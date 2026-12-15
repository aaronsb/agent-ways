// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's Usage: the tokens and model its transcripts record.
//!
//! A transcript's newest assistant turn carries the API usage
//! ([`claude_sessions::usage::last_context_tokens`]) and the model
//! ([`claude_sessions::usage::last_model`]). Before any turn reports usage,
//! the count is estimated from the transcript bytes since the last summary.
//! The ways engine turns these figures into a fill
//! ([`ways_core::context_fill`]); the functions here that return a
//! [`ContextFill`] are that composition for a transcript.
//!
//! References:
//! - ADR-420 item 2: usage figures are an optional capability.
//! - ADR-420 item 8, increment 7: transcripts and context fill live only in
//!   `harness-claude`.

use claude_sessions::ClaudeDir;
use harness_api::{CountSource, TurnUsage, Usage};
use std::path::Path;
use ways_core::context_fill::{ContextFill, Owner};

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
    fn session_usage(&self, project: Option<&str>, session_id: &str) -> Option<TurnUsage> {
        let transcript = self.claude.find_transcript(project, session_id)?;
        std::fs::read_to_string(transcript).ok().map(|content| turn_usage(&content))
    }
}

/// The usage a transcript's text records.
pub fn turn_usage(content: &str) -> TurnUsage {
    let model = claude_sessions::usage::last_model(content);
    let (context_tokens, source) = match claude_sessions::usage::last_context_tokens(content) {
        Some(tokens) => (tokens, CountSource::Reported),
        None => (estimate_from_bytes(content), CountSource::Estimated),
    };
    TurnUsage { context_tokens, model, source }
}

/// The fill a transcript's text records.
pub fn measure(content: &str, owner: Owner) -> ContextFill {
    ContextFill::from_usage(turn_usage(content), owner)
}

/// [`measure`] of the transcript file at `path`.
pub fn measure_transcript(path: &Path, owner: Owner) -> std::io::Result<ContextFill> {
    Ok(measure(&std::fs::read_to_string(path)?, owner))
}

/// The fill of session `session_id`'s own transcript under `claude`, looked
/// for first in the directory of the project at `project`. `None` when the
/// session has no transcript or it cannot be read.
pub fn measure_session(claude: &ClaudeDir, project: Option<&str>, session_id: &str) -> Option<ContextFill> {
    ways_core::context_fill::measure_session(&ClaudeUsage::at(claude.clone()), project, session_id, Owner::Own)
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
    use ways_core::context_fill::Method;
    use ways_core::context_window::WindowSource;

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
    /// place of a model is a sentinel to the window resolver, so the core
    /// never reads one as a model it does not know.
    #[test]
    fn the_core_reads_every_claude_placeholder_as_no_model() {
        for placeholder in claude_sessions::usage::PLACEHOLDER_MODELS {
            assert!(ways_core::context_window::is_sentinel(placeholder), "{placeholder:?}");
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
        let got = usage.session_usage(Some("/work/p"), "s1").expect("s1 has a transcript");
        assert_eq!(got.context_tokens, 100_000);
        assert_eq!(got.source, CountSource::Reported);
        assert_eq!(measure_session(&claude, Some("/work/p"), "s1").map(|f| f.pct_used()), Some(50));
        assert_eq!(usage.session_usage(Some("/work/p"), "s2"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
