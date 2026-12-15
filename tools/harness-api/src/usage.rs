// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Usage: what a harness records about the tokens a session has used.

/// How an adapter arrived at [`TurnUsage::context_tokens`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountSource {
    /// The harness recorded the count the model's API reported.
    Reported,
    /// No turn reported a count yet, and the adapter estimated one from
    /// what the harness wrote.
    Estimated,
}

/// The usage figures of a session's newest model turn, as one harness
/// records them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnUsage {
    /// The tokens the session's context held at its newest turn.
    pub context_tokens: u64,
    /// The newest model that answered. `None` before the first answer; a
    /// placeholder the harness writes in place of a model is never given.
    pub model: Option<String>,
    pub source: CountSource,
}

/// One harness's usage figures for its sessions. The capability is
/// optional: a harness that records no usage has no implementation, and
/// the figures it would give are unknown.
///
/// The ways engine resolves the context window from the model and turns
/// the count into a fill; an adapter reports only what its harness
/// recorded.
///
/// References:
/// - ADR-420 item 2: usage figures are an optional capability, and
///   nothing in the core depends on them.
/// - ADR-420 item 8, increment 7: usage lives only in an adapter.
pub trait Usage {
    /// The newest turn's usage of session `session_id`, looked for first
    /// among the sessions of the project at `project`. `None` when the
    /// harness recorded nothing for the session, or it cannot be read.
    fn session_usage(&self, project: Option<&str>, session_id: &str) -> Option<TurnUsage>;
}
