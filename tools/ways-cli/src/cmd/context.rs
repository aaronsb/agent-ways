// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Context window usage — accurate token counts from transcript API data.
//!
//! Replaces: scripts/context-usage.sh
//! Reads the active transcript's API usage data for real token counts,
//! detects the model and context window size, provides JSON and human output.

use anyhow::Result;
use serde_json::json;
use std::path::{Path, PathBuf};
use harness_api::HarnessKind;
use harness_claude::usage;
use ways_core::context_fill::Owner;
use ways_core::context_window::WindowSource;

pub struct ContextInfo {
    pub tokens_used: u64,
    pub tokens_total: u64,
    pub tokens_remaining: u64,
    pub pct_used: u64,
    pub pct_remaining: u64,
    pub model: String,
    pub method: String,
    pub session: String,
    /// How `tokens_total` was arrived at (ADR-166). Carried so a defaulted window
    /// is never mistaken for a detected one — the failure that let a 1M Fable
    /// session report 106% of a 200k window.
    pub window_source: WindowSource,
    /// The transcript file the figures were read from.
    pub transcript: String,
    /// The last assistant usage entries, oldest first (ADR-182). The keepwarm
    /// sensor reads the idle clock and the cache verdict from these.
    pub usage_tail: Vec<UsageEntry>,
}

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

/// How many assistant usage entries `usage_tail` carries. A ten-step turn
/// inside one sensor poll interval still fits with room to spare.
pub const USAGE_TAIL_LEN: usize = 32;

/// Get context info for the current session. Used by `ways context` and `ways session ways`.
///
/// When `session_id` is provided, the transcript is located by scanning
/// `~/.claude/projects/*/<session_id>.jsonl` — this is robust against
/// cwd/project mismatches (e.g. a session rooted in `~/.claude` while the
/// shell cwd is elsewhere). Falls back to `project_dir` + newest-transcript
/// lookup when no session id is given.
pub fn get_context(project_dir: Option<&str>) -> Result<ContextInfo> {
    get_context_inner(project_dir, None)
}

/// Like `get_context`, but pinned to a known session id. Locates the
/// transcript by session id across all project dirs rather than guessing
/// the project from cwd.
pub fn get_context_for_session(session_id: &str) -> Result<ContextInfo> {
    get_context_inner(None, Some(session_id))
}

/// Like `get_context`, but reads one named transcript file. This is the path
/// a hook payload hands over as `transcript_path`: authoritative for the
/// invoking agent (a subagent's own transcript, not its parent's) and free of
/// the directory walk the session-id lookup pays.
pub fn get_context_for_transcript(transcript: &str) -> Result<ContextInfo> {
    let path = PathBuf::from(transcript);
    if !path.is_file() {
        anyhow::bail!("No transcript at: {transcript}");
    }
    context_from_transcript(path)
}

/// The project heuristic for a session already known by id: the newest
/// transcript of `project_dir`, for a Claude Code session whose own is not
/// found. An error for a session of another harness, whose figures no Claude
/// Code transcript holds.
pub fn get_context_near_session(session_id: &str, project_dir: &str) -> Result<ContextInfo> {
    claude_only(crate::session::harness_of_session(session_id))?;
    get_context(Some(project_dir))
}

/// Refuse a harness other than Claude Code: the gauge reads Claude Code's
/// transcripts, so any figure it gave would be another session's.
fn claude_only(harness: HarnessKind) -> Result<()> {
    if harness != HarnessKind::ClaudeCode {
        anyhow::bail!("context usage is unavailable for a {} session: ways reads it from Claude Code transcripts only", harness.registered().name);
    }
    Ok(())
}

/// The harness this process runs in, by the resolvers attend and the MCP
/// server ask, in their order: Claude Code's process walk first, so a Claude
/// Code session started from a Codex shell keeps its own gauge though it
/// inherits `CODEX_THREAD_ID`, and a Codex session started from a Claude Code
/// shell is Codex. Where neither finds one, the variable the tool shell sets
/// decides. `None` in a person's own shell.
///
/// References:
/// - ADR-420 item 2, Discover: the resolvers and their order.
fn caller_harness() -> Option<HarnessKind> {
    let claude = harness_claude::ClaudeCode::user();
    let registered = attend_presence::registry::Registered::user();
    harness_api::resolve_first(&[&claude, &registered], std::process::id())
        .harness()
        .or_else(|| ways_core::handoff::shell_member(&|name| std::env::var(name).ok()).map(|(harness, _)| harness))
}

/// Accurate context-fill percentage (0–100) from a transcript file path.
///
/// The `context-threshold` trigger in `scan/state.rs` reads this; it is the
/// same measurement `ways context` prints ([`usage::measure`]): real
/// API token counts divided by the model window. The transcript *file* is far
/// larger than the live context (it holds full tool output, persisted-output
/// blobs that aren't in context, and JSON envelope overhead), so its byte size
/// is never the gauge.
///
/// References:
/// - ADR-166: the one resolver for a model's context window.
pub fn pct_used_from_transcript(transcript: &str) -> Option<u64> {
    let fill = usage::measure_transcript(Path::new(transcript), Owner::Own).ok()?;
    (fill.window.tokens > 0).then(|| fill.pct_used())
}

fn get_context_inner(project_dir: Option<&str>, session_id: Option<&str>) -> Result<ContextInfo> {
    let projects_root = projects_root();
    let env_session_id = std::env::var("CLAUDE_CODE_SESSION_ID").ok();
    let transcript = resolve_transcript(
        project_dir,
        session_id,
        env_session_id.as_deref(),
        &projects_root,
    )?;
    context_from_transcript(transcript)
}

/// Read one transcript file into a `ContextInfo`: model, window, usage.
fn context_from_transcript(transcript: PathBuf) -> Result<ContextInfo> {
    let session = transcript
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    let content = std::fs::read_to_string(&transcript)?;
    let fill = usage::measure(&content, Owner::Own);
    let pct_used = fill.pct_used();
    let usage_tail = read_usage_tail(&content, USAGE_TAIL_LEN);

    Ok(ContextInfo {
        tokens_used: fill.tokens_used,
        tokens_total: fill.window.tokens,
        tokens_remaining: fill.tokens_remaining(),
        pct_used,
        pct_remaining: 100u64.saturating_sub(pct_used),
        method: fill.method.as_str().to_string(),
        model: fill.model.unwrap_or_else(|| UNKNOWN_MODEL.to_string()),
        session,
        window_source: fill.window.source,
        transcript: transcript.to_string_lossy().to_string(),
        usage_tail,
    })
}

/// Resolve which transcript file to read from the caller's inputs and the
/// ambient session environment. Kept pure w.r.t. globals — the env session id
/// and projects root are passed in — so the precedence below is unit-testable.
///
/// Precedence:
///   1. an explicit `session_id` (e.g. `get_context_for_session`);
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
        .or_else(crate::util::project_root)
        .unwrap_or_else(|| ".".to_string());

    claude_sessions::find_project_dir_in(projects_root, &project)
        .and_then(|dir| claude_sessions::newest_transcript(&dir))
        .ok_or_else(|| anyhow::anyhow!("No active transcript found for project: {project}"))
}

pub fn run(project: Option<&str>, session: Option<&str>, json_out: bool) -> Result<()> {
    let ctx = match (session, project) {
        (Some(sid), _) => {
            claude_only(crate::session::harness_of_session(sid))?;
            get_context_for_session(sid)?
        }
        (None, Some(_)) => get_context(project)?,
        (None, None) => {
            if let Some(harness) = caller_harness() {
                claude_only(harness)?;
            }
            get_context(None)?
        }
    };

    if json_out {
        let output = json!({
            "tokens_used": ctx.tokens_used,
            "tokens_remaining": ctx.tokens_remaining,
            "tokens_total": ctx.tokens_total,
            "pct_used": ctx.pct_used,
            "pct_remaining": ctx.pct_remaining,
            "model": ctx.model,
            "method": ctx.method,
            "session": ctx.session,
            "window_source": ctx.window_source.as_str(),
            "transcript": ctx.transcript,
            "last_assistant_at": ctx.usage_tail.last().map(|u| u.at.clone()),
            "last_assistant_at_epoch": ctx.usage_tail.last().map(|u| u.at_epoch),
            "usage_tail": ctx.usage_tail,
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
        return Ok(());
    }

    let used_k = ctx.tokens_used / 1000;
    let total_k = ctx.tokens_total / 1000;
    let remaining_k = ctx.tokens_remaining / 1000;

    let mut out = String::new();
    agent_fmt::say!(out);

    // Token bar
    let bar_width = 60;
    let filled = (ctx.pct_used as usize * bar_width / 100).min(bar_width);

    let bar_style = if ctx.pct_used < 50 {
        Style::new().role(Role::Ok)
    } else if ctx.pct_used < 75 {
        Style::new().role(Role::Warn).bold()
    } else {
        Style::new().role(Role::Err)
    };

    // Token-usage bar. The old "25% re-disclosure marker" was dropped
    // when ADR-123 moved firing dynamics onto per-way curves — no
    // single tick on a global context bar captures per-way behavior.
    // Use `ways session ways` to see per-way re-fire points.
    let mut bar = String::new();
    for i in 0..bar_width {
        if i < filled {
            bar.push('█');
        } else {
            bar.push('░');
        }
    }

    agent_fmt::say!(out, "  {} {}%", paint(bar_style, &bar), ctx.pct_used);
    agent_fmt::say!(out);
    agent_fmt::say!(
        out,
        "  {} / {total_k}K tokens used  {}",
        paint(Style::new().bold(), format!("{used_k}K")),
        paint(Role::Muted, format!("({remaining_k}K remaining)"))
    );
    agent_fmt::say!(
        out,
        "  {}",
        paint(Role::Muted, format!("Model: {}  Method: {}", ctx.model, ctx.method))
    );
    agent_fmt::say!(out);
    agent_fmt::print_block(&out);

    Ok(())
}

// ── Internals ──────────────────────────────────────────────────

/// The model `ContextInfo` names when the transcript holds no assistant turn
/// yet — the launch race. It is the *absence* of a model, not a model id.
pub(crate) const UNKNOWN_MODEL: &str = "unknown";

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

/// The root every session transcript lives under, one directory per project.
pub(crate) fn projects_root() -> PathBuf {
    harness_claude::transcripts_root()
}

use agent_theme::{paint, Role, Style};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn pct_used_from_transcript_is_token_based_not_byte_based() {
        // A transcript whose FILE is tiny but whose API usage reports 500k
        // tokens on a 1M (opus) window must read as 50% — the regression guard
        // for the context-threshold byte-heuristic bug: the gauge is token
        // counts ÷ model window, never transcript file size.
        let path = std::env::temp_dir().join(format!("ways_pct_test_{}.jsonl", std::process::id()));
        let line = r#"{"type":"assistant","message":{"model":"claude-opus-4-8","usage":{"cache_read_input_tokens":500000,"cache_creation_input_tokens":0,"input_tokens":0}}}"#;
        {
            let mut f = std::fs::File::create(&path).unwrap();
            writeln!(f, "{line}").unwrap();
        }
        let pct = pct_used_from_transcript(path.to_str().unwrap());
        let _ = std::fs::remove_file(&path);
        assert_eq!(pct, Some(50));
    }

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
        let project = crate::util::project_root().unwrap_or_else(|| ".".to_string());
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
