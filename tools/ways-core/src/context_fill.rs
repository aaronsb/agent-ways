// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How full a session's context window is: the one measurement.
//!
//! `ways context`, the `context-threshold` trigger, attend's context sensor and
//! the peers sensor all compute a session's fill here. The token count and the
//! model are what the harness recorded for the newest turn, through its
//! adapter's [`Usage`]; the window comes from [`context_window`]. A second
//! copy of this arithmetic is how attend's sensor came to report 69% of a 1M
//! window that `ways context` read as 17% (#1361).
//!
//! A harness without [`Usage`] has no fill: the figures are unknown, and
//! nothing here guesses them.
//!
//! References:
//! - ADR-166: the one resolver for a model's context window.
//! - ADR-420 item 2: usage figures are an optional capability.

use crate::context_window::{self, ContextWindow};
use harness_api::{CountSource, TurnUsage, Usage};

/// Whose session the figures belong to. It decides whether
/// `CLAUDE_CONTEXT_WINDOW` applies: the override states the window of the
/// process that set it, so it applies to that process's own session only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The caller's own session: the override applies ([`context_window::resolve`]).
    Own,
    /// A peer's or a recorded session: the model decides
    /// ([`context_window::resolve_for_foreign_session`]).
    Foreign,
}

/// Where the token count came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The newest assistant turn's API usage.
    Api,
    /// No turn reports usage yet; the adapter estimated the count, as
    /// Claude Code's does from transcript bytes since the last summary.
    Bytes,
}

impl Method {
    /// Stable wire name, as `ways context --json` prints it.
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Api => "api",
            Method::Bytes => "bytes",
        }
    }
}

/// A session's context fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextFill {
    pub tokens_used: u64,
    pub window: ContextWindow,
    /// The newest real model; `None` before the first assistant turn.
    pub model: Option<String>,
    pub method: Method,
}

impl ContextFill {
    /// The fill `usage` records, with the window resolved for `owner`'s
    /// session from the model.
    pub fn from_usage(usage: TurnUsage, owner: Owner) -> Self {
        let model = usage.model;
        let window = match owner {
            Owner::Own => context_window::resolve(model.as_deref()),
            Owner::Foreign => context_window::resolve_for_foreign_session(model.as_deref()),
        };
        let method = match usage.source {
            CountSource::Reported => Method::Api,
            CountSource::Estimated => Method::Bytes,
        };
        ContextFill { tokens_used: usage.context_tokens, window, model, method }
    }

    /// Whole percent of the window used, rounded down. This is the figure
    /// `ways context` prints, so every reader shows the same number.
    pub fn pct_used(&self) -> u64 {
        (self.tokens_used * 100).checked_div(self.window.tokens).unwrap_or(0)
    }

    /// Percent of the window used, unrounded, for rates and comparisons.
    pub fn percent(&self) -> f64 {
        match self.window.tokens {
            0 => 0.0,
            w => self.tokens_used as f64 * 100.0 / w as f64,
        }
    }

    pub fn tokens_remaining(&self) -> u64 {
        self.window.tokens.saturating_sub(self.tokens_used)
    }
}

/// The fill of session `session_id`, as `usage` reports it, looked for first
/// among the sessions of the project at `project`. `None` when the harness
/// recorded nothing for the session.
pub fn measure_session(usage: &dyn Usage, project: Option<&str>, session_id: &str, owner: Owner) -> Option<ContextFill> {
    usage.session_usage(project, session_id).map(|u| ContextFill::from_usage(u, owner))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_window::WindowSource;

    fn reported(model: Option<&str>, tokens: u64) -> TurnUsage {
        TurnUsage { context_tokens: tokens, model: model.map(str::to_string), source: CountSource::Reported }
    }

    /// #1361: 173,884 tokens on claude-opus-5-5 is 17% of its 1M window.
    #[test]
    fn opus_5_5_at_174k_is_17_percent() {
        let fill = ContextFill::from_usage(reported(Some("claude-opus-5-5"), 173_884), Owner::Foreign);
        assert_eq!(fill.window.tokens, 1_000_000);
        assert_eq!(fill.window.source, WindowSource::ModelTable);
        assert_eq!(fill.method, Method::Api);
        assert_eq!(fill.pct_used(), 17);
        assert_eq!(fill.tokens_remaining(), 826_116);
    }

    #[test]
    fn an_estimate_without_a_model_gets_the_default_window() {
        let usage = TurnUsage { context_tokens: 10, model: None, source: CountSource::Estimated };
        let fill = ContextFill::from_usage(usage, Owner::Foreign);
        assert_eq!(fill.method, Method::Bytes);
        assert_eq!(fill.model, None);
        assert_eq!(fill.window.source, WindowSource::Default);
    }

    /// A harness's usage, keyed by session id.
    struct Recorded(Vec<(&'static str, TurnUsage)>);

    impl Usage for Recorded {
        fn session_usage(&self, _project: Option<&str>, session_id: &str) -> Option<TurnUsage> {
            self.0.iter().find(|(id, _)| *id == session_id).map(|(_, u)| u.clone())
        }
    }

    /// A session the harness recorded nothing for has no fill, and is not
    /// given one.
    #[test]
    fn a_session_without_usage_has_no_fill() {
        let usage = Recorded(vec![("s1", reported(Some("claude-haiku-4-5"), 100_000))]);
        let fill = measure_session(&usage, None, "s1", Owner::Foreign).expect("s1 has usage");
        assert_eq!(fill.pct_used(), 50);
        assert_eq!(measure_session(&usage, None, "s2", Owner::Foreign), None);
    }
}
