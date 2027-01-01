// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `listen`: whether the drain delivers to this session, set without
//! joining a channel. The Stop hook delivers only to a session the attend
//! mod enrolled (`--host mod`).
//!
//! Listening is enrollment (ADR-172, addendum of 2026-10-01). A session
//! listens once it runs `attend listen on` or joins a channel, and stops
//! at `attend listen off` or `attend channel scene private`.
//! While it is not listening the drain delivers nothing and marks nothing
//! read; the messages wait in the store.
//!
//! `attend listen finish` marks the session finished: peers see it so, and
//! attend refuses new messages to it, while its Claude Code process runs
//! on. `attend listen on` clears the mark.
//!
//! References:
//! - ADR-406 item 10: listening is set without joining a channel.
//! - ADR-416, turn-end settlement: who the Stop hook delivers to.
//! - ADR-418 item 12: a stopped session is marked finished.

use crate::util::{adopt_previous_enrollment, current_session, enroll_as, enroll_unless_off, Session};
use attend_presence::enrollment::{self, Host, Source};
use serde::Serialize;

/// This session's listening state.
#[derive(Debug, Clone, Serialize)]
pub struct Listening {
    pub session_id: String,
    /// Whether the session id was resolved from a Claude Code session. An
    /// unresolved session never listens: the drain does not run for it.
    pub resolved: bool,
    pub listening: bool,
    /// The ways it is listening: `listen`, `join`, `add`. Empty when not.
    pub via: Vec<&'static str>,
    /// What hosts delivery when it is not a shell: `mod` once the attend
    /// mod turned listening on. The drain speaks that host's
    /// tools and format.
    pub host: Option<&'static str>,
    /// When the session was marked finished, in seconds since the epoch;
    /// `None` while it is not.
    pub finished: Option<u64>,
    /// What switches attend off for this session, which then does not
    /// listen, whatever it was told: the option and its file, or what is
    /// wrong with a settings file that closes every switch in it.
    ///
    /// References:
    /// - ADR-521 item 3: attend has its own switch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switched_off: Option<String>,
}

/// Why `on` or `off` changed nothing.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ListenError {
    /// No Claude Code session owns this process, so there is no session to
    /// listen for.
    Unresolved,
    /// The enrollment record could not be written.
    Unwritable { error: String },
    /// attend is switched off, and only the operator changes that.
    SwitchedOff { why: String },
}

impl std::fmt::Display for ListenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unresolved => write!(f, "no Claude Code session owns this process, so there is no session to listen for"),
            Self::Unwritable { error } => write!(f, "could not record the listening state: {error}"),
            Self::SwitchedOff { why } => write!(f, "attend is off: {why}; nothing was changed"),
        }
    }
}

impl std::error::Error for ListenError {}

/// This session's state, read now. An enrollment this Claude Code process
/// made under its id before `/clear` counts, and moves to the current id.
pub fn status() -> Listening {
    let me = current_session();
    let listening = me.resolved() && adopt_previous_enrollment(&me);
    state(&me, listening)
}

/// Turn listening on. When the session was not listening, the cold-start
/// rule applies again at the next drain, as it does for a join
/// ([`enroll_as`]): what was addressed to its project since its Claude
/// Code process started is delivered, and `#open` and channel messages from
/// before now are held back and counted.
/// Delivers nothing itself. `host` names what hosts delivery (the attend
/// mod passes [`Host::Mod`]); `None` keeps the host already recorded.
/// With `unless_off`, a session told to stop listening in this Claude Code
/// process stays not listening, and the state returned says so: the mod asks
/// again for a request attend could not meet, and an off since must stand.
/// Where attend is switched off, nothing listens, and the request is refused.
pub fn on(host: Option<Host>, unless_off: bool) -> Result<Listening, ListenError> {
    let me = current_session();
    if !me.resolved() {
        return Err(ListenError::Unresolved);
    }
    if let Some(why) = switched_off(&me) {
        return Err(ListenError::SwitchedOff { why });
    }
    let enrolled = if unless_off { enroll_unless_off(&me, host) } else { enroll_as(&me, Source::Listen, host).map(|_| true) };
    if !enrolled.map_err(|e| ListenError::Unwritable { error: e.to_string() })? {
        return Ok(state(&me, false));
    }
    // A listening session looks alive to peers and to `/purge` from now,
    // not from its first drain.
    attend_presence::heartbeat::touch(&me.session_id).ok();
    Ok(state(&me, true))
}

/// Mark this session finished ([`enrollment::finish`]). It keeps its ways
/// and its queued messages; peers see it finished and attend refuses new
/// messages to it, until `attend listen on` clears the mark.
pub fn finish() -> Result<Listening, ListenError> {
    let me = current_session();
    if !me.resolved() {
        return Err(ListenError::Unresolved);
    }
    let listening = adopt_previous_enrollment(&me);
    enrollment::finish(&me.session_id).map_err(|e| ListenError::Unwritable { error: e.to_string() })?;
    Ok(state(&me, listening))
}

/// Stop listening. Channel memberships stay; the drain delivers nothing
/// until the session listens again.
pub fn off() -> Result<Listening, ListenError> {
    let me = current_session();
    if !me.resolved() {
        return Err(ListenError::Unresolved);
    }
    adopt_previous_enrollment(&me);
    enrollment::opt_out(&me.session_id).map_err(|e| ListenError::Unwritable { error: e.to_string() })?;
    let listening = enrollment::is_enrolled(&me.session_id);
    Ok(state(&me, listening))
}

/// Touch the heartbeat of a listening session, and deliver nothing. After
/// a `/clear` it first moves the enrollment the session's earlier id made
/// under this Claude Code process to the current id, as the drain does
/// ([`adopt_previous_enrollment`]), so the beat lands on the id the session
/// goes on under. The attend mod calls it on its own timer, since its poll
/// and the Stop-hook drain, which also touch the heartbeat, run only between
/// turns (ADR-129, addendum of 2026-10-13). A session that does not listen
/// is written nothing, as the drain writes it nothing. A beat leaves a
/// finished mark in place, since the mod beats whether or not anyone uses
/// the session. `mod_version` is the
/// attend mod's own version, recorded for the session so the drain can tell
/// a session that loaded an older mod than the installed one.
pub fn beat(mod_version: Option<&str>) -> Result<Listening, ListenError> {
    let me = current_session();
    if !me.resolved() {
        return Err(ListenError::Unresolved);
    }
    let listening = adopt_previous_enrollment(&me);
    if listening {
        attend_presence::heartbeat::touch(&me.session_id).map_err(|e| ListenError::Unwritable { error: e.to_string() })?;
        if let Some(v) = mod_version.map(str::trim).filter(|v| !v.is_empty()) {
            attend_state::StateStore::new(Some(me.session_id.clone())).record_mod_version(v);
        }
    }
    Ok(state(&me, listening))
}

/// What switches attend off for `me`, if anything does.
pub(crate) fn switched_off(me: &Session) -> Option<String> {
    crate::util::switched_off(me.harness, std::path::Path::new(&me.origin_path)).filter(|_| me.resolved()).map(|o| o.why)
}

fn state(me: &Session, listening: bool) -> Listening {
    let resolved = me.resolved();
    let switched_off = switched_off(me);
    let listening = listening && switched_off.is_none();
    Listening {
        session_id: me.session_id.clone(),
        resolved,
        listening,
        via: if listening { enrollment::sources(&me.session_id).into_iter().map(Source::as_str).collect() } else { Vec::new() },
        host: if listening { enrollment::host(&me.session_id).map(Host::as_str) } else { None },
        finished: enrollment::finished_since(&me.session_id)
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
        switched_off,
    }
}
