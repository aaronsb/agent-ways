// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Whether a session enrolled in attend (#720).
//!
//! A session enrolls by joining a channel, by turning listening on
//! (`attend listen on`, which the attend mod runs), or by another member
//! adding it to a channel. Enrollment is what
//! the Stop-hook drain delivers to, and it is a durable fact about the
//! session, kept apart from liveness: a stale heartbeat does not un-enroll
//! a session. An explicit opt-out does, and so does losing the last
//! channel: the join's and the add's ways are withdrawn when the session
//! leaves it, is removed from it, or it is dissolved. The membership sweep,
//! which drops a member whose liveness lapsed, withdraws only the add's
//! way: a session's own join survives it.
//!
//! The record is `<cache>/enrolled/<session-id>`, one line each for:
//! - every way the session enrolled (`join`, `listen`, `add`);
//! - `host <name> [<key>]`, what hosts the session's delivery when it is
//!   not the default (a shell): `host mod <key>` when the attend
//!   mod turned listening on (ADR-406), so the drain speaks that host's
//!   tools. `<key>` is the Claude Code process the mod ran in: the host
//!   holds only for that process, since a resumed session may have no mod;
//! - `claude <key>`, the Claude Code process the session ran in (pid, start
//!   time and host, `<pid>-<start>@<host>`), so a session whose id changes
//!   under the same process (`/clear`) can find its enrollment again.
//!   `by-claude/<pid>-<start>` indexes it, the host left out so a renamed
//!   host still finds it;
//! - `since <secs>`, when the session last went from not listening to
//!   listening, in seconds since the epoch. From then it is a member of
//!   `#open` (ADR-404 D3a), so its cold start replays what was posted there
//!   since (D3b);
//! - `finished <secs>`, when the session was marked finished
//!   (`attend listen finish`), in seconds since the epoch. Peers see the
//!   session finished, and attend refuses new messages to it. The mark
//!   leaves listening and keepwarm as they were. Listening again
//!   (`enroll` by `listen`) clears the mark, and a
//!   `/clear` leaves it behind with the earlier id ([`carry`]);
//! - `off <ms>`, when the session was told to stop listening
//!   ([`opt_out`]), in milliseconds since the epoch, until it listens
//!   again. A request to listen made before then can so give way to it
//!   ([`enroll_unless_off`]).
//!
//! The session is enrolled while the record holds a way. A record whose
//! last way goes keeps only its `claude`, `finished` and `off` lines, so whether
//! the session has exited or finished can still be judged
//! ([`process_has_exited`], [`is_finished`]); a record with neither is
//! removed. Once that process has exited and no
//! invitation or briefing names the session, the sweep removes the record
//! ([`prune_exited`]). Every edit is a read-modify-write under one
//! lock (`agent_settings::writer::Lock`), and every file is written
//! atomically (`write_atomic`).
//!
//! Records written while `attend run` existed (#1316) can carry a `run`
//! way, an `optout` line and an `optout_at <ms>` line. The parser skips
//! them, so the run's enrollment counts for nothing, and the next write
//! drops them.
//!
//! References:
//! - ADR-406: the attend mod turns listening on.
//! - ADR-404 D1: another member's add enrolls the session it adds.
//! - ADR-418 item 12: a stopped session is marked finished.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// A way a session enrolled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `attend channel join`, or a scene that joins a channel.
    Join,
    /// `attend listen on`: listening without joining a channel.
    Listen,
    /// Another member added it to a channel (ADR-404 D1).
    Add,
}

impl Source {
    /// The word the record keeps it under, also what `attend listen
    /// status --json` reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Join => "join",
            Source::Listen => "listen",
            Source::Add => "add",
        }
    }
}

/// What hosts a session's delivery, when it is not the default. The default
/// host is a shell, whose agent answers with the `attend` CLI; it is
/// recorded as no host at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    /// The attend mod (ADR-406): the agent answers with the `attend_reply`
    /// and `attend_send` tools, and reads deliveries in the mod's format.
    Mod,
}

impl Host {
    /// The word the record keeps it under, also what `attend listen
    /// status --json` reports.
    pub fn as_str(self) -> &'static str {
        match self {
            Host::Mod => "mod",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "mod" => Some(Host::Mod),
            _ => None,
        }
    }
}

/// One session's enrollment record.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Record {
    sources: Vec<Source>,
    host: Option<HostRecord>,
    claude: Option<String>,
    since: Option<u64>,
    /// When the session was marked finished, in seconds since the epoch.
    finished: Option<u64>,
    /// When the session was told to stop listening, in milliseconds since
    /// the epoch.
    off: Option<u64>,
    /// The ids this session had before each `/clear`, oldest first.
    previous: Vec<String>,
}

/// How many earlier ids a record keeps.
const PREVIOUS_KEPT: usize = 8;

/// A recorded host and the Claude Code process it was recorded in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HostRecord {
    host: Host,
    claude: Option<String>,
}

impl Record {
    fn parse(text: &str) -> Self {
        let mut r = Record::default();
        for line in text.lines().map(str::trim) {
            match line {
                "join" => r.sources.push(Source::Join),
                "listen" => r.sources.push(Source::Listen),
                "add" => r.sources.push(Source::Add),
                // Lines `attend run` left (#1316), skipped.
                "run" | "optout" => {}
                _ => {
                    if let Some(key) = line.strip_prefix("claude ") {
                        r.claude = Some(key.to_string());
                    } else if let Some(sid) = line.strip_prefix("previous ") {
                        r.previous.push(sid.trim().to_string());
                    } else if let Some(secs) = line.strip_prefix("since ") {
                        r.since = secs.trim().parse().ok();
                    } else if let Some(secs) = line.strip_prefix("finished ") {
                        r.finished = secs.trim().parse().ok();
                    } else if let Some(ms) = line.strip_prefix("off ") {
                        r.off = ms.trim().parse().ok();
                    } else if let Some(rest) = line.strip_prefix("host ") {
                        let mut words = rest.split_whitespace();
                        r.host = words
                            .next()
                            .and_then(Host::parse)
                            .map(|host| HostRecord { host, claude: words.next().map(str::to_string) });
                    }
                }
            }
        }
        r
    }

    fn render(&self) -> String {
        let mut out: String = self.sources.iter().map(|s| format!("{}\n", s.as_str())).collect();
        if let Some(h) = &self.host {
            match &h.claude {
                Some(key) => out.push_str(&format!("host {} {key}\n", h.host.as_str())),
                None => out.push_str(&format!("host {}\n", h.host.as_str())),
            }
        }
        if let Some(key) = &self.claude {
            out.push_str(&format!("claude {key}\n"));
        }
        if let Some(secs) = self.since {
            out.push_str(&format!("since {secs}\n"));
        }
        if let Some(secs) = self.finished {
            out.push_str(&format!("finished {secs}\n"));
        }
        if let Some(ms) = self.off {
            out.push_str(&format!("off {ms}\n"));
        }
        for sid in &self.previous {
            out.push_str(&format!("previous {sid}\n"));
        }
        out
    }
}

fn dir() -> PathBuf {
    records_dir()
}

/// Where the enrollment records live, under attend's cache.
pub fn records_dir() -> PathBuf {
    crate::cache::dir().join("enrolled")
}

fn read(session_id: &str) -> Option<Record> {
    read_in(&dir(), session_id)
}

fn read_in(dir: &Path, session_id: &str) -> Option<Record> {
    fs::read_to_string(dir.join(session_id)).ok().map(|t| Record::parse(&t))
}

/// Write `record` for `session_id` under `dir`. A record that holds no way
/// is written as its process, its finished mark and its off alone, or
/// removed when it holds none of them. While
/// the record holds a way, the process's index entry names `session_id`
/// afterwards, unless it names an earlier id of the same process that is
/// still enrolled and was not carried here ([`indexes_another`]).
fn write_in(dir: &Path, session_id: &str, record: &Record) -> io::Result<()> {
    let p = dir.join(session_id);
    if record.sources.is_empty() {
        let kept = Record { claude: record.claude.clone(), finished: record.finished, off: record.off, ..Record::default() };
        return if kept == Record::default() {
            match fs::remove_file(&p) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            agent_settings::writer::write_atomic(&p, kept.render())
        };
    }
    agent_settings::writer::write_atomic(&p, record.render())?;
    if let Some(key) = &record.claude {
        if !indexes_another(dir, key, session_id, record) {
            agent_settings::writer::write_atomic(&dir.join("by-claude").join(process_part(key)), session_id)?;
        }
    }
    Ok(())
}

/// Whether the index entry for process `key` names an id other than
/// `session_id` that is enrolled under the same process and not among
/// `record`'s earlier ids: the id the process had before a `/clear` that no
/// move has carried yet. An add after the `/clear` records the new id under
/// the process; the entry keeps the earlier id, so the session still reads
/// as it ([`reading_ids`]) and the next move finds it ([`previous_id`]).
fn indexes_another(dir: &Path, key: &str, session_id: &str, record: &Record) -> bool {
    let Ok(indexed) = fs::read_to_string(dir.join("by-claude").join(process_part(key))) else { return false };
    let indexed = indexed.trim();
    indexed != session_id && !record.previous.iter().any(|p| p == indexed) && enrolled_under(dir, indexed, key)
}

/// Whether `session_id` is enrolled under the records in `dir` and its
/// record names the process `key` does.
fn enrolled_under(dir: &Path, session_id: &str, key: &str) -> bool {
    read_in(dir, session_id).is_some_and(|r| !r.sources.is_empty() && r.claude.as_deref().is_some_and(|k| same_process(k, key)))
}

/// Run `edit` on `session_id`'s record under the enrollment lock and write
/// the result.
fn edit(session_id: &str, edit: impl FnOnce(&mut Record)) -> io::Result<()> {
    edit_in(&dir(), session_id, edit)
}

/// [`edit`] on the records under `dir`.
fn edit_in(dir: &Path, session_id: &str, edit: impl FnOnce(&mut Record)) -> io::Result<()> {
    let _lock = agent_settings::writer::Lock::acquire(&dir.join(".edit"))?;
    let mut record = read_in(dir, session_id).unwrap_or_default();
    edit(&mut record);
    write_in(dir, session_id, &record)
}

/// The key of the Claude Code process this process runs under.
fn own_claude_key() -> Option<String> {
    crate::session::identity_for_pid(std::process::id()).claude_key()
}

/// Whether `session_id` is enrolled: its record holds a way.
pub fn is_enrolled(session_id: &str) -> bool {
    !session_id.is_empty() && read(session_id).is_some_and(|r| !r.sources.is_empty())
}

/// Whether `session_id` listens and the Claude Code process it enrolled in
/// still runs on this host: the pid of the record's `claude` key is held by
/// the process that started when the key says. A process on another host reads as not running, so a session there is judged by its
/// heartbeat alone (ADR-406 item 12).
pub fn process_is_live(session_id: &str) -> bool {
    let Some(record) = read(session_id).filter(|r| !r.sources.is_empty()) else { return false };
    record.claude.as_deref().map(process_fact) == Some(Fact::Running)
}

/// Whether `session_id`'s enrollment record names a Claude Code process
/// of this host that is no longer running, enrolled or not: a session that
/// stopped listening keeps its process in the record. False with no
/// record, a record that names no process, or a key from another host or
/// with no host: nothing here says the session has gone.
pub fn process_has_exited(session_id: &str) -> bool {
    read(session_id).and_then(|r| r.claude).map(|key| process_fact(&key)) == Some(Fact::Exited)
}

/// The session whose record names `id` as an earlier id, when it listens
/// in a Claude Code process that runs on this host: a `/clear`'s move
/// carried `id`'s enrollment there and may not yet have renamed its
/// channel memberships ([`carry`]). The membership sweep renames such an
/// id to it.
pub fn live_successor(id: &str) -> Option<String> {
    live_successor_in(&dir(), id)
}

/// [`live_successor`] under the records in `dir`.
pub fn live_successor_in(dir: &Path, id: &str) -> Option<String> {
    let entries = fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| !name.starts_with('.') && name != id)
        .find(|sid| {
            read_in(dir, sid).is_some_and(|r| {
                !r.sources.is_empty()
                    && r.previous.iter().any(|p| p == id)
                    && r.claude.as_deref().map(process_fact) == Some(Fact::Running)
            })
        })
}

/// Remove every record that holds only a process of this host that has
/// exited, unless `named` says an invitation or a briefing still names the
/// session: nothing is left to judge by it. The index entry goes with it
/// when it names the session, and so does the session's heartbeat, which
/// would otherwise hold it short of [`crate::gone`] for a week. Each record
/// is read again under the lock.
pub fn prune_exited(named: impl Fn(&str) -> bool) {
    prune_exited_in(&dir(), &crate::heartbeat::heartbeat_dir(), named, |key| process_fact(key) == Fact::Exited);
}

/// [`prune_exited`] under the records in `dir` and the heartbeats in
/// `heartbeats`, with an injectable judgement of which process keys have
/// exited.
fn prune_exited_in(dir: &Path, heartbeats: &Path, named: impl Fn(&str) -> bool, exited: impl Fn(&str) -> bool) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let ids: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| !name.starts_with('.'))
        .collect();
    for sid in ids {
        if named(&sid) {
            continue;
        }
        let Ok(_lock) = agent_settings::writer::Lock::acquire(&dir.join(".edit")) else { return };
        let Some(key) = read_in(dir, &sid).filter(|r| r.sources.is_empty()).and_then(|r| r.claude) else { continue };
        if !exited(&key) {
            continue;
        }
        fs::remove_file(dir.join(&sid)).ok();
        crate::heartbeat::clear_in(heartbeats, &sid).ok();
        let index = dir.join("by-claude").join(process_part(&key));
        if fs::read_to_string(&index).is_ok_and(|s| s.trim() == sid) {
            fs::remove_file(index).ok();
        }
    }
}

/// What this host can say of the process a key names.
#[derive(Debug, PartialEq, Eq)]
enum Fact {
    /// The pid is held by the process that started at the key's time.
    Running,
    /// The pid is free, or held by a process that started later.
    Exited,
    /// The key is another host's, or names no host (a record from before
    /// keys carried one): this host cannot judge its pid.
    Unknown,
}

/// The fact for a `<pid>-<start time>@<host>` key.
fn process_fact(key: &str) -> Fact {
    let Some((process, host)) = key.rsplit_once('@') else { return Fact::Unknown };
    if host != crate::process::host_name() {
        return Fact::Unknown;
    }
    let Some((pid, started)) = process.split_once('-') else { return Fact::Unknown };
    let Ok(pid) = pid.parse::<u32>() else { return Fact::Unknown };
    if crate::process::is_running(pid) && crate::process::start_time(pid).as_deref() == Some(started) {
        Fact::Running
    } else {
        Fact::Exited
    }
}

/// A key's `<pid>-<start>`, its host dropped: what names a process to
/// itself. A host can be renamed while its processes run (a laptop moving
/// networks), so only liveness judgments read the host.
fn process_part(key: &str) -> &str {
    key.rsplit_once('@').map_or(key, |(process, _)| process)
}

/// Whether `recorded`, a key in a record, names the process `own` does: the
/// same pid and start time, whatever host name either was written under,
/// and a key written before keys carried a host among them.
fn same_process(recorded: &str, own: &str) -> bool {
    process_part(recorded) == process_part(own)
}

/// The ways `session_id` enrolled, empty when it is not enrolled.
pub fn sources(session_id: &str) -> Vec<Source> {
    read(session_id).map(|r| r.sources).unwrap_or_default()
}

/// Record that `session_id` enrolled by `source`. Idempotent. Enrolling
/// records the Claude Code process.
/// `host`, when given, records what hosts the session's delivery, for this
/// Claude Code process; `None` keeps whatever host the record holds, so a
/// join or a shell's `listen on` in a mod-hosted session leaves it
/// mod-hosted. A session that was not enrolled starts listening now
/// ([`listening_since`]).
pub fn enroll(session_id: &str, source: Source, host: Option<Host>) -> io::Result<()> {
    enroll_in(&dir(), session_id, source, host, own_claude_key())
}

/// Record, under the records in `dir` ([`records_dir`]), that another member
/// added `session_id` to a channel (ADR-404 D1). The add speaks for a session
/// other than the caller, so the Claude Code process recorded is the
/// session's own, `claude` ([`crate::session::claude_key_of`]); with none,
/// the record names no process and the session's liveness rests on its
/// heartbeat.
pub fn enroll_added_in(dir: &Path, session_id: &str, claude: Option<String>) -> io::Result<()> {
    enroll_in(dir, session_id, Source::Add, None, claude)
}

/// Whether `session_id` is enrolled under the records in `dir`
/// ([`records_dir`]).
pub fn is_enrolled_in(dir: &Path, session_id: &str) -> bool {
    read_in(dir, session_id).is_some_and(|r| !r.sources.is_empty())
}

/// [`withdraw`] under the records in `dir` ([`records_dir`]).
pub fn withdraw_in(dir: &Path, session_id: &str, source: Source) -> io::Result<()> {
    edit_in(dir, session_id, |r| r.sources.retain(|s| *s != source))
}

/// [`enroll`] by [`Source::Listen`], unless the session was told to stop
/// listening at or after `since_ms`, in milliseconds since the epoch: the
/// time of a request to listen that could not be met then. The check and the
/// write are one edit under the lock, so an off that came later than the
/// request always stands. Returns whether it enrolled.
pub fn enroll_unless_off(session_id: &str, host: Option<Host>, since_ms: u64) -> io::Result<bool> {
    let mut enrolled = false;
    let claude = own_claude_key();
    edit(session_id, |r| {
        enrolled = r.off.is_none_or(|off| off < since_ms);
        if enrolled {
            add_way(r, Source::Listen, host, claude);
        }
    })?;
    Ok(enrolled)
}

fn enroll_in(dir: &Path, session_id: &str, source: Source, host: Option<Host>, claude: Option<String>) -> io::Result<()> {
    edit_in(dir, session_id, |r| add_way(r, source, host, claude))
}

/// Give `r` the way `source`, from the Claude Code process `claude`.
fn add_way(r: &mut Record, source: Source, host: Option<Host>, claude: Option<String>) {
    if r.sources.is_empty() {
        r.since = Some(now_secs());
    }
    r.off = None;
    if source == Source::Listen {
        r.finished = None;
    }
    if !r.sources.contains(&source) {
        r.sources.push(source);
    }
    if let Some(host) = host {
        r.host = Some(HostRecord { host, claude: claude.clone() });
    }
    if claude.is_some() {
        r.claude = claude;
    }
}

/// Now, since the epoch.
fn now() -> std::time::Duration {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default()
}

/// Now, in seconds since the epoch.
fn now_secs() -> u64 {
    now().as_secs()
}

/// Mark `session_id` finished now. The session keeps its ways and its
/// queued messages; peers see it finished, and attend refuses new messages
/// to it, until it listens again ([`enroll`] by [`Source::Listen`]). A
/// record that names no process records this one, so the sweep can remove
/// it once the process exits ([`prune_exited`]).
pub fn finish(session_id: &str) -> io::Result<()> {
    let (now, claude) = (now_secs(), own_claude_key());
    edit(session_id, |r| {
        r.finished = Some(now);
        if r.claude.is_none() {
            r.claude = claude;
        }
    })
}

/// Whether `session_id` is marked finished ([`finish`]).
pub fn is_finished(session_id: &str) -> bool {
    finished_since(session_id).is_some()
}

/// When `session_id` was marked finished, while the mark holds.
pub fn finished_since(session_id: &str) -> Option<std::time::SystemTime> {
    let secs = read(session_id)?.finished?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

/// When `session_id` last started listening, while it is enrolled; `None`
/// for a record written before attend kept the time.
pub fn listening_since(session_id: &str) -> Option<std::time::SystemTime> {
    let r = read(session_id).filter(|r| !r.sources.is_empty())?;
    r.since.map(|s| std::time::UNIX_EPOCH + std::time::Duration::from_secs(s))
}

/// What hosts `session_id`'s delivery, when it is enrolled and not hosted
/// by the default (a shell). A host recorded in another Claude
/// Code process does not hold: enrollment outlives the process, and a
/// session resumed in a new one may run without the mod, or with it
/// dormant. The mod records itself again when it turns listening on.
pub fn host(session_id: &str) -> Option<Host> {
    let h = read(session_id).filter(|r| !r.sources.is_empty()).and_then(|r| r.host)?;
    // Outside any Claude Code process (a shell, a CI runner) neither side
    // has a key, and a host recorded there holds there.
    let here = match (h.claude.as_deref(), own_claude_key()) {
        (Some(recorded), Some(own)) => same_process(recorded, &own),
        (None, None) => true,
        _ => false,
    };
    here.then_some(h.host)
}

/// Withdraw one way `session_id` enrolled. The session stays enrolled while
/// another way remains.
pub fn withdraw(session_id: &str, source: Source) -> io::Result<()> {
    withdraw_in(&dir(), session_id, source)
}

/// `attend channel scene private` and `attend listen off`: the explicit
/// opt-out. Withdraws every way. The record keeps the session's process
/// ([`process_has_exited`]) and the time of the opt-out, for a session that
/// never listened too, so an earlier request to listen that is asked again
/// gives way ([`enroll_unless_off`]). Only a record that names a process keeps
/// the time: the sweep removes no other ([`prune_exited`]).
pub fn opt_out(session_id: &str) -> io::Result<()> {
    let own = own_claude_key();
    edit(session_id, |r| {
        r.sources.clear();
        if r.claude.is_none() {
            r.claude = own;
        }
        r.off = r.claude.as_ref().map(|_| u64::try_from(now().as_millis()).unwrap_or(u64::MAX));
    })
}

/// Move `old`'s enrollment to `new`, for a session whose id changed under
/// the same process (`/clear`). Keeps any way `new` already had, and records
/// `old` and the ids before it as `new`'s earlier ids ([`previous_ids`]).
/// A finished mark stays behind: a `/clear` is the operator at work, and the
/// new id has not finished.
pub fn carry(old: &str, new: &str) -> io::Result<()> {
    carry_in(&dir(), old, new)
}

/// [`carry`] under the records in `dir` ([`records_dir`]).
pub fn carry_in(dir: &Path, old: &str, new: &str) -> io::Result<()> {
    let Some(from) = read_in(dir, old) else { return Ok(()) };
    edit_in(dir, new, |r| {
        for sid in from.previous.iter().map(String::as_str).chain([old]) {
            if sid != new && !r.previous.iter().any(|p| p == sid) {
                r.previous.push(sid.to_string());
            }
        }
        let extra = r.previous.len().saturating_sub(PREVIOUS_KEPT);
        r.previous.drain(..extra);
        for s in &from.sources {
            if !r.sources.contains(s) {
                r.sources.push(*s);
            }
        }
        if r.host.is_none() {
            r.host = from.host;
        }
        if r.claude.is_none() {
            r.claude = from.claude.clone();
        }
        if r.since.is_none() {
            r.since = from.since;
        }
    })?;
    edit_in(dir, old, |r| *r = Record::default())
}

/// The ids `session_id` had before each `/clear` that carried its
/// enrollment, oldest first. A message sent to one of them is still the
/// session's to read, and a reply to one it sent still wakes it (ADR-401,
/// `to`).
pub fn previous_ids(session_id: &str) -> Vec<String> {
    read(session_id).map(|r| r.previous).unwrap_or_default()
}

/// The ids session `ident` reads as: its own, then the ids it had before
/// each `/clear` ([`previous_ids`]). A message sent to an earlier id is
/// still its to read, a reply to one it sent under an earlier id still
/// wakes it, and a post it wrote under one is its own (ADR-401, `to`).
/// Before a verb that enrolls has moved the enrollment to the new id, the
/// earlier id is found through this Claude Code process's index entry
/// ([`previous_id`]), and nothing is moved. Every reader resolves `ident`
/// when it reads, so the drain and the sensor host hold one id set.
pub fn reading_ids(ident: &crate::session::SessionIdentity) -> Vec<String> {
    let mut ids = vec![ident.session_id.clone()];
    ids.extend(previous_ids(&ident.session_id));
    if ids.len() == 1 && any_indexed() {
        if let Some(old) = ident.claude_key().and_then(|key| previous_id(&key, &ident.session_id)) {
            ids.extend(previous_ids(&old));
            ids.push(old);
        }
    }
    ids
}

/// Every session id with an enrollment record: enrolled, or holding only
/// its process. Read-only.
pub fn recorded_ids() -> Vec<String> {
    fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| !name.starts_with('.'))
        .collect()
}

/// Whether any enrollment was ever recorded under a Claude Code process
/// key. A cheap test before computing this process's key.
pub fn any_indexed() -> bool {
    dir().join("by-claude").is_dir()
}

/// The enrolled session recorded for the Claude Code process `claude_key`,
/// when it is not `current`: the id this process had before `/clear`.
/// The index is kept under the key's process part, so a renamed host, or an
/// entry written before keys carried a host, still finds it.
pub fn previous_id(claude_key: &str, current: &str) -> Option<String> {
    previous_id_in(&dir(), claude_key, current)
}

/// [`previous_id`] under the records in `dir` ([`records_dir`]).
pub fn previous_id_in(dir: &Path, claude_key: &str, current: &str) -> Option<String> {
    let sid = fs::read_to_string(dir.join("by-claude").join(process_part(claude_key))).ok()?;
    let sid = sid.trim();
    (sid != current && enrolled_under(dir, sid, claude_key)).then(|| sid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_cache(f: impl FnOnce()) {
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!(
            "attend-enrol-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let prev = std::env::var_os("XDG_CACHE_HOME");
        std::env::set_var("XDG_CACHE_HOME", &root);
        f();
        match prev {
            Some(v) => std::env::set_var("XDG_CACHE_HOME", v),
            None => std::env::remove_var("XDG_CACHE_HOME"),
        }
        fs::remove_dir_all(&root).ok();
    }

    /// A record enrolled under the Claude Code process `key`, as `enroll`
    /// writes one from inside a session.
    fn enroll_in(session_id: &str, key: &str) {
        edit(session_id, |r| {
            r.sources.push(Source::Listen);
            r.claude = Some(key.to_string());
        })
        .unwrap();
    }

    /// An add records the added session's own Claude Code process, not the
    /// caller's, under the directory it is given.
    #[test]
    fn an_add_enrolls_another_session_under_its_own_process() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().and_then(Path::parent).unwrap().join("test-scratch").join(format!("attend-enrol-add-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let key = "4242-1700000000@elsewhere".to_string();
        enroll_added_in(&dir, "s", Some(key.clone())).unwrap();
        enroll_added_in(&dir, "s", Some(key.clone())).unwrap();
        let r = read_in(&dir, "s").unwrap();
        assert_eq!((r.sources, r.claude.as_deref()), (vec![Source::Add], Some(key.as_str())));
        assert!(r.since.is_some(), "the session starts listening at the add");
        assert_eq!(fs::read_to_string(dir.join("by-claude").join("4242-1700000000")).unwrap(), "s");
        withdraw_in(&dir, "s", Source::Add).unwrap();
        let kept = fs::read_to_string(dir.join("s"));
        enroll_added_in(&dir, "t", None).unwrap();
        withdraw_in(&dir, "t", Source::Add).unwrap();
        let gone = !dir.join("t").exists();
        fs::remove_dir_all(&dir).ok();
        assert_eq!(kept.unwrap(), format!("claude {key}\n"), "a record with no way left keeps only its process");
        assert!(gone, "and one with no process is removed");
    }

    /// A record holding only a process that has exited is removed, with
    /// its index entry, unless an invitation or a briefing names the
    /// session. A record with a way, or whose process runs, stays.
    #[test]
    fn a_record_holding_only_an_exited_process_is_pruned_unless_named() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().and_then(Path::parent).unwrap().join("test-scratch").join(format!("attend-enrol-prune-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        let (gone, live) = ("1-1@here".to_string(), "2-2@here".to_string());
        for (sid, key) in [("gone", &gone), ("named", &gone), ("live", &live), ("enrolled", &gone)] {
            enroll_added_in(&dir, sid, Some(key.clone())).unwrap();
            if sid != "enrolled" {
                withdraw_in(&dir, sid, Source::Add).unwrap();
            }
        }
        // `enrolled` holds the index entry; point it at `gone`, as the
        // entry an exited session leaves.
        agent_settings::writer::write_atomic(&dir.join("by-claude").join("1-1"), "gone").unwrap();
        prune_exited_in(&dir, &dir.join("heartbeat"), |sid| sid == "named", |key| key == gone);
        let left: Vec<bool> = ["gone", "named", "live", "enrolled"].iter().map(|s| dir.join(s).is_file()).collect();
        let index = dir.join("by-claude").join("1-1").exists();
        fs::remove_dir_all(&dir).ok();
        assert_eq!(left, vec![false, true, true, true], "gone, named, live, enrolled");
        assert!(!index, "the index entry naming the pruned id goes with it");
    }

    /// A session that stopped listening keeps its process in its record:
    /// it is neither enrolled nor alive by that process, its record is no
    /// earlier id to adopt, and once the process exits it has exited.
    #[test]
    fn an_opted_out_record_keeps_only_its_process() {
        with_cache(|| {
            let none = std::collections::HashSet::new();
            enroll_in("off", &own_key());
            edit("off", |r| {
                r.sources.push(Source::Join);
                r.host = Some(HostRecord { host: Host::Mod, claude: Some(own_key()) });
                r.since = Some(1);
            })
            .unwrap();
            opt_out("off").unwrap();
            let kept = read("off").unwrap();
            assert!(kept.off.is_some(), "and when it was told to stop");
            assert_eq!(kept, Record { claude: Some(own_key()), off: kept.off, ..Record::default() });
            assert!(!is_enrolled("off") && !is_enrolled_in(&records_dir(), "off"));
            assert!(sources("off").is_empty() && listening_since("off").is_none() && host("off").is_none());
            assert!(!crate::alive("off", &none) && !crate::has_exited("off"), "its process runs, and it does not listen");
            assert_eq!(previous_id(&own_key(), "after-clear"), None, "no enrollment to adopt");
            super::enroll_in(&records_dir(), "off", Source::Listen, None, None).unwrap();
            assert_eq!(read("off").map(|r| (r.host, r.since.is_some_and(|s| s > 1))), Some((None, true)), "listening again starts a fresh record");

            let gone = format!("{}-1@{}", gone_pid(), crate::process::host_name());
            enroll_in("exited", &gone);
            opt_out("exited").unwrap();
            assert!(crate::has_exited("exited"), "its process has exited");
        });
    }

    /// This test process, keyed as a Claude Code process is.
    fn own_key() -> String {
        let pid = std::process::id();
        format!("{pid}-{}@{}", crate::process::start_time(pid).unwrap(), crate::process::host_name())
    }

    /// A pid no process holds now: a child that has exited and been reaped.
    fn gone_pid() -> u32 {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    // A session whose heartbeat lapsed during a long turn, while its Claude
    // Code process ran on and it listened, is alive; one whose process has
    // exited, or that no longer listens, is gone (the mod-session
    // liveness defect of 2026-10-13).
    #[test]
    fn a_listening_session_whose_process_runs_is_alive_without_a_heartbeat() {
        with_cache(|| {
            let none = std::collections::HashSet::new();
            enroll_in("running", &own_key());
            assert!(!crate::heartbeat::heartbeat_path("running").exists());
            assert!(crate::alive("running", &none), "its Claude Code process runs and it listens");

            enroll_in("exited", &format!("{}-1@{}", gone_pid(), crate::process::host_name()));
            assert!(!crate::alive("exited", &none), "its process has exited");

            let pid = std::process::id();
            enroll_in("reused", &format!("{pid}-not-when-it-started@{}", crate::process::host_name()));
            assert!(!crate::alive("reused", &none), "the pid is another process's now");

            enroll_in("left", &own_key());
            opt_out("left").unwrap();
            assert!(!crate::alive("left", &none), "it stopped listening");
            assert!(!crate::alive("never", &none), "it never enrolled");
        });
    }

    #[test]
    fn a_session_has_exited_only_when_this_host_saw_its_process_go() {
        with_cache(|| {
            enroll_in("running", &own_key());
            assert!(!crate::has_exited("running"));
            enroll_in("exited", &format!("{}-1@{}", gone_pid(), crate::process::host_name()));
            assert!(crate::has_exited("exited"));
            assert!(!crate::has_exited("unknown"), "no record: perhaps another host, perhaps not listening");
        });
    }

    // Review of #998, finding 2: with a cache shared between hosts, a key
    // recorded on another host names a pid this host cannot judge. It is
    // neither alive nor exited, so the session reads as quiet.
    #[test]
    fn a_process_key_from_another_host_is_neither_alive_nor_exited() {
        with_cache(|| {
            let none = std::collections::HashSet::new();
            let pid = std::process::id();
            let start = crate::process::start_time(pid).unwrap();
            enroll_in("there", &format!("{pid}-{start}@another-host"));
            assert!(!crate::alive("there", &none), "a pid on another host is not this process");
            assert!(!crate::has_exited("there"), "nor is it known to have exited");
            enroll_in("there-gone", &format!("{}-1@another-host", gone_pid()));
            assert!(!crate::has_exited("there-gone"), "a pid this host does not hold says nothing of another host");
            enroll_in("legacy", &format!("{}-1", gone_pid()));
            assert!(!crate::has_exited("legacy"), "a key with no host is not judged either");
        });
    }

    // Re-review of #998: a host can be renamed while its processes run (a
    // laptop moving networks). The process is the same, so its own records
    // are found again under the new name; only liveness reads the host.
    #[test]
    fn a_renamed_host_still_finds_its_own_process() {
        with_cache(|| {
            enroll_in("before", "123-456@host-a");
            assert_eq!(previous_id("123-456@host-b", "after"), Some("before".to_string()), "a /clear after the rename still adopts");
            assert!(same_process("123-456@host-a", "123-456@host-b"), "the own-process match ignores the host");
            assert!(!same_process("123-457@host-a", "123-456@host-a"), "another process is still another");
        });
    }

    /// An add after `/clear` records the new id under the same Claude Code
    /// process. Until a move carries the earlier id, the index keeps naming
    /// it, so the session still reads as it and adoption still finds it.
    #[test]
    fn an_add_under_the_same_process_leaves_the_earlier_id_findable() {
        with_cache(|| {
            let key = own_key();
            enroll_in("old", &key);
            enroll_added_in(&records_dir(), "new", Some(key.clone())).unwrap();
            assert_eq!(previous_id(&key, "new"), Some("old".to_string()));
            let ident = crate::session::SessionIdentity {
                session_id: "new".into(),
                origin_path: "/w".into(),
                session_resolved: true,
                origin_resolved: true,
                claude_pid: Some(std::process::id()),
                harness: None,
                unbound: None,
            };
            assert_eq!(reading_ids(&ident), ["new", "old"]);
            carry("old", "new").unwrap();
            assert_eq!(previous_id(&key, "new"), None, "carried: the index names the new id");
            assert_eq!(reading_ids(&ident), ["new", "old"]);
        });
    }

    #[test]
    fn a_carry_records_the_earlier_ids() {
        with_cache(|| {
            enroll("a", Source::Listen, None).unwrap();
            carry("a", "b").unwrap();
            carry("b", "c").unwrap();
            assert_eq!(previous_ids("c"), ["a", "b"]);
            assert!(previous_ids("a").is_empty() && previous_ids("nobody").is_empty());
        });
    }

    #[test]
    fn enrollment_lasts_until_its_last_way_is_withdrawn() {
        with_cache(|| {
            assert!(!is_enrolled("s"));
            enroll("s", Source::Join, None).unwrap();
            enroll("s", Source::Listen, None).unwrap();
            enroll("s", Source::Join, None).unwrap();
            assert_eq!(sources("s"), vec![Source::Join, Source::Listen]);
            withdraw("s", Source::Join).unwrap();
            assert!(is_enrolled("s"), "listen still holds it");
            withdraw("s", Source::Listen).unwrap();
            assert!(!is_enrolled("s"));
            withdraw("s", Source::Listen).unwrap();
        });
    }

    /// #725 re-review, finding 8: `attend listen on`'s enroll and `attend
    /// leave`'s withdraw race on one record; neither may lose the other's
    /// write.
    #[test]
    fn concurrent_edits_lose_no_way() {
        with_cache(|| {
            for round in 0..1000 {
                let sid = format!("race-{round}");
                enroll(&sid, Source::Join, None).unwrap();
                let go = std::sync::Arc::new(std::sync::Barrier::new(2));
                let a = {
                    let (sid, go) = (sid.clone(), go.clone());
                    std::thread::spawn(move || {
                        go.wait();
                        enroll(&sid, Source::Listen, None).unwrap()
                    })
                };
                let b = {
                    let (sid, go) = (sid.clone(), go.clone());
                    std::thread::spawn(move || {
                        go.wait();
                        withdraw(&sid, Source::Join).unwrap()
                    })
                };
                a.join().unwrap();
                b.join().unwrap();
                assert_eq!(sources(&sid), vec![Source::Listen], "round {round}");
            }
        });
    }

    /// A record `attend run` left (#1316) can carry a `run` way, an
    /// `optout` line and an `optout_at` line. The parser skips each of them
    /// without a word: a record holding only the run's way enrolls nothing,
    /// one with another way keeps it, and the next write drops the legacy
    /// lines.
    #[test]
    fn a_legacy_record_s_run_and_opt_out_lines_are_skipped() {
        with_cache(|| {
            fs::create_dir_all(dir()).unwrap();
            fs::write(dir().join("only-run"), "run\noptout\noptout_at 1700000000000\nclaude 1-2@h\nsince 5\n").unwrap();
            let r = read("only-run").unwrap();
            assert_eq!((r.sources.clone(), r.claude.as_deref(), r.since), (vec![], Some("1-2@h"), Some(5)));
            assert!(!is_enrolled("only-run") && !is_enrolled_in(&records_dir(), "only-run"));
            assert!(sources("only-run").is_empty());

            fs::write(dir().join("run-and-join"), "run\njoin\noptout_at 9\nsince 5\n").unwrap();
            assert!(is_enrolled("run-and-join"));
            assert_eq!(sources("run-and-join"), vec![Source::Join]);
            enroll("run-and-join", Source::Listen, None).unwrap();
            let text = fs::read_to_string(dir().join("run-and-join")).unwrap();
            assert!(text.lines().all(|l| l != "run" && l != "optout" && !l.starts_with("optout_at")), "{text}");
            assert_eq!(sources("run-and-join"), vec![Source::Join, Source::Listen]);
        });
    }

    #[test]
    fn listening_enrolls_and_the_opt_out_ends_it() {
        with_cache(|| {
            enroll("s", Source::Listen, None).unwrap();
            enroll("s", Source::Join, None).unwrap();
            assert!(is_enrolled("s"));
            assert_eq!(Record::parse(&read("s").unwrap().render()).sources, vec![Source::Listen, Source::Join]);
            opt_out("s").unwrap();
            assert!(!is_enrolled("s"), "every way ends");
        });
    }

    /// A request to listen that is asked again gives way to an off that came
    /// at or after it, and not to one from before it. Listening again, by any
    /// way, spends the off.
    #[test]
    fn a_later_off_stands_against_an_earlier_request_to_listen() {
        with_cache(|| {
            let off_at = |ms| edit("s", |r| *r = Record { claude: Some(own_key()), off: Some(ms), ..Record::default() }).unwrap();
            off_at(1_000);
            for since in [999, 1_000] {
                assert!(!enroll_unless_off("s", Some(Host::Mod), since).unwrap());
                assert!(!is_enrolled("s") && read("s").unwrap().off == Some(1_000), "nothing changed");
            }
            assert!(enroll_unless_off("s", Some(Host::Mod), 1_001).unwrap(), "asked after the off");
            assert_eq!((sources("s"), read("s").unwrap().off), (vec![Source::Listen], None));
            assert!(enroll_unless_off("s", None, 0).unwrap(), "no off stands");
            assert!(enroll_unless_off("never", None, 0).unwrap(), "nor for a session with no record");
            off_at(1_000);
            enroll("s", Source::Join, None).unwrap();
            assert!(enroll_unless_off("s", None, 0).unwrap(), "a join listens again");
        });
    }

    /// The time a session started listening holds while it listens, starts
    /// over when it listens again after an opt-out, and moves with the id.
    #[test]
    fn listening_since_is_set_when_listening_starts() {
        with_cache(|| {
            let at = |s: u64| Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(s));
            assert_eq!(listening_since("s"), None);
            enroll("s", Source::Listen, None).unwrap();
            assert!(listening_since("s").is_some(), "set on enrolling");
            write_in(&dir(), "s", &Record { since: Some(1), ..read("s").unwrap() }).unwrap();
            enroll("s", Source::Join, None).unwrap();
            assert_eq!(listening_since("s"), at(1), "another way keeps it");
            assert_eq!(Record::parse(&read("s").unwrap().render()).since, Some(1));
            opt_out("s").unwrap();
            assert_eq!(listening_since("s"), None, "not listening");
            enroll("s", Source::Listen, None).unwrap();
            assert!(listening_since("s") > at(1), "listening again starts it over");
            carry("s", "t").unwrap();
            assert!(listening_since("t") > at(1), "it moves with the id");
        });
    }

    #[test]
    fn carry_moves_every_way_to_the_new_id() {
        with_cache(|| {
            enroll("old", Source::Listen, None).unwrap();
            enroll("old", Source::Join, Some(Host::Mod)).unwrap();
            carry("old", "new").unwrap();
            assert!(!is_enrolled("old"));
            assert_eq!(sources("new"), vec![Source::Listen, Source::Join]);
            assert_eq!(host("new"), Some(Host::Mod), "the host moves with the ways");
        });
    }

    /// ADR-406: the mod records itself as the host when it turns listening
    /// on; a later join or a shell's `listen on` keeps it, and the opt-out
    /// that ends the enrollment ends the host with it.
    #[test]
    fn the_host_is_kept_until_the_enrollment_ends() {
        with_cache(|| {
            enroll("s", Source::Listen, None).unwrap();
            assert_eq!(host("s"), None, "a shell's listen on is the default host");
            enroll("s", Source::Listen, Some(Host::Mod)).unwrap();
            enroll("s", Source::Join, None).unwrap();
            assert_eq!(host("s"), Some(Host::Mod));
            assert_eq!(Record::parse(&read("s").unwrap().render()).host.map(|h| h.host), Some(Host::Mod));
            opt_out("s").unwrap();
            assert_eq!(host("s"), None);
        });
    }

    /// A finished mark survives the record's round trip and a join, and
    /// listening again clears it. A record written before the mark parses
    /// as unfinished, and so does one whose session never finished.
    #[test]
    fn a_finished_mark_round_trips_and_listening_clears_it() {
        with_cache(|| {
            fs::create_dir_all(dir()).unwrap();
            fs::write(dir().join("old"), "listen\nclaude 1-2@h\nsince 5\n").unwrap();
            assert_eq!(read("old").map(|r| r.finished), Some(None), "a record without the line");
            assert!(!is_finished("old") && !is_finished("nobody"));

            enroll("s", Source::Listen, None).unwrap();
            finish("s").unwrap();
            assert!(is_finished("s"));
            let r = read("s").unwrap();
            assert!(r.finished.is_some());
            assert_eq!(Record::parse(&r.render()), r, "the finished line round-trips");
            assert!(finished_since("s").is_some());

            enroll("s", Source::Join, None).unwrap();
            assert!(is_finished("s"), "a join leaves the mark");
            opt_out("s").unwrap();
            assert!(is_finished("s"), "so does the opt-out");
            enroll("s", Source::Listen, None).unwrap();
            assert!(!is_finished("s"), "listening again clears it");
            assert_eq!(read("s").map(|r| r.finished), Some(None));

            finish("s").unwrap();
            carry("s", "t").unwrap();
            assert!(!is_finished("t") && is_enrolled("t"), "a /clear leaves the mark with the earlier id");
        });
    }

    /// The reviewer's finding on #927: enrollment outlives the Claude Code
    /// process, so a session resumed in a new process (perhaps with no mod)
    /// must not read as mod-hosted.
    #[test]
    fn a_host_recorded_in_another_process_does_not_hold() {
        with_cache(|| {
            enroll("s", Source::Listen, Some(Host::Mod)).unwrap();
            assert_eq!(host("s"), Some(Host::Mod));
            let other = Record { host: Some(HostRecord { host: Host::Mod, claude: Some("1-999".into()) }), ..read("s").unwrap() };
            write_in(&dir(), "s", &other).unwrap();
            assert_eq!(Record::parse(&read("s").unwrap().render()), other);
            assert_eq!(host("s"), None, "recorded under another process");
            assert!(is_enrolled("s"), "the enrollment itself still holds");
        });
    }
}
