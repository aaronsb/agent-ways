// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Which ways each agent thread was shown, and what may bring one back.
//!
//! A way is shown once to each agent thread. It returns only after the
//! agent reads it again (`ways_read`) in a later context window, and then
//! after g^n compactions, n being the reads so far. Tokens decide nothing,
//! so the rule holds in a harness that gives no token position. The record
//! must outlive a compaction and a resume, which both clear the session's
//! runtime directory, so it lives under the durable state root:
//!
//! ```text
//! $XDG_STATE_HOME/agent-ways/refire-counts/<member>/<agent>.json            {"<way>": {"reads": 0, "epoch": 3, "order": 7}, ...}
//! $XDG_STATE_HOME/agent-ways/refire-counts/<member>/discarded/<agent>.json  the same, for switched-off ways
//! $XDG_STATE_HOME/agent-ways/refire-counts/<member>/compactions             a number
//! ```
//!
//! [`super::request`] keeps a thread's last request in a directory beside
//! these, so it lives and goes with them.
//!
//! A way with an entry was shown; one without was not. The directory keeps
//! the name it had when its files held fire counts, `{"<way>": n}`. Such an
//! entry with n of 1 or more reads as shown and never read, in epoch 0,
//! since it does not say when. A missing file reads as nothing shown.
//!
//! A file that cannot serve must not remove the gate unseen. One that does
//! not parse is moved aside to `<agent>.json.unparsable` and a new one is
//! started; one that exists and cannot be read is never written over. Either,
//! or a failed write, logs one `shown_record_failed` row for each agent and
//! context window. A `compactions` file that does not parse goes on from the
//! highest epoch the session's records hold. Meanwhile the window's own marker ([`super::way_is_shown`])
//! holds a way the record does not name, and the hold records it again.
//!
//! `<member>` is the session's member id ([`super::member_key`]), the name
//! of its runtime folder; each function takes either id of the session and
//! resolves it. `<agent>` is `main` or the subagent's key
//! ([`super::agent_key`]), as the session state names it. `compactions` is
//! the session's compaction epoch: it grows by one at each compaction, which
//! clears every thread at once. Whole session directories are pruned by age
//! at SessionStart, and `ways session reset --confirm` removes one session's
//! directory.
//!
//! References:
//! - ADR-715: shown once per thread, the reads that open a way to return,
//!   and the back-off counted in compactions.
//! - ADR-711 item 1: each agent thread has a record of its own, outside the
//!   session directory.
//! - ADR-519 item 4: each session's state is keyed by member id.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{is_plain_session_id, member_key};

/// The record of one shown way in one agent thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Showing {
    /// How many times the agent read the way after it was shown, counting
    /// one read a context window.
    pub reads: u64,
    /// The compaction epoch of the last showing or counted read.
    pub epoch: u64,
    /// The place of the last showing or read among the thread's, so ways of
    /// one epoch still sort by when they came. An entry from before the
    /// field has 0 and sorts after the others of its epoch.
    #[serde(default, skip_serializing_if = "is_zero")]
    order: u64,
    /// The epoch whose `way_suppressed` row is already logged, so a way that
    /// keeps matching logs one row a window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    held: Option<u64>,
}

type Ways = BTreeMap<String, Showing>;

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Whether a way may fire in a thread now, and if not, what it waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Never shown to the thread: a match shows it.
    Unshown,
    /// Shown, read since, and waited long enough: a match shows it again.
    Open,
    /// Shown and not read since: no match and no compaction brings it back.
    Shown,
    /// Shown and read since: a match may show it after this many more
    /// compactions.
    Waiting(u64),
}

impl Standing {
    /// Whether a match shows the way.
    pub fn may_fire(self) -> bool {
        matches!(self, Standing::Unshown | Standing::Open)
    }

    /// The compactions before a match may show the way: 0 when one may now,
    /// `None` when no compaction brings it back and only a read does.
    pub fn compactions_left(self) -> Option<u64> {
        match self {
            Standing::Unshown | Standing::Open => Some(0),
            Standing::Waiting(left) => Some(left),
            Standing::Shown => None,
        }
    }

    /// Where a way recorded as `showing` stands in compaction epoch `epoch`,
    /// under the back-off factor `g`.
    fn of(showing: Option<&Showing>, epoch: u64, g: f64) -> Standing {
        match showing {
            None => Standing::Unshown,
            Some(s) if s.reads == 0 => Standing::Shown,
            Some(s) => match s.epoch.saturating_add(wait(s.reads, g)).saturating_sub(epoch) {
                0 => Standing::Open,
                left => Standing::Waiting(left),
            },
        }
    }
}

/// The compactions a way waits after its `reads`-th read: g^reads, in whole
/// compactions, at most `u64::MAX`.
///
/// A factor of 1 turns the growth off, not the rule: every wait is one
/// compaction, so a way the agent has read returns in each later window it
/// matches in. It is never less than one, since a way read in this window
/// is still in context, and a way never read has no wait to end.
fn wait(reads: u64, g: f64) -> u64 {
    let waited = g.max(1.0).powi(i32::try_from(reads).unwrap_or(i32::MAX));
    // The cast saturates, at infinity as well.
    waited.ceil() as u64
}

/// The compactions a way shown now waits before it may return, `None` for
/// one the agent has not read since its showing, which only a read brings
/// back.
pub fn return_after(reads: u64) -> Option<u64> {
    (reads > 0).then(|| wait(reads, backoff()))
}

fn backoff() -> f64 {
    crate::config::global().refire_backoff()
}

/// One entry of a thread's file, in this form or as a fire count; `None` for
/// a count of 0 and for anything else.
fn entry(v: serde_json::Value) -> Option<Showing> {
    match v.as_u64() {
        Some(fires) => (fires > 0).then_some(Showing { reads: 0, epoch: 0, order: 0, held: None }),
        None => serde_json::from_value(v).ok(),
    }
}

/// What a thread's file held.
enum Stored {
    /// Its entries, none for a missing file.
    Ways(Ways),
    /// It is there, and reading it failed.
    Unreadable(String),
    /// It was read, and it is no record.
    Unparsable(String),
}

fn stored(path: Option<&Path>) -> Stored {
    let Some(path) = path else { return Stored::Ways(Ways::new()) };
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(&bytes) {
            Ok(entries) => Stored::Ways(entries.into_iter().filter_map(|(way, v)| Some((way, entry(v)?))).collect()),
            Err(e) => Stored::Unparsable(e.to_string()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stored::Ways(Ways::new()),
        Err(e) => Stored::Unreadable(e.to_string()),
    }
}

/// The store under the state root. Every reader and writer goes through
/// one, so the tests point it at a directory of their own.
struct Store {
    root: PathBuf,
}

/// The root of every session's record, one directory per session, named by
/// its member id: `$XDG_STATE_HOME/agent-ways/refire-counts`.
pub fn root() -> PathBuf {
    crate::paths::state_root().join("refire-counts")
}

/// Which ways a thread's file is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The ways the thread was shown.
    Shown,
    /// The switched-off ways it would have been shown (scan/discard.rs).
    Discarded,
}

impl Store {
    fn live() -> Store {
        Store { root: root() }
    }

    /// The session's directory, `None` for an id that is not one plain path
    /// component, so a payload's id never climbs out of the root.
    fn session(&self, session_id: &str) -> Option<PathBuf> {
        is_plain_session_id(session_id).then(|| self.root.join(session_id))
    }

    fn path(&self, session_id: &str, agent: &str, kind: Kind) -> Option<PathBuf> {
        let dir = self.session(session_id)?;
        let file = format!("{agent}.json");
        Some(match kind {
            Kind::Shown => dir.join(file),
            Kind::Discarded => dir.join("discarded").join(file),
        })
    }

    fn load(&self, session_id: &str, agent: &str, kind: Kind) -> Ways {
        match stored(self.path(session_id, agent, kind).as_deref()) {
            Stored::Ways(ways) => ways,
            Stored::Unreadable(_) | Stored::Unparsable(_) => Ways::new(),
        }
    }

    /// The thread's record as it is on disk, without its lock: for a
    /// reader, and for a hook's first look before it takes the lock.
    fn peek(&self, session_id: &str, agent: &str, kind: Kind) -> Thread {
        // A switched-off way the thread was already shown would not have
        // been delivered again, so its discard starts from that record.
        let delivered = if kind == Kind::Discarded { self.load(session_id, agent, Kind::Shown) } else { Ways::new() };
        Thread {
            path: self.path(session_id, agent, kind),
            epoch: self.epoch(session_id),
            ways: self.load(session_id, agent, kind),
            delivered,
            owner: None,
            writable: true,
            _lock: None,
        }
    }

    /// [`Store::peek`] under the thread's lock, blocking until it is free,
    /// ready to be written: a file that does not parse is moved aside first.
    /// With the thread comes what was wrong with its file, if anything was.
    fn open(&self, session_id: &str, agent: &str, kind: Kind) -> (Thread, Option<Fault>) {
        let path = self.path(session_id, agent, kind);
        // The lock file is `<agent>.lock` beside the record. It is never
        // removed on release, so every process locks the same inode.
        let lock = path.as_ref().and_then(|p| {
            let _ = std::fs::create_dir_all(p.parent()?);
            agent_settings::writer::Lock::acquire_kept(&p.with_extension("")).ok()
        });
        // The entries and the fault come from this one read: `peek`'s own
        // could fail where this one does not, or the reverse.
        let (ways, writable, fault) = match (stored(path.as_deref()), &path) {
            (Stored::Ways(ways), _) => (ways, true, None),
            (Stored::Unparsable(error), Some(path)) => {
                let aside = std::fs::rename(path, path.with_extension("json.unparsable")).is_ok();
                (Ways::new(), aside, Some(Fault { file: "record", what: "unparsable", error }))
            }
            (Stored::Unreadable(error) | Stored::Unparsable(error), _) => (Ways::new(), false, Some(Fault { file: "record", what: "unreadable", error })),
        };
        (Thread { ways, writable, _lock: lock, ..self.peek(session_id, agent, kind) }, fault)
    }

    fn epoch(&self, session_id: &str) -> u64 {
        self.stored_epoch(session_id).0
    }

    /// The session's epoch, and what is wrong with its file, if anything is.
    /// A file that does not serve does not start the count again: the highest
    /// epoch in the records of the session's threads stands in for it.
    fn stored_epoch(&self, session_id: &str) -> (u64, Option<Fault>) {
        let Some(dir) = self.session(session_id) else { return (0, None) };
        let (what, error) = match std::fs::read(dir.join("compactions")) {
            Ok(bytes) => match String::from_utf8_lossy(&bytes).trim().parse() {
                Ok(epoch) => return (epoch, None),
                Err(e) => ("unparsable", e.to_string()),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (0, None),
            Err(e) => ("unreadable", e.to_string()),
        };
        let recorded = files_in(&dir)
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .flat_map(|f| match stored(Some(f.path())) {
                Stored::Ways(ways) => ways.into_values().map(|s| s.epoch.max(s.held.unwrap_or(0))).max(),
                Stored::Unreadable(_) | Stored::Unparsable(_) => None,
            })
            .max();
        (recorded.unwrap_or(0), Some(Fault { file: "epoch", what, error }))
    }

    /// Counts a compaction. An epoch file that is there and does not read is
    /// left as it is, and the count stands still.
    fn bump(&self, session_id: &str) -> (u64, Option<Fault>) {
        let Some(dir) = self.session(session_id) else { return (0, None) };
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("compactions");
        let _lock = agent_settings::writer::Lock::acquire_kept(&path).ok();
        let (epoch, fault) = self.stored_epoch(session_id);
        if fault.as_ref().is_some_and(|f| f.what == "unreadable") {
            return (epoch, fault);
        }
        let next = epoch.saturating_add(1);
        let _ = agent_settings::writer::write_atomic(&path, next.to_string());
        (next, fault)
    }

    #[cfg(test)]
    fn bump_epoch(&self, session_id: &str) -> u64 {
        self.bump(session_id).0
    }

    /// The number of files the session's record and epoch take, `None`
    /// when the session has none.
    fn files(&self, session_id: &str) -> Option<usize> {
        let dir = self.session(session_id).filter(|d| d.is_dir())?;
        Some(files_in(&dir).count())
    }

    /// Remove the session's record and its epoch. Returns the number of
    /// files removed, `None` when the session has none.
    fn clear(&self, session_id: &str) -> Option<usize> {
        let files = self.files(session_id)?;
        let _ = std::fs::remove_dir_all(self.root.join(session_id));
        Some(files)
    }

    fn prune(&self, max_age: std::time::Duration, starting: Option<&str>) {
        let Ok(sessions) = std::fs::read_dir(&self.root) else { return };
        for session in sessions.flatten() {
            let dir = session.path();
            if !dir.is_dir() || starting.is_some_and(|s| session.file_name() == s) {
                continue;
            }
            let fresh = files_in(&dir)
                .any(|f| f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_none_or(|age| age <= max_age));
            if !fresh {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
}

fn files_in(dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    walkdir::WalkDir::new(dir).into_iter().flatten().filter(|e| e.file_type().is_file())
}

/// What is wrong with a thread's file or the session's epoch file.
struct Fault {
    /// `record` or `epoch`.
    file: &'static str,
    /// `unreadable`, `unparsable` or `unwritable`.
    what: &'static str,
    error: String,
}

impl Fault {
    /// Logs the fault, once for each agent and context window, so a hook on
    /// every tool call does not flood the log.
    fn log(&self, owner: &Owner) {
        if !super::first_mark(&owner.session, &format!("{}-{}.{}", self.file, self.what, owner.agent)) {
            return;
        }
        super::log_event(&[
            ("event", "shown_record_failed"),
            ("file", self.file),
            ("fault", self.what),
            ("error", &self.error),
            ("session", &owner.session),
            ("agent_id", &owner.agent),
        ]);
    }
}

/// The session and agent a live record belongs to, by the id its caller
/// holds. A record of the unit tests' own store has none.
struct Owner {
    session: String,
    agent: String,
}

/// One agent thread's record. Every way of a thread shares one file, so a
/// writer holds the thread's lock from the read its decision rests on to the
/// write: parallel tool calls run concurrent hooks, and without the lock two
/// could both find a way unshown and both deliver it. The lock is an OS file
/// lock, released when the value drops or the process ends. Writes are best
/// effort: where one fails, the window's marker holds the way instead.
pub struct Thread {
    path: Option<PathBuf>,
    epoch: u64,
    ways: Ways,
    /// For the discard record, the thread's own record, which stands in for
    /// a way the discards do not name.
    delivered: Ways,
    owner: Option<Owner>,
    /// False when the file is there and does not read: it is not written
    /// over.
    writable: bool,
    _lock: Option<agent_settings::writer::Lock>,
}

impl Thread {
    /// The session's compaction epoch when the record was read.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The way's record, `None` when the thread was not shown it.
    pub fn showing(&self, way_id: &str) -> Option<Showing> {
        self.ways.get(way_id).or_else(|| self.delivered.get(way_id)).copied()
    }

    /// Whether the way may fire in this thread now. A way the record does not
    /// name was shown all the same when this window has its marker: the
    /// record was lost or could not be written. The marker says nothing of a
    /// way the record names, which may return in a window that has it.
    pub fn standing(&self, way_id: &str) -> Standing {
        match Standing::of(self.showing(way_id).as_ref(), self.epoch, backoff()) {
            Standing::Unshown if self.marked_here(way_id) => Standing::Shown,
            standing => standing,
        }
    }

    /// Whether this window has the way's marker.
    fn marked_here(&self, way_id: &str) -> bool {
        self.owner.as_ref().is_some_and(|o| super::way_marker_path(way_id, &o.session, &o.agent).exists())
    }

    fn owned_by(self, session_id: &str, agent: &str) -> Thread {
        Thread { owner: Some(Owner { session: session_id.to_string(), agent: agent.to_string() }), ..self }
    }

    /// Every way the thread was shown.
    pub fn ways(&self) -> impl Iterator<Item = &str> {
        self.ways.keys().map(String::as_str)
    }

    /// The ways the thread was last shown or last read in an earlier context
    /// window, the latest first: what a compaction may have taken. None
    /// before the first compaction.
    pub fn from_earlier_windows(&self) -> Vec<&str> {
        let mut ways: Vec<(&String, &Showing)> = self.ways.iter().filter(|(_, s)| s.epoch < self.epoch).collect();
        ways.sort_by_key(|(id, s)| (std::cmp::Reverse((s.epoch, s.order)), *id));
        ways.into_iter().map(|(id, _)| id.as_str()).collect()
    }

    /// The place of a showing or read made now: after every other.
    fn next_order(&self) -> u64 {
        self.ways.values().map(|s| s.order).max().unwrap_or(0).saturating_add(1)
    }

    /// Whether the way matched in this window, was held, and is logged so.
    pub fn held_here(&self, way_id: &str) -> bool {
        self.showing(way_id).is_some_and(|s| s.held == Some(self.epoch))
    }

    /// Record the way as shown in `epoch`: its first showing, or a return,
    /// which moves the epoch and keeps the reads. Returns false, and changes
    /// nothing, when the record already holds a showing or a read of that
    /// epoch or a later one, so recording a showing twice records it once.
    pub fn show(&mut self, way_id: &str, epoch: u64) -> bool {
        let before = self.showing(way_id);
        if before.is_some_and(|s| s.epoch >= epoch) {
            return false;
        }
        self.put(way_id, Showing { reads: before.map_or(0, |s| s.reads), epoch, order: self.next_order(), held: None });
        true
    }

    /// Record that the agent read the way. A way not yet shown is shown by
    /// the read. A read in a later epoch than the last showing or counted
    /// read counts one and moves the epoch; one in the same epoch counts
    /// nothing, since the text is still in context, and only makes the way
    /// the thread's latest.
    pub fn read(&mut self, way_id: &str) {
        match self.showing(way_id) {
            None => {
                self.show(way_id, self.epoch);
            }
            Some(s) if self.epoch > s.epoch => {
                self.put(way_id, Showing { reads: s.reads.saturating_add(1), epoch: self.epoch, order: self.next_order(), ..s });
            }
            Some(s) => {
                self.put(way_id, Showing { order: self.next_order(), ..s });
            }
        }
    }

    /// The record without its lock, for the work after the decision.
    pub fn unlocked(mut self) -> Thread {
        self._lock = None;
        self
    }

    /// Set the way's entry and write the record. Returns whether it was
    /// written.
    fn put(&mut self, way_id: &str, showing: Showing) -> bool {
        self.ways.insert(way_id.to_string(), showing);
        let Some(path) = self.path.as_ref().filter(|_| self.writable) else { return false };
        let written = serde_json::to_string(&self.ways)
            .map_err(|e| e.to_string())
            .and_then(|body| agent_settings::writer::write_atomic(path, body).map_err(|e| e.to_string()));
        match (written, &self.owner) {
            (Ok(_), _) => true,
            (Err(error), Some(owner)) => {
                Fault { file: "record", what: "unwritable", error }.log(owner);
                false
            }
            (Err(_), None) => false,
        }
    }

    /// Whether this is the window's first hold of the shown way, and mark it
    /// logged. A way only the window's marker names is recorded by the hold.
    /// False when the mark could not be written: with nothing to limit them,
    /// the rows would repeat on every match.
    fn first_hold(&mut self, way_id: &str) -> bool {
        let showing = match self.showing(way_id) {
            Some(s) if s.held == Some(self.epoch) => return false,
            Some(s) => s,
            None if self.marked_here(way_id) => Showing { reads: 0, epoch: self.epoch, order: self.next_order(), held: None },
            None => return false,
        };
        self.put(way_id, Showing { held: Some(self.epoch), ..showing })
    }
}

/// `agent`'s record in `session_id`, for a reader.
pub fn thread_of(session_id: &str, agent: &str) -> Thread {
    Store::live().peek(&member_key(session_id), agent, Kind::Shown).owned_by(session_id, agent)
}

/// [`thread_of`] the agent this process serves.
pub fn thread(session_id: &str) -> Thread {
    thread_of(session_id, &super::current_agent())
}

/// The record of the agent this process serves, under its lock, for a
/// decision and the write that rests on it.
pub fn lock_thread(session_id: &str) -> Thread {
    open_live(session_id, Kind::Shown)
}

fn open_live(session_id: &str, kind: Kind) -> Thread {
    let agent = super::current_agent();
    let (thread, fault) = Store::live().open(&member_key(session_id), &agent, kind);
    let thread = thread.owned_by(session_id, &agent);
    if let (Some(fault), Some(owner)) = (fault, &thread.owner) {
        fault.log(owner);
    }
    thread
}

/// Whether the way's `way_suppressed` row of this window is still to be
/// logged, and mark it logged: true once a window for each thread and way,
/// whatever runs in parallel and however often the session resumes.
pub fn first_hold_in_window(session_id: &str, way_id: &str) -> bool {
    !thread(session_id).held_here(way_id) && lock_thread(session_id).first_hold(way_id)
}

/// Whether the switched-off way would be shown to the current agent now, by
/// the rule a delivered way follows. A way the thread was shown before it
/// was switched off keeps that record.
pub fn discard_open(session_id: &str, way_id: &str) -> bool {
    let agent = super::current_agent();
    Store::live().peek(&member_key(session_id), &agent, Kind::Discarded).owned_by(session_id, &agent).standing(way_id).may_fire()
}

/// Claim a discarded fire of the way: true, and recorded, when
/// [`discard_open`] still holds under the lock, so parallel hooks claim it
/// once. A discard leaves no marker, so one that could not be recorded is
/// not claimed: it would be logged on every match.
pub fn claim_discard(session_id: &str, way_id: &str) -> bool {
    let mut discards = open_live(session_id, Kind::Discarded);
    let reads = discards.showing(way_id).map_or(0, |s| s.reads);
    discards.standing(way_id).may_fire() && discards.put(way_id, Showing { reads, epoch: discards.epoch, order: 0, held: None })
}

/// The session's compaction epoch: how many compactions it has had.
pub fn compaction_epoch(session_id: &str) -> u64 {
    Store::live().epoch(&member_key(session_id))
}

/// Record one compaction of the session and return the new epoch.
pub fn bump_compaction_epoch(session_id: &str) -> u64 {
    let (epoch, fault) = Store::live().bump(&member_key(session_id));
    if let Some(fault) = fault {
        fault.log(&Owner { session: session_id.to_string(), agent: super::current_agent() });
    }
    epoch
}

/// Remove the session's record and its compaction epoch, so every thread is
/// a new one. `ways session reset --confirm` runs it; SessionStart and
/// compaction keep the record. Returns the files removed, `None` when the
/// session has none.
pub fn clear(session_id: &str) -> Option<usize> {
    Store::live().clear(&member_key(session_id))
}

/// The number of files [`clear`] would remove, `None` when the session has
/// none.
pub fn files(session_id: &str) -> Option<usize> {
    Store::live().files(&member_key(session_id))
}

/// Remove the records of sessions untouched for longer than `max_age`,
/// passing over the session `starting`. Every SessionStart runs it, so a
/// session idle for longer than that keeps its record only when no other
/// session started meanwhile: once one has, the record is gone, and the ways
/// it named may each fire once more after a resume. A session is touched
/// when any of its files is written: at a compaction, at a showing, and at
/// the first hold of a way in each window.
pub fn prune(max_age: std::time::Duration, starting: Option<&str>) {
    Store::live().prune(max_age, starting.map(member_key).as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store in a directory of the test's own, removed on drop.
    struct Scratch(Store);

    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let root = std::env::temp_dir().join(format!("ways-shown-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            Scratch(Store { root })
        }

        fn open(&self, session: &str, agent: &str) -> Thread {
            self.0.open(session, agent, Kind::Shown).0
        }

        /// (reads, epoch) of a shown way.
        fn at(&self, session: &str, agent: &str, way: &str) -> Option<(u64, u64)> {
            self.0.peek(session, agent, Kind::Shown).showing(way).map(|s| (s.reads, s.epoch))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.root);
        }
    }

    fn seen(reads: u64, epoch: u64) -> Option<Showing> {
        Some(Showing { reads, epoch, order: 0, held: None })
    }

    /// The gate's whole contract, from the record, the epoch and g alone: a
    /// way never shown fires, one shown and never read does not, whatever
    /// the epoch, and one read waits g^n compactions from the read.
    #[test]
    fn standing_contract() {
        let at = |s: Option<Showing>, epoch: u64| Standing::of(s.as_ref(), epoch, 2.0);
        assert_eq!((at(None, 0), at(None, 9)), (Standing::Unshown, Standing::Unshown));
        for epoch in [0, 1, 1_000, u64::MAX] {
            assert_eq!(at(seen(0, 0), epoch), Standing::Shown);
        }
        let from_read: Vec<Standing> = (3..=6).map(|e| at(seen(1, 3), e)).collect();
        assert_eq!(from_read, vec![Standing::Waiting(2), Standing::Waiting(1), Standing::Open, Standing::Open]);
        assert_eq!((at(seen(2, 3), 6), at(seen(2, 3), 7)), (Standing::Waiting(1), Standing::Open));
        assert_eq!((at(seen(3, 3), 10), at(seen(3, 3), 11)), (Standing::Waiting(1), Standing::Open));
        assert!(Standing::Unshown.may_fire() && Standing::Open.may_fire());
        assert!(!Standing::Shown.may_fire() && !Standing::Waiting(1).may_fire());
    }

    /// The wait is g^n in whole compactions. A factor of 1, or below it,
    /// keeps every wait at one, and one too large to count saturates.
    #[test]
    fn the_wait_grows_by_g_with_each_read() {
        assert_eq!([wait(1, 2.0), wait(2, 2.0), wait(3, 2.0), wait(10, 2.0)], [2, 4, 8, 1024]);
        assert_eq!([wait(1, 1.0), wait(5, 1.0), wait(u64::MAX, 1.0)], [1, 1, 1]);
        assert_eq!([wait(1, 1.5), wait(2, 1.5), wait(2, 3.0)], [2, 3, 9], "a part of a compaction rounds up");
        assert_eq!(wait(3, 0.5), 1, "a factor below 1 never shortens the wait");
        assert_eq!([wait(64, 2.0), wait(u64::MAX, 2.0)], [u64::MAX, u64::MAX]);
        assert_eq!(Standing::of(seen(u64::MAX, 7).as_ref(), 9, 2.0), Standing::Waiting(u64::MAX - 9));
    }

    #[test]
    fn a_showing_is_recorded_once_for_each_thread() {
        let s = Scratch::new("show");
        assert_eq!(s.at("s1", "main", "d/w"), None);
        assert!(s.open("s1", "main").show("d/w", 0));
        assert!(!s.open("s1", "main").show("d/w", 0), "the same showing again");
        assert!(s.open("s1", "main").show("d/x", 0));
        assert_eq!((s.at("s1", "main", "d/w"), s.at("s1", "main", "d/x")), (Some((0, 0)), Some((0, 0))));
        assert_eq!(s.at("s1", "asub", "d/w"), None, "another thread has its own record");
        assert_eq!(s.at("s2", "main", "d/w"), None, "another session too");
    }

    /// A return moves the epoch and keeps the reads. A showing of an
    /// earlier epoch, such as a commit applied late, changes nothing.
    #[test]
    fn a_return_moves_the_epoch_and_keeps_the_reads() {
        let s = Scratch::new("return");
        s.open("s1", "main").show("d/w", 0);
        for _ in 0..3 {
            s.0.bump_epoch("s1");
        }
        s.open("s1", "main").read("d/w");
        assert_eq!(s.at("s1", "main", "d/w"), Some((1, 3)));
        assert!(s.open("s1", "main").show("d/w", 5));
        assert_eq!(s.at("s1", "main", "d/w"), Some((1, 5)));
        assert!(!s.open("s1", "main").show("d/w", 4));
        assert_eq!(s.at("s1", "main", "d/w"), Some((1, 5)));
    }

    #[test]
    fn a_read_counts_once_in_each_later_epoch() {
        let s = Scratch::new("read");
        s.open("s1", "main").read("d/w");
        assert_eq!(s.at("s1", "main", "d/w"), Some((0, 0)), "a read of an unshown way shows it");
        s.open("s1", "main").read("d/w");
        assert_eq!(s.at("s1", "main", "d/w"), Some((0, 0)), "the same epoch");
        s.0.bump_epoch("s1");
        s.open("s1", "main").read("d/w");
        s.open("s1", "main").read("d/w");
        assert_eq!(s.at("s1", "main", "d/w"), Some((1, 1)));
        s.0.bump_epoch("s1");
        s.open("s1", "main").read("d/w");
        assert_eq!(s.at("s1", "main", "d/w"), Some((2, 2)));
    }

    /// The ways of earlier windows come latest first: by epoch, then by the
    /// order they were shown or read in, a read in the same window included.
    /// Those of the window in progress are left out, so a thread that has
    /// not compacted has none. Entries from before the order sort last in
    /// their epoch, by name.
    #[test]
    fn the_ways_of_earlier_windows_come_latest_first() {
        let s = Scratch::new("order");
        let path = s.0.path("s1", "main", Kind::Shown).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"d/old":3,"d/older":{"reads":0,"epoch":0}}"#).unwrap();
        for way in ["d/z", "d/a", "d/m"] {
            s.open("s1", "main").show(way, 0);
        }
        s.open("s1", "main").read("d/z");
        let earlier = || s.open("s1", "main").from_earlier_windows().join(" ");
        assert_eq!(earlier(), "", "before the first compaction");
        s.0.bump_epoch("s1");
        assert_eq!(earlier(), "d/z d/m d/a d/old d/older");
        s.open("s1", "main").read("d/old");
        s.open("s1", "main").show("d/new", 1);
        assert_eq!(earlier(), "d/z d/m d/a d/older", "a way shown or read in this window is in context");
        s.0.bump_epoch("s1");
        assert_eq!(earlier(), "d/new d/old d/z d/m d/a d/older");
        assert!(s.open("s1", "asub").from_earlier_windows().is_empty(), "another thread was shown nothing");
    }

    /// A window logs a way's first hold and no other, and a way never shown
    /// has nothing to hold.
    #[test]
    fn a_hold_is_first_once_in_each_epoch() {
        let s = Scratch::new("hold");
        assert!(!s.open("s1", "main").first_hold("d/w"));
        s.open("s1", "main").show("d/w", 0);
        assert!(!s.open("s1", "main").held_here("d/w"));
        assert!(s.open("s1", "main").first_hold("d/w"));
        assert!(!s.open("s1", "main").first_hold("d/w"));
        assert!(s.open("s1", "main").held_here("d/w"));
        s.0.bump_epoch("s1");
        assert!(!s.open("s1", "main").held_here("d/w"));
        s.open("s1", "main").read("d/w");
        assert!(s.open("s1", "main").first_hold("d/w"));
        assert!(!s.open("s1", "main").first_hold("d/w"));
        assert_eq!(s.at("s1", "main", "d/w"), Some((1, 1)), "a hold moves neither the reads nor the epoch");
    }

    /// A discard starts from the thread's own record, and is written apart
    /// from it.
    #[test]
    fn a_discard_follows_the_rule_on_a_record_of_its_own() {
        let s = Scratch::new("discard");
        let open = |way: &str| s.0.open("s1", "main", Kind::Discarded).0.standing(way);
        s.open("s1", "main").show("d/shown", 0);
        assert_eq!((open("d/shown"), open("d/w")), (Standing::Shown, Standing::Unshown));
        assert!(s.0.open("s1", "main", Kind::Discarded).0.show("d/w", 0));
        assert_eq!(open("d/w"), Standing::Shown);
        assert_eq!(s.at("s1", "main", "d/w"), None, "a discard is not a showing");
    }

    /// Entries from before this record are fire counts. A count of 1 or more
    /// is a shown way, and the next write puts every entry in this form.
    #[test]
    fn a_fire_count_reads_as_shown() {
        let s = Scratch::new("counts");
        let path = s.0.path("s1", "main", Kind::Shown).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"d/a":14,"d/b":1,"d/c":0,"d/d":"x"}"#).unwrap();
        let at = |way: &str| s.at("s1", "main", way);
        assert_eq!((at("d/a"), at("d/b"), at("d/c"), at("d/d")), (Some((0, 0)), Some((0, 0)), None, None));
        s.open("s1", "main").show("d/new", 0);
        let shown = r#"{"reads":0,"epoch":0}"#;
        assert_eq!(std::fs::read_to_string(&path).unwrap(), format!(r#"{{"d/a":{shown},"d/b":{shown},"d/new":{{"reads":0,"epoch":0,"order":1}}}}"#));
    }

    /// A file that does not parse, such as one cut short, reads as nothing
    /// shown. A reader leaves it; the lock moves it aside with its bytes, and
    /// the next write starts a new one.
    #[test]
    fn an_unparsable_record_is_moved_aside_before_a_write() {
        let s = Scratch::new("garbage");
        let path = s.0.path("s1", "main", Kind::Shown).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for garbage in [&b"{\"d/w\": 3"[..], &b"\xff\xfe"[..], &b"[1]"[..]] {
            std::fs::write(&path, garbage).unwrap();
            assert_eq!(s.at("s1", "main", "d/w"), None);
            assert_eq!(std::fs::read(&path).unwrap(), garbage, "a reader leaves the file");
            let (mut thread, fault) = s.0.open("s1", "main", Kind::Shown);
            assert_eq!(fault.map(|f| f.what), Some("unparsable"));
            assert!(thread.show("d/w", 0));
            drop(thread);
            assert_eq!(std::fs::read(path.with_extension("json.unparsable")).unwrap(), garbage);
            assert_eq!(s.at("s1", "main", "d/w"), Some((0, 0)));
        }
    }

    /// A record and an epoch that are there and do not read are left as they
    /// are.
    #[test]
    fn an_unreadable_file_is_not_written_over() {
        let s = Scratch::new("unreadable");
        let dir = s.0.root.join("s1");
        for file in ["main.json", "compactions"] {
            std::fs::create_dir_all(dir.join(file).join("keep")).unwrap();
        }
        let (mut thread, fault) = s.0.open("s1", "main", Kind::Shown);
        assert_eq!(fault.map(|f| f.what), Some("unreadable"));
        thread.show("d/w", 0);
        assert!(!thread.put("d/w", Showing { reads: 0, epoch: 0, order: 0, held: None }), "nothing was written");
        drop(thread);
        assert_eq!(s.0.bump_epoch("s1"), 0);
        assert!(dir.join("main.json/keep").is_dir() && dir.join("compactions/keep").is_dir());
    }

    /// An epoch file that does not parse does not start the count again: it
    /// goes on from the highest epoch any thread's record holds, as a showing,
    /// a read or a hold.
    #[test]
    fn an_unparsable_epoch_goes_on_from_the_records() {
        let s = Scratch::new("epoch-garbage");
        s.open("s1", "main").show("d/w", 4);
        s.open("s1", "asub").show("d/w", 9);
        std::fs::write(s.0.root.join("s1/compactions"), "\u{0}\u{0}").unwrap();
        assert_eq!(s.0.epoch("s1"), 9);
        assert_eq!(s.0.bump_epoch("s1"), 10);
        assert_eq!(std::fs::read_to_string(s.0.root.join("s1/compactions")).unwrap(), "10");
        assert!(s.open("s1", "main").first_hold("d/w"));
        std::fs::write(s.0.root.join("s1/compactions"), "x").unwrap();
        assert_eq!(s.0.bump_epoch("s1"), 11, "a hold marks its window too");
    }

    /// The entries and the fault come from one read of the file. The file
    /// here is a pipe that gives garbage to the first read and a whole record
    /// to a second one, as a failure that passes would: a thread that took its
    /// entries from the first and its fault from the second would be empty,
    /// writable and silent.
    #[cfg(unix)]
    #[test]
    fn a_record_and_its_fault_come_from_one_read() {
        let s = Scratch::new("one-read");
        let path = s.0.path("s1", "main", Kind::Shown).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&path).status().unwrap().success());
        let pipe = path.clone();
        std::thread::spawn(move || {
            for body in ["{", r#"{"d/w":{"reads":0,"epoch":0}}"#] {
                let _ = std::fs::write(&pipe, body);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        let (_, fault) = s.0.open("s1", "main", Kind::Shown);
        assert_eq!(fault.map(|f| f.what), Some("unparsable"));
    }

    #[test]
    fn an_id_that_is_not_plain_stores_nothing() {
        let s = Scratch::new("plain");
        s.open("../escape", "main").show("d/w", 0);
        assert_eq!(s.0.bump_epoch("a/b"), 0);
        assert!(!s.0.root.exists());
    }

    /// The thread's lock keeps `<agent>.lock` on release, so every process
    /// locks one inode.
    #[test]
    fn the_thread_lock_keeps_its_sentinel() {
        let s = Scratch::new("sentinel");
        drop(s.open("s1", "main"));
        assert!(s.0.root.join("s1/main.lock").is_file());
    }

    #[test]
    fn the_compaction_epoch_grows_by_one() {
        let scratch = Scratch::new("epoch");
        let s = &scratch.0;
        assert_eq!(s.epoch("s1"), 0);
        assert_eq!(s.bump_epoch("s1"), 1);
        assert_eq!(s.bump_epoch("s1"), 2);
        assert_eq!(s.epoch("s1"), 2);
        assert_eq!(s.epoch("s2"), 0);
    }

    #[test]
    fn clear_removes_one_sessions_record_and_epoch() {
        let s = Scratch::new("clear");
        s.open("s1", "main").show("d/w", 0);
        s.open("s1", "asub").show("d/w", 0);
        s.0.open("s1", "main", Kind::Discarded).0.show("d/off", 0);
        s.0.bump_epoch("s1");
        s.open("s2", "main").show("d/w", 0);
        // Four state files and the locks beside them.
        assert!(s.0.clear("s1").is_some_and(|n| n >= 4));
        assert_eq!((s.at("s1", "main", "d/w"), s.at("s1", "asub", "d/w"), s.0.epoch("s1")), (None, None, 0));
        assert_eq!(s.at("s2", "main", "d/w"), Some((0, 0)), "another session keeps its record");
        assert_eq!(s.0.clear("s1"), None);
        assert_eq!(s.0.clear("../s2"), None);
    }

    /// Prune removes the sessions older than the age, except the one that is
    /// starting. That spares a session its own start, not the start of any
    /// other session while it was idle: see `old`.
    #[test]
    fn prune_removes_only_other_sessions_older_than_the_age() {
        let s = Scratch::new("prune");
        for session in ["old", "resumed", "new"] {
            s.open(session, "main").show("d/w", 0);
        }
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for session in ["old", "resumed"] {
            for f in std::fs::read_dir(s.0.root.join(session)).unwrap().flatten() {
                std::fs::File::options().write(true).open(f.path()).unwrap().set_modified(past).unwrap();
            }
        }
        s.0.prune(std::time::Duration::from_secs(60), Some("resumed"));
        assert!(!s.0.root.join("old").exists(), "the stale session is removed");
        assert_eq!(s.at("resumed", "main", "d/w"), Some((0, 0)), "the one that starts is not");
        assert_eq!(s.at("new", "main", "d/w"), Some((0, 0)), "the fresh one stays");
    }

    /// The fires recorded while a compaction brought every way back, replayed
    /// through the gate and the store as each thread's compactions and
    /// matches came. A match in every recorded window, and no read: each way
    /// comes once to each thread.
    ///
    /// References:
    /// - ADR-715: the figures its evidence gives for these rows.
    #[test]
    fn the_recorded_fires_come_once_to_each_thread() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay/fires.tsv");
        // The ways each thread matched, by epoch.
        let mut threads: BTreeMap<(String, String), BTreeMap<u64, Vec<String>>> = BTreeMap::new();
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let [harness, thread, way, epochs] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let matches = threads.entry((harness.into(), thread.into())).or_default();
            for epoch in epochs.split(',') {
                matches.entry(epoch.parse().unwrap()).or_default().push(way.into());
            }
        }
        let s = Scratch::new("replay");
        // The matches of one thread, and how many of them the gate lets fire.
        let replay = |session: &str, matches: &BTreeMap<u64, Vec<String>>| {
            let (mut matched, mut fired) = (0, 0);
            for (epoch, ways) in matches {
                while s.0.epoch(session) < *epoch {
                    s.0.bump_epoch(session);
                }
                for way in ways {
                    let mut record = s.open(session, "main");
                    matched += 1;
                    if record.standing(way).may_fire() {
                        assert!(record.show(way, record.epoch()), "{session} {way}");
                        fired += 1;
                    }
                }
            }
            (matched, fired)
        };
        let mut totals: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        // The threads share nothing, so they replay side by side.
        std::thread::scope(|scope| {
            let replay = &replay;
            let running: Vec<_> = threads
                .iter()
                .map(|((harness, thread), matches)| (harness, scope.spawn(move || replay(&format!("{harness}-{thread}"), matches))))
                .collect();
            for (harness, thread) in running {
                let (matched, fired) = thread.join().unwrap();
                let total = totals.entry(harness).or_default();
                *total = (total.0 + matched, total.1 + fired);
            }
        });
        assert_eq!(totals, BTreeMap::from([("claude-code", (3_545, 906)), ("codex", (1_564, 480))]));
    }
}
