// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Read-only reader for Claude Code session transcripts: which one is an
//! agent thread's own, and which message each prompt injection followed.
//!
//! Transcripts live at `~/.claude/projects/<slug>/<session>.jsonl`
//! (Claude-Code-owned; agent-ways is a read-only consumer). This reader
//! recovers the **foreign key** the firing-event log lacks. Every
//! `UserPromptSubmit` hook injection is recorded as an `attachment` line whose
//! `parentUuid` chain walks back to the `user` message it augmented, so the
//! message a set of ways was injected into is recoverable post-hoc, without any
//! fire-time capture and even for historical sessions.
//!
//! [`prompt_turns`] is deliberately *not* a general transcript parser: it extracts only
//! `(timestamp, user-message uuid)` per prompt injection. Absence and truncation
//! are normal (return empty), never an error.
//!
//! References:
//! - ADR-153 §3: the transcript key that upgrades the introspection join.

use claude_sessions::ClaudeDir;
use harness_api::Thread;
use std::collections::HashMap;
use std::path::PathBuf;
use ways_core::introspection::PromptTurn;

/// The transcript of `thread` under `claude`. For the main agent: the one the
/// hook's payload named when it names this session, else the session-id
/// lookup. For a subagent: its `agent-<id>.jsonl` under the session's
/// `subagents/` directory. The parent's transcript never stands in for a
/// subagent's.
pub fn of_thread(claude: &ClaudeDir, thread: &Thread<'_>) -> Option<PathBuf> {
    match thread.agent {
        None => session_transcript(claude, thread),
        Some(agent) => subagent_transcript(claude, thread, agent),
    }
}

/// The session's own transcript: the hook's when its stem is the session id,
/// else the session-id lookup.
fn session_transcript(claude: &ClaudeDir, thread: &Thread<'_>) -> Option<PathBuf> {
    thread
        .named
        .map(PathBuf::from)
        .filter(|t| t.file_stem().is_some_and(|s| s == thread.session_id) && t.is_file())
        .or_else(|| claude.find_transcript(thread.project, thread.session_id))
}

/// A subagent's transcript. Claude Code writes a Task subagent's to
/// `<session>/subagents/agent-<id>.jsonl` and a workflow agent's to
/// `<session>/subagents/workflows/<run>/agent-<id>.jsonl`, beside the
/// session's own `<session>.jsonl`. Claude Code's hooks reference says a
/// hook's `transcript_path` always names the main session's transcript, so
/// the first branch below does not fire today; it keeps the lookup right if
/// a hook ever names the subagent's own file.
fn subagent_transcript(claude: &ClaudeDir, thread: &Thread<'_>, agent: &str) -> Option<PathBuf> {
    let file = format!("agent-{agent}.jsonl");
    let named = thread.named.map(PathBuf::from);
    if let Some(t) = named.filter(|t| t.file_name().is_some_and(|n| n == file.as_str()) && t.is_file()) {
        return Some(t);
    }
    let subagents = session_transcript(claude, thread)?.with_extension("").join("subagents");
    let direct = subagents.join(&file);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(subagents.join("workflows"))
        .ok()?
        .flatten()
        .map(|run| run.path().join(&file))
        .find(|p| p.is_file())
}

/// Resolve every `UserPromptSubmit` injection in a session's transcript
/// under `claude` to its triggering user message. Empty when the transcript
/// is absent or unreadable.
pub fn prompt_turns(claude: &ClaudeDir, project: &str, session_id: &str) -> Vec<PromptTurn> {
    let transcript = claude.find_transcript(Some(project), session_id);
    match transcript.and_then(|p| std::fs::read_to_string(p).ok()) {
        Some(content) => prompt_turns_from_str(&content),
        None => Vec::new(),
    }
}

/// Pure core: parse a transcript's JSONL text into resolved prompt turns.
/// Factored out so the `parentUuid`-walk is testable against a fixture string.
pub fn prompt_turns_from_str(content: &str) -> Vec<PromptTurn> {
    // uuid -> (parentUuid, type). Only the fields the walk needs are retained, so
    // even a large transcript stays light.
    let mut parent_of: HashMap<String, (Option<String>, String)> = HashMap::new();
    // (ts, own uuid) for each UserPromptSubmit attachment, in file order.
    let mut injections: Vec<(String, String)> = Vec::new();

    for line in content.lines() {
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(_) => continue,
        };
        let Some(uuid) = v["uuid"].as_str() else {
            continue;
        };
        let ty = v["type"].as_str().unwrap_or("").to_string();
        let parent = v["parentUuid"].as_str().map(|s| s.to_string());
        if ty == "attachment" && v["attachment"]["hookEvent"].as_str() == Some("UserPromptSubmit")
        {
            let ts = v["timestamp"].as_str().unwrap_or("").to_string();
            injections.push((ts, uuid.to_string()));
        }
        parent_of.insert(uuid.to_string(), (parent, ty));
    }

    injections
        .into_iter()
        .filter_map(|(ts, uuid)| {
            walk_to_user(&uuid, &parent_of).map(|user_uuid| PromptTurn { ts, user_uuid })
        })
        .collect()
}

/// Follow `parentUuid` from `start` back to the first `type == "user"` entry.
/// Bounded so a malformed/cyclic chain can't loop forever.
fn walk_to_user(start: &str, parent_of: &HashMap<String, (Option<String>, String)>) -> Option<String> {
    let mut cur = start.to_string();
    for _ in 0..64 {
        let (parent, _) = parent_of.get(&cur)?;
        let parent = parent.as_ref()?;
        let (_, ty) = parent_of.get(parent)?;
        if ty == "user" {
            return Some(parent.clone());
        }
        cur = parent.clone();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_ups_injection_to_its_user_message() {
        // user message → an intervening attachment → the UserPromptSubmit
        // injection. The parentUuid chain must walk from the injection back to
        // the user message, skipping the intervening attachment.
        let jsonl = [
            r#"{"uuid":"u1","parentUuid":"a0","type":"user","timestamp":"2026-01-01T00:00:00.000Z"}"#,
            r#"{"uuid":"mid","parentUuid":"u1","type":"attachment","timestamp":"2026-01-01T00:00:01.000Z"}"#,
            r#"{"uuid":"ups","parentUuid":"mid","type":"attachment","timestamp":"2026-01-01T00:00:01.200Z","attachment":{"hookEvent":"UserPromptSubmit","content":"[ways]"}}"#,
            r#"{"uuid":"asst","parentUuid":"ups","type":"assistant","timestamp":"2026-01-01T00:00:02.000Z"}"#,
        ]
        .join("\n");

        let turns = prompt_turns_from_str(&jsonl);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].user_uuid, "u1");
        assert_eq!(turns[0].ts, "2026-01-01T00:00:01.200Z");
    }

    #[test]
    fn ignores_non_ups_and_unresolvable() {
        let jsonl = [
            // A PreToolUse hook attachment — not a prompt injection.
            r#"{"uuid":"x","parentUuid":"u1","type":"attachment","attachment":{"hookEvent":"PreToolUse"}}"#,
            // A UPS injection whose chain never reaches a user message.
            r#"{"uuid":"orphan","parentUuid":"missing","type":"attachment","timestamp":"t","attachment":{"hookEvent":"UserPromptSubmit"}}"#,
            r#"garbage-not-json"#,
        ]
        .join("\n");
        assert!(prompt_turns_from_str(&jsonl).is_empty());
    }
}
