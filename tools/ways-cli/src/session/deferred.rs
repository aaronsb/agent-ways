// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Disclosure held back until the hook's output has reached the harness.
//!
//! Claude Code's hooks record a fire as they show the way: a hook that
//! printed its output is the one that delivered it, and the show path's
//! deadline guard keeps a record from standing for text a killed hook never
//! printed. A thin host of another harness writes the output itself, after
//! the engine has answered, so the engine must not record what that host
//! may yet fail to write. In a deferred run the writes that make a way, a
//! check or the core posture read as shown are queued here instead,
//! returned with the text, and applied by `ways hook commit` once the host
//! has written the output (`cmd::show::apply_disclosure`).
//!
//! Until then the queue is part of the session's state: [`super::way_is_shown`]
//! and [`super::get_check_fires`] read it, so a second match in the same
//! output sees what the first one queued. Outside a deferred run the queue
//! is absent and every reader sees the disk alone.
//!
//! Telemetry (the event log, the metrics, the decision record) is written
//! as it happens in either mode.
//!
//! References:
//! - ADR-420 item 1: the host runs an operation's commit only after its
//!   output is written (hook-host's `Part`).

use serde::{Deserialize, Serialize};
use std::sync::Mutex;

/// One write that records a disclosure.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "write", rename_all = "kebab-case")]
pub enum Disclosure {
    /// Names the run, so a commit applied twice records once. First in
    /// every commit. `agent` is the subagent the run served, whose record,
    /// stamps and counts its writes belong to; absent for the main agent. An
    /// engine from before the field files them under the main agent.
    Commit {
        session: String,
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    /// A way shown at token position `tick` in compaction epoch `epoch`: its
    /// record and its disclosure stamps. The engine that answered the call
    /// wrote this, and an update can put another one in its place before the
    /// commit runs, so a payload without the epoch is read as shown in the
    /// epoch the commit finds, and a field this engine does not know is
    /// passed over.
    Way {
        id: String,
        session: String,
        #[serde(default)]
        tick: Option<u64>,
        #[serde(default)]
        epoch: Option<u64>,
    },
    /// A check's sections shown, decided on `seen` recorded fires: its
    /// fire count. The count the decision read tells whether another run
    /// recorded it.
    Check {
        id: String,
        session: String,
        #[serde(default)]
        seen: u64,
    },
    /// The core posture shown, with the ways its line after a compaction
    /// listed. The list travels here and not as a write of its own, which an
    /// engine from before it could not read, and with it the whole commit.
    Core {
        session: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        listed: Vec<String>,
    },
}

impl Disclosure {
    /// The session the write belongs to.
    pub fn session(&self) -> &str {
        match self {
            Disclosure::Commit { session, .. } | Disclosure::Way { session, .. } | Disclosure::Check { session, .. } | Disclosure::Core { session, .. } => session,
        }
    }
}

/// The writes of the deferred run in progress; `None` outside one.
static PENDING: Mutex<Option<Vec<Disclosure>>> = Mutex::new(None);

fn pending() -> std::sync::MutexGuard<'static, Option<Vec<Disclosure>>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts a deferred run for `session` and the agent this process serves,
/// named `id`: from now on [`defer`] queues.
pub fn begin(session: &str, id: &str) {
    let agent = Some(super::current_agent()).filter(|a| a != super::MAIN_AGENT);
    *pending() = Some(vec![Disclosure::Commit { session: session.to_string(), id: id.to_string(), agent }]);
}

/// Queues `write` when a deferred run is in progress and returns true;
/// returns false outside one, and the caller writes it now.
pub fn defer(write: Disclosure) -> bool {
    match pending().as_mut() {
        Some(queue) => {
            queue.push(write);
            true
        }
        None => false,
    }
}

/// Adds the ways the core posture's line listed to the queued posture and
/// returns true; returns false outside a deferred run, and the caller
/// records them now.
pub fn defer_listed(ways: &[String]) -> bool {
    let mut pending = pending();
    let Some(queue) = pending.as_mut() else { return false };
    if let Some(Disclosure::Core { listed, .. }) = queue.iter_mut().rev().find(|w| matches!(w, Disclosure::Core { .. })) {
        *listed = ways.to_vec();
    }
    true
}

/// Whether this run has queued the way as shown.
pub fn way_pending(id: &str, session_id: &str) -> bool {
    pending().as_ref().is_some_and(|q| q.iter().any(|w| matches!(w, Disclosure::Way { id: i, session: s, .. } if i == id && s == session_id)))
}

/// The fires of the check this run has queued.
pub fn check_fires_pending(id: &str, session_id: &str) -> u64 {
    pending().as_ref().map_or(0, |q| q.iter().filter(|w| matches!(w, Disclosure::Check { id: i, session: s, .. } if i == id && s == session_id)).count() as u64)
}

/// The number of writes queued so far, for [`truncate`].
pub fn mark() -> usize {
    pending().as_ref().map_or(0, Vec::len)
}

/// Drops the writes queued since `mark`: their text was not kept.
pub fn truncate(mark: usize) {
    if let Some(queue) = pending().as_mut() {
        queue.truncate(mark.max(1));
    }
}

/// Ends the deferred run and returns its writes, or none when it queued no
/// disclosure.
pub fn take() -> Vec<Disclosure> {
    let queue = pending().take().unwrap_or_default();
    if queue.len() <= 1 {
        return Vec::new();
    }
    queue
}

#[cfg(test)]
mod tests {
    use super::Disclosure;

    /// The commit an engine from before the compaction epoch queued, with
    /// the refire curve it carried instead, still reads, and names no epoch.
    #[test]
    fn a_commit_from_an_older_engine_reads_without_an_epoch() {
        let raw = r#"{"write":"way","id":"d/w","session":"s","tick":7,"curve":{"Exponential":{"half_life":30000}}}"#;
        let Disclosure::Way { id, tick, epoch, .. } = serde_json::from_str(raw).unwrap() else { panic!("not a way") };
        assert_eq!((id.as_str(), tick, epoch), ("d/w", Some(7), None));
    }
}
