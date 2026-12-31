// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The session a `--session` id names, on the `ways session` verbs: its full
//! native id or its member id, or on the read-only verbs the 12 characters
//! the list prints. An id that names none, or more than one, says so.

use anyhow::{bail, Result};

use super::sessions;
use crate::session;

/// Run a read-only `verb` on the session `id` names, by its native id, or on
/// no named one when `id` is `None`. An id that matches no session is said and `verb` does not
/// run. A prefix of several is refused with its matches. With `json` each
/// answer is an object on stdout, and the refusal is on stderr as well.
pub(crate) fn with_session(id: Option<String>, json: bool, verb: impl FnOnce(Option<&str>) -> Result<()>) -> Result<()> {
    let Some(id) = id else { return verb(None) };
    let mut matches = expand(&id);
    if matches.is_empty() {
        matches.extend(native(&id));
    }
    match matches.as_slice() {
        [one] => return verb(Some(one)),
        [] if json => println!("{}", serde_json::json!({ "error": "no session matches this id", "session": id })),
        [] => agent_fmt::print_block(&format!("No session matches {id}. `ways session list --all` lists the sessions.\n")),
        several => {
            if json {
                println!("{}", serde_json::json!({ "error": "session prefix is ambiguous", "session": id, "matches": several }));
            }
            bail!("session prefix {id} is ambiguous. Name one of its matches by its full id:\n  {}", several.join("\n  "));
        }
    }
    Ok(())
}

/// The sessions on record that the 12 characters `short` begin, by full id.
/// An exact id wins. Any other length is not a short id and matches none.
fn expand(short: &str) -> Vec<String> {
    if short.chars().count() != 12 {
        return Vec::new();
    }
    let mut ids: Vec<String> = sessions::gather_sessions(&ways_core::firing::load_events_text(), None)
        .into_iter()
        .map(|s| s.id)
        .filter(|id| id.starts_with(short))
        .collect();
    if ids.iter().any(|id| id == short) {
        return vec![short.to_string()];
    }
    ids.sort();
    ids.dedup();
    ids
}

/// The native id of the session `id` names, which the event log and the
/// transcripts are read by. `id` is a native id or a member id; the two
/// differ on every harness but Claude Code. A session is known by its state,
/// a record of shown ways, a Claude Code transcript or an event on record. The event
/// log is read only when no file gives the native id, since it is slow.
fn native(id: &str) -> Option<String> {
    let plain = session::is_plain_session_id(id);
    if plain {
        if let Some(native) = session::recorded_native(id) {
            return Some(native);
        }
        if harness_claude::claude_dir().find_transcript(None, id).is_some() {
            return Some(id.to_string());
        }
    }
    let has_state = || plain && (session::session_dir(id).is_dir() || session::shown::files(id).is_some());
    logged(id).or_else(|| has_state().then(|| id.to_string()))
}

/// The native id of the session the event log records under `id`. A session
/// with that native id wins over one with that member id.
fn logged(id: &str) -> Option<String> {
    let mut by_member = None;
    for line in ways_core::firing::load_events_text_for_session(id).lines().filter(|l| l.contains(id)) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(native) = v["session"].as_str() else { continue };
        if native == id {
            return Some(id.to_string());
        }
        if by_member.is_none() && v["member_id"] == id {
            by_member = Some(native.to_string());
        }
    }
    by_member
}

/// Whether `id`, a native or a member id, names a session.
pub(crate) fn exists(id: &str) -> bool {
    native(id).is_some()
}

/// What a verb that changes a session's state says of a full id that names
/// no session.
pub(crate) fn unknown(id: &str) -> String {
    format!("no session has the id {id}; `ways session list --all --json` lists the full ids")
}
