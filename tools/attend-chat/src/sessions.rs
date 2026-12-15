// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Seed the identity registry from attend's roster.
//!
//! Without this, the TUI only knows about agents who have emitted a
//! signal that's still in its buffer — so a fresh launch shows an
//! empty `@` legend and `@Nickname` routing fails even for sessions
//! that are visibly alive in `attend peer list`. The roster holds every
//! session on attend, of any harness, live or offline, rooted at the
//! origin it registered with (`attend_presence::presence::roster`).
//!
//! We deliberately don't filter by liveness here: an offline session is
//! cheap legend clutter; a missing live agent is a broken Tab-completion
//! and a silent send-failure. Callers judge liveness themselves.
//!
//! References:
//! - ADR-420 item 4: attend-chat's sessions and @-names read attend's
//!   registry, never a harness's session records.

/// A session to seed the legend with: its member id and origin.
///
/// `session_id` lets the group-membership glyph lookup match a seeded peer
/// against `_groups.yaml` members.
///
/// References:
/// - ADR-124: the group-membership glyph.
#[derive(Debug, Clone)]
pub struct DiscoveredSession {
    pub cwd: String,
    pub session_id: String,
}

/// Every session on attend's roster that has not ended.
pub fn discover() -> Vec<DiscoveredSession> {
    seeds(attend_presence::presence::roster())
}

/// The seeds for the roster's `members`, each rooted at its origin.
pub fn seeds(members: Vec<attend_presence::presence::Member>) -> Vec<DiscoveredSession> {
    members.into_iter().map(|m| DiscoveredSession { cwd: m.origin, session_id: m.member_id }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use attend_presence::presence::Member;
    use harness_api::{HarnessKind, Presence};

    /// Every member seeds the legend at its origin under its member id,
    /// whatever its harness and whether it is live or offline.
    #[test]
    fn every_member_seeds_at_its_origin() {
        let member = |id: &str, harness, origin: &str, presence| Member { member_id: id.into(), harness, origin: origin.into(), presence };
        let found = seeds(vec![
            member("sess-a", HarnessKind::ClaudeCode, "/home/me/proj-a", Presence::Live),
            member("sess-b", HarnessKind::Codex, "/home/me/proj-b", Presence::Offline),
        ]);
        let got: Vec<(&str, &str)> = found.iter().map(|s| (s.session_id.as_str(), s.cwd.as_str())).collect();
        assert_eq!(got, [("sess-a", "/home/me/proj-a"), ("sess-b", "/home/me/proj-b")]);
    }
}
