// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The one plan shape every harness's activation reports.

use harness_api::HarnessKind;
use serde::Serialize;

/// Whether a run converges a target toward its spec or withdraws from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Converge,
    Withdraw,
}

/// A step's state: what applying it does, or why it does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Add,
    Keep,
    Refresh,
    Replace,
    Remove,
    /// Something there is the user's, and the step leaves it.
    KeptForUser,
    /// The step changes something and may not run now.
    Blocked,
    /// The step changes nothing of ours, but moves something of the user's
    /// that the harness reviews.
    AwaitingReview,
    /// The harness declares a facility the item needs unsupported.
    Unsupported,
}

impl State {
    /// Whether applying the step writes or runs anything.
    pub fn changes(self) -> bool {
        matches!(self, State::Add | State::Refresh | State::Replace | State::Remove | State::AwaitingReview)
    }
}

/// Why a step is blocked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Blocker {
    /// A process of the harness runs and writes the document the step
    /// writes.
    Process { pid: u32, argv: Vec<String> },
    Reason(String),
}

/// One item's part of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    /// The item kind, as the spec names it: `link`, `hook-entries`, ...
    pub kind: &'static str,
    /// What the step acts on: a path, a document and pointer, or a name.
    pub subject: String,
    pub state: State,
    /// A line for the report.
    pub detail: String,
    /// What awaits the user's review in the harness, one line each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub review: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<Blocker>,
    /// Blocked by the running-harness rule, which force overrides. No other
    /// block yields to it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub forceable: bool,
    /// Notes the report adds, such as a harness session left open under
    /// `--force` or as an ancestor of the repair.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Step {
    pub(crate) fn new(kind: &'static str, subject: impl Into<String>, state: State, detail: impl Into<String>) -> Step {
        Step { kind, subject: subject.into(), state, detail: detail.into(), review: Vec::new(), blocked_by: None, forceable: false, notes: Vec::new() }
    }
}

/// What a run would do in one target.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub harness: HarnessKind,
    pub home: String,
    pub mode: Mode,
    pub steps: Vec<Step>,
}

impl Plan {
    /// Whether applying the plan writes or runs anything.
    pub fn changes(&self) -> bool {
        self.steps.iter().any(|s| s.state.changes())
    }
}

/// What an apply did: the plan it ran and a line per thing it did or failed
/// to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub plan: Plan,
    pub done: Vec<String>,
    pub failed: Vec<String>,
}
