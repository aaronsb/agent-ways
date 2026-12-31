// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's Usage: the tokens and model its transcripts record, and the
//! window they are measured against.
//!
//! A transcript's newest assistant turn carries the API usage
//! ([`claude_sessions::usage::last_context_tokens`]) and the model
//! ([`claude_sessions::usage::last_model`]). Before any turn reports usage,
//! the count is estimated from the transcript bytes since the last summary.
//! The window comes from the model ([`crate::context_window`]).
//! The ways engine turns these figures into a fill
//! ([`ways_core::context_fill`]); the functions here that return a
//! [`ContextFill`] are that composition for a transcript.
//!
//! References:
//! - ADR-420 item 2: usage figures are an optional capability.
//! - ADR-420 item 8, increment 7: transcripts and context fill live only in
//!   `harness-claude`.
//! - ADR-521 item 2: the window and its fill are limits this adapter reports.

use crate::context_window::window_for;
use claude_sessions::ClaudeDir;
use harness_api::{CountSource, Limit, Owner, Thread, TurnUsage, Usage};
use std::path::{Path, PathBuf};
use ways_core::context_fill::ContextFill;

/// Claude Code's [`Usage`], over the transcripts under one config directory.
pub struct ClaudeUsage {
    claude: ClaudeDir,
}

impl ClaudeUsage {
    /// Over the transcripts under `claude`.
    pub fn at(claude: ClaudeDir) -> Self {
        Self { claude }
    }

    /// Over the transcripts under `~/.claude` ([`crate::claude_dir`]).
    pub fn user() -> Self {
        Self::at(crate::claude_dir())
    }
}

impl Usage for ClaudeUsage {
    fn record(&self, thread: &Thread<'_>) -> Option<PathBuf> {
        crate::transcript::of_thread(&self.claude, thread)
    }

    fn read(&self, path: &Path, owner: Owner) -> Limit<TurnUsage> {
        std::fs::read_to_string(path).ok().map(|content| turn_usage(&content, owner)).into()
    }
}

/// The usage a transcript's text records, in the window of `owner`'s session.
pub fn turn_usage(content: &str, owner: Owner) -> TurnUsage {
    let model = claude_sessions::usage::last_model(content);
    let (context_tokens, source) = match claude_sessions::usage::last_context_tokens(content) {
        Some(tokens) => (tokens, CountSource::Reported),
        None => (estimate_from_bytes(content), CountSource::Estimated),
    };
    let window = Limit::Known(window_for(owner, model.as_deref()));
    TurnUsage { context_tokens, model, source, window }
}

/// The fill a transcript's text records.
pub fn measure(content: &str, owner: Owner) -> ContextFill {
    ContextFill::from_usage(turn_usage(content, owner)).expect("turn_usage always knows the window")
}

/// The fill of session `session_id`'s own transcript under `claude`, looked
/// for first in the directory of the project at `project`. `None` when the
/// session has no transcript or it cannot be read.
pub fn measure_session(claude: &ClaudeDir, project: Option<&str>, session_id: &str) -> Option<ContextFill> {
    ways_core::context_fill::measure_session(&ClaudeUsage::at(claude.clone()), project, session_id, Owner::Own)
}

/// The window of the recorded session whose transcript is at `path`.
///
/// It is a foreign session's: every caller replays a session identified by
/// project and id, not the operator's live one. The window of a recorded
/// session is a property of the model it ran, so the operator's
/// `CLAUDE_CONTEXT_WINDOW`, which states their current session's window, must
/// not rescale it.
pub fn window_of_recorded(path: &Path) -> u64 {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    measure(&content, Owner::Foreign).window.tokens
}

/// The context size of each assistant turn in the transcript at `path`, with
/// the turn's timestamp as written, oldest first. A turn with no timestamp is
/// left out; an unreadable transcript has none.
pub fn timeline(path: &Path) -> Vec<(String, u64)> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    content
        .lines()
        .filter(|line| line.contains("cache_read_input_tokens"))
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|v| v["type"] == "assistant")
        .filter_map(|v| {
            let at = v["timestamp"].as_str().filter(|at| !at.is_empty())?.to_string();
            Some((at, claude_sessions::usage::usage_total(v.get("message")?.get("usage")?)))
        })
        .collect()
}

/// Tokens estimated from the transcript bytes after the last summary, at a
/// conservative 6.3 transcript JSON bytes per token.
fn estimate_from_bytes(content: &str) -> u64 {
    let mut last_summary_end: u64 = 0;
    let mut pos: u64 = 0;
    for line in content.lines() {
        if line.contains("\"type\":\"summary\"") {
            last_summary_end = pos + line.len() as u64 + 1;
        }
        pos += line.len() as u64 + 1;
    }
    let active_bytes = (content.len() as u64).saturating_sub(last_summary_end);
    active_bytes * 10 / 63
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::WindowSource;
    use ways_core::context_fill::Method;

    fn turn(model: &str, cache_read: u64) -> String {
        format!(
            r#"{{"type":"assistant","message":{{"model":"{model}","usage":{{"input_tokens":0,"cache_read_input_tokens":{cache_read},"cache_creation_input_tokens":0}}}}}}"#
        )
    }

    /// #1361: 173,884 tokens on claude-opus-5-5 is 17% of its 1M window.
    #[test]
    fn opus_5_5_at_174k_is_17_percent() {
        let fill = measure(&turn("claude-opus-5-5", 173_884), Owner::Foreign);
        assert_eq!(fill.window.tokens, 1_000_000);
        assert_eq!(fill.window.source, WindowSource::ModelTable);
        assert_eq!(fill.method, Method::Api);
        assert_eq!(fill.pct_used(), 17);
        assert_eq!(fill.tokens_remaining(), 826_116);
    }

    #[test]
    fn no_usage_estimates_from_bytes() {
        let content = r#"{"type":"user","message":{"content":"hello"}}"#;
        let fill = measure(content, Owner::Foreign);
        assert_eq!(fill.method, Method::Bytes);
        assert_eq!(fill.model, None);
        assert_eq!(fill.window.source, WindowSource::Default);
    }

    #[test]
    fn a_synthetic_last_turn_keeps_the_real_model() {
        let content = format!("{}\n{}\n", turn("claude-opus-5-5", 50_000), turn("<synthetic>", 0));
        let fill = measure(&content, Owner::Foreign);
        assert_eq!(fill.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(fill.window.tokens, 1_000_000);
        assert_eq!(fill.tokens_used, 50_000);
    }

    /// Every placeholder Claude Code's transcripts and agent-ways write in
    /// place of a model is a sentinel to the window resolver, which never
    /// reads one as a model it does not know.
    #[test]
    fn the_resolver_reads_every_claude_placeholder_as_no_model() {
        for placeholder in claude_sessions::usage::PLACEHOLDER_MODELS {
            assert!(crate::context_window::is_sentinel(placeholder), "{placeholder:?}");
        }
    }

    /// A session found under the config directory gives its usage through
    /// the capability; one with no transcript gives none.
    #[test]
    fn usage_reads_the_session_transcript() {
        let root = std::env::temp_dir().join(format!("harness-claude-usage-{}", std::process::id()));
        let claude = ClaudeDir::at(&root);
        let dir = claude.project_dir("/work/p");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("s1.jsonl"), turn("claude-haiku-4-5", 100_000)).unwrap();

        let usage = ClaudeUsage::at(claude.clone());
        let of = |session_id| usage.usage(&Thread { project: Some("/work/p"), session_id, ..Thread::default() }, Owner::Own).known();
        let got = of("s1").expect("s1 has a transcript");
        assert_eq!(got.context_tokens, 100_000);
        assert_eq!(got.source, CountSource::Reported);
        assert_eq!(measure_session(&claude, Some("/work/p"), "s1").map(|f| f.pct_used()), Some(50));
        assert_eq!(of("s2"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn detects_opus_1m_but_falls_back_before_first_model_turn() {
        let dir = std::env::temp_dir();
        let opus = dir.join(format!("ways-ctx-opus-{}.jsonl", std::process::id()));
        let early = dir.join(format!("ways-ctx-early-{}.jsonl", std::process::id()));

        // A transcript with an opus-4 assistant turn resolves to the 1M window.
        // This path resolves for a foreign/recorded session, so it never reads
        // CLAUDE_CONTEXT_WINDOW — the assertion is env-independent by construction.
        std::fs::write(
            &opus,
            "{\"type\":\"user\"}\n{\"type\":\"assistant\",\"message\":{\"model\":\"claude-opus-4-8\"}}\n",
        )
        .unwrap();
        assert_eq!(window_of_recorded(&opus), 1_000_000);

        // The launch race: the monitor can start seconds into a session, before the
        // first assistant turn is written. With no model to read, detection returns
        // the 200K default — NOT 1M — which is why the live view must re-detect on
        // refresh rather than cache this startup value for the whole session. Again
        // env-independent: the foreign-session resolver does not consult the override.
        std::fs::write(&early, "{\"type\":\"user\"}\n").unwrap();
        assert_eq!(window_of_recorded(&early), 200_000);

        let _ = std::fs::remove_file(&opus);
        let _ = std::fs::remove_file(&early);
    }

    #[test]
    fn walks_back_past_a_synthetic_newest_turn() {
        // Regression for the sentinel-skip: a real opus turn followed by a
        // `<synthetic>` interrupt must still resolve to opus's 1M window, not the
        // 200K default the sentinel alone would yield.
        let dir = std::env::temp_dir();
        let f = dir.join(format!("ways-ctx-synth-{}.jsonl", std::process::id()));
        std::fs::write(
            &f,
            "{\"type\":\"assistant\",\"message\":{\"model\":\"claude-opus-4-8\"}}\n\
             {\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\"}}\n",
        )
        .unwrap();
        assert_eq!(
            window_of_recorded(&f),
            1_000_000,
            "a synthetic newest turn must not mask the real model behind it"
        );
        let _ = std::fs::remove_file(&f);
    }
}
