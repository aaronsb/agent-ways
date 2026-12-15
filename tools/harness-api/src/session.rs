// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A session bound to its member id, and the answers to "which session is
//! this process".

use crate::{HarnessKind, MemberId, NativeId};
use serde::{Deserialize, Serialize};

/// One session of one harness, bound to the member id attend knows it by.
///
/// References:
/// - ADR-420 item 3: the origin is fixed when the session registers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRef {
    pub harness: HarnessKind,
    /// The id the harness gave the session.
    pub native_id: NativeId,
    /// The id attend knows the session by: the session id for Claude Code,
    /// [`MemberId::derive`] for any other harness.
    pub member_id: MemberId,
    /// The directory the session started in, as the harness reported it
    /// when the session registered. A later `cd` in a tool shell does not
    /// change it.
    pub origin: String,
}

/// What resolving the calling process to a session found. Every adapter's
/// resolver gives one of these answers.
///
/// Only [`Resolution::NoHarness`] lets a process act as the person at the
/// machine. A process inside an identified harness whose session cannot be
/// bound is refused with the reason, and never falls back to the person.
///
/// References:
/// - ADR-420 item 2, Discover: the four answers, and the refusal.
/// - ADR-401: an unresolved process sends as the person at the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "resolution", rename_all = "kebab-case")]
pub enum Resolution {
    /// The process runs in no harness attend knows, such as a person's own
    /// shell.
    NoHarness,
    /// The process belongs to this session.
    Bound(SessionRef),
    /// The harness is known, and nothing binds the process to one of its
    /// sessions, for example a Codex thread that has not registered.
    Unbound { harness: HarnessKind, reason: String },
    /// The evidence fits more than one session of the harness, and the
    /// resolver will not pick one.
    Ambiguous { harness: HarnessKind, candidates: Vec<NativeId> },
    /// The evidence names a session that has ended or whose record no
    /// longer matches it.
    Stale { harness: HarnessKind, reason: String },
}

impl Resolution {
    /// The harness the process was found in; `None` for
    /// [`Resolution::NoHarness`].
    pub fn harness(&self) -> Option<HarnessKind> {
        match self {
            Resolution::NoHarness => None,
            Resolution::Bound(s) => Some(s.harness),
            Resolution::Unbound { harness, .. } | Resolution::Ambiguous { harness, .. } | Resolution::Stale { harness, .. } => Some(*harness),
        }
    }

    /// The session the process is bound to, when there is one.
    pub fn session(&self) -> Option<&SessionRef> {
        match self {
            Resolution::Bound(s) => Some(s),
            _ => None,
        }
    }

    /// Whether the process may act as the person at the machine: only when
    /// it runs in no harness.
    pub fn acts_as_person(&self) -> bool {
        matches!(self, Resolution::NoHarness)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound() -> SessionRef {
        let native_id = NativeId::new("thread-1").unwrap();
        SessionRef { harness: HarnessKind::Codex, member_id: MemberId::derive(HarnessKind::Codex, &native_id), native_id, origin: "/src/p".to_string() }
    }

    #[test]
    fn only_no_harness_acts_as_the_person() {
        let answers = [
            Resolution::NoHarness,
            Resolution::Bound(bound()),
            Resolution::Unbound { harness: HarnessKind::Codex, reason: "not registered".to_string() },
            Resolution::Ambiguous { harness: HarnessKind::Codex, candidates: vec![NativeId::new("a").unwrap(), NativeId::new("b").unwrap()] },
            Resolution::Stale { harness: HarnessKind::ClaudeCode, reason: "ended".to_string() },
        ];
        let acts: Vec<bool> = answers.iter().map(Resolution::acts_as_person).collect();
        assert_eq!(acts, [true, false, false, false, false]);
        let harnesses: Vec<Option<HarnessKind>> = answers.iter().map(Resolution::harness).collect();
        assert_eq!(harnesses, [None, Some(HarnessKind::Codex), Some(HarnessKind::Codex), Some(HarnessKind::Codex), Some(HarnessKind::ClaudeCode)]);
        assert_eq!(answers[1].session(), Some(&bound()));
        assert_eq!(answers[2].session(), None);
    }

    #[test]
    fn a_resolution_round_trips_through_json() {
        let json = serde_json::to_value(Resolution::Bound(bound())).unwrap();
        assert_eq!(json["resolution"], "bound");
        assert_eq!(json["harness"], "codex");
        assert_eq!(serde_json::from_value::<Resolution>(json).unwrap(), Resolution::Bound(bound()));
        let unbound = serde_json::to_value(Resolution::Unbound { harness: HarnessKind::Codex, reason: "r".to_string() }).unwrap();
        assert_eq!(unbound, serde_json::json!({ "resolution": "unbound", "harness": "codex", "reason": "r" }));
    }
}
