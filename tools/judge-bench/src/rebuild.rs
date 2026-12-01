// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A recorded scan's turns, rebuilt from the agent's transcript as it stood
//! when the scan ran.
//!
//! The lanes build their turns in `ways-cli` (`cmd/scan/*.rs`), a binary
//! crate this one cannot link, so the few functions they use are ported
//! here, each naming its source. What each lane sends:
//!
//! | Lane | Turns |
//! |---|---|
//! | command | the request, then [`bash_call`] of the Bash call |
//! | file | the request, then `About to edit: <file_path>` |
//! | tool | the request, then `About to use the <tool> tool.` |
//! | post_tool | the request, then `Used the <tool> tool.` |
//! | task | the Agent call's prompt, lowercased |
//! | state | the prompt, or the request when the prompt is an envelope |
//! | prompt | the prompt, lowercased (the profile's one turn drops the reply before it) |
//!
//! "The request" is the agent's last human turn ([`requests`]), read
//! back from the scan's time. The transcript is cut at the scan's second,
//! so a record written in that second after the hook is read as before it.

use std::path::{Path, PathBuf};

use serde_json::Value;
use ways_agent_core::judge::{Role, Turn};

use crate::time;

/// One transcript line with its time, parsed on demand.
pub struct Line {
    pub secs: Option<i64>,
    pub raw: String,
}

impl Line {
    fn json(&self) -> Option<Value> {
        serde_json::from_str(&self.raw).ok()
    }
}

/// The agent's transcript: the session's own for `main`, a subagent's
/// under the session's `subagents/` directory otherwise.
pub fn transcript_path(session: &str, agent: &str) -> Option<PathBuf> {
    let projects = ways_core::paths::claude_dir().projects_dir();
    let name = match agent {
        "main" => format!("{session}.jsonl"),
        a => format!("{session}/subagents/agent-{a}.jsonl"),
    };
    std::fs::read_dir(projects).ok()?.flatten().map(|d| d.path().join(&name)).find(|p| p.is_file())
}

/// Every line of `path` with its time; a line with none takes the time of
/// the line before it.
pub fn load(path: &Path) -> std::io::Result<Vec<Line>> {
    let text = std::fs::read_to_string(path)?;
    let mut last = None;
    Ok(text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let secs = l.find("\"timestamp\":\"").and_then(|i| time::secs(&l[i + 13..])).or(last);
            last = secs;
            Line { secs, raw: l.to_string() }
        })
        .collect())
}

/// The number of lines written up to and including second `at`.
pub fn cut(lines: &[Line], at: i64) -> usize {
    lines.iter().position(|l| l.secs.is_some_and(|s| s > at)).unwrap_or(lines.len())
}

/// The newest `k` human turns before `end`, newest first ([`request_text`]);
/// with none, the first line's (a subagent's brief). The first is the
/// request the tool lanes read.
///
/// Port of `ways-cli` `lookbehind::recent_turns_in`, without its 32 MB cap.
pub fn requests(lines: &[Line], end: usize, k: usize) -> Vec<String> {
    let found: Vec<String> = lines[..end]
        .iter()
        .rev()
        .filter(|l| l.raw.contains("\"user\"") || l.raw.contains("\"queued_command\""))
        .filter_map(|l| request_text(&l.json()?))
        .take(k)
        .collect();
    if !found.is_empty() {
        return found;
    }
    lines.first().and_then(|l| request_text(&l.json()?)).into_iter().collect()
}

/// The text of the newest assistant record before `end` that has any:
/// the reply a prompt answers.
pub fn reply_before(lines: &[Line], end: usize) -> Option<String> {
    lines[..end].iter().rev().filter(|l| l.raw.contains("\"assistant\"")).find_map(|l| {
        let v = l.json()?;
        if turn_role(&v) != Some("assistant") {
            return None;
        }
        joined_text(v.pointer("/message/content"))
    })
}

/// The newest `tool_use` block before `end` that `pick` accepts, with its name.
pub fn tool_use(lines: &[Line], end: usize, pick: impl Fn(&str, &Value) -> bool) -> Option<(String, Value)> {
    lines[..end].iter().rev().filter(|l| l.raw.contains("\"tool_use\"")).find_map(|l| {
        let v = l.json()?;
        if turn_role(&v) != Some("assistant") {
            return None;
        }
        v.pointer("/message/content")?.as_array()?.iter().rev().find_map(|b| {
            let name = b.get("name")?.as_str()?;
            let input = b.get("input")?;
            (b.get("type")?.as_str()? == "tool_use" && pick(name, input)).then(|| (name.to_string(), input.clone()))
        })
    })
}

/// The call a PostToolUse hook follows: the tool whose result is the
/// newest before `end`, when `pick` accepts its name. Returns the name,
/// the call's input, and the result's `toolUseResult.type` when it has one
/// (a Write's `create` or `update`).
pub fn last_result(lines: &[Line], end: usize, pick: impl Fn(&str) -> bool) -> Option<(String, Value, Option<String>)> {
    let (id, kind) = lines[..end].iter().rev().filter(|l| l.raw.contains("\"tool_result\"")).find_map(|l| {
        let v = l.json()?;
        let id = v.pointer("/message/content")?.as_array()?.iter().find_map(|b| b.get("tool_use_id")?.as_str().map(str::to_string))?;
        Some((id, v.pointer("/toolUseResult/type").and_then(Value::as_str).map(str::to_string)))
    })?;
    let call = lines[..end].iter().rev().filter(|l| l.raw.contains(&id) && l.raw.contains("\"tool_use\"")).find_map(|l| {
        let v = l.json()?;
        v.pointer("/message/content")?.as_array()?.iter().find_map(|b| {
            (b.get("id")?.as_str()? == id).then(|| Some((b.get("name")?.as_str()?.to_string(), b.get("input").cloned().unwrap_or(Value::Null)))).flatten()
        })
    })?;
    pick(&call.0).then_some((call.0, call.1, kind))
}

/// The prompt a UserPromptSubmit scan at `at` read: the prompt record
/// closest to that second, from 15 s before it to 5 s after, the later on a
/// tie. A typed prompt is written in the scan's second; a message folded
/// into a running turn (a peer's, a subagent's hand-back) is written when
/// it is queued, some seconds before its hook runs. `skip_envelopes` leaves
/// out the harness envelopes the prompt lane drops before it judges.
pub fn prompt_at(lines: &[Line], at: i64, skip_envelopes: bool) -> Option<(usize, String)> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.secs.is_some_and(|s| (at - 15..=at + 5).contains(&s)))
        .filter(|(_, l)| l.raw.contains("\"user\"") || l.raw.contains("\"queued_command\""))
        .filter_map(|(i, l)| Some(((l.secs? - at).abs(), l.secs?, i, prompt_text(&l.json()?)?)))
        .filter(|(_, _, _, t)| !(skip_envelopes && is_system_envelope(t)))
        .min_by_key(|(d, s, _, _)| (*d, -*s))
        .map(|(_, _, i, t)| (i, t))
}

/// The text of any record a UserPromptSubmit hook can carry: a user turn
/// that is not a tool result, of any origin, or a queued command.
fn prompt_text(v: &Value) -> Option<String> {
    if v.get("type").and_then(Value::as_str) == Some("attachment") {
        let a = v.get("attachment")?;
        return (a.get("type").and_then(Value::as_str) == Some("queued_command")).then(|| joined_text(a.get("prompt"))).flatten();
    }
    let content = v.get("message").and_then(|m| m.get("content"));
    let text = (turn_role(v) == Some("user") && is_human_message(content)).then(|| joined_text(content)).flatten()?;
    Some(peer_message(&text).unwrap_or(text))
}

/// A peer's message as its UserPromptSubmit hook reads it: the transcript
/// records it after a `Another Claude session sent a message:` line and
/// with a footer after the closing tag, and the hook's prompt has neither.
/// Found by token counts against the live calls (judge-bench `check`).
fn peer_message(text: &str) -> Option<String> {
    let body = text.strip_prefix("Another Claude session sent a message:")?.trim_start();
    let close = ["</agent-message>", "</teammate-message>"].iter().filter_map(|t| body.find(t).map(|i| i + t.len())).min()?;
    Some(body[..close].to_string())
}

/// The Bash call as the judge reads it. Port of `ways-cli`
/// `scan::judged::bash_call`: the described block, then `$ ` and the
/// command cut to 400 characters.
pub fn bash_call(command: &str, description: Option<&str>) -> String {
    let segments = command_describer::parse(command);
    let summaries = command_describer::Summaries::load(&ways_core::paths::tldr_summaries()).unwrap_or_default();
    let block = command_describer::described_block(description.unwrap_or(""), &segments, &summaries);
    format!("{}\n$ {}", block.trim_end(), cut_chars(command, 400))
}

fn cut_chars(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Port of `ways-cli` `scan::prompt::is_system_envelope`.
pub fn is_system_envelope(s: &str) -> bool {
    let t = s.trim_start().to_ascii_lowercase();
    [
        "<task-notification",
        "<system-reminder",
        "<local-command",
        "<command-",
        "<persisted-output",
        "[attend",
        "silence is a valid reply to the messages below;",
        "base directory for this skill:",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

pub fn user(text: String) -> Turn {
    Turn { role: Role::User, text }
}

pub fn assistant(text: String) -> Turn {
    Turn { role: Role::Assistant, text }
}

// ── Port of ways-cli cmd/scan/lookbehind.rs ─────────────────────────────

/// The text of a record that asks the agent for something: a typed prompt,
/// a subagent's brief, a lead's message, a `/goal` continuation.
fn request_text(v: &Value) -> Option<String> {
    if v.get("type").and_then(Value::as_str) == Some("attachment") {
        let a = v.get("attachment")?;
        let asked = a.get("type").and_then(Value::as_str) == Some("queued_command")
            && (a.get("humanTurn").and_then(Value::as_bool) == Some(true)
                || a.get("origin").and_then(|o| o.get("kind")).and_then(Value::as_str).is_some_and(asks));
        return asked.then(|| joined_text(a.get("prompt"))).flatten();
    }
    if turn_role(v) != Some("user") {
        return None;
    }
    let content = v.get("message").and_then(|m| m.get("content"));
    if !is_human_message(content) {
        return None;
    }
    match v.get("origin").and_then(|o| o.get("kind")).and_then(Value::as_str) {
        Some(kind) if asks(kind) => {}
        Some(_) => return None,
        None => {
            let flag = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
            if flag("isMeta") || flag("isCompactSummary") {
                return None;
            }
        }
    }
    let text = joined_text(content)?;
    let harness = v.get("origin").is_none() && HARNESS_PREFIXES.iter().any(|p| text.starts_with(p));
    (!harness).then_some(text)
}

fn asks(kind: &str) -> bool {
    matches!(kind, "human" | "coordinator" | "auto-continuation")
}

const HARNESS_PREFIXES: &[&str] = &[
    "<command-name>",
    "<command-message>",
    "<local-command-",
    "<bash-input>",
    "<bash-stdout>",
    "<bash-stderr>",
    "<task-notification>",
    "[Request interrupted",
    "Another Claude session sent a message",
];

fn joined_text(content: Option<&Value>) -> Option<String> {
    let text: Vec<&str> = match content {
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect(),
        _ => vec![],
    };
    let joined = text.iter().filter(|t| !t.trim().is_empty()).copied().collect::<Vec<_>>().join(" ");
    let joined = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    (!joined.is_empty()).then_some(joined)
}

fn turn_role(v: &Value) -> Option<&str> {
    let role = v.get("message")?.get("role")?.as_str()?;
    (v.get("type").and_then(Value::as_str) == Some(role)).then_some(role)
}

fn is_human_message(content: Option<&Value>) -> bool {
    match content {
        Some(Value::String(_)) => true,
        Some(Value::Array(blocks)) => {
            let ty = |b: &Value| b.get("type").and_then(Value::as_str).map(str::to_string);
            blocks.iter().any(|b| ty(b).as_deref() == Some("text")) && !blocks.iter().any(|b| ty(b).as_deref() == Some("tool_result"))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_message_loses_its_header_and_footer() {
        let record = "Another Claude session sent a message:\n<agent-message from=\"x\">\nhi\n</agent-message>\nfooter about permission laundering";
        assert_eq!(peer_message(record).as_deref(), Some("<agent-message from=\"x\">\nhi\n</agent-message>"));
        assert_eq!(peer_message("a typed prompt"), None);
    }

    #[test]
    fn a_human_turn_is_a_request_and_a_tool_result_is_not() {
        let typed: Value = serde_json::json!({"type": "user", "origin": {"kind": "human"}, "message": {"role": "user", "content": "fix  the\nbug"}});
        let result: Value = serde_json::json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "content": "x"}]}});
        let peer: Value = serde_json::json!({"type": "user", "origin": {"kind": "peer"}, "message": {"role": "user", "content": "hello"}});
        assert_eq!(request_text(&typed).as_deref(), Some("fix the bug"));
        assert_eq!(request_text(&result), None);
        assert_eq!(request_text(&peer), None);
        assert_eq!(prompt_text(&peer).as_deref(), Some("hello"));
    }

    #[test]
    fn the_bash_call_ends_with_the_command_cut_to_400() {
        let long = "x".repeat(450);
        let call = bash_call(&long, Some("print x"));
        assert!(call.ends_with(&format!("$ {}…", "x".repeat(400))), "{call}");
    }
}
