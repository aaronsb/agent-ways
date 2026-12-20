// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Shared per-session sensor state — checkpoint/restore for attend's
//! sensors and the consumption record the ADR-172 drain writes.
//!
//! Extracted from `attend::state` when `attend message inbox --drain` became a
//! second writer to the seen-set (ADR-172): the drain (a one-shot
//! process at the turn boundary), the long-running sensor loop, and
//! `/purge`'s read-only consult in attend-chat all speak this format,
//! so one crate owns it — the same single-owner move attend-groups
//! made for `_groups.yaml`.
//!
//! **Merge/append discipline (ADR-172 Decision 3).** Every write path
//! goes through a read-union-write cycle under an advisory lock: the
//! on-disk seen-set and the writer's view are unioned, never
//! overwritten. A whole-set snapshot from either writer would fork the
//! "one" seen-set into two — a stale sensor checkpoint resurrecting a
//! message the drain already consumed (double delivery), or vice
//! versa. Union semantics make both writers append-only with respect
//! to each other's marks.
//!
//! Storage: `<state_dir>/{session-id}.state`, where `state_dir` is
//! [`attend_presence::cache::state_dir`] (`$XDG_STATE_HOME/attend/state`),
//! line-oriented,
//! no serde. Session-id keying is the ADR-171 stable identity: callers
//! construct the store with a *resolved* session id or `None` ("no
//! session, no persistence" — an unresolved `pid-<pid>` fallback must
//! never write, or it would alias sessions and corrupt the shared set).

pub mod cold_start;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Serializable state snapshot.
/// Simple line-oriented format — no serde dependency.
///
/// Format:
///   seen_signal: <signal filename>
///   disclosed_thresholds: 40,50,65,...
///   context_pct: 31.2
///   git_branch: main
///   git_head: abc1234
///   baselined: true
///   sensor_memory: <sensor name> <its session memory, on one line>
///   version: 0.1.0
#[derive(Debug, Default)]
pub struct StateSnapshot {
    pub seen_signals: HashSet<String>,
    /// A conduit applied the cold-start rule (`cold_start`) for this
    /// session. Until one has, the session is cold whatever else the file
    /// holds: the sensor host checkpoints its own state into the file
    /// before any drain runs.
    pub baselined: bool,
    pub disclosed_thresholds: Vec<u8>,
    pub context_pct: Option<f64>,
    pub git_branch: Option<String>,
    pub git_head: Option<String>,
    /// The attend mod version this session's mod last reported with its
    /// beat (`attend listen beat --mod`). `None` until a mod that reports
    /// one beats.
    pub mod_version: Option<String>,
    /// The installed mod version the stale-mod notice announced to this
    /// session. The notice goes again when a different version is installed
    /// and this session's mod is still older than it.
    pub mod_stale_noted: Option<String>,
    /// Each file sensor's trigger memory for this session, by sensor name,
    /// as the sensor exports it on one line. The sensor loop is its only
    /// writer, so a re-executed run picks up where the last one stopped.
    pub sensor_memory: BTreeMap<String, String>,
}

impl StateSnapshot {
    /// Serialize to line-oriented format.
    fn serialize(&self) -> String {
        let mut lines = Vec::new();

        if !self.seen_signals.is_empty() {
            // Encode newlines in keys to avoid format confusion
            let signals: Vec<String> = self.seen_signals.iter()
                .map(|s| s.replace('\n', "\\n"))
                .collect();
            lines.push(format!("seen_signal_count: {}", signals.len()));
            for s in &signals {
                lines.push(format!("seen_signal: {}", s));
            }
        }

        if !self.disclosed_thresholds.is_empty() {
            let thresholds: Vec<String> = self.disclosed_thresholds.iter()
                .map(|t| t.to_string())
                .collect();
            lines.push(format!("disclosed_thresholds: {}", thresholds.join(",")));
        }

        if let Some(pct) = self.context_pct {
            lines.push(format!("context_pct: {:.1}", pct));
        }

        if let Some(ref branch) = self.git_branch {
            lines.push(format!("git_branch: {}", branch));
        }
        if let Some(ref head) = self.git_head {
            lines.push(format!("git_head: {}", head));
        }

        if self.baselined {
            lines.push("baselined: true".to_string());
        }
        if let Some(ref v) = self.mod_version {
            lines.push(format!("mod_version: {}", v));
        }
        if let Some(ref v) = self.mod_stale_noted {
            lines.push(format!("mod_stale_noted: {}", v));
        }
        for (name, memo) in &self.sensor_memory {
            lines.push(format!("sensor_memory: {name} {memo}"));
        }

        lines.push(format!("version: {}", env!("CARGO_PKG_VERSION")));

        lines.join("\n") + "\n"
    }

    /// Deserialize from line-oriented format.
    fn deserialize(content: &str) -> Self {
        let mut state = StateSnapshot::default();

        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() { continue; }

            if let Some((key, value)) = line.split_once(": ") {
                match key {
                    "seen_signal" => {
                        state.seen_signals.insert(value.replace("\\n", "\n"));
                    }
                    "disclosed_thresholds" => {
                        state.disclosed_thresholds = value.split(',')
                            .filter_map(|s| s.trim().parse().ok())
                            .collect();
                    }
                    "context_pct" => {
                        state.context_pct = value.parse().ok();
                    }
                    // The peers sensor's reply hint, which went with its
                    // message scanning (#1316): a file an older attend wrote
                    // still holds the line.
                    "reply_hint_shown" => {}
                    "git_branch" => {
                        state.git_branch = Some(value.to_string());
                    }
                    "git_head" => {
                        state.git_head = Some(value.to_string());
                    }
                    "baselined" => {
                        state.baselined = value == "true";
                    }
                    "mod_version" => {
                        state.mod_version = Some(value.to_string());
                    }
                    "mod_stale_noted" => {
                        state.mod_stale_noted = Some(value.to_string());
                    }
                    "sensor_memory" => {
                        if let Some((name, memo)) = value.split_once(' ') {
                            state.sensor_memory.insert(name.to_string(), memo.to_string());
                        }
                    }
                    _ => {} // ignore unknown keys for forward compat
                }
            }
        }

        state
    }
}

/// A seen-set key is the signal's filename (`<id>.signal`). Signal ids are
/// unique across trays and rooms, so a signal moved from one tray to
/// another keeps its key and is not delivered twice.
pub fn seen_key(filename: &str) -> String {
    filename.to_string()
}

/// The filenames of every signal under `signals_base`, one level of trays
/// and rooms down. `None` when the base cannot be read, so nothing is
/// pruned on a read error.
fn existing_signal_names(signals_base: &Path) -> Option<HashSet<String>> {
    let mut names = HashSet::new();
    for dir in fs::read_dir(signals_base).ok()?.flatten() {
        if let Ok(files) = fs::read_dir(dir.path()) {
            names.extend(files.flatten().filter_map(|f| f.file_name().into_string().ok()));
        }
    }
    Some(names)
}

/// State store manages checkpoint/restore for a session.
pub struct StateStore {
    state_dir: PathBuf,
    session_id: Option<String>,
    /// The trays and rooms whose signals the seen-set marks; a mark whose
    /// signal is under none of them is pruned on write.
    signals_base: PathBuf,
}

/// How long a writer spins for the advisory lock before proceeding
/// without it. Losing the race costs at worst a duplicate notification
/// (at-least-once), never a lost message, so waiting forever would be
/// the wrong trade at a turn boundary.
const LOCK_WAIT: Duration = Duration::from_millis(500);
/// A lock file older than this is a crashed writer's leftover; steal it.
const LOCK_STALE: Duration = Duration::from_secs(5);

impl StateStore {
    pub fn new(session_id: Option<String>) -> Self {
        Self::new_in(attend_presence::cache::state_dir(), session_id).with_signals_base(attend_presence::cache::signals_dir())
    }

    /// Test seam: a store rooted at an explicit directory. Signals are
    /// looked for in `signals/` beside it, as attend's state root lays
    /// them out; [`Self::with_signals_base`] names another base.
    pub fn new_in(state_dir: PathBuf, session_id: Option<String>) -> Self {
        let signals_base = state_dir.parent().unwrap_or(&state_dir).join("signals");
        Self { state_dir, session_id, signals_base }
    }

    /// The same store with its signals under `signals_base`.
    pub fn with_signals_base(mut self, signals_base: PathBuf) -> Self {
        self.signals_base = signals_base;
        self
    }

    fn state_path(&self) -> Option<PathBuf> {
        self.session_id.as_ref().map(|id| {
            self.state_dir.join(format!("{}.state", id))
        })
    }

    /// Load state for this session without logging. `None` when there is
    /// no session id or no state file — callers distinguish "cold start"
    /// (baseline, don't flood) from "warm" (deliver the unseen).
    pub fn load(&self) -> Option<StateSnapshot> {
        let path = self.state_path()?;
        let content = fs::read_to_string(&path).ok()?;
        Some(StateSnapshot::deserialize(&content))
    }

    /// Try to load existing state for this session, logging the restore.
    pub fn restore(&self) -> Option<StateSnapshot> {
        let state = self.load()?;
        if let Some(path) = self.state_path() {
            eprintln!("[attend] state: restored from {} ({} seen signals, {} disclosed thresholds)",
                path.display(), state.seen_signals.len(), state.disclosed_thresholds.len());
        }
        Some(state)
    }

    /// Checkpoint current state to disk. Atomic write; seen-set is
    /// UNIONED with what's already on disk (ADR-172 Decision 3) so a
    /// long-running sensor's snapshot can never overwrite consumption
    /// marks the drain recorded since the sensor last read the file.
    /// Non-seen fields (thresholds, git, context) are taken from the
    /// caller's snapshot — the sensor loop is their only writer.
    pub fn checkpoint(&self, state: &StateSnapshot) {
        self.write_merged(state, false);
    }

    /// Record consumption of `keys` (the drain's write path). Seen-set
    /// unions like `checkpoint`; every other field is preserved from
    /// disk, because the drain has no sensor state to contribute.
    pub fn mark_seen<I, S>(&self, keys: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let seen: HashSet<String> = keys.into_iter().map(Into::into).collect();
        if seen.is_empty() {
            return;
        }
        let snap = StateSnapshot { seen_signals: seen, ..Default::default() };
        self.write_merged(&snap, true);
    }

    /// Record a cold-start baseline: the keys, and `baselined: true`.
    /// Unlike [`mark_seen`], this ALWAYS writes, even with no keys: the
    /// field is what "warm" means, so an empty baseline that skipped the
    /// write would leave the next drain cold and make it baseline again,
    /// silently swallowing whatever arrived in between (PR #385 review,
    /// blocking finding). Returns whether the file was written.
    pub fn baseline<I, S>(&self, keys: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let snap = StateSnapshot {
            seen_signals: keys.into_iter().map(Into::into).collect(),
            baselined: true,
            ..Default::default()
        };
        self.write_merged(&snap, true)
    }

    /// Record the attend mod version the session's mod reported. Writes
    /// only when it differs from the recorded one, so the 30-second beat
    /// costs a read. Returns whether the file now says `version`.
    pub fn record_mod_version(&self, version: &str) -> bool {
        if self.load().is_some_and(|s| s.mod_version.as_deref() == Some(version)) {
            return true;
        }
        let snap = StateSnapshot { mod_version: Some(version.to_string()), ..Default::default() };
        self.write_merged(&snap, true)
    }

    /// Record that the stale-mod notice announced `installed` to this
    /// session. Returns whether the file now says so.
    pub fn mark_mod_stale_noted(&self, installed: &str) -> bool {
        let snap = StateSnapshot { mod_stale_noted: Some(installed.to_string()), ..Default::default() };
        self.write_merged(&snap, true)
    }

    /// Make the session cold again: clear `baselined` and keep the seen-set,
    /// so the next conduit applies the cold-start rule (`cold_start`) to
    /// what arrived since. A session that turns listening back on after a
    /// stretch of not listening gets its addressed mail, not the whole
    /// backlog of the rooms it kept. Returns whether the file now says cold;
    /// no file is cold already.
    pub fn reopen_cold_start(&self) -> bool {
        let Some(path) = self.state_path() else { return false };
        let _lock = LockGuard::acquire(&path.with_extension("state.lock"));
        let Ok(content) = fs::read_to_string(&path) else { return true };
        let mut snap = StateSnapshot::deserialize(&content);
        if !snap.baselined {
            return true;
        }
        snap.baselined = false;
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, snap.serialize()).is_ok() && fs::rename(&tmp, &path).is_ok()
    }

    /// Shared read-union-prune-write cycle under the advisory lock.
    /// `fields_from_disk` selects which side's non-seen fields survive;
    /// `baselined` survives from either. Returns whether the file was
    /// written.
    fn write_merged(&self, mem: &StateSnapshot, fields_from_disk: bool) -> bool {
        let path = match self.state_path() {
            Some(p) => p,
            None => return false,
        };
        fs::create_dir_all(&self.state_dir).ok();

        let _lock = LockGuard::acquire(&path.with_extension("state.lock"));

        let disk = fs::read_to_string(&path)
            .ok()
            .map(|c| StateSnapshot::deserialize(&c))
            .unwrap_or_default();

        let mut merged = StateSnapshot {
            seen_signals: HashSet::new(),
            baselined: disk.baselined || mem.baselined,
            // The mod's fields have writers of their own (the beat and the
            // drain), so a sensor checkpoint keeps what the disk holds.
            mod_version: mem.mod_version.clone().or_else(|| disk.mod_version.clone()),
            mod_stale_noted: mem.mod_stale_noted.clone().or_else(|| disk.mod_stale_noted.clone()),
            ..if fields_from_disk {
                StateSnapshot {
                    disclosed_thresholds: disk.disclosed_thresholds.clone(),
                    context_pct: disk.context_pct,
                    git_branch: disk.git_branch.clone(),
                    git_head: disk.git_head.clone(),
                    sensor_memory: disk.sensor_memory.clone(),
                    ..Default::default()
                }
            } else {
                StateSnapshot {
                    disclosed_thresholds: mem.disclosed_thresholds.clone(),
                    context_pct: mem.context_pct,
                    git_branch: mem.git_branch.clone(),
                    git_head: mem.git_head.clone(),
                    sensor_memory: mem.sensor_memory.clone(),
                    ..Default::default()
                }
            }
        };

        // Union, then prune keys whose signal file is gone — a deleted
        // signal can never be re-delivered, so its mark is dead weight.
        // Pruning here (the single write path) keeps the file bounded by
        // the live ledger instead of growing for the session's lifetime.
        let existing = existing_signal_names(&self.signals_base);
        merged.seen_signals = disk
            .seen_signals
            .union(&mem.seen_signals)
            .filter(|k| existing.as_ref().is_none_or(|names| names.contains(k.as_str())))
            .cloned()
            .collect();

        // Per-writer tmp name: two writers that both fell through the
        // lock timeout must not interleave on one tmp file.
        let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp, merged.serialize()).is_ok() && fs::rename(&tmp, &path).is_ok()
    }

    /// Remove state file (on clean exit if desired).
    #[allow(dead_code)]
    pub fn clear(&self) {
        if let Some(path) = self.state_path() {
            fs::remove_file(&path).ok();
        }
    }
}

/// Read-only consult: the seen-set another session has recorded.
/// `None` when that session has no state file (never checkpointed).
/// This is `/purge`'s seam (ADR-170 tightening, co-shipped with the
/// drain per ADR-172 Decision 5): a live session's unconsumed message
/// must survive a purge.
pub fn seen_keys_for(session_id: &str) -> Option<HashSet<String>> {
    seen_keys_for_in(&attend_presence::cache::state_dir(), session_id)
}

/// Test seam for [`seen_keys_for`].
pub fn seen_keys_for_in(state_dir: &Path, session_id: &str) -> Option<HashSet<String>> {
    let content = fs::read_to_string(state_dir.join(format!("{session_id}.state"))).ok()?;
    Some(StateSnapshot::deserialize(&content).seen_signals)
}

/// Advisory create-new lock file with stale-steal. Best-effort by
/// design: if the lock can't be won inside LOCK_WAIT the writer
/// proceeds anyway — the failure mode is a duplicate notification,
/// which at-least-once delivery tolerates; a stuck turn boundary
/// would not be.
struct LockGuard {
    path: Option<PathBuf>,
}

impl LockGuard {
    fn acquire(path: &Path) -> Self {
        let deadline = std::time::Instant::now() + LOCK_WAIT;
        loop {
            match fs::OpenOptions::new().write(true).create_new(true).open(path) {
                Ok(_) => return Self { path: Some(path.to_path_buf()) },
                Err(_) => {
                    // Steal locks left by a crashed writer — by RENAME,
                    // not remove: two stealers both removing and then
                    // both creating would double-grant. Rename is the
                    // arbiter (exactly one succeeds); both then race
                    // create_new fairly on the next iteration.
                    let stale = fs::metadata(path)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > LOCK_STALE);
                    if stale {
                        let grave = path.with_extension(
                            format!("lock.stale.{}", std::process::id()),
                        );
                        if fs::rename(path, &grave).is_ok() {
                            fs::remove_file(&grave).ok();
                        }
                        continue;
                    }
                    if std::time::Instant::now() >= deadline {
                        return Self { path: None };
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        if let Some(ref p) = self.path {
            fs::remove_file(p).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "attend-state-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Each sensor's session memory round-trips through the file, comes
    /// from the sensor loop's checkpoint, and survives the drain's writes.
    #[test]
    fn sensor_memory_round_trips_and_survives_the_drain() {
        let dir = temp_dir("sensor-memory");
        let store = StateStore::new_in(dir.join("state"), Some("s1".into()));
        let memo = r#"{"held":{"behind":{"test":"ab","seen":{"$":true}}},"spent":["behind"]}"#;
        let snap = StateSnapshot { sensor_memory: [("ways-update".to_string(), memo.to_string())].into(), ..Default::default() };
        store.checkpoint(&snap);
        assert_eq!(store.load().unwrap().sensor_memory, [("ways-update".to_string(), memo.to_string())].into());
        store.mark_seen(["a.signal"]);
        assert!(store.baseline(["b.signal"]));
        assert_eq!(store.load().unwrap().sensor_memory, [("ways-update".to_string(), memo.to_string())].into(), "the drain's writes keep it");
        store.checkpoint(&StateSnapshot::default());
        assert!(store.load().unwrap().sensor_memory.is_empty(), "the sensor loop is its writer, so its checkpoint replaces it");
        let _ = fs::remove_dir_all(&dir);
    }

    /// The mod's version and the stale-note flag survive every other write
    /// to the file, and neither write disturbs the seen-set.
    #[test]
    fn mod_fields_persist_across_other_writes() {
        let dir = temp_dir("mod-fields");
        let store = StateStore::new_in(dir.join("state"), Some("s1".into()));
        assert!(store.record_mod_version("0.27.1"));
        assert!(store.mark_mod_stale_noted("0.28.0"));
        store.mark_seen(["a.signal"]);
        store.checkpoint(&StateSnapshot::default());
        let snap = store.load().unwrap();
        assert_eq!(snap.mod_version.as_deref(), Some("0.27.1"));
        assert_eq!(snap.mod_stale_noted.as_deref(), Some("0.28.0"));
        assert!(store.mark_mod_stale_noted("0.29.0"));
        assert_eq!(store.load().unwrap().mod_stale_noted.as_deref(), Some("0.29.0"), "a later announcement replaces the earlier");
        assert!(!snap.baselined, "recording a mod version does not warm the session");
        assert!(store.record_mod_version("0.28.0"));
        assert_eq!(store.load().unwrap().mod_version.as_deref(), Some("0.28.0"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Golden wire-format round-trip: the drain, the sensor loop, and
    /// purge's consult all parse this exact shape — a format change
    /// must be a deliberate, versioned decision, not a refactor side
    /// effect.
    #[test]
    fn golden_wire_format_round_trip() {
        let mut snap = StateSnapshot {
            disclosed_thresholds: vec![40, 50],
            context_pct: Some(31.2),
            git_branch: Some("main".into()),
            git_head: Some("abc1234".into()),
            ..Default::default()
        };
        snap.seen_signals.insert("abc-123.signal".into());

        let text = snap.serialize();
        assert!(text.contains("seen_signal: abc-123.signal"));
        assert!(text.contains("disclosed_thresholds: 40,50"));
        assert!(text.contains("context_pct: 31.2"));
        assert!(!text.contains("reply_hint_shown"), "no reply hint is written");
        assert!(text.contains("git_branch: main"));
        assert!(text.contains("git_head: abc1234"));

        let back = StateSnapshot::deserialize(&text);
        assert_eq!(back.seen_signals, snap.seen_signals);
        assert_eq!(back.disclosed_thresholds, snap.disclosed_thresholds);
        assert_eq!(back.context_pct, snap.context_pct);
        assert_eq!(back.git_branch, snap.git_branch);
        assert_eq!(back.git_head, snap.git_head);
    }

    /// A state file an older attend wrote holds a `reply_hint_shown` line,
    /// from the peers sensor's message scanning that #1316 removed. It is
    /// skipped, and the lines around it still read.
    #[test]
    fn an_old_reply_hint_line_is_skipped() {
        let back = StateSnapshot::deserialize("seen_signal: a.signal\nreply_hint_shown: true\ncontext_pct: 31.2\nbaselined: true\n");
        assert!(back.seen_signals.contains("a.signal"));
        assert_eq!(back.context_pct, Some(31.2));
        assert!(back.baselined);
        assert!(!back.serialize().contains("reply_hint_shown"), "the next write drops it");
    }

    /// ADR-172 Decision 3: a sensor checkpoint whose in-memory set
    /// predates a drain mark must not erase that mark.
    #[test]
    fn checkpoint_unions_with_drain_marks_on_disk() {
        let dir = temp_dir("union");
        let sig_dir = dir.join("signals");
        fs::create_dir_all(&sig_dir).unwrap();
        // Both signal files exist, so pruning keeps them.
        fs::write(sig_dir.join("drained.signal"), "x").unwrap();
        fs::write(sig_dir.join("sensor.signal"), "x").unwrap();
        let drained_key = "drained.signal".to_string();
        let sensor_key = "sensor.signal".to_string();

        let store = StateStore::new_in(dir.clone(), Some("s1".into())).with_signals_base(dir.clone());
        // Drain marks a message the sensor has never seen.
        store.mark_seen([drained_key.clone()]);
        // Sensor checkpoints a snapshot that lacks the drain's mark.
        let mut mem = StateSnapshot::default();
        mem.seen_signals.insert(sensor_key.clone());
        store.checkpoint(&mem);

        let after = store.load().unwrap();
        assert!(after.seen_signals.contains(&drained_key),
            "sensor checkpoint erased the drain's consumption mark");
        assert!(after.seen_signals.contains(&sensor_key));
        fs::remove_dir_all(&dir).ok();
    }

    /// mark_seen must not clobber sensor-owned fields.
    #[test]
    fn mark_seen_preserves_disk_fields() {
        let dir = temp_dir("fields");
        let sig_dir = dir.join("signals");
        fs::create_dir_all(&sig_dir).unwrap();
        fs::write(sig_dir.join("a.signal"), "x").unwrap();
        let key = "a.signal".to_string();

        let store = StateStore::new_in(dir.clone(), Some("s2".into())).with_signals_base(dir.clone());
        let mem = StateSnapshot {
            disclosed_thresholds: vec![40],
            context_pct: Some(12.0),
            ..Default::default()
        };
        store.checkpoint(&mem);

        store.mark_seen([key.clone()]);
        let after = store.load().unwrap();
        assert_eq!(after.disclosed_thresholds, vec![40]);
        assert_eq!(after.context_pct, Some(12.0));
        assert!(after.seen_signals.contains(&key));
        fs::remove_dir_all(&dir).ok();
    }

    /// Keys whose signal file is gone are pruned at write time; keys
    /// whose file still exists survive.
    #[test]
    fn write_prunes_keys_for_deleted_signals() {
        let dir = temp_dir("prune");
        let sig_dir = dir.join("signals");
        fs::create_dir_all(&sig_dir).unwrap();
        fs::write(sig_dir.join("live.signal"), "x").unwrap();
        let live_key = "live.signal".to_string();
        let dead_key = "gone.signal".to_string();

        let store = StateStore::new_in(dir.clone(), Some("s3".into())).with_signals_base(dir.clone());
        store.mark_seen([live_key.clone(), dead_key.clone()]);
        // dead_key's file never existed → pruned on the next write.
        store.mark_seen([live_key.clone()]);

        let after = store.load().unwrap();
        assert!(after.seen_signals.contains(&live_key));
        assert!(!after.seen_signals.contains(&dead_key),
            "mark for a deleted signal should be pruned");
        fs::remove_dir_all(&dir).ok();
    }

    /// "No session, no persistence": a store with no id never writes.
    #[test]
    fn no_session_id_never_writes() {
        let dir = temp_dir("noid");
        let store = StateStore::new_in(dir.clone(), None);
        store.mark_seen(["x:y.signal".to_string()]);
        store.checkpoint(&StateSnapshot::default());
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn seen_keys_for_reads_other_sessions() {
        let dir = temp_dir("consult");
        let sig_dir = dir.join("signals");
        fs::create_dir_all(&sig_dir).unwrap();
        fs::write(sig_dir.join("m.signal"), "x").unwrap();
        let key = "m.signal".to_string();

        let store = StateStore::new_in(dir.clone(), Some("peer-1".into())).with_signals_base(dir.clone());
        store.mark_seen([key.clone()]);

        let seen = seen_keys_for_in(&dir, "peer-1").unwrap();
        assert!(seen.contains(&key));
        assert!(seen_keys_for_in(&dir, "peer-2").is_none());
        fs::remove_dir_all(&dir).ok();
    }
}
