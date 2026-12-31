// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Usage: what a harness records about the tokens a session has used, and
//! the window they are measured against.

use crate::Limit;
use std::path::{Path, PathBuf};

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
    /// The size of the context window the session runs in.
    pub window: Limit<ContextWindow>,
}

impl TurnUsage {
    /// The session's token position: the count its newest turn reported, 0
    /// before any turn does. An estimate is no position.
    pub fn position(&self) -> u64 {
        match self.source {
            CountSource::Reported => self.context_tokens,
            CountSource::Estimated => 0,
        }
    }
}

/// How a window was arrived at. Carried alongside the number so a default is
/// never mistaken for a detection.
///
/// References:
/// - ADR-166: a window names its source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSource {
    /// The operator stated it, in the harness's own variable.
    EnvOverride,
    /// The adapter's table lists the model.
    ModelTable,
    /// Nothing matched, and the adapter assumed its harness's smallest.
    Default,
}

impl WindowSource {
    /// Stable wire name, as emitted by `ways context --json`.
    pub fn as_str(self) -> &'static str {
        match self {
            WindowSource::EnvOverride => "env_override",
            WindowSource::ModelTable => "model_table",
            WindowSource::Default => "default",
        }
    }
}

/// A resolved context window and the provenance of that answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextWindow {
    pub tokens: u64,
    pub source: WindowSource,
}

/// Whose session the figures belong to. It decides whether the operator's
/// stated window applies: it states the window of the process that set it,
/// so it applies to that process's own session only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The caller's own session: the operator's window applies.
    Own,
    /// A peer's or a recorded session: the model decides.
    Foreign,
}

/// The agent thread whose usage is asked for.
#[derive(Clone, Copy, Debug, Default)]
pub struct Thread<'a> {
    /// The project to look in first.
    pub project: Option<&'a str>,
    pub session_id: &'a str,
    /// The subagent, `None` for the session's main agent. The parent's
    /// figures never stand in for a subagent's.
    pub agent: Option<&'a str>,
    /// The record the calling hook's payload named.
    pub named: Option<&'a str>,
}

/// One harness's usage figures for its sessions. The capability is
/// optional: a harness that records no usage agent-ways can read has no
/// implementation, and the figures it would give are unknown.
///
/// An adapter reports what its harness recorded and the window it knows.
/// The ways engine turns them into a fill and decides what follows.
///
/// References:
/// - ADR-420 item 2: usage figures are an optional capability, and
///   nothing in the core depends on them.
/// - ADR-420 item 8, increment 7: usage lives only in an adapter.
/// - ADR-521 item 2: the window and how full it is are limits an adapter
///   reports, with unknown as an answer.
pub trait Usage {
    /// The file that records `thread`'s turns, `None` when there is none.
    fn record(&self, thread: &Thread<'_>) -> Option<PathBuf>;

    /// The newest turn's usage in the record at `path`, unknown when it
    /// cannot be read.
    fn read(&self, path: &Path, owner: Owner) -> Limit<TurnUsage>;

    /// The newest turn's usage of `thread`, unknown when the harness
    /// recorded nothing for it.
    fn usage(&self, thread: &Thread<'_>, owner: Owner) -> Limit<TurnUsage> {
        self.record(thread).map_or(Limit::Unknown, |path| self.read(&path, owner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_estimate_is_no_position() {
        let usage = |source| TurnUsage { context_tokens: 7, model: None, source, window: Limit::Unknown };
        assert_eq!((usage(CountSource::Reported).position(), usage(CountSource::Estimated).position()), (7, 0));
    }

    #[test]
    fn source_wire_names_are_stable() {
        assert_eq!(WindowSource::EnvOverride.as_str(), "env_override");
        assert_eq!(WindowSource::ModelTable.as_str(), "model_table");
        assert_eq!(WindowSource::Default.as_str(), "default");
    }
}
