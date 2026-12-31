// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What `ways context` reads of Claude Code beside the fill: which
//! transcript is the caller's, and the usage of its last turns.

use anyhow::Result;
use std::path::{Path, PathBuf};

/// One assistant message's API usage, as the transcript records it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct UsageEntry {
    /// ISO-8601 timestamp as written in the transcript.
    pub at: String,
    /// The same instant as Unix seconds, 0 when the timestamp did not parse.
    pub at_epoch: u64,
    pub model: String,
    pub input: u64,
    pub cache_read: u64,
    pub cache_creation: u64,
    pub output: u64,
    /// Cache tier the write landed on: "1h", "5m", or "" when nothing was written.
    pub tier: String,
}

/// How many assistant usage entries [`usage_tail`] carries. A ten-step turn
/// inside one sensor poll interval still fits with room to spare.
pub const USAGE_TAIL_LEN: usize = 32;

/// The transcript `ways context` reads for a shell no session is known for:
/// the newest of `project_dir`, or without one that of the session Claude
/// Code names in this shell, else the newest of the caller's project.
pub fn locate(project_dir: Option<&str>) -> Result<PathBuf> {
    let var = harness_api::HarnessKind::ClaudeCode.registered().session_var;
    resolve_transcript(project_dir, None, std::env::var(var).ok().as_deref(), &crate::transcripts_root())
}

/// The last [`USAGE_TAIL_LEN`] turns' usage in the transcript at `path`,
/// oldest first; empty when it cannot be read.
///
/// References:
/// - ADR-182: the keepwarm sensor reads the idle clock and the cache verdict
///   from these.
pub fn usage_tail(path: &Path) -> Vec<UsageEntry> {
    std::fs::read_to_string(path).map(|content| read_usage_tail(&content, USAGE_TAIL_LEN)).unwrap_or_default()
}

/// Resolve which transcript file to read from the caller's inputs and the
/// ambient session environment. Kept pure w.r.t. globals — the env session id
/// and projects root are passed in — so the precedence below is unit-testable.
///
/// Precedence:
///   1. an explicit `session_id`;
///   2. otherwise, when no explicit `project_dir` was given, the *current*
///      session id from the environment (`CLAUDE_CODE_SESSION_ID`). This is
///      cwd-independent: it is what lets `ways context` report the live session
///      even when the shell cwd has drifted from the project — the failure the
///      `wrap` / `context-status` skills hit when they run the gauge from
///      wherever the agent's shell happens to sit;
///   3. finally, with no session id at all, the `project_dir` /
///      `CLAUDE_PROJECT_DIR` / cwd slug plus the newest transcript in that
///      project.
///
/// A session id that names no transcript is an error, never a reason to fall
/// back to step 3: the newest transcript in the project can be another
/// session's, and its fill would be reported as this one's (#1361).
fn resolve_transcript(
    project_dir: Option<&str>,
    session_id: Option<&str>,
    env_session_id: Option<&str>,
    projects_root: &Path,
) -> Result<PathBuf> {
    let env_session_id = env_session_id.filter(|s| !s.is_empty() && project_dir.is_none());
    if let Some(sid) = session_id.or(env_session_id) {
        return claude_sessions::find_transcript_in(projects_root, None, sid)
            .ok_or_else(|| anyhow::anyhow!("No transcript found for session: {sid}"));
    }

    let project = project_dir
        .map(|s| s.to_string())
        .or_else(ways_core::util::project_root)
        .unwrap_or_else(|| ".".to_string());

    claude_sessions::find_project_dir_in(projects_root, &project)
        .and_then(|dir| claude_sessions::newest_transcript(&dir))
        .ok_or_else(|| anyhow::anyhow!("No active transcript found for project: {project}"))
}

/// The last `n` assistant messages that carry usage, oldest first. Sentinel
/// turns (`<synthetic>`) carry no usage and are skipped by the usage check.
///
/// Claude Code writes one transcript line per content block, and every line
/// of one response carries the same `message.id` and the same usage. One
/// entry per id, keyed on the last line written, so its timestamp is the
/// latest one for that response.
fn read_usage_tail(content: &str, n: usize) -> Vec<UsageEntry> {
    let mut tail: Vec<UsageEntry> = Vec::new();
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for line in content.lines().rev() {
        if tail.len() >= n {
            break;
        }
        if !line.contains("cache_read_input_tokens") {
            continue;
        }
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if val.get("type").and_then(|t| t.as_str()) != Some("assistant") {
            continue;
        }
        let Some(message) = val.get("message") else { continue };
        let Some(usage) = message.get("usage") else { continue };
        if let Some(id) = message.get("id").and_then(|i| i.as_str()) {
            if !seen_ids.insert(id.to_string()) {
                continue;
            }
        }
        let at = val.get("timestamp").and_then(|t| t.as_str()).unwrap_or("").to_string();
        let creation = usage.get("cache_creation");
        let tier_tokens = |key: &str| {
            creation.and_then(|c| c.get(key)).and_then(|v| v.as_u64()).unwrap_or(0)
        };
        let tier = if tier_tokens("ephemeral_1h_input_tokens") > 0 {
            "1h"
        } else if tier_tokens("ephemeral_5m_input_tokens") > 0 {
            "5m"
        } else {
            ""
        };
        tail.push(UsageEntry {
            at_epoch: agent_fmt::when::parse_utc_iso(&at).unwrap_or(0),
            at,
            model: message.get("model").and_then(|m| m.as_str()).unwrap_or("").to_string(),
            input: usage["input_tokens"].as_u64().unwrap_or(0),
            cache_read: usage["cache_read_input_tokens"].as_u64().unwrap_or(0),
            cache_creation: usage["cache_creation_input_tokens"].as_u64().unwrap_or(0),
            output: usage["output_tokens"].as_u64().unwrap_or(0),
            tier: tier.to_string(),
        });
    }
    tail.reverse();
    tail
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a temp projects root with `<slug>/<sid>.jsonl` transcripts.
    /// Unique per call site via `line!()` so parallel tests don't collide;
    /// no env mutation, no `tempfile` dependency.
    fn temp_projects_root(unique: u32, transcripts: &[(&str, &str)]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("ways_ctx_test_{}_{}", std::process::id(), unique));
        let _ = std::fs::remove_dir_all(&root);
        for (slug, sid) in transcripts {
            let dir = root.join(slug);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{sid}.jsonl")), "{}\n").unwrap();
        }
        root
    }

    #[test]
    fn env_session_id_resolves_regardless_of_cwd() {
        // The bug: `ways context` from a drifted cwd found nothing. With the
        // session id from the environment, it locates the transcript by id in
        // any project dir — no --project, no matching cwd needed.
        let root = temp_projects_root(line!(), &[("-home-aaron-someproj", "sid-abc")]);
        let got = resolve_transcript(None, None, Some("sid-abc"), &root).unwrap();
        assert_eq!(got, root.join("-home-aaron-someproj/sid-abc.jsonl"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn explicit_session_id_takes_precedence_over_env() {
        let root = temp_projects_root(line!(), &[("-p", "explicit-sid"), ("-q", "env-sid")]);
        let got = resolve_transcript(None, Some("explicit-sid"), Some("env-sid"), &root).unwrap();
        assert_eq!(got, root.join("-p/explicit-sid.jsonl"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn explicit_project_ignores_env_session_id() {
        // A caller-supplied --project targets that project's newest transcript,
        // not whatever session the environment names.
        let root = temp_projects_root(
            line!(),
            &[
                ("-home-aaron-target", "proj-sid"),
                ("-elsewhere", "env-sid"),
            ],
        );
        let got =
            resolve_transcript(Some("/home/aaron/target"), None, Some("env-sid"), &root).unwrap();
        assert_eq!(got, root.join("-home-aaron-target/proj-sid.jsonl"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn explicit_long_project_finds_its_truncated_dir() {
        // Claude Code cuts a slug over 200 characters and appends a hash; the
        // project branch looked for the uncut slug and found nothing.
        let project = format!("/srv/{}", "deep_dir/".repeat(30));
        let project = project.trim_end_matches('/');
        let name = claude_sessions::project_slug(project);
        // The hash Claude Code 2.1.287 computes for this path, under node.
        assert!(name.ends_with("-deep-d-8gbmig"), "{name}");
        let root = temp_projects_root(line!(), &[(name.as_str(), "sid-long")]);
        let got = resolve_transcript(Some(project), None, None, &root).unwrap();
        assert_eq!(got, root.join(&name).join("sid-long.jsonl"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn env_session_id_with_missing_transcript_errors_and_does_not_guess() {
        // #1361: a session id names one transcript. When it is not found, the
        // newest transcript of the project may be any session's, so reading it
        // would report another session's fill as this one's. The project here
        // holds such a transcript, where the heuristic would find it.
        let project = ways_core::util::project_root().unwrap_or_else(|| ".".to_string());
        let slug = claude_sessions::project_slug(&project);
        let root = temp_projects_root(line!(), &[(slug.as_str(), "someone-else")]);
        let err = resolve_transcript(None, None, Some("ghost-sid"), &root).unwrap_err();
        assert!(err.to_string().contains("No transcript found for session: ghost-sid"), "{err}");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn empty_env_session_id_does_not_short_circuit() {
        // An empty CLAUDE_CODE_SESSION_ID with no --project must reach the
        // is_none() branch, be dropped by the non-empty filter, and fall
        // through to the heuristic (error against the empty projects root) —
        // never a spurious scan for a `.jsonl` file with an empty stem.
        let root = temp_projects_root(line!(), &[]);
        let err = resolve_transcript(None, None, Some(""), &root).unwrap_err();
        assert!(err.to_string().contains("No active transcript"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn usage_tail_is_oldest_first_and_skips_non_assistant_lines() {
        let a = r#"{"type":"assistant","timestamp":"2026-09-17T20:00:00Z","message":{"model":"claude-fable-5-1","usage":{"input_tokens":10,"cache_creation_input_tokens":90000,"cache_read_input_tokens":0,"output_tokens":5,"cache_creation":{"ephemeral_1h_input_tokens":90000,"ephemeral_5m_input_tokens":0}}}}"#;
        let user = r#"{"type":"user","timestamp":"2026-09-17T20:01:00Z","message":{"content":"cache_read_input_tokens in a prompt"}}"#;
        let b = r#"{"type":"assistant","timestamp":"2026-09-17T20:02:00Z","message":{"model":"claude-fable-5-1","usage":{"input_tokens":3,"cache_creation_input_tokens":120,"cache_read_input_tokens":90000,"output_tokens":2}}}"#;
        let content = format!("{a}\n{user}\n{b}\n");
        let tail = read_usage_tail(&content, 32);
        assert_eq!(tail.len(), 2);
        assert_eq!(tail[0].cache_creation, 90000);
        assert_eq!(tail[0].tier, "1h");
        assert_eq!(tail[0].at_epoch, 1_789_675_200);
        assert_eq!(tail[1].cache_read, 90000);
        assert_eq!(tail[1].tier, "");
        assert_eq!(read_usage_tail(&content, 1)[0].at, "2026-09-17T20:02:00Z");
    }

    #[test]
    fn usage_tail_collapses_the_lines_of_one_response() {
        // One response, three content blocks, three lines with the same id and usage.
        let line = |ts: &str| format!(r#"{{"type":"assistant","timestamp":"{ts}","message":{{"id":"msg_1","model":"claude-fable-5-1","usage":{{"input_tokens":3,"cache_creation_input_tokens":24000,"cache_read_input_tokens":23805,"output_tokens":2}}}}}}"#);
        let content = format!("{}\n{}\n{}\n", line("2026-09-17T20:02:00Z"), line("2026-09-17T20:02:01Z"), line("2026-09-17T20:02:02Z"));
        let tail = read_usage_tail(&content, 32);
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].at, "2026-09-17T20:02:02Z");
    }
}
