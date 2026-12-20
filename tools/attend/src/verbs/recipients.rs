// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Who reads the bus: the live agent sessions and the ids each reads as
//! (`attend_groups::readers`, which attend-chat's Tombstone… offer asks
//! too), and the ids the caller reads as. `delete` and `tombstone` both ask
//! here (ADR-404 D3e).

/// The ids the caller reads as: a session's id and the ids it had before
/// each `/clear`, or, in no harness, the member id of the person at the
/// terminal. A process in a harness whose session cannot be bound reads as
/// no one, so a delete or a tombstone never acts on the person's ids for
/// it.
///
/// References:
/// - ADR-420 item 2, Discover: only "no harness" acts as the person.
pub(crate) fn caller_ids() -> Vec<String> {
    let me = crate::util::current_session();
    if me.refusal().is_some() {
        Vec::new()
    } else if me.resolved() {
        attend_presence::enrollment::reading_ids(&me)
    } else {
        person_ids()
    }
}

/// The ids the person at the terminal reads as: their member id, with no
/// walk up the process tree to a Claude Code session (`--as-person`).
pub(crate) fn person_ids() -> Vec<String> {
    vec![agent_identity::signal::human_member_id()]
}

pub(crate) use attend_groups::readers::{identity_of, live_sessions, reading_ids_of};

