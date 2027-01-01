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
use crate::cmd::harness;
use harness_api::{HarnessKind, Owner, Thread, Usage, WindowSource};
use ways_core::context_fill::ContextFill;

pub struct ContextInfo {
    /// The harness whose adapter gave the figures.
    harness: HarnessKind,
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

/// The figures of the newest session `harness` has in `project_dir`, or in
/// the caller's project: for a shell that no session is known for.
fn context_near(harness: HarnessKind, project_dir: Option<&str>) -> Result<ContextInfo> {
    let usage = reader(harness)?;
    context_in(harness, usage.as_ref(), harness::newest_record(harness, project_dir)?)
}

/// The figures of session `session_id`, from its own harness's adapter. The
/// record is found by session id across all projects, so a session rooted in
/// one folder is found from a shell in another.
pub fn get_context_for_session(session_id: &str) -> Result<ContextInfo> {
    context_of(crate::session::harness_of_session(session_id), session_id)
}

fn context_of(harness: HarnessKind, session_id: &str) -> Result<ContextInfo> {
    let usage = reader(harness)?;
    let record = usage.record(&Thread { session_id, ..Thread::default() });
    context_in(harness, usage.as_ref(), record.ok_or_else(|| anyhow::anyhow!("No transcript found for session: {session_id}"))?)
}

/// The figures of one named record. This is the path a hook payload hands
/// over as `transcript_path`: authoritative for the invoking agent (a
/// subagent's own transcript, not its parent's) and free of the directory
/// walk the session-id lookup pays.
pub fn get_context_for_transcript(transcript: &str) -> Result<ContextInfo> {
    let path = PathBuf::from(transcript);
    if !path.is_file() {
        anyhow::bail!("No transcript at: {transcript}");
    }
    let usage = reader(harness::here())?;
    context_in(harness::here(), usage.as_ref(), path)
}

/// The project heuristic for a session already known by id: the newest record
/// of `project_dir`, for a session whose own is not found. An error for a
/// harness whose newest agent-ways cannot tell.
pub fn get_context_near_session(session_id: &str, project_dir: &str) -> Result<ContextInfo> {
    context_near(crate::session::harness_of_session(session_id), Some(project_dir))
}

/// The usage reader of `harness`, or why its figures are unknown.
fn reader(harness: HarnessKind) -> Result<Box<dyn Usage>> {
    harness::usage(harness).ok_or_else(|| {
        let row = harness.registered();
        let why = row.support(harness_api::Facility::TokenPosition).reason().unwrap_or("agent-ways knows no way to read its token counts");
        anyhow::anyhow!("context usage is unavailable for a {} session: {why}", row.name)
    })
}

/// The token count and the window of session `session_id`, in thousands, each
/// `None` when unknown, both from one answer of its harness's adapter. With
/// nothing on record they are `position` and the window the harness is assumed
/// to have before a first turn.
pub(crate) fn gauge_k(harness: HarnessKind, session_id: &str, position: Option<u64>) -> (Option<u64>, Option<u64>) {
    let thread = Thread { session_id, ..Thread::default() };
    let seen = harness::usage(harness).and_then(|u| u.usage(&thread, Owner::Own).known());
    let (tokens, window) = match seen {
        Some(u) => (Some(u.context_tokens), u.window.known().map(|w| w.tokens)),
        None => (position, position.and(harness::assumed_window(harness).known())),
    };
    (tokens.map(|t| t / 1000), window.map(|w| w / 1000))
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
    fill_of(harness::usage(harness::here())?.as_ref(), path)
}

fn fill_of(usage: &dyn Usage, path: &Path) -> Option<ContextFill> {
    usage.read(path, Owner::Own).known().and_then(ContextFill::from_usage)
}

/// What `usage` reads in one record, as a `ContextInfo`: model, window, usage.
fn context_in(harness: HarnessKind, usage: &dyn Usage, transcript: PathBuf) -> Result<ContextInfo> {
    let session = transcript
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();

    let Some(fill) = fill_of(usage, &transcript) else {
        // A reader answers unknown for a file it cannot read. Say why it
        // could not, where that is the cause.
        std::fs::read_to_string(&transcript)?;
        anyhow::bail!("No usage could be read from: {}", transcript.display());
    };
    let pct_used = fill.pct_used();

    Ok(ContextInfo {
        harness,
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
        (None, Some(_)) => context_near(harness::here(), project)?,
        (None, None) => match crate::session::caller() {
            Some((harness, bound)) => {
                // The shell's own variable first: it names the session this
                // command was typed in.
                let named = std::env::var(harness.registered().session_var).ok().filter(|s| !s.is_empty());
                match named.or(bound) {
                    Some(id) => context_of(harness, &id)?,
                    None => context_near(harness, None)?,
                }
            }
            None => context_near(harness::here(), None)?,
        },
    };

    if json_out {
        let usage_tail = harness::usage_tail(ctx.harness, Path::new(&ctx.transcript));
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
    use harness_api::{ContextWindow, CountSource, Limit, TurnUsage};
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

    /// An adapter that has a record of every session, at 42,000 tokens of a
    /// window it does not know for the session `windowless`.
    struct Reporting;

    impl Usage for Reporting {
        fn record(&self, thread: &Thread<'_>) -> Option<PathBuf> {
            Some(Path::new("/reporting").join(thread.session_id))
        }

        fn read(&self, path: &Path, _: Owner) -> Limit<TurnUsage> {
            let window = ContextWindow { tokens: 100_000, source: WindowSource::ModelTable };
            let window = if path.ends_with("windowless") { Limit::Unknown } else { Limit::Known(window) };
            Limit::Known(TurnUsage { context_tokens: 42_000, model: Some("m".into()), source: CountSource::Reported, window })
        }
    }

    /// A session's figures come from its own harness's adapter: another
    /// harness that reports usage is not answered with Claude Code's.
    #[test]
    fn a_sessions_figures_come_from_its_own_adapter() {
        harness::with_usage(HarnessKind::Codex, || Box::new(Reporting), || {
            let ctx = context_of(HarnessKind::Codex, "s").unwrap();
            assert_eq!((ctx.tokens_used, ctx.tokens_total, Path::new(&ctx.transcript)), (42_000, 100_000, Path::new("/reporting/s")));
            assert!(context_of(HarnessKind::Codex, "windowless").is_err(), "a fill needs a window");
            assert_eq!(gauge_k(HarnessKind::Codex, "s", None), (Some(42), Some(100)));
            assert_eq!(gauge_k(HarnessKind::Codex, "windowless", None), (Some(42), None), "and the count stands without one");
            // The project's newest is Claude Code's to find.
            assert!(context_near(HarnessKind::Codex, Some("/p")).is_err());
        });
        assert!(context_of(HarnessKind::Codex, "s").is_err(), "without a reader it is unavailable");
        assert_eq!(gauge_k(HarnessKind::Codex, "s", None), (None, None));
        assert_eq!(gauge_k(HarnessKind::ClaudeCode, "no-such-session", Some(0)), (Some(0), Some(200)));
    }
}
