// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Whether a session is on attend, and what a harness's own evidence says
//! of it.
//!
//! attend's registry holds every session that registered, and its presence
//! lease. An adapter adds what only its harness can tell: which of its
//! sessions run now, and whether one has exited. The core asks the
//! adapters through [`Lifecycle`] and never reads a harness's files.
//!
//! References:
//! - ADR-420 item 2, Lifecycle: register, renew, end.
//! - ADR-420 item 4: live, offline, ended; the roster reads the registry,
//!   and an adapter registers from its harness's files and corroborates.

use crate::{HarnessKind, NativeId};
use serde::{Deserialize, Serialize};

/// Where a registered session stands on attend.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Presence {
    /// Its lease is fresh, or its adapter sees it running. Messages route
    /// to it.
    Live,
    /// Its lease lapsed and nothing ended it. It keeps its member id, its
    /// origin, its enrollment and its channels, and its mail waits.
    Offline,
    /// It ended: an end event, or its adapter saw its process exit. Its
    /// member id and origin stay recorded.
    Ended,
}

impl Presence {
    /// The state's name: `live`, `offline` or `ended`.
    pub fn as_str(self) -> &'static str {
        match self {
            Presence::Live => "live",
            Presence::Offline => "offline",
            Presence::Ended => "ended",
        }
    }
}

/// What an adapter's own evidence says of one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// Its process runs on this host.
    Running,
    /// This host saw its process exit.
    Exited,
    /// Nothing here speaks for it: no record, or one on another host.
    Unknown,
}

/// A session an adapter sees running now, with the origin its harness
/// reports for it and the process that runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sighting {
    pub native_id: NativeId,
    pub origin: String,
    /// The process, in a form only this adapter reads (see
    /// [`Lifecycle::exited`]); `None` where the adapter sees none.
    pub process: Option<String>,
}

/// One harness's lifecycle evidence. attend's core holds the adapters a
/// binary's composition root installs, and asks them; a harness with no
/// adapter installed is judged by its lease alone.
pub trait Lifecycle: Send + Sync {
    /// The harness this adapter speaks for.
    fn harness(&self) -> HarnessKind;

    /// What this harness's evidence says now of the session attend knows
    /// as `member_id`, whose attachment was registered with `process` (as
    /// this adapter wrote it). A judgement per read: it ends nothing.
    fn evidence(&self, member_id: &str, process: Option<&str>) -> Evidence;

    /// Whether the process this adapter recorded for an attachment
    /// (`process`) is gone: the one fact that lets attend end a session no
    /// end event reached.
    fn exited(&self, process: &str) -> bool;

    /// The sessions of this harness running now. The core registers each
    /// one that attend does not hold yet, so a session that never ran
    /// attend, or one started before an upgrade, is on the roster.
    fn running(&self) -> Vec<Sighting>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_serializes_by_name() {
        for p in [Presence::Live, Presence::Offline, Presence::Ended] {
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.as_str()));
        }
    }
}
