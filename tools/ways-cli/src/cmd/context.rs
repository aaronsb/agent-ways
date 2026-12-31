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
use harness_api::{HarnessKind, Owner, WindowSource};
use harness_claude::gauge;
use ways_core::context_fill::ContextFill;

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
}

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
    reports_usage(crate::session::harness_of_session(session_id))?;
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
    reports_usage(crate::session::harness_of_session(session_id))?;
    get_context(Some(project_dir))
}

/// Refuse a harness whose usage is unknown: any figure the gauge gave would
/// be another session's.
fn reports_usage(harness: HarnessKind) -> Result<()> {
    if crate::cmd::harness::usage(harness).is_none() {
        let row = harness.registered();
        let why = row.support(harness_api::Facility::TokenPosition).reason().unwrap_or("agent-ways knows no way to read its token counts");
        anyhow::bail!("context usage is unavailable for a {} session: {why}", row.name);
    }
    Ok(())
}

/// Accurate context-fill percentage (0–100) from a transcript file path.
///
/// The `context-threshold` trigger in `scan/state.rs` reads this; it is the
/// same measurement `ways context` prints ([`fill_in`]): real
/// API token counts divided by the model window. The transcript *file* is far
/// larger than the live context (it holds full tool output, persisted-output
/// blobs that aren't in context, and JSON envelope overhead), so its byte size
/// is never the gauge. `None` when the fill is unknown.
///
/// References:
/// - ADR-166: the one resolver for a model's context window.
pub fn pct_used_from_transcript(transcript: &str) -> Option<u64> {
    let fill = fill_in(Path::new(transcript))?;
    (fill.window.tokens > 0).then(|| fill.pct_used())
}

/// The fill the record at `path` reports for the caller's own session, read
/// by the adapter of the harness this process serves; `None` when unknown.
fn fill_in(path: &Path) -> Option<ContextFill> {
    crate::cmd::harness::own_usage()?.read(path, Owner::Own).known().and_then(ContextFill::from_usage)
}

fn get_context_inner(project_dir: Option<&str>, session_id: Option<&str>) -> Result<ContextInfo> {
    context_from_transcript(gauge::locate(project_dir, session_id)?)
}

/// Read one transcript file into a `ContextInfo`: model, window, usage.
fn context_from_transcript(transcript: PathBuf) -> Result<ContextInfo> {
    let session = transcript
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    let fill = fill_in(&transcript).ok_or_else(|| anyhow::anyhow!("No usage could be read from: {}", transcript.display()))?;
    let pct_used = fill.pct_used();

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
    })
}

pub fn run(project: Option<&str>, session: Option<&str>, json_out: bool) -> Result<()> {
    let ctx = match (session, project) {
        (Some(sid), _) => get_context_for_session(sid)?,
        (None, Some(_)) => get_context(project)?,
        (None, None) => {
            if let Some((harness, _)) = crate::session::caller() {
                reports_usage(harness)?;
            }
            get_context(None)?
        }
    };

    if json_out {
        let usage_tail = gauge::usage_tail(Path::new(&ctx.transcript));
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
            "last_assistant_at": usage_tail.last().map(|u| u.at.clone()),
            "last_assistant_at_epoch": usage_tail.last().map(|u| u.at_epoch),
            "usage_tail": usage_tail,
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
}
