// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How full a session's context window is: the one measurement.
//!
//! `ways context`, the `context-threshold` trigger, attend's context sensor and
//! the peers sensor all compute a session's fill here. The token count, the
//! model and the window are what the harness's adapter reports for the newest
//! turn, through its [`Usage`]. A second copy of this arithmetic is how
//! attend's sensor came to report 69% of a 1M window that `ways context` read
//! as 17% (#1361).
//!
//! A harness without [`Usage`], or whose adapter does not know the window, has
//! no fill: the figures are unknown, and nothing here guesses them.
//!
//! References:
//! - ADR-420 item 2: usage figures are an optional capability.
//! - ADR-521 item 2: an adapter that cannot tell reports unknown.

pub use harness_api::Owner;
use harness_api::{ContextWindow, CountSource, Thread, TurnUsage, Usage};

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
    /// The fill `usage` records, `None` when the window is unknown.
    pub fn from_usage(usage: TurnUsage) -> Option<Self> {
        let window = usage.window.known()?;
        let method = match usage.source {
            CountSource::Reported => Method::Api,
            CountSource::Estimated => Method::Bytes,
        };
        Some(ContextFill { tokens_used: usage.context_tokens, window, model: usage.model, method })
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
/// recorded nothing for the session, or the window is unknown.
pub fn measure_session(usage: &dyn Usage, project: Option<&str>, session_id: &str, owner: Owner) -> Option<ContextFill> {
    usage.usage(&Thread { project, session_id, ..Thread::default() }, owner).known().and_then(ContextFill::from_usage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::{Limit, WindowSource};
    use std::path::{Path, PathBuf};

    fn reported(window: Limit<ContextWindow>, tokens: u64) -> TurnUsage {
        TurnUsage { context_tokens: tokens, model: Some("m".into()), source: CountSource::Reported, window }
    }

    fn window(tokens: u64) -> Limit<ContextWindow> {
        Limit::Known(ContextWindow { tokens, source: WindowSource::ModelTable })
    }

    /// #1361: 173,884 tokens is 17% of a 1M window.
    #[test]
    fn a_fill_at_174k_of_1m_is_17_percent() {
        let fill = ContextFill::from_usage(reported(window(1_000_000), 173_884)).unwrap();
        assert_eq!(fill.method, Method::Api);
        assert_eq!(fill.pct_used(), 17);
        assert_eq!(fill.tokens_remaining(), 826_116);
        let estimate = TurnUsage { source: CountSource::Estimated, model: None, ..reported(window(10), 1) };
        assert_eq!(ContextFill::from_usage(estimate).map(|f| (f.method, f.model)), Some((Method::Bytes, None)));
    }

    /// A count with no window is no fill, whatever the count.
    #[test]
    fn an_unknown_window_has_no_fill() {
        assert_eq!(ContextFill::from_usage(reported(Limit::Unknown, 173_884)), None);
    }

    /// A harness's usage, keyed by session id.
    struct Recorded(Vec<(&'static str, TurnUsage)>);

    impl Usage for Recorded {
        fn record(&self, thread: &Thread<'_>) -> Option<PathBuf> {
            Some(thread.session_id.into())
        }

        fn read(&self, path: &Path, _owner: Owner) -> Limit<TurnUsage> {
            self.0.iter().find(|(id, _)| Path::new(id) == path).map(|(_, u)| u.clone()).into()
        }
    }

    /// A session the harness recorded nothing for has no fill, and is not
    /// given one.
    #[test]
    fn a_session_without_usage_has_no_fill() {
        let usage = Recorded(vec![("s1", reported(window(200_000), 100_000))]);
        let fill = measure_session(&usage, None, "s1", Owner::Foreign).expect("s1 has usage");
        assert_eq!(fill.pct_used(), 50);
        assert_eq!(measure_session(&usage, None, "s2", Owner::Foreign), None);
    }
}
