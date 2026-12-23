// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The agent-ways log streams' writer: append, size compaction, the daily
//! pass and archiving (ADR-134 task E, ADR-701 §2). The daily pass bounds the
//! event log by age and the decision log by turns ([`turns`]).
//!
//! Hooks append with `O_APPEND` and take no lock. Compaction and the daily pass
//! rewrite the live file under a sidecar lock, archive what they remove
//! through `ways_core::event_archive` first, and carry over appends that land
//! while they work. Extracted from `session.rs`, which had passed the
//! 800-line priority threshold, when ADR-701 §2 added a second stream.

use ways_core::event_archive::{Stream, DECISIONS, EVENTS};

mod identity;
mod turns;

pub use identity::{harness_of_session, hook_harness, member_id, record_hook_harness as record_hook_markers, recorded_harness, recorded_native, set_hook_harness};
pub(crate) use identity::resolve_in as resolve_session_in;

/// Append one JSONL record as a single `write` on an `O_APPEND` handle.
///
/// `writeln!` on a `File` issues two writes, the record and then the newline.
/// Parallel hooks append to the same logs, and two processes interleaving as
/// `recA recB \n \n` corrupt both lines, which readers then drop. That lost the
/// `way_fired` and `way_suppressed` rows of two racing PreToolUse hooks in CI
/// (#528). One buffer, one `write_all`, keeps each record whole.
pub(super) fn append_jsonl_line(path: &std::path::Path, line: &str) {
    use std::io::Write;
    let mut buf = String::with_capacity(line.len() + 1);
    buf.push_str(line);
    buf.push('\n');
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(buf.as_bytes()));
}

// ── Event logging ───────────────────────────────────────────────

/// Size at which the event log is compacted (ADR-134 task E). The near-miss and
/// fire-score streams (tasks A/D) grow `events.jsonl` faster than fires alone,
/// so it needs a ceiling. 32 MiB is about 65 days of history at the rates seen
/// on a working install; what the cap removes goes to the dated archives.
const MAX_EVENTS_BYTES: u64 = 32 * 1024 * 1024;
/// Target size kept after compaction (the most recent bytes). The gap to
/// MAX provides hysteresis: ~8 MiB (~30k events) of new logging between
/// compactions, so the rewrite is rare, not per-append.
const KEEP_EVENTS_BYTES: u64 = 24 * 1024 * 1024;
/// Compaction carries every `judge_call` line (#750), so the file settles at
/// KEEP + judge history. Once that history exceeds MAX - KEEP the file is over
/// MAX right after compacting; a rewrite that frees less than this is skipped so
/// appends do not re-read and rewrite the whole file each time. Non-judge lines
/// then accumulate until a compaction frees at least half the MAX-KEEP gap. The
/// file is bounded by KEEP + judge history + MAX-KEEP/2 + that accumulation.
const MIN_FREED_BYTES: u64 = (MAX_EVENTS_BYTES - KEEP_EVENTS_BYTES) / 2;
/// Days of events the live file holds. Older lines move to the dated archives
/// (ADR-701 §2); `ways.event_retention_days` governs those archives, not this.
const LIVE_EVENT_DAYS: u32 = 90;
/// Archiving wins over the size bound up to this size. Past it with the
/// archive still failing, the cap drops the head unarchived and logs one
/// `event_log_dropped` event, so a broken archive cannot grow the log forever.
const CEILING_EVENTS_BYTES: u64 = 4 * MAX_EVENTS_BYTES;

/// What a stream's live file holds. The daily pass moves the rest to the
/// stream's dated archives. Each stream has its own bound (ADR-701 §2): the
/// event log is kept by age and size, the decision log by turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LiveBound {
    /// Lines younger than this many days.
    Days(u32),
    /// The newest this many turns (see [`turns`]).
    Turns(u64),
}

/// The event stream's daily bound.
const EVENT_BOUND: LiveBound = LiveBound::Days(LIVE_EVENT_DAYS);

/// `stream`'s retention under `cfg`: the days its archives are kept and the
/// bound of its live file. The writers take both from here, so no stream is
/// held to another stream's bound.
fn retention(stream: Stream, cfg: &crate::config::Config) -> (u32, LiveBound) {
    let bound = match stream {
        Stream::Events => EVENT_BOUND,
        Stream::Decisions => LiveBound::Turns(cfg.decision_retention_turns),
    };
    (cfg.event_retention_days, bound)
}

/// Age past which a `write_atomic` temp of a live file counts as left by a
/// crash (see [`sweep_temps`]).
const STALE_TEMP: std::time::Duration = std::time::Duration::from_secs(3600);

// Every sidecar is named for its stream, so two streams sharing the state
// directory never share a lock, a day's rotation slot or a failure marker.

/// Sidecar that one rotation or compaction of `stream` at a time holds,
/// non-blocking.
fn log_lock_name(stream: Stream) -> String {
    format!("{}.compact.lock", stream.stem())
}

/// Prefix of `stream`'s daily rotation claim files.
fn rotate_claim_prefix(stream: Stream) -> String {
    format!("{}.rotated-", stream.stem())
}

/// Prefix of `stream`'s day-dated marker: the archive failed today, so retry
/// tomorrow.
fn archive_failed_prefix(stream: Stream) -> String {
    format!("{}.archive-failed-", stream.stem())
}

/// Prefix of `stream`'s day-dated marker: replacing the live file failed
/// today after its removed lines were archived, so no pass rewrites it again
/// until tomorrow.
fn publish_failed_prefix(stream: Stream) -> String {
    format!("{}.publish-failed-", stream.stem())
}

/// Log an event to the telemetry log ($XDG_STATE/agent-ways/events.jsonl — see
/// paths::events_log). A row about a session also carries `harness` and
/// `member_id` ([`identity`]).
///
/// References:
/// - ADR-519 item 4: each row carries `harness` and `member_id`.
pub fn log_event(fields: &[(&str, &str)]) {
    log_event_with(fields, &[]);
}

/// [`log_event`] with structured values beside the string fields, for an event
/// that carries numbers or lists (`way_pulled`). Readers key on `event` and read the
/// fields they know, so an extra nested value costs them nothing.
pub fn log_event_with(fields: &[(&str, &str)], extra: &[(&str, serde_json::Value)]) {
    let now = agent_fmt::when::now_secs();
    let rotate = rotation_due_today(EVENTS, now).then(|| retention(EVENTS, crate::config::global()));
    log_event_to(&crate::paths::state_root(), EVENTS, now, rotate, fields, extra);
}

/// Append one decision record to the decision log
/// ($XDG_STATE/agent-ways/decisions.jsonl, see paths::decisions_log), as one
/// line. The record carries its own `ts`; `harness` and `member_id` are
/// added as for an event ([`identity`]).
///
/// The first record a process writes each day runs the stream's daily pass
/// before it is appended: the live file keeps `ways.decision_retention_turns`
/// turns and its archives expire under `ways.event_retention_days`. The event
/// log's size cap and age bound do not apply to this stream.
///
/// References:
/// - ADR-701 §2: the decision log, one record per line.
/// - ADR-519 item 4: each record carries `harness` and `member_id`.
pub fn log_decision(record: &serde_json::Value) {
    let now = agent_fmt::when::now_secs();
    let trim = rotation_due_today(DECISIONS, now).then(|| retention(DECISIONS, crate::config::global()));
    log_decision_to(&crate::paths::state_root(), now, trim, record);
}

/// Append `record` to the decision log in `dir`. With `trim` set (the archive
/// retention in days and the live bound), the daily pass runs first, as
/// [`log_event_to`] runs the event stream's.
fn log_decision_to(dir: &std::path::Path, now: u64, trim: Option<(u32, LiveBound)>, record: &serde_json::Value) {
    let _ = std::fs::create_dir_all(dir);
    if let Some((archive_days, bound)) = trim {
        rotate_if_due(dir, DECISIONS, now, archive_days, bound);
    }
    let mut record = record.clone();
    if let serde_json::Value::Object(row) = &mut record {
        identity::stamp(row);
    }
    if let Ok(line) = serde_json::to_string(&record) {
        append_jsonl_line(&dir.join(DECISIONS.live_name()), &line);
    }
}

/// Append one event to `stream`'s live file in `dir`, stamped `now`. The file
/// is named from the stream, so a caller cannot write one stream's lines
/// under another stream's lock and archives.
///
/// With `rotate` set (the archive retention in days and the live bound), the
/// daily pass and the archive expiry run first, before this event is written. The log's newest
/// line is then a real earlier event, which anchors both cutoffs (see
/// [`rotate_log_by_age`]). Rotating after the append would let the event,
/// stamped by a clock that ran ahead, pull the cutoff past history the
/// retention should keep.
fn log_event_to(dir: &std::path::Path, stream: Stream, now: u64, rotate: Option<(u32, LiveBound)>, fields: &[(&str, &str)], extra: &[(&str, serde_json::Value)]) {
    let _ = std::fs::create_dir_all(dir);
    if let Some((archive_days, bound)) = rotate {
        // The daily pass and archive expiry (ADR-701 §2): one winner a day across processes.
        rotate_if_due(dir, stream, now, archive_days, bound);
    }
    let live = dir.join(stream.live_name());

    let mut obj = serde_json::Map::new();
    obj.insert("ts".to_string(), serde_json::Value::String(agent_fmt::when::utc_iso(now)));
    for (k, v) in fields {
        obj.insert(k.to_string(), serde_json::Value::String(v.to_string()));
    }
    for (k, v) in extra {
        obj.insert(k.to_string(), v.clone());
    }
    identity::stamp(&mut obj);

    if let Ok(line) = serde_json::to_string(&serde_json::Value::Object(obj)) {
        append_jsonl_line(&live, &line);
    }

    // Amortized cap: only when the log crosses MAX do we rewrite it to the most
    // recent KEEP bytes. A single stat() per append; the O(n) rewrite happens
    // once per ~8 MiB of growth. Readers always see a complete file: a reader
    // that opened the pre-compaction inode keeps reading it intact (the rename
    // is atomic and unlinks the old name only after), and each compaction
    // publishes a whole file via its own private temp. One compaction or
    // rotation runs at a time (a non-blocking lock; a loser skips), so the
    // dropped head is archived once.
    if let Ok(meta) = std::fs::metadata(&live) {
        if meta.len() > MAX_EVENTS_BYTES {
            let _ = compact_locked(dir, stream, now, KEEP_EVENTS_BYTES, MIN_FREED_BYTES, CEILING_EVENTS_BYTES);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How long a test thread waits for a busy lock. A test binary runs many
    /// threads and some spawn processes; a child holds a copy of every
    /// descriptor open at the fork, and with it the flock, until it execs. A
    /// lock another thread released then reads busy for a moment, longer under
    /// load. The product never waits: one process rotates at a time and the
    /// loser skips. A test that holds the lock on purpose sets this to zero.
    static LOCK_PATIENCE: std::cell::Cell<std::time::Duration> = const { std::cell::Cell::new(std::time::Duration::from_secs(10)) };
}

/// How long to wait for a busy lock: never in the product, where one process
/// rotates at a time and the loser skips; see `LOCK_PATIENCE` for tests.
fn lock_patience() -> std::time::Duration {
    #[cfg(test)]
    return LOCK_PATIENCE.with(|p| p.get());
    #[cfg(not(test))]
    std::time::Duration::ZERO
}

/// Hold `stream`'s sidecar lock in `dir`, waiting [`lock_patience`] at most.
/// `None` when another process holds it. Where the filesystem cannot lock, the
/// pass runs unlocked.
fn try_log_lock(dir: &std::path::Path, stream: Stream) -> Option<std::fs::File> {
    let f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join(log_lock_name(stream))).ok()?;
    let (started, patience) = (std::time::Instant::now(), lock_patience());
    loop {
        match f.try_lock() {
            Err(std::fs::TryLockError::WouldBlock) if started.elapsed() < patience => std::thread::sleep(std::time::Duration::from_millis(2)),
            Err(std::fs::TryLockError::WouldBlock) => return None,
            _ => return Some(f),
        }
    }
}

/// [`compact_log_tail_with`] on `stream`'s live file in `dir`, under the
/// stream's lock. `None` when another process is already rotating or
/// compacting it.
fn compact_locked(dir: &std::path::Path, stream: Stream, now: u64, keep_bytes: u64, min_freed: u64, ceiling: u64) -> Option<std::io::Result<()>> {
    let _lock = try_log_lock(dir, stream)?;
    Some(compact_log_tail_with(&dir.join(stream.live_name()), stream, now, keep_bytes, min_freed, ceiling))
}

#[cfg(test)]
fn compact_log_tail(path: &std::path::Path, stream: Stream, now: u64, keep_bytes: u64, min_freed: u64) -> std::io::Result<()> {
    compact_log_tail_with(path, stream, now, keep_bytes, min_freed, CEILING_EVENTS_BYTES)
}

/// Rewrite `path` in place to retain only its most recent `keep_bytes`, cut at a
/// line boundary so the first retained line is whole. The new contents are
/// written to a per-process, per-attempt temp, synced, then atomically renamed
/// over `path`, so a published `events.jsonl` is always a complete file.
/// `judge_call` lines in the dropped head are carried ahead of the tail (#750).
///
/// The rest of the dropped head is appended to the archive for the day of `now`
/// first, and durably; when that fails nothing is removed and today's failure
/// marker stops further attempts until tomorrow. Past `ceiling` bytes with the
/// archive still failing, the head is dropped unarchived and one
/// `event_log_dropped` event records it.
///
/// One handle serves the read and the carry: after the rename, whatever the old
/// file gained since is appended to the new one. Callers hold the log lock.
fn compact_log_tail_with(path: &std::path::Path, stream: Stream, now: u64, keep_bytes: u64, min_freed: u64, ceiling: u64) -> std::io::Result<()> {
    compact_log_tail_hooked(path, stream, now, keep_bytes, min_freed, ceiling, &mut || {})
}

/// [`compact_log_tail_with`] with `before_publish` run once the new contents
/// are built and before the file is checked and replaced, for tests that need
/// something to happen in that window.
fn compact_log_tail_hooked(path: &std::path::Path, stream: Stream, now: u64, keep_bytes: u64, min_freed: u64, ceiling: u64, before_publish: &mut dyn FnMut()) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom, Write};
    // Size and markers first: a failing archive or publish must not cost a read
    // of the whole file on every append. A failed publish stands the pass down
    // whatever the size: past the ceiling the head would be archived again on
    // every append, and dropping it unarchived goes through the same publish.
    let size = std::fs::metadata(path)?.len();
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    if size <= keep_bytes || publish_failed_today(dir, stream, now) || (size <= ceiling && archive_failed_today(dir, stream, now)) {
        return Ok(()); // nothing to cut, or retry tomorrow
    }
    let f = std::fs::File::open(path)?;
    let mut data = Vec::new();
    (&f).read_to_end(&mut data)?;
    let keep = keep_bytes as usize;
    if data.len() <= keep {
        return Ok(());
    }
    let over_ceiling = data.len() as u64 > ceiling;
    // Start `keep` bytes from the end, then advance past the next newline so we
    // never retain a partial leading line.
    let cut = data.len() - keep;
    let start = match data[cut..].iter().position(|&b| b == b'\n') {
        Some(off) => cut + off + 1,
        None => data.len(), // single huge line / no boundary: drop it all
    };

    // The judge's spend history must outlive the cut (#750): `ways agent cost`
    // reads `judge_call` lines from this file, so the ones in the dropped head
    // are carried ahead of the kept tail. A call is ~300 bytes, so a year of
    // heavy use adds a few MiB. Carried lines sit in the head region on the
    // next compaction and are carried again, never duplicated.
    let mut out: Vec<u8> = Vec::new();
    let mut removed: Vec<u8> = Vec::new();
    for line in data[..start].split_inclusive(|&b| b == b'\n') {
        let dest = if is_judge_call(line) { &mut out } else { &mut removed };
        dest.extend_from_slice(line);
        if !line.ends_with(b"\n") {
            dest.push(b'\n');
        }
    }
    out.extend_from_slice(&data[start..]);
    if ((data.len() - out.len()) as u64) < min_freed {
        return Ok(()); // would not pay for the rewrite
    }
    before_publish();
    if !same_file(&f, path) {
        return Ok(());
    }
    // The archive first: a failure stands the pass down with the log intact,
    // unless the log has passed the ceiling.
    let mut unarchived = None;
    if let Err(e) = archive_removed(path, stream, now, &removed) {
        mark_archive_failed(dir, stream, now);
        if !over_ceiling {
            return Err(e);
        }
        unarchived = Some((removed.len(), e.to_string()));
    }
    publish_after_archive(path, stream, now, &mut || agent_settings::writer::write_atomic(path, &out))?;
    // Appends that landed on the old file while the new one was written.
    (&f).seek(SeekFrom::Start(data.len() as u64))?;
    let mut gained = Vec::new();
    (&f).read_to_end(&mut gained)?;
    if !gained.is_empty() {
        std::fs::OpenOptions::new().append(true).open(path)?.write_all(&gained)?;
    }
    if let Some((bytes, reason)) = unarchived {
        let event = serde_json::json!({"ts": agent_fmt::when::utc_iso(now), "event": "event_log_dropped", "bytes": bytes, "reason": reason});
        append_jsonl_line(path, &event.to_string());
    }
    Ok(())
}

/// Replace `path` by running `publish`, once the lines it drops are archived.
///
/// A failure here leaves those lines in the archive and in the log alike. The
/// next append would archive them again, once per append while the log stays
/// over the size bound, so the failure sets today's publish-failed marker and
/// every rewrite of the stream stands down until tomorrow.
fn publish_after_archive(path: &std::path::Path, stream: Stream, now: u64, publish: &mut dyn FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let result = publish_fault().and_then(|()| publish());
    if result.is_err() {
        mark_day(path.parent().unwrap_or(std::path::Path::new(".")), &publish_failed_prefix(stream), now);
    }
    result
}

#[cfg(test)]
thread_local! {
    /// Makes the next publishes on this test thread fail, as a rename refused
    /// by the platform would. A publish failure cannot be produced on Unix
    /// without also making the marker beside the log unwritable.
    static FAIL_PUBLISH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The test seam behind [`FAIL_PUBLISH`]; `Ok` in the product.
fn publish_fault() -> std::io::Result<()> {
    #[cfg(test)]
    if FAIL_PUBLISH.with(|f| f.get()) {
        return Err(std::io::Error::other("publish refused (test)"));
    }
    Ok(())
}

fn archive_failed_today(dir: &std::path::Path, stream: Stream, now: u64) -> bool {
    dir.join(day_file(&archive_failed_prefix(stream), now)).exists()
}

/// Whether replacing `stream`'s live file failed today (see [`publish_after_archive`]).
fn publish_failed_today(dir: &std::path::Path, stream: Stream, now: u64) -> bool {
    dir.join(day_file(&publish_failed_prefix(stream), now)).exists()
}

/// Record that archiving `stream` failed today and clear its markers of other days.
fn mark_archive_failed(dir: &std::path::Path, stream: Stream, now: u64) {
    mark_day(dir, &archive_failed_prefix(stream), now);
}

/// Set today's marker named by `prefix` and clear that marker's other days.
fn mark_day(dir: &std::path::Path, prefix: &str, now: u64) {
    let mine = day_file(prefix, now);
    remove_other_days(dir, prefix, &mine);
    let _ = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join(mine));
}

const DAY_SECS: u64 = 86_400;

/// The name of a day-dated sidecar: `prefix` and the day number of `now`.
fn day_file(prefix: &str, now: u64) -> String {
    format!("{prefix}{}", now / DAY_SECS)
}

/// Remove every file in `dir` that starts with `prefix`, except `mine`.
fn remove_other_days(dir: &std::path::Path, prefix: &str, mine: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(prefix) && name != mine {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Whether this process has yet to check `stream`'s age rotation today. The
/// first call each day answers true, so the claim directory is scanned once per
/// process per day and not on every append. Each stream keeps its own day.
fn rotation_due_today(stream: Stream, now: u64) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static EVENTS_DAY: AtomicU64 = AtomicU64::new(0);
    static DECISIONS_DAY: AtomicU64 = AtomicU64::new(0);
    let checked = match stream {
        Stream::Events => &EVENTS_DAY,
        Stream::Decisions => &DECISIONS_DAY,
    };
    let day = now / DAY_SECS + 1; // +1 so the initial 0 never matches
    checked.swap(day, Ordering::Relaxed) != day
}

/// Append lines about to leave `path` to `stream`'s dated archive beside it.
/// Callers remove nothing from the log unless this returns `Ok`.
fn archive_removed(path: &std::path::Path, stream: Stream, now: u64, removed: &[u8]) -> std::io::Result<()> {
    match path.parent() {
        Some(dir) => ways_core::event_archive::append(dir, stream, now, removed),
        None => Ok(()),
    }
}

/// Bring `stream`'s live file in `dir` within `bound` if no process has
/// claimed today's slot: by age ([`rotate_log_by_age`]) or by turns
/// ([`turns::trim_to_turns`]).
///
/// The slot is a file named for the stream and the day, made with
/// `create_new`, so exactly one of any number of parallel hooks wins it. Claim
/// files for earlier days are removed, and so are claims for days still to
/// come: those only exist after the clock ran ahead and was set back, and would
/// otherwise block rotation until the calendar caught up. The slot's winner
/// also deletes the stream's archives older than `archive_days` and the temp
/// files crashed rewrites of the live file left ([`sweep_temps`]). Returns
/// whether lines left the live log.
fn rotate_if_due(dir: &std::path::Path, stream: Stream, now: u64, archive_days: u32, bound: LiveBound) -> bool {
    let path = &dir.join(stream.live_name());
    let prefix = rotate_claim_prefix(stream);
    let mine = day_file(&prefix, now);
    remove_other_days(dir, &prefix, &mine);
    // The lock first, so a busy log does not spend today's slot.
    let Some(_lock) = try_log_lock(dir, stream) else { return false };
    if std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(&mine)).is_err() {
        return false; // claimed today already, here or by a parallel hook
    }
    // Expiry anchors to the log like the rotation cutoff: a clock that ran
    // ahead must not delete archives. With no readable line there is no anchor
    // and nothing expires.
    if let Some(anchor) = std::fs::File::open(path).ok().and_then(|f| newest_ts(&f).ok().flatten()) {
        ways_core::event_archive::expire(dir, stream, anchor.min(now), archive_days);
    }
    sweep_temps(dir, stream, std::time::SystemTime::now());
    match bound {
        LiveBound::Days(days) => rotate_log_by_age(path, stream, now, days).unwrap_or(false),
        LiveBound::Turns(keep) => turns::trim_to_turns(path, stream, now, keep).unwrap_or(false),
    }
}

/// Remove the temp files in `dir` that rewrites of `stream`'s live file left
/// when their process died before the rename.
///
/// A trim's temp (`.<live>.<pid>.trim.tmp`) goes whatever its age: one trim a
/// day runs, under the day's claim, so no other one is live. A `write_atomic`
/// temp (`.<live>.<pid>.<n>.tmp`) goes once older than [`STALE_TEMP`]: every
/// rewrite that publishes one holds the stream's lock, but the lock is skipped
/// where the filesystem cannot lock and compaction is not claim-gated, so a
/// fresh one may belong to a rewrite still running. Other names are left alone.
fn sweep_temps(dir: &std::path::Path, stream: Stream, now: std::time::SystemTime) {
    let prefix = format!(".{}.", stream.live_name());
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(&prefix)).and_then(|r| r.strip_suffix(".tmp")) else { continue };
        let Some((pid, tag)) = rest.split_once('.') else { continue };
        let stale = digits(pid)
            && (tag == "trim"
                || (digits(tag) && e.metadata().and_then(|m| m.modified()).is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > STALE_TEMP))));
        if stale {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Move event lines older than `retention_days` out of `path` and into the
/// dated archive beside it (ADR-701 §2).
///
/// The cutoff is `min(now, newest line's ts) - retention`. Anchoring to the log
/// keeps a clock that ran ahead from aging out real history: the newest line is
/// an earlier real event, so the cutoff cannot pass it.
///
/// The log is append-ordered, so the old lines are a prefix. Only that prefix is
/// examined, and only the leading `{"ts":"..."` of each line is read; the scan
/// stops at the first line at or after the cutoff and the rest is copied
/// unchanged. A log with nothing old costs one line read. Every `judge_call` and
/// every line with an unreadable ts is kept (#750) and does not end the scan.
///
/// One handle serves the scan, the copy and the carry. Hooks append with
/// `O_APPEND` and take no lock, so after the survivors are published, whatever
/// the old file gained since is appended to the new one. Before publishing, the
/// handle's file is compared with the path's: a size compaction that replaced
/// the log meanwhile makes the rotation stand down. The expired lines are
/// archived, durably, before the log is replaced; an archive failure is an
/// error and the log is left as it was. Returns whether any line was moved.
fn rotate_log_by_age(path: &std::path::Path, stream: Stream, now: u64, retention_days: u32) -> std::io::Result<bool> {
    rotate_log_by_age_hooked(path, stream, now, retention_days, &mut || {})
}

/// [`rotate_log_by_age`] with `before_publish` run once the survivors are
/// collected and before the file is checked and replaced, for tests that need
/// something to happen in that window.
fn rotate_log_by_age_hooked(path: &std::path::Path, stream: Stream, now: u64, retention_days: u32, before_publish: &mut dyn FnMut()) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom, Write};
    if path.parent().is_some_and(|dir| publish_failed_today(dir, stream, now)) {
        return Ok(false); // a publish failed today; retry tomorrow
    }
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let anchor = newest_ts(&f)?.map_or(now, |n| n.min(now));
    let cutoff = anchor.saturating_sub(u64::from(retention_days.max(1)) * DAY_SECS);
    let Some(split) = split_expired(&f, cutoff)? else { return Ok(false) };
    let (mut out, expired) = (split.kept, split.expired);
    // Everything from `current_from` on is current; copy it up to the handle's own length.
    let mut pos = split.current_from;
    loop {
        (&f).seek(SeekFrom::Start(pos))?;
        pos += (&f).read_to_end(&mut out)? as u64;
        if f.metadata()?.len() <= pos {
            break;
        }
    }
    before_publish();
    if !same_file(&f, path) {
        return Ok(false);
    }
    archive_removed(path, stream, now, &expired)?;
    publish_after_archive(path, stream, now, &mut || agent_settings::writer::write_atomic(path, &out))?;
    // Appends that landed on the old file while the new one was written.
    (&f).seek(SeekFrom::Start(pos))?;
    let mut gained = Vec::new();
    (&f).read_to_end(&mut gained)?;
    if !gained.is_empty() {
        std::fs::OpenOptions::new().append(true).open(path)?.write_all(&gained)?;
    }
    Ok(true)
}

/// Whether the open handle and `path` are the same file: the device and inode
/// on Unix, the volume serial and file id on Windows ([`windows_file_id`]).
/// Where the platform gives no file identity this is assumed.
fn same_file(f: &std::fs::File, path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (f.metadata(), std::fs::metadata(path)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        match (windows_file_id(f), std::fs::File::open(path).ok().as_ref().and_then(windows_file_id)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (f, path);
        true
    }
}

/// A file's identity on Windows: the 64-bit volume serial and the 128-bit
/// file id from `FileIdInfo`, exact on NTFS and ReFS alike. Where a file system
/// does not support `FileIdInfo`, the 32-bit volume serial and 64-bit file
/// index of `GetFileInformationByHandle`, which ReFS does not keep unique.
#[cfg(windows)]
fn windows_file_id(f: &std::fs::File) -> Option<(u64, [u8; 16])> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION, FILE_ID_INFO};
    let handle = f.as_raw_handle();
    // SAFETY: both structs are plain data, valid when zeroed; the handle is
    // open for both calls and each out-pointer is valid for its size.
    let mut ex: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<FILE_ID_INFO>() as u32;
    if unsafe { GetFileInformationByHandleEx(handle, FileIdInfo, (&mut ex as *mut FILE_ID_INFO).cast(), size) } != 0 {
        return Some((ex.VolumeSerialNumber, ex.FileId.Identifier));
    }
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
        return None;
    }
    let mut id = [0u8; 16];
    id[..4].copy_from_slice(&info.nFileIndexLow.to_le_bytes());
    id[4..8].copy_from_slice(&info.nFileIndexHigh.to_le_bytes());
    Some((u64::from(info.dwVolumeSerialNumber), id))
}

/// The ts of the log's newest line, read from its last 64 KiB.
fn newest_ts(f: &std::fs::File) -> std::io::Result<Option<u64>> {
    use std::io::{Read, Seek, SeekFrom};
    let len = f.metadata()?.len();
    let start = len.saturating_sub(64 * 1024);
    (&*f).seek(SeekFrom::Start(start))?;
    let mut tail = Vec::new();
    (&*f).read_to_end(&mut tail)?;
    Ok(tail.rsplit(|&b| b == b'\n').find_map(line_ts))
}

/// The old prefix of the log, sorted into what stays and what expires.
struct Split {
    /// Head lines that survive (judge calls, lines with no readable ts).
    kept: Vec<u8>,
    /// The lines that expire.
    expired: Vec<u8>,
    /// Byte offset of the first current line.
    current_from: u64,
}

/// Scan the old prefix of the log from the start. `None` when there is nothing to drop or the
/// scan must not drop (no line reaches `cutoff`).
fn split_expired(file: &std::fs::File, cutoff: u64) -> std::io::Result<Option<Split>> {
    use std::io::{BufRead, Seek, SeekFrom};
    (&*file).seek(SeekFrom::Start(0))?;
    let mut reader = std::io::BufReader::new(file);
    let (mut kept, mut expired) = (Vec::new(), Vec::new());
    let (mut pos, mut line) = (0u64, Vec::new());
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(None); // no line reached the cutoff
        }
        // A judge_call is kept wherever it sits and never ends the scan: size
        // compaction carries recent ones to the head ahead of older lines.
        if is_judge_call(&line) {
            kept.extend_from_slice(&line);
            pos += n as u64;
            continue;
        }
        match line_ts(&line) {
            Some(ts) if ts >= cutoff => {
                return Ok((!expired.is_empty()).then_some(Split { kept, expired, current_from: pos }));
            }
            Some(_) => expired.extend_from_slice(&line),
            None => kept.extend_from_slice(&line),
        }
        pos += n as u64;
    }
}

/// The Unix second of an event line's leading `"ts":"..."`, read from its first
/// bytes without parsing the line.
fn line_ts(line: &[u8]) -> Option<u64> {
    let rest = line.strip_prefix(b"{\"ts\":\"")?;
    let end = rest.iter().position(|&b| b == b'"')?;
    agent_fmt::when::parse_utc_iso(std::str::from_utf8(&rest[..end]).ok()?)
}

/// A whole `judge_call` event line (substring prefilter, then a real parse).
fn is_judge_call(line: &[u8]) -> bool {
    const NEEDLE: &[u8] = b"judge_call";
    line.windows(NEEDLE.len()).any(|w| w == NEEDLE)
        && serde_json::from_slice::<serde_json::Value>(line).is_ok_and(|v| v.get("event").and_then(|e| e.as_str()) == Some("judge_call"))
}

#[cfg(test)]
mod compaction_tests {
    use super::*;

    // ── ADR-701 §2: rotation by age ────────────────────────────────

    const NOW: u64 = 1_800_000_000;
    const DAY: u64 = 86_400;

    fn line(event: &str, age_days: u64, tag: &str) -> String {
        format!("{{\"ts\":\"{}\",\"event\":\"{event}\",\"tag\":\"{tag}\"}}\n", agent_fmt::when::utc_iso(NOW - age_days * DAY))
    }

    /// The events file in a fresh directory, which is removed, contents and
    /// all, when the guard drops. Bind it for the whole test.
    fn tmp(tag: &str) -> crate::test_dir::TestDir {
        crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-rot-{tag}-{}", std::process::id()))).under("events.jsonl")
    }

    #[test]
    fn rotation_drops_lines_older_than_the_retention_and_keeps_the_rest() {
        let p = tmp("age");
        let mut body = String::new();
        body.push_str(&line("way_fired", 120, "old"));
        body.push_str(&line("judge_call", 120, "old-judge"));
        body.push_str("not json at all\n");
        body.push_str(&line("way_fired", 89, "recent"));
        body.push_str(&line("way_fired", 0, "today"));
        std::fs::write(&p, &body).unwrap();

        assert!(rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(!got.contains("\"old\""), "a line past retention is dropped");
        assert!(got.contains("old-judge"), "judge_call history outlives rotation (#750)");
        assert!(got.contains("not json at all"), "a line with no readable ts is kept");
        assert!(got.contains("recent") && got.contains("today"));
    }

    #[test]
    fn rotation_never_touches_a_log_with_nothing_old() {
        let p = tmp("noop");
        let body = format!("{}{}", line("way_fired", 1, "a"), line("way_fired", 0, "b"));
        std::fs::write(&p, &body).unwrap();
        assert!(!rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), body, "the current session's events are never lost");
    }

    #[test]
    fn rotation_on_a_missing_log_is_a_noop() {
        let p = tmp("missing");
        assert!(!rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
    }

    #[test]
    fn rotation_runs_once_a_day() {
        let p = tmp("throttle");
        let current = line("way_fired", 0, "now");
        std::fs::write(&p, format!("{}{current}", line("way_fired", 200, "old"))).unwrap();
        assert!(rotate_if_due(p.parent().unwrap(), EVENTS, NOW, 90, EVENT_BOUND));
        // An old line appears again: the day's slot is spent.
        std::fs::write(&p, format!("{}{current}", line("way_fired", 200, "old2"))).unwrap();
        assert!(!rotate_if_due(p.parent().unwrap(), EVENTS, NOW + 60, 90, EVENT_BOUND));
        assert!(std::fs::read_to_string(&p).unwrap().contains("old2"));
        // A day later it is due again, and yesterday's claim is gone.
        let later = NOW + DAY + 60;
        std::fs::write(&p, format!("{}{}", line("way_fired", 200, "old2"), line("way_fired", 0, "x"))).unwrap();
        assert!(rotate_if_due(p.parent().unwrap(), EVENTS, later, 90, EVENT_BOUND));
        assert!(!std::fs::read_to_string(&p).unwrap().contains("old2"));
        let claims = |d: &std::path::Path| std::fs::read_dir(d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&rotate_claim_prefix(EVENTS))).count();
        assert_eq!(claims(p.parent().unwrap()), 1);
    }

    #[test]
    fn only_one_of_many_parallel_claims_rotates() {
        let p = tmp("claims");
        std::fs::write(&p, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        let wins: usize = std::thread::scope(|s| {
            let hs: Vec<_> = (0..8).map(|_| s.spawn(|| rotate_if_due(p.parent().unwrap(), EVENTS, NOW, 90, EVENT_BOUND))).collect();
            hs.into_iter().map(|h| usize::from(h.join().unwrap())).sum()
        });
        assert_eq!(wins, 1);
    }

    /// A claim for a day that has not come (the clock ran ahead, then back)
    /// must not block rotation.
    #[test]
    fn a_claim_from_the_future_is_discarded() {
        let p = tmp("future");
        std::fs::write(&p, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        std::fs::write(p.parent().unwrap().join(day_file(&rotate_claim_prefix(EVENTS), NOW + 30 * DAY)), "").unwrap();
        assert!(rotate_if_due(p.parent().unwrap(), EVENTS, NOW, 90, EVENT_BOUND));
        assert!(!std::fs::read_to_string(&p).unwrap().contains("old"));
        assert!(!p.parent().unwrap().join(day_file(&rotate_claim_prefix(EVENTS), NOW + 30 * DAY)).exists());
    }

    /// When the clock jumped ahead, every line is "old". Refuse rather than
    /// empty the log.
    #[test]
    fn rotation_refuses_when_no_line_reaches_the_cutoff() {
        let p = tmp("ahead");
        let body = format!("{}{}", line("way_fired", 10, "a"), line("way_fired", 5, "b"));
        std::fs::write(&p, &body).unwrap();
        assert!(!rotate_log_by_age(&p, EVENTS, NOW + 400 * DAY, 90).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), body);
    }

    /// The hook appends the current event, stamped by the same clock. A clock
    /// that ran ahead must not let that event pull the cutoff past real history.
    #[test]
    fn a_skewed_clock_cannot_age_out_real_history() {
        let p = tmp("skew");
        std::fs::write(&p, format!("{}{}", line("way_fired", 30, "real-30d"), line("way_fired", 0, "real-now"))).unwrap();
        // 80 days ahead, retention 90: the naive cutoff is NOW - 10 days.
        log_event_to(p.parent().unwrap(), EVENTS, NOW + 80 * DAY, Some((90, EVENT_BOUND)), &[("event", "skewed")], &[]);
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(got.contains("real-30d"), "history inside the retention survives a fast clock:\n{got}");
        assert!(got.contains("\"event\":\"skewed\""), "the event itself is still logged");
    }

    /// A skewed line already in the log, then the clock set right: the cutoff
    /// follows the clock, not the future line.
    #[test]
    fn a_future_line_does_not_pull_the_cutoff_forward() {
        let p = tmp("future-line");
        let future = format!("{{\"ts\":\"{}\",\"event\":\"way_fired\",\"tag\":\"future\"}}\n", agent_fmt::when::utc_iso(NOW + 80 * DAY));
        std::fs::write(&p, format!("{}{}{future}", line("way_fired", 120, "old"), line("way_fired", 30, "real-30d"))).unwrap();
        assert!(rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(!got.contains("\"old\"") && got.contains("real-30d") && got.contains("future"));
    }

    /// A recent judge_call carried to the head by size compaction is kept and
    /// does not end the scan.
    #[test]
    fn a_recent_judge_call_in_the_head_does_not_disable_rotation() {
        let p = tmp("judge-head");
        let body = format!("{}{}{}", line("judge_call", 10, "judge"), line("way_fired", 200, "old"), line("way_fired", 0, "now"));
        std::fs::write(&p, body).unwrap();
        assert!(rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(got.contains("judge") && got.contains("now") && !got.contains("\"old\""));
    }

    /// Events appended while the survivors are written land in the new log.
    #[test]
    fn events_appended_during_the_write_are_carried_over() {
        let p = tmp("carry");
        std::fs::write(&p, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        let during = line("way_fired", 0, "during");
        let appender = p.clone();
        let mut hook = move || append_jsonl_line(&appender, during.trim_end());
        assert!(rotate_log_by_age_hooked(&p, EVENTS, NOW, 90, &mut hook).unwrap());
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(got.contains("during") && got.contains("\"now\"") && !got.contains("\"old\""), "{got}");
    }

    /// A size compaction that replaced the file meanwhile makes the rotation
    /// stand down rather than overwrite it.
    #[test]
    fn rotation_stands_down_when_the_file_was_replaced_meanwhile() {
        let p = tmp("replaced");
        std::fs::write(&p, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        let replacement = line("way_fired", 0, "compacted");
        let target = p.clone();
        let mut hook = move || {
            let tmp = target.with_extension("swap");
            std::fs::write(&tmp, &replacement).unwrap();
            std::fs::rename(&tmp, &target).unwrap();
        };
        assert!(!rotate_log_by_age_hooked(&p, EVENTS, NOW, 90, &mut hook).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), line("way_fired", 0, "compacted"));
    }

    #[test]
    fn rotation_stops_at_the_first_current_line_and_copies_the_rest_unchanged() {
        let p = tmp("prefix");
        // A later line with an old ts (clock skew) sits in the copied region and stays.
        let body = format!("{}{}{}{}", line("way_fired", 200, "old"), line("way_fired", 1, "cur"), line("way_fired", 300, "skewed"), line("way_fired", 0, "z"));
        std::fs::write(&p, body).unwrap();
        assert!(rotate_log_by_age(&p, EVENTS, NOW, 90).unwrap());
        let got = std::fs::read_to_string(&p).unwrap();
        assert!(!got.contains("\"old\"") && got.contains("cur") && got.contains("skewed") && got.contains("\"z\""));
    }

    #[test]
    fn compact_log_tail_keeps_recent_whole_lines() {
        // A unique temp path (process id; no clock/random in this crate's tests).
        let dir = tmp("evt");
        let path = dir.to_path_buf();
        // 1000 numbered JSON lines (~20 bytes each → ~20 KB).
        let mut content = String::new();
        for i in 0..1000 {
            content.push_str(&format!("{{\"n\":{i}}}\n"));
        }
        std::fs::write(&path, &content).unwrap();
        let before = std::fs::metadata(&path).unwrap().len();

        // Keep ~2 KB → far below the file size, so it must compact.
        compact_log_tail(&path, EVENTS, NOW, 2000, 0).unwrap();

        let after = std::fs::read_to_string(&path).unwrap();
        let after_len = after.len() as u64;
        assert!(after_len < before, "file should shrink");
        assert!(after_len <= 2000 + 32, "retained ~keep_bytes (+ one boundary line)");

        let lines: Vec<&str> = after.lines().collect();
        // Every retained line is whole, parseable JSON (no partial leading line).
        for l in &lines {
            serde_json::from_str::<serde_json::Value>(l).expect("retained line is valid JSON");
        }
        // The most recent line is preserved; the oldest are dropped.
        assert_eq!(*lines.last().unwrap(), "{\"n\":999}");
        assert!(!after.contains("{\"n\":0}"), "oldest events dropped");

    }

    #[test]
    fn compaction_keeps_judge_calls_so_spend_still_counts_them() {
        let dir = tmp("evt-judge");
        let path = dir.to_path_buf();
        let judge = |ts: &str| format!("{{\"event\":\"judge_call\",\"ts\":\"{ts}\",\"session\":\"s\",\"project\":\"/p\",\"input_tokens\":\"10\",\"output_tokens\":\"1\",\"cost_usd\":\"0.0100\",\"cost_source\":\"provider\"}}\n");
        let filler = |s: &mut String| {
            for i in 0..500 {
                s.push_str(&format!("{{\"event\":\"way_fired\",\"n\":\"{i}\"}}\n"));
            }
        };
        // Two old judge calls buried in filler that the cut drops.
        let mut content = judge("2026-01-05T10:00:00Z");
        filler(&mut content);
        content.push_str(&judge("2026-01-06T10:00:00Z"));
        filler(&mut content);
        content.push_str(&judge("2026-10-01T10:00:00Z"));
        std::fs::write(&path, &content).unwrap();

        compact_log_tail(&path, EVENTS, NOW, 2000, 0).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.len() < content.len(), "filler is cut");

        let calls = ways_agent_core::spend::parse_log(&after);
        assert_eq!(calls.len(), 3, "all three judge calls survive");
        assert_eq!(ways_agent_core::spend::covers_since(&calls).as_deref(), Some("2026-01-05T10:00:00Z"));

        // A second compaction carries them again without duplicating.
        compact_log_tail(&path, EVENTS, NOW, 2000, 0).unwrap();
        assert_eq!(ways_agent_core::spend::parse_log(&std::fs::read_to_string(&path).unwrap()).len(), 3);
    }

    #[test]
    fn compaction_skips_a_rewrite_that_frees_too_little_and_keeps_judge_calls() {
        let dir = tmp("evt-gap");
        let path = dir.to_path_buf();
        let judge = |i: usize| format!("{{\"event\":\"judge_call\",\"ts\":\"2026-01-05T10:00:{:02}Z\",\"cost_source\":\"unknown\"}}\n", i % 60);
        // Judge history (~4 KB) larger than the gap (keep 500, min_freed 1000).
        let mut content: String = (0..50).map(judge).collect();
        std::fs::write(&path, &content).unwrap();
        let (keep, min_freed) = (500, 1000);

        // Appending filler: the first compactions free < min_freed, so the file is left as is.
        for i in 0..10 {
            content.push_str(&format!("{{\"event\":\"way_fired\",\"n\":\"{i}\"}}\n"));
            std::fs::write(&path, &content).unwrap();
            let before = std::fs::read(&path).unwrap();
            compact_log_tail(&path, EVENTS, NOW, keep, min_freed).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), before, "no rewrite while it frees too little");
        }

        // Enough filler to free more than min_freed: it compacts, and judge calls survive.
        for i in 0..100 {
            content.push_str(&format!("{{\"event\":\"way_fired\",\"n\":\"{i}\"}}\n"));
        }
        std::fs::write(&path, &content).unwrap();
        compact_log_tail(&path, EVENTS, NOW, keep, min_freed).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.len() < content.len(), "compacted once it pays");
        assert_eq!(ways_agent_core::spend::parse_log(&after).len(), 50, "every judge call kept");
    }

    #[test]
    fn compact_log_tail_noop_when_under_keep() {
        let dir = tmp("evt-small");
        let path = dir.to_path_buf();
        let content = "{\"n\":1}\n{\"n\":2}\n";
        std::fs::write(&path, content).unwrap();
        compact_log_tail(&path, EVENTS, NOW, 1024 * 1024, 0).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }

    #[test]
    fn compact_log_tail_drops_oversized_unbroken_blob() {
        // A single line larger than keep_bytes with no newline has no boundary
        // to cut at — the intended behavior is to drop it (it is already corrupt
        // for a line-oriented log), leaving an empty file rather than a partial.
        let dir = tmp("evt-blob");
        let path = dir.to_path_buf();
        std::fs::write(&path, "x".repeat(5000)).unwrap();
        compact_log_tail(&path, EVENTS, NOW, 1000, 0).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
    }

    #[test]
    fn compact_log_tail_is_idempotent() {
        // After one compaction the file is under keep, so a second is a no-op.
        let dir = tmp("evt-idem");
        let path = dir.to_path_buf();
        let mut content = String::new();
        for i in 0..500 {
            content.push_str(&format!("{{\"n\":{i}}}\n"));
        }
        std::fs::write(&path, &content).unwrap();
        compact_log_tail(&path, EVENTS, NOW, 1500, 0).unwrap();
        let once = std::fs::read_to_string(&path).unwrap();
        compact_log_tail(&path, EVENTS, NOW, 1500, 0).unwrap();
        let twice = std::fs::read_to_string(&path).unwrap();
        assert_eq!(once, twice, "second compaction is a no-op");
    }
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use ways_core::event_archive::{archive_path, archives, read_source, DECISIONS};

    const NOW: u64 = 1_800_000_000;
    const DAY: u64 = 86_400;

    fn line(event: &str, age_days: u64, tag: &str) -> String {
        format!("{{\"ts\":\"{}\",\"event\":\"{event}\",\"tag\":\"{tag}\"}}\n", agent_fmt::when::utc_iso(NOW - age_days * DAY))
    }

    fn state(tag: &str) -> (crate::test_dir::TestDir, std::path::PathBuf) {
        let d = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-arch-sess-{tag}-{}", std::process::id())));
        let log = d.join("events.jsonl");
        (d, log)
    }

    #[test]
    fn rotation_archives_the_expired_lines_and_the_live_file_loses_them() {
        let (dir, log) = state("rot");
        std::fs::write(&log, format!("{}{}{}", line("way_fired", 200, "old1"), line("way_fired", 150, "old2"), line("way_fired", 0, "now"))).unwrap();
        assert!(rotate_log_by_age(&log, EVENTS, NOW, 90).unwrap());
        let archived = read_source(&archive_path(&dir, EVENTS, NOW)).unwrap();
        assert_eq!(archived, format!("{}{}", line("way_fired", 200, "old1"), line("way_fired", 150, "old2")), "oldest first, byte for byte");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), line("way_fired", 0, "now"));
    }

    #[test]
    fn a_failed_archive_write_makes_rotation_stand_down_and_remove_nothing() {
        let (dir, log) = state("rot-fail");
        let body = format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"));
        std::fs::write(&log, &body).unwrap();
        std::fs::create_dir(archive_path(&dir, EVENTS, NOW)).unwrap(); // the archive cannot be opened
        assert!(rotate_log_by_age(&log, EVENTS, NOW, 90).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), body, "the live file is untouched");
    }

    #[test]
    fn the_size_cap_archives_its_dropped_head_and_keeps_judge_calls_live() {
        let (dir, log) = state("cap");
        let mut body = String::new();
        for i in 0..50 {
            body.push_str(&line("way_fired", 5, &format!("n{i:02}")));
            if i == 3 {
                body.push_str(&line("judge_call", 5, "judge"));
            }
        }
        std::fs::write(&log, &body).unwrap();
        compact_log_tail(&log, EVENTS, NOW, 1500, 0).unwrap();
        let live = std::fs::read_to_string(&log).unwrap();
        let archived = read_source(&archive_path(&dir, EVENTS, NOW)).unwrap();
        assert!(live.contains("judge") && !archived.contains("judge"), "judge_call stays in the live file");
        assert!(live.contains("n49") && !live.contains("n00"), "the live file keeps the tail");
        assert!(archived.starts_with(&line("way_fired", 5, "n00")), "the head went to the archive:\n{archived}");
        // Archived head then live tail is the original order, with nothing lost or doubled.
        let rejoined: Vec<&str> = archived.lines().chain(live.lines().filter(|l| !l.contains("judge"))).collect();
        let original: Vec<&str> = body.lines().filter(|l| !l.contains("judge")).collect();
        assert_eq!(rejoined, original);
    }

    #[test]
    fn a_failed_archive_write_makes_the_size_cap_stand_down() {
        let (dir, log) = state("cap-fail");
        let mut body = String::new();
        for i in 0..50 {
            body.push_str(&line("way_fired", 5, &format!("n{i:02}")));
        }
        std::fs::write(&log, &body).unwrap();
        std::fs::create_dir(archive_path(&dir, EVENTS, NOW)).unwrap();
        assert!(compact_log_tail(&log, EVENTS, NOW, 1500, 0).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), body, "nothing was removed");
    }

    #[test]
    fn the_daily_pass_expires_archives_past_the_retention_and_never_the_live_log() {
        let (dir, log) = state("expire");
        std::fs::write(&log, line("way_fired", 0, "now")).unwrap();
        ways_core::event_archive::append(&dir, EVENTS, NOW - 400 * DAY, b"ancient\n").unwrap();
        ways_core::event_archive::append(&dir, EVENTS, NOW - 30 * DAY, b"recent\n").unwrap();
        rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND);
        assert_eq!(archives(&dir, EVENTS), [archive_path(&dir, EVENTS, NOW - 30 * DAY)]);
        assert!(log.exists());
        // A one-day retention still leaves the live log alone.
        rotate_if_due(&dir, EVENTS, NOW + DAY, 1, EVENT_BOUND);
        assert!(archives(&dir, EVENTS).is_empty() && log.exists());
    }

    #[test]
    fn a_clock_jump_does_not_expire_archives() {
        let (dir, log) = state("clock-jump");
        std::fs::write(&log, line("way_fired", 0, "now")).unwrap();
        ways_core::event_archive::append(&dir, EVENTS, NOW - 30 * DAY, b"recent\n").unwrap();
        rotate_if_due(&dir, EVENTS, NOW + 400 * DAY, 365, EVENT_BOUND);
        assert_eq!(archives(&dir, EVENTS), [archive_path(&dir, EVENTS, NOW - 30 * DAY)], "the cutoff follows the log, not a clock that ran ahead");
    }

    fn numbered(n: usize) -> String {
        (0..n).map(|i| line("way_fired", 5, &format!("n{i:04}"))).collect()
    }

    #[test]
    fn two_concurrent_compactions_archive_the_head_once() {
        let (dir, log) = state("concurrent");
        let body = numbered(3000);
        std::fs::write(&log, &body).unwrap();
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let runs: Vec<_> = (0..2)
            .map(|_| {
                let (dir, barrier) = (dir.clone(), barrier.clone());
                std::thread::spawn(move || {
                    barrier.wait();
                    compact_locked(&dir, EVENTS, NOW, 20_000, 0, CEILING_EVENTS_BYTES)
                })
            })
            .collect();
        for r in runs {
            let _ = r.join().unwrap();
        }
        let archived = read_source(&archive_path(&dir, EVENTS, NOW)).unwrap();
        let live = std::fs::read_to_string(&log).unwrap();
        let rejoined: Vec<&str> = archived.lines().chain(live.lines()).collect();
        assert_eq!(rejoined, body.lines().collect::<Vec<_>>(), "each line is in exactly one place, once");
    }

    #[test]
    fn a_pass_skips_while_another_holds_the_log_lock() {
        let (dir, log) = state("locked");
        std::fs::write(&log, numbered(100)).unwrap();
        let held = try_log_lock(&dir, EVENTS).expect("first holder");
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::ZERO));
        assert!(compact_locked(&dir, EVENTS, NOW, 500, 0, CEILING_EVENTS_BYTES).is_none());
        assert!(!rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND));
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::from_secs(10)));
        drop(held);
        assert!(compact_locked(&dir, EVENTS, NOW, 500, 0, CEILING_EVENTS_BYTES).is_some());
    }

    #[test]
    fn a_failing_archive_is_retried_once_a_day_not_per_append() {
        let (dir, log) = state("retry");
        let body = numbered(50);
        std::fs::write(&log, &body).unwrap();
        std::fs::create_dir(archive_path(&dir, EVENTS, NOW)).unwrap();
        assert!(compact_log_tail(&log, EVENTS, NOW, 1500, 0).is_err());
        // Today's marker is down: the next attempt does not even try.
        std::fs::remove_dir(archive_path(&dir, EVENTS, NOW)).unwrap();
        assert!(compact_log_tail(&log, EVENTS, NOW, 1500, 0).is_ok());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), body, "no attempt was made");
        // Tomorrow it is tried again, and succeeds.
        assert!(compact_log_tail(&log, EVENTS, NOW + DAY, 1500, 0).is_ok());
        assert!(std::fs::read_to_string(&log).unwrap().len() < body.len());
        assert!(archive_failed_today(&dir, EVENTS, NOW) && !archive_failed_today(&dir, EVENTS, NOW + DAY));
    }

    /// A publish that fails after the head was archived sets today's
    /// publish-failed marker, so the appends that follow do not archive the
    /// same head again, below the ceiling or past it.
    #[test]
    fn a_failed_publish_archives_the_head_once_not_once_per_append() {
        let body = numbered(50);
        for (tag, ceiling) in [("publish-fail", CEILING_EVENTS_BYTES), ("publish-fail-ceiling", 2000)] {
            let (dir, log) = state(tag);
            std::fs::write(&log, &body).unwrap();
            assert_eq!(body.len() as u64 > ceiling, ceiling == 2000);
            FAIL_PUBLISH.with(|f| f.set(true));
            let first = compact_log_tail_with(&log, EVENTS, NOW, 1500, 0, ceiling);
            let again: Vec<bool> = (0..3).map(|_| compact_log_tail_with(&log, EVENTS, NOW, 1500, 0, ceiling).is_ok()).collect();
            FAIL_PUBLISH.with(|f| f.set(false));
            assert!(first.is_err(), "{tag}: the publish failed");
            assert_eq!(again, [true, true, true], "{tag}: later appends stand down");
            assert!(publish_failed_today(&dir, EVENTS, NOW) && !archive_failed_today(&dir, EVENTS, NOW), "{tag}: the publish marker, not the archive one");
            assert_eq!(std::fs::read_to_string(&log).unwrap(), body, "{tag}: the live file is untouched");
            let archived = read_source(&archive_path(&dir, EVENTS, NOW)).unwrap();
            assert!(archived.starts_with(&line("way_fired", 5, "n0000")), "{tag}: {archived}");
            assert_eq!(archived.matches("\"n0000\"").count(), 1, "{tag}: the head is archived once");
        }
    }

    /// The age rotation's publish failure sets the same marker, so neither a
    /// size compaction nor a rotation later that day archives the expired
    /// lines again.
    #[test]
    fn a_failed_rotation_publish_marks_the_day() {
        let (dir, log) = state("rotate-publish-fail");
        let body = format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"));
        std::fs::write(&log, &body).unwrap();
        FAIL_PUBLISH.with(|f| f.set(true));
        let r = rotate_log_by_age(&log, EVENTS, NOW, 90);
        FAIL_PUBLISH.with(|f| f.set(false));
        assert!(r.is_err());
        assert!(publish_failed_today(&dir, EVENTS, NOW));
        assert!(!rotate_log_by_age(&log, EVENTS, NOW, 90).unwrap(), "a second rotation today stands down");
        assert!(compact_log_tail_with(&log, EVENTS, NOW, 10, 0, 20).is_ok(), "so does compaction, past the ceiling too");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), body);
        assert_eq!(read_source(&archive_path(&dir, EVENTS, NOW)).unwrap(), line("way_fired", 200, "old"));
    }

    #[test]
    fn past_the_ceiling_with_archiving_failing_the_cap_drops_the_head_and_says_so() {
        let (dir, log) = state("ceiling");
        std::fs::write(&log, numbered(50)).unwrap();
        std::fs::create_dir(archive_path(&dir, EVENTS, NOW)).unwrap();
        compact_log_tail_with(&log, EVENTS, NOW, 1500, 0, 2000).unwrap();
        let live = std::fs::read_to_string(&log).unwrap();
        assert!(!live.contains("n0000") && live.contains("n0049"), "the head went");
        let dropped = live.lines().find(|l| l.contains("event_log_dropped")).expect("one event_log_dropped line");
        let v: serde_json::Value = serde_json::from_str(dropped).unwrap();
        assert!(v["bytes"].as_u64().unwrap() > 0 && v["reason"].as_str().is_some_and(|r| !r.is_empty()), "{dropped}");
        assert_eq!(live.matches("event_log_dropped").count(), 1);
    }

    #[test]
    fn under_the_ceiling_a_failing_archive_still_preserves_everything() {
        let (dir, log) = state("under-ceiling");
        let body = numbered(50);
        std::fs::write(&log, &body).unwrap();
        std::fs::create_dir(archive_path(&dir, EVENTS, NOW)).unwrap();
        assert!(compact_log_tail_with(&log, EVENTS, NOW, 1500, 0, 10_000_000).is_err());
        assert_eq!(std::fs::read_to_string(&log).unwrap(), body);
    }

    #[test]
    fn events_appended_during_a_compaction_are_carried_over() {
        let (_dir, log) = state("cap-carry");
        std::fs::write(&log, numbered(100)).unwrap();
        let late = line("way_fired", 0, "late");
        let target = log.clone();
        let mut hook = move || append_jsonl_line(&target, late.trim_end());
        compact_log_tail_hooked(&log, EVENTS, NOW, 500, 0, CEILING_EVENTS_BYTES, &mut hook).unwrap();
        let live = std::fs::read_to_string(&log).unwrap();
        assert!(live.contains("late") && live.contains("n0099") && !live.contains("n0000"), "{live}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_archive_costs_no_read_of_the_log_once_marked() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, log) = state("no-read");
        std::fs::write(&log, numbered(50)).unwrap();
        mark_archive_failed(&dir, EVENTS, NOW);
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::File::open(&log).is_ok() {
            return; // running as a user the mode does not bind
        }
        let r = compact_log_tail(&log, EVENTS, NOW, 1500, 0);
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(r.is_ok(), "the marker and the size decide before the file is opened: {r:?}");
    }

    #[test]
    fn a_busy_lock_does_not_spend_the_days_rotation_slot() {
        let (dir, log) = state("slot");
        std::fs::write(&log, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        let held = try_log_lock(&dir, EVENTS).unwrap();
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::ZERO));
        assert!(!rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND));
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::from_secs(10)));
        let claimed = |d: &std::path::Path| std::fs::read_dir(d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&rotate_claim_prefix(EVENTS)));
        assert!(!claimed(&dir), "the slot is still open");
        drop(held);
        assert!(rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND), "and the day's rotation runs when the lock frees");
    }

    /// A clock left ahead is logged, so the next day's anchor is ahead too.
    /// Expiry then bites, but only a file or two per daily pass.
    #[test]
    fn a_clock_left_ahead_costs_at_most_two_archives_a_day() {
        let (dir, log) = state("ahead");
        std::fs::write(&log, line("way_fired", 0, "now")).unwrap();
        for age in [30u64, 20, 10, 5, 2] {
            ways_core::event_archive::append(&dir, EVENTS, NOW - age * DAY, b"x\n").unwrap();
        }
        log_event_to(&dir, EVENTS, NOW + 400 * DAY, Some((365, EVENT_BOUND)), &[("event", "ahead")], &[]);
        // The rotation itself archives the real line the jump aged out; count the planted ones.
        let planted = || archives(&dir, EVENTS).into_iter().filter(|a| *a < archive_path(&dir, EVENTS, NOW + DAY)).count();
        assert_eq!(planted(), 5, "day one: the anchor is a real line");
        rotate_if_due(&dir, EVENTS, NOW + 401 * DAY, 365, EVENT_BOUND);
        assert_eq!(planted(), 3, "day two: the oldest two at most");
        rotate_if_due(&dir, EVENTS, NOW + 402 * DAY, 365, EVENT_BOUND);
        assert_eq!(planted(), 1);
    }

    /// The events stream keeps the names it always had, and the decisions
    /// stream gets its own beside it: one stream's rotation never takes the
    /// other's lock, slot or failure marker.
    #[test]
    fn each_stream_has_its_own_lock_claim_and_failure_marker() {
        assert_eq!(log_lock_name(EVENTS), "events.compact.lock");
        assert_eq!(rotate_claim_prefix(EVENTS), "events.rotated-");
        assert_eq!(archive_failed_prefix(EVENTS), "events.archive-failed-");
        assert_eq!(publish_failed_prefix(EVENTS), "events.publish-failed-");
        assert_eq!(publish_failed_prefix(DECISIONS), "decisions.publish-failed-");
        assert_eq!(log_lock_name(DECISIONS), "decisions.compact.lock");
        assert_eq!(rotate_claim_prefix(DECISIONS), "decisions.rotated-");
        assert_eq!(archive_failed_prefix(DECISIONS), "decisions.archive-failed-");

        let (dir, events) = state("streams");
        let decisions = dir.join(DECISIONS.live_name());
        let held = try_log_lock(&dir, EVENTS).unwrap();
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::ZERO));
        let other = try_log_lock(&dir, DECISIONS);
        let same = try_log_lock(&dir, EVENTS);
        LOCK_PATIENCE.with(|p| p.set(std::time::Duration::from_secs(10)));
        assert!(other.is_some(), "the events lock does not block the decisions stream");
        assert!(same.is_none());
        drop((held, other));

        std::fs::write(&events, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        std::fs::write(&decisions, "{\"turn_start\":true,\"n\":1}\n{\"turn_start\":true,\"n\":2}\n").unwrap();
        let one_turn = LiveBound::Turns(1);
        assert!(rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND));
        assert!(rotate_if_due(&dir, DECISIONS, NOW, 365, one_turn), "today's events claim is not the decisions claim");
        assert!(!rotate_if_due(&dir, DECISIONS, NOW, 365, one_turn));
        assert!(dir.join(day_file(&rotate_claim_prefix(EVENTS), NOW)).exists(), "the decisions sweep left today's events claim");
        assert_eq!(archives(&dir, EVENTS), [archive_path(&dir, EVENTS, NOW)]);
        assert_eq!(archives(&dir, DECISIONS), [archive_path(&dir, DECISIONS, NOW)]);

        mark_archive_failed(&dir, EVENTS, NOW);
        assert!(archive_failed_today(&dir, EVENTS, NOW) && !archive_failed_today(&dir, DECISIONS, NOW));
        mark_archive_failed(&dir, DECISIONS, NOW);
        assert!(archive_failed_today(&dir, EVENTS, NOW), "the decisions marker sweep left the events marker");
    }

    /// Compaction rewrites the live file of the stream it was given: the
    /// decisions log shrinks into decisions archives, and the event log and
    /// its archives are left as they were.
    #[test]
    fn compaction_rewrites_only_its_own_streams_file() {
        let (dir, events) = state("compact-stream");
        let decisions = dir.join(DECISIONS.live_name());
        let body = numbered(100);
        std::fs::write(&decisions, &body).unwrap();
        let small = line("way_fired", 0, "events-only");
        std::fs::write(&events, &small).unwrap();
        compact_locked(&dir, DECISIONS, NOW, 500, 0, CEILING_EVENTS_BYTES).unwrap().unwrap();
        assert!(std::fs::read_to_string(&decisions).unwrap().len() < body.len(), "the decisions log shrank");
        assert_eq!(archives(&dir, DECISIONS), [archive_path(&dir, DECISIONS, NOW)]);
        assert_eq!(std::fs::read_to_string(&events).unwrap(), small, "the event log is untouched");
        assert!(archives(&dir, EVENTS).is_empty(), "no events archive was written");
    }

    /// The writer names the live file from the stream: a decisions append
    /// lands in `decisions.jsonl` and never in the event log.
    #[test]
    fn the_live_file_is_named_from_the_stream() {
        let (dir, events) = state("live-name");
        log_event_to(&dir, DECISIONS, NOW, Some((365, LiveBound::Turns(1))), &[("event", "decided")], &[]);
        let decided = std::fs::read_to_string(dir.join("decisions.jsonl")).unwrap();
        assert!(decided.contains("\"event\":\"decided\""), "{decided}");
        assert!(!events.exists(), "nothing reached events.jsonl");
        assert!(dir.join(day_file(&rotate_claim_prefix(DECISIONS), NOW)).exists() && !dir.join(day_file(&rotate_claim_prefix(EVENTS), NOW)).exists());
    }

    /// A decision record is one whole line in `decisions.jsonl`, appended as
    /// given. A write with the day's pass already checked touches nothing
    /// beside the decision log.
    #[test]
    fn a_decision_record_is_appended_whole() {
        let (dir, events) = state("decision");
        let a = serde_json::json!({"kind": "scan", "scan_id": "a", "outcomes": [{"way": "x", "result": "fired"}]});
        let b = serde_json::json!({"kind": "scan", "scan_id": "b", "outcomes": []});
        log_decision_to(&dir, NOW, None, &a);
        log_decision_to(&dir, NOW, None, &b);
        let got: Vec<serde_json::Value> = std::fs::read_to_string(dir.join("decisions.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(got, [a, b]);
        assert!(!events.exists(), "nothing reached events.jsonl");
        let claims = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name() != "decisions.jsonl").count();
        assert_eq!(claims, 0, "no lock, claim or marker beside the decision log");
    }

    /// The per-process day check is per stream. A day far from any real clock
    /// keeps the events slot clear of hooks logging in parallel test threads,
    /// and nothing else checks the decisions slot.
    /// Each stream is held to its own bound and archive retention, read from
    /// the settings.
    #[test]
    fn each_stream_takes_its_own_retention_from_the_settings() {
        let mut cfg = crate::config::Config::default();
        cfg.event_retention_days = 30;
        cfg.decision_retention_turns = 1234;
        assert_eq!(retention(EVENTS, &cfg), (30, LiveBound::Days(LIVE_EVENT_DAYS)));
        assert_eq!(retention(DECISIONS, &cfg), (30, LiveBound::Turns(1234)));
    }

    /// The daily pass removes the temps crashed rewrites of its own stream
    /// left: a trim's at any age, a `write_atomic` one once it is an hour old.
    /// A fresh `write_atomic` temp, another stream's and other names stay.
    #[test]
    fn the_daily_pass_sweeps_its_streams_crash_debris() {
        let (dir, events) = state("debris");
        std::fs::write(&events, line("way_fired", 0, "now")).unwrap();
        std::fs::write(dir.join(DECISIONS.live_name()), "{\"turn_start\":true}\n").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        let plant = |name: &str, aged: bool| {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            if aged {
                f.set_modified(old).unwrap();
            }
        };
        plant(".events.jsonl.123.7.tmp", true);
        plant(".events.jsonl.124.8.tmp", false);
        plant(".decisions.jsonl.125.trim.tmp", false);
        plant(".decisions.jsonl.126.9.tmp", true);
        plant(".decisions.jsonl.127.10.tmp", false);
        plant(".events.jsonl.x.1.tmp", true);
        plant(".other.jsonl.1.2.tmp", true);
        let temps = || {
            let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".tmp")).collect();
            names.sort();
            names
        };
        rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND);
        assert_eq!(
            temps(),
            [".decisions.jsonl.125.trim.tmp", ".decisions.jsonl.126.9.tmp", ".decisions.jsonl.127.10.tmp", ".events.jsonl.124.8.tmp", ".events.jsonl.x.1.tmp", ".other.jsonl.1.2.tmp"],
            "the events pass took only its own stale temp"
        );
        rotate_if_due(&dir, DECISIONS, NOW, 365, LiveBound::Turns(10));
        assert_eq!(temps(), [".decisions.jsonl.127.10.tmp", ".events.jsonl.124.8.tmp", ".events.jsonl.x.1.tmp", ".other.jsonl.1.2.tmp"]);
    }

    #[test]
    fn checking_one_streams_day_does_not_mark_the_others() {
        let day = NOW + 5000 * DAY;
        assert!(rotation_due_today(EVENTS, day));
        assert!(rotation_due_today(DECISIONS, day), "the events check did not mark decisions");
        assert!(!rotation_due_today(DECISIONS, day));
        let next = day + DAY;
        assert!(rotation_due_today(DECISIONS, next));
        assert!(rotation_due_today(EVENTS, next), "the decisions check did not mark events");
    }

    /// The flake's mechanism: another test thread spawns a process while this
    /// one holds the lock. The child's copy of the descriptor keeps the flock
    /// held from the fork until it execs, so a lock this thread already
    /// released reads busy for a moment. Held here by a thread for 100 ms.
    #[test]
    fn the_lock_waits_out_a_descriptor_a_forked_child_still_holds() {
        let (dir, log) = state("inherited");
        std::fs::write(&log, format!("{}{}", line("way_fired", 200, "old"), line("way_fired", 0, "now"))).unwrap();
        let inherited = try_log_lock(&dir, EVENTS).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(inherited);
        });
        assert!(rotate_if_due(&dir, EVENTS, NOW, 365, EVENT_BOUND), "the pass ran once the descriptor was released");
        release.join().unwrap();
    }
}
