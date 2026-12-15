// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Disclosure held back until the hook's output has reached the harness.
//!
//! Claude Code's hooks record a fire as they show the way: a hook that
//! printed its output is the one that delivered it, and the deadline
//! guard ([`super::SHOW_MARGIN`]) keeps a record from standing for text a
//! killed hook never printed. A thin host of another harness writes the
//! output itself, after the engine has answered, so the engine must not
//! record what that host may yet fail to write. In a deferred run the
//! writes that make a way, a check or the core posture read as shown are
//! queued here instead, returned with the text, and applied by
//! `ways hook commit` once the host has written the output.
//!
//! Telemetry (the event log, the metrics, the decision record) is written
//! as it happens in either mode.
//!
//! References:
//! - ADR-420 item 1: the host runs an operation's commit only after its
//!   output is written (hook-host's `Part`).

use serde::{Deserialize, Serialize};
use std::sync::Mutex;

use crate::session;

/// One write that records a disclosure.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "write", rename_all = "kebab-case")]
pub enum Disclosure {
    /// A way shown at `tick` under `curve`: its fire, its fire count and its
    /// disclosure stamps.
    Way { id: String, session: String, tick: u64, curve: sensor_trait::Curve },
    /// A check's sections shown: its fire count.
    Check { id: String, session: String },
    /// The core posture shown.
    Core { session: String },
}

/// The writes of the deferred run in progress; `None` outside one.
static PENDING: Mutex<Option<Vec<Disclosure>>> = Mutex::new(None);

fn pending() -> std::sync::MutexGuard<'static, Option<Vec<Disclosure>>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts a deferred run: from now on [`defer`] queues.
pub(crate) fn begin() {
    *pending() = Some(Vec::new());
}

/// Queues `write` when a deferred run is in progress and returns true;
/// returns false outside one, and the caller writes it now.
pub(crate) fn defer(write: Disclosure) -> bool {
    match pending().as_mut() {
        Some(queue) => {
            queue.push(write);
            true
        }
        None => false,
    }
}

/// Whether this run has already shown the way, so a second match in the
/// same output (a check pulling its parent, a second path of one patch)
/// holds it as a recorded fire would.
pub(crate) fn way_pending(id: &str, session_id: &str) -> bool {
    pending().as_ref().is_some_and(|q| q.iter().any(|w| matches!(w, Disclosure::Way { id: i, session: s, .. } if i == id && s == session_id)))
}

/// The number of writes queued so far, for [`truncate`].
pub(crate) fn mark() -> usize {
    pending().as_ref().map_or(0, Vec::len)
}

/// Drops the writes queued since `mark`: their text was not kept.
pub(crate) fn truncate(mark: usize) {
    if let Some(queue) = pending().as_mut() {
        queue.truncate(mark);
    }
}

/// Ends the deferred run and returns its writes.
pub(crate) fn take() -> Vec<Disclosure> {
    pending().take().unwrap_or_default()
}

/// Applies one write, as the show path would have applied it when shown.
pub(crate) fn apply(write: &Disclosure) {
    match write {
        Disclosure::Way { id, session: session_id, tick, curve } => {
            let lock = session::lock_engagement(id, session_id);
            session::record_way_fire(id, session_id, curve, *tick);
            session::refire_count::bump_fire_count(session_id, id);
            drop(lock);
            super::stamp_disclosure(id, session_id, *tick);
        }
        Disclosure::Check { id, session: session_id } => {
            session::bump_check_fires(id, session_id);
        }
        Disclosure::Core { session: session_id } => session::stamp_core(session_id),
    }
}
