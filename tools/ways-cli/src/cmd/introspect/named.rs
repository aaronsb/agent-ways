// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The session a `--session` id names, on the `ways session` verbs: the full
//! id, or on the read-only verbs the 12 characters the list prints. An id
//! that names none, or more than one, says so.

use anyhow::{bail, Result};

use super::sessions;
use crate::session;

/// Run a read-only `verb` on the session `id` names, or on no named one when
/// `id` is `None`. An id that matches no session is said and `verb` does not
/// run. A prefix of several is refused with its matches. With `json` each
/// answer is an object on stdout, and the refusal is on stderr as well.
pub(crate) fn with_session(id: Option<String>, json: bool, verb: impl FnOnce(Option<&str>) -> Result<()>) -> Result<()> {
    let Some(id) = id else { return verb(None) };
    let matches = expand(&id);
    match matches.as_slice() {
        [one] => return verb(Some(one)),
        [] if exists(&id) => return verb(Some(&id)),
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

/// Whether `id`, a native or a member id, names a session: it has state, a
/// refire count, a Claude Code transcript or an event on record. The event
/// log is read last, since it is the slow one.
pub(crate) fn exists(id: &str) -> bool {
    let has_files = session::is_plain_session_id(id)
        && (session::session_dir(id).is_dir()
            || session::refire_count::files(id).is_some()
            || harness_claude::claude_dir().find_transcript(None, id).is_some());
    has_files || has_events(id)
}

fn has_events(id: &str) -> bool {
    ways_core::firing::load_events_text_for_session(id)
        .lines()
        .filter(|l| l.contains(id))
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .any(|v| v["session"] == id || v["member_id"] == id)
}

/// What a verb that changes a session's state says of a full id that names
/// no session.
pub(crate) fn unknown(id: &str) -> String {
    format!("no session has the id {id}; `ways session list --all --json` lists the full ids")
}
