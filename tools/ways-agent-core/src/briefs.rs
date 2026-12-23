// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Kept briefs: one local record for each continuance call, so a replay or
//! an eval can read back what the judge read and what it answered.
//!
//! `ways judge continuance` leaves a [`Brief`] for each call in
//! [`continuance_dir`], one JSON file per call. A record holds the handoff
//! as the verb read it, the conditions, the prompt, and the [`Outcome`].
//! [`Brief::render`] turns the handoff and the conditions back into the
//! prompt.
//!
//! On the claude-code engine one call takes two runs of the verb: the job
//! step keeps a record that is pending, and the `--parse` step answers it
//! ([`Store::answer`]). The caller hands the second run no id of the first,
//! so the session id and the time join them: a session judges one boundary
//! at a time, and a job's answer comes soon after its deadline or not at
//! all. Where that leaves more than one record, or none, the answer is kept
//! as a record of its own and never guessed onto one.
//!
//! The folder and the files are the user's alone (0700 and 0600), since a
//! handoff can hold sensitive text. A record is written to a dot-file in the
//! folder and renamed into place, so a reader sees a whole record or none.
//! Each write also prunes the folder to its [`Retention`]. Nothing here
//! takes a lock or waits.
//!
//! References:
//! - ADR-418 §10: the brief the continuance judge reads.
//! - ADR-418 §14: on the Claude Code engine the call is `$.model.complete`.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::continuance::{self, Conditions, Verdict};
use crate::cost::Usage;
use crate::profile::Provider;

/// The record's schema version. A removed field, or a change to what one
/// means, takes a new version; an added optional field does not.
pub const SCHEMA: u32 = 1;

/// How long a record is kept, in days: a release or two of judge changes to
/// replay against. An older handoff is sensitive text kept for no use.
pub const MAX_AGE_DAYS: u64 = 90;

/// The most records kept.
pub const MAX_RECORDS: usize = 2_000;

/// The most bytes the records take together. A handoff has no size limit of
/// its own, so the count alone would not bound the folder.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// How long past its job's deadline a pending record still takes an answer:
/// the caller's two process starts and the model call's own overrun.
const ANSWER_GRACE_SECS: u64 = 60;

/// How far ahead of the clock a record may be dated and still count as new:
/// the small step a time service takes. One dated further ahead is from
/// before the clock was set back, and its age is unknown until the clock
/// catches up: it takes no answer, and goes first when a cap is exceeded.
const AHEAD_SECS: u64 = 60;

/// How old a dot-file is before it counts as left by a write that died.
const LEFTOVER_SECS: u64 = 3_600;

const NANOS_PER_SEC: u128 = 1_000_000_000;

/// What a pending record's name carries before the session.
const PENDING: &str = "-pending";

/// Where the continuance records live:
/// `$XDG_STATE_HOME/agent-ways/briefs/continuance`.
pub fn continuance_dir() -> PathBuf {
    ways_core::paths::state_root().join("briefs").join("continuance")
}

/// What became of the call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Outcome {
    /// The job went to the caller, and no answer has come back.
    Pending,
    /// The judge answered with the closed verdict.
    Verdict { verdict: Verdict },
    /// No verdict, and why. The caller takes it as doubt.
    Fallback { reason: String },
}

/// One continuance call. A field the call did not have is `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brief {
    pub schema: u32,
    /// When the call began, `YYYY-MM-DDThh:mm:ssZ`.
    pub ts: String,
    pub session: String,
    /// The verb's working directory.
    pub project: String,
    /// The ways version and build that judged.
    pub ways_version: String,
    /// The `wrap=<id>` on the handoff's first line.
    pub wrap_id: Option<String>,
    /// `None` when the session resolved no engine.
    pub engine: Option<String>,
    pub provider: Option<Provider>,
    pub model: Option<String>,
    /// The call's deadline in milliseconds.
    pub timeout_ms: Option<u64>,
    /// The handoff as read. `None` when it could not be read, and on an
    /// answer kept with no job to join.
    pub handoff: Option<String>,
    /// The [`Conditions`] as the verb parsed them, the focus included. Kept
    /// as JSON, so a record from before a condition was added still reads.
    pub conditions: Option<Value>,
    pub system: Option<String>,
    /// The user message, rendered from the handoff and the conditions.
    pub prompt: Option<String>,
    pub outcome: Outcome,
    pub usage: Option<Usage>,
}

impl Brief {
    /// A pending record that begins now, with nothing read yet.
    pub fn new(session: &str, project: &str, ways_version: &str) -> Brief {
        Brief {
            schema: SCHEMA,
            ts: agent_fmt::when::now_utc_iso(),
            session: session.to_string(),
            project: project.to_string(),
            ways_version: ways_version.to_string(),
            wrap_id: None,
            engine: None,
            provider: None,
            model: None,
            timeout_ms: None,
            handoff: None,
            conditions: None,
            system: None,
            prompt: None,
            outcome: Outcome::Pending,
            usage: None,
        }
    }

    /// Fills in what the judge reads: the handoff with its wrap id, the
    /// conditions, the system text and the prompt.
    pub fn set_read(&mut self, handoff: &str, conditions: &Conditions) {
        self.wrap_id = ways_core::handoff::wrap_id_of(handoff).map(str::to_string);
        self.handoff = Some(handoff.to_string());
        self.conditions = serde_json::to_value(conditions).ok();
        self.system = Some(continuance::SYSTEM.to_string());
        self.prompt = Some(continuance::render_prompt(handoff, conditions));
    }

    /// The prompt this build renders from the record's handoff and
    /// conditions. It equals [`Brief::prompt`] unless the prompt's wording
    /// has changed since. `None` when the record has no handoff, or
    /// conditions this build does not read.
    pub fn render(&self) -> Option<String> {
        let conditions = serde_json::from_value(self.conditions.clone()?).ok()?;
        Some(continuance::render_prompt(self.handoff.as_deref()?, &conditions))
    }
}

/// How much the store keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub max_age_secs: u64,
    pub max_records: usize,
    pub max_bytes: u64,
}

impl Default for Retention {
    fn default() -> Retention {
        Retention { max_age_secs: MAX_AGE_DAYS * 86_400, max_records: MAX_RECORDS, max_bytes: MAX_BYTES }
    }
}

/// A folder of records named `<nanoseconds>-<pid>-<seq>_<session>.json`, with
/// `-pending` before the `_` until a job is answered. The name sorts by when
/// the record was first written and says whose it is without opening it.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    retention: Retention,
}

impl Store {
    /// The continuance records under the state root.
    pub fn continuance() -> Store {
        Store::at(continuance_dir())
    }

    /// A store in `dir`, with the default retention.
    pub fn at(dir: impl Into<PathBuf>) -> Store {
        Store { dir: dir.into(), retention: Retention::default() }
    }

    pub fn with_retention(self, retention: Retention) -> Store {
        Store { retention, ..self }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Keeps `brief` as a new record, prunes, and returns its path.
    pub fn keep(&self, brief: &Brief) -> io::Result<PathBuf> {
        let name = record_name(&brief.session, brief.outcome == Outcome::Pending)?;
        let staged = self.stage(brief)?;
        self.place(&staged, &name)?;
        self.prune(now_nanos(), &name);
        Ok(self.dir.join(name))
    }

    /// Keeps the answer to a job: its outcome and usage go into the
    /// session's pending record, when exactly one still waits for an answer.
    /// Otherwise the answer is a record of its own. Prunes, and returns the
    /// path of the record that holds the answer. An answer that cannot be
    /// written leaves the pending record as it was.
    pub fn answer(&self, answer: Brief) -> io::Result<PathBuf> {
        let mut waiting = self.waiting(&answer.session, now_nanos())?;
        let (Some((pending, brief)), true) = (waiting.pop(), waiting.is_empty()) else {
            return self.keep(&answer);
        };
        let name = pending.replacen(PENDING, "", 1);
        // Written before the claim, so no claimed record waits on a write.
        let staged = self.stage(&Brief { outcome: answer.outcome.clone(), usage: answer.usage.clone(), ..brief })?;
        // The rename is the claim: of two answers to one job, one moves the
        // file, and the other is kept on its own.
        if std::fs::rename(self.dir.join(&pending), self.dir.join(&name)).is_err() {
            let _ = std::fs::remove_file(&staged);
            return self.keep(&answer);
        }
        self.place(&staged, &name)?;
        self.prune(now_nanos(), &name);
        Ok(self.dir.join(name))
    }

    /// The records' paths, oldest first. A missing folder has none.
    pub fn records(&self) -> io::Result<Vec<PathBuf>> {
        Ok(self.names()?.into_iter().map(|n| self.dir.join(n)).collect())
    }

    /// The session's pending records whose job can still be answered at
    /// `now`, with their names, oldest first.
    fn waiting(&self, session: &str, now: u128) -> io::Result<Vec<(String, Brief)>> {
        let waits = |b: &Brief| u128::from(b.timeout_ms.unwrap_or(0) / 1000 + ANSWER_GRACE_SECS) * NANOS_PER_SEC;
        Ok(self
            .names()?
            .into_iter()
            .filter(|n| n.split_once('_').is_some_and(|(head, whose)| head.ends_with(PENDING) && whose.strip_suffix(".json") == Some(session)))
            .filter_map(|n| read(&self.dir.join(&n)).ok().map(|b| (n, b)))
            .filter(|(n, b)| written_at(n).is_some_and(|t| !is_ahead(t, now) && now.saturating_sub(t) <= waits(b)))
            .collect())
    }

    /// Removes the records past the retention at `now`, in nanoseconds since
    /// the epoch: those too old, then past the count or the bytes the ones
    /// dated ahead ([`AHEAD_SECS`]) and after them the oldest. `written`, the
    /// record just written, stays whatever its size or its date. Dot-files a
    /// dead write left go too. A file that cannot be removed is left for the
    /// next write.
    fn prune(&self, now: u128, written: &str) {
        let expired = |name: &str, secs: u64| written_at(name).is_some_and(|t| now.saturating_sub(t) > u128::from(secs) * NANOS_PER_SEC);
        for entry in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.to_str().and_then(|n| n.strip_prefix('.')).is_some_and(|n| expired(n, LEFTOVER_SECS)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let size = |name: &str| std::fs::metadata(self.dir.join(name)).map_or(0, |m| m.len());
        let (mut count, mut bytes) = (1, size(written));
        let mut names = self.names().unwrap_or_default();
        // First to go first: those dated ahead, then by age.
        names.sort_by_key(|n| !written_at(n).is_some_and(|t| is_ahead(t, now)));
        for name in names.iter().rev().filter(|n| *n != written) {
            let mut gone = expired(name, self.retention.max_age_secs);
            if !gone {
                count += 1;
                bytes += size(name);
                gone = count > self.retention.max_records || bytes > self.retention.max_bytes;
            }
            if gone {
                let _ = std::fs::remove_file(self.dir.join(name));
            }
        }
    }

    /// The names of the records in the folder, oldest first.
    fn names(&self) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".json") && written_at(n).is_some())
            .collect();
        names.sort_unstable();
        Ok(names)
    }

    /// Writes `brief` whole to a dot-file of its own in the folder, 0600 from
    /// its creation, for [`Store::place`] to name. Returns its path.
    fn stage(&self, brief: &Brief) -> io::Result<PathBuf> {
        ways_core::handoff::create_private(&self.dir)?;
        let body = serde_json::to_vec_pretty(brief)?;
        let staged = self.dir.join(format!(".{}.tmp", stamp()));
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        if let Err(e) = open.open(&staged).and_then(|mut f| f.write_all(&body)) {
            let _ = std::fs::remove_file(&staged);
            return Err(e);
        }
        Ok(staged)
    }

    /// Renames the dot-file `staged` to the record `name`.
    fn place(&self, staged: &Path, name: &str) -> io::Result<()> {
        std::fs::rename(staged, self.dir.join(name)).inspect_err(|_| {
            let _ = std::fs::remove_file(staged);
        })
    }
}

/// Reads one record.
pub fn read(path: &Path) -> io::Result<Brief> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos())
}

/// Whether a record written at `t` is dated ahead of `now`, past
/// [`AHEAD_SECS`].
fn is_ahead(t: u128, now: u128) -> bool {
    t > now + u128::from(AHEAD_SECS) * NANOS_PER_SEC
}

/// `<nanoseconds>-<pid>-<seq>`: sorts by time, unique across processes.
fn stamp() -> String {
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{:020}-{}-{seq}", now_nanos(), std::process::id())
}

/// A new record's name. A session id that is not plain could name a path
/// outside the folder, so it is refused.
fn record_name(session: &str, pending: bool) -> io::Result<String> {
    if !crate::engine::is_plain_session_id(session) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a session id: {session:?}")));
    }
    let pending = if pending { PENDING } else { "" };
    Ok(format!("{}{pending}_{session}.json", stamp()))
}

/// When the record `name` was first written, in nanoseconds since the epoch.
fn written_at(name: &str) -> Option<u128> {
    let (digits, _) = name.split_once('-')?;
    (digits.len() == 20).then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::continuance::{Decision, Sufficiency};

    const HANDOFF: &str = "2026-12-08 90772d0a wrap=wrap-0007\nContinue the judge.\nDO NEXT: keep the brief\n";
    const DAY: u64 = 86_400;

    /// A store in a folder of its own under the temp dir, removed on drop.
    struct Fx(PathBuf);

    impl Fx {
        fn new(tag: &str) -> Fx {
            let dir = std::env::temp_dir().join(format!("ways-briefs-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Fx(dir)
        }

        fn store(&self) -> Store {
            Store::at(self.0.join("briefs/continuance"))
        }

        /// Plants `brief` as if it was written `secs` ago, with no prune.
        fn aged(&self, brief: &Brief, secs: u64) -> PathBuf {
            self.dated(brief, now_nanos() - u128::from(secs) * NANOS_PER_SEC)
        }

        /// Plants `brief` as if it was written `secs` from now, as a clock
        /// set back since leaves it.
        fn ahead(&self, brief: &Brief, secs: u64) -> PathBuf {
            self.dated(brief, now_nanos() + u128::from(secs) * NANOS_PER_SEC)
        }

        fn dated(&self, brief: &Brief, at: u128) -> PathBuf {
            let name = record_name(&brief.session, brief.outcome == Outcome::Pending).unwrap();
            let path = self.store().dir().join(format!("{at:020}{}", &name[20..]));
            std::fs::create_dir_all(self.store().dir()).unwrap();
            std::fs::write(&path, serde_json::to_vec(brief).unwrap()).unwrap();
            path
        }
    }

    impl Drop for Fx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn conditions() -> Conditions {
        serde_json::from_str(include_str!("../../judge-core/tests/fixtures/conditions.json")).unwrap()
    }

    fn pending(session: &str) -> Brief {
        let mut b = Brief::new(session, "/p", "1.0.0 (test)");
        b.set_read(HANDOFF, &conditions());
        (b.engine, b.provider, b.model) = (Some("claude-code".into()), Some(Provider::ClaudeCode), Some("claude-haiku-5-5".into()));
        b.timeout_ms = Some(30_000);
        b
    }

    fn answer(session: &str) -> Brief {
        let verdict = Verdict { verdict: Decision::Compact, handoff: Sufficiency::Sufficient, reason: "work remains".into(), turns_left: 4, next_step: "keep the brief".into() };
        let mut b = Brief::new(session, "/p", "1.0.0 (test)");
        b.outcome = Outcome::Verdict { verdict };
        b.usage = Some(Usage { input_tokens: 10, output_tokens: 2, ..Default::default() });
        b
    }

    /// The store's records, oldest first.
    fn all(store: &Store) -> Vec<Brief> {
        store.records().unwrap().iter().map(|p| read(p).unwrap()).collect()
    }

    #[test]
    fn a_record_reads_back_whole_and_renders_the_prompt() {
        let fx = Fx::new("roundtrip");
        // A price with every digit a float has.
        let mut b = pending("s1");
        let c = Conditions { price_per_ping_usd: continuance::Measured::Known(0.39427020962578635), ..conditions() };
        b.set_read(HANDOFF, &c);
        let path = fx.store().keep(&b).unwrap();
        assert_eq!(fx.store().records().unwrap(), std::slice::from_ref(&path));
        let kept = read(&path).unwrap();
        assert_eq!(kept, b);
        assert_eq!((kept.wrap_id.as_deref(), kept.handoff.as_deref()), (Some("wrap-0007"), Some(HANDOFF)));
        assert_eq!(kept.render(), Some(continuance::render_prompt(HANDOFF, &c)));
        assert_eq!(kept.render(), kept.prompt);
        assert_eq!(answer("s1").render(), None);
    }

    #[cfg(unix)]
    #[test]
    fn an_open_folder_is_made_private() {
        use std::os::unix::fs::PermissionsExt;
        let fx = Fx::new("loose");
        let dir = fx.store().dir().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        fx.store().keep(&pending("s1")).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[test]
    fn an_answer_joins_its_own_sessions_pending_record() {
        let fx = Fx::new("join");
        let store = fx.store();
        store.keep(&pending("s2")).unwrap();
        store.keep(&pending("s1")).unwrap();
        // A session id may hold the words the names use.
        store.keep(&pending("s1-pending_s1")).unwrap();
        let got = read(&store.answer(answer("s1")).unwrap()).unwrap();
        assert_eq!((got.handoff.as_deref(), &got.outcome, &got.usage), (Some(HANDOFF), &answer("s1").outcome, &answer("s1").usage));
        assert_eq!((got.engine.as_deref(), got.session.as_str()), (Some("claude-code"), "s1"));
        let outcomes: Vec<_> = all(&store).into_iter().map(|b| (b.session, b.outcome == Outcome::Pending)).collect();
        assert_eq!(outcomes, [("s2".into(), true), ("s1".into(), false), ("s1-pending_s1".into(), true)]);
        // The job is answered, so a second answer is a record of its own.
        store.answer(answer("s1")).unwrap();
        assert_eq!(all(&store).last().unwrap().handoff, None);
        assert_eq!(all(&store).len(), 4);
    }

    #[test]
    fn an_answer_never_joins_a_job_whose_time_is_past() {
        let fx = Fx::new("stale");
        let store = fx.store();
        // The answer to this job never came.
        let stale = fx.aged(&pending("s1"), 30 + ANSWER_GRACE_SECS + 1);
        // The next job's record could not be written: its answer stands alone.
        store.answer(answer("s1")).unwrap();
        assert_eq!(read(&stale).unwrap().outcome, Outcome::Pending);
        assert_eq!(all(&store).iter().map(|b| b.handoff.is_some()).collect::<Vec<_>>(), [true, false]);
        // A job written now is the one the next answer joins.
        let now = store.keep(&pending("s1")).unwrap();
        let joined = store.answer(answer("s1")).unwrap();
        assert_eq!(joined.to_str().unwrap(), now.to_str().unwrap().replace(PENDING, ""));
        assert_eq!(read(&stale).unwrap().outcome, Outcome::Pending);
    }

    #[test]
    fn with_two_jobs_waiting_in_one_session_an_answer_joins_neither() {
        let fx = Fx::new("ambiguous");
        let store = fx.store();
        store.keep(&pending("s1")).unwrap();
        store.keep(&pending("s1")).unwrap();
        store.answer(answer("s1")).unwrap();
        let kept: Vec<_> = all(&store).into_iter().map(|b| (b.handoff.is_some(), b.outcome == Outcome::Pending)).collect();
        assert_eq!(kept, [(true, true), (true, true), (false, false)]);
    }

    #[test]
    fn of_many_answers_to_one_job_one_joins_and_none_is_lost() {
        let fx = Fx::new("race");
        for round in 0..20 {
            let store = Store::at(fx.0.join(round.to_string()));
            store.keep(&pending("s1")).unwrap();
            let ready = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        ready.wait();
                        store.answer(answer("s1")).unwrap();
                    });
                }
            });
            let kept = all(&store);
            assert_eq!(kept.len(), 8, "round {round}");
            assert_eq!(kept.iter().filter(|b| b.handoff.is_some()).count(), 1, "round {round}");
            assert!(kept.iter().all(|b| b.outcome != Outcome::Pending), "round {round}");
        }
    }

    #[test]
    fn a_session_id_that_names_a_path_is_refused() {
        let fx = Fx::new("plain");
        assert_eq!(fx.store().keep(&pending("../x")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(!fx.0.exists());
    }

    #[test]
    fn a_write_drops_records_past_the_age_and_leftover_dot_files() {
        let fx = Fx::new("age");
        let store = fx.store();
        fx.aged(&answer("s1"), (MAX_AGE_DAYS + 1) * DAY);
        let young = fx.aged(&answer("s1"), (MAX_AGE_DAYS - 1) * DAY);
        let at = |secs: u64| now_nanos() - u128::from(secs) * NANOS_PER_SEC;
        let dead = store.dir().join(format!(".{:020}-1-0_s1.json.tmp", at(LEFTOVER_SECS + 1)));
        let live = store.dir().join(format!(".{:020}-1-1_s1.json.tmp", at(1)));
        let other = store.dir().join("notes.txt");
        for p in [&dead, &live, &other] {
            std::fs::write(p, "").unwrap();
        }
        let new = store.keep(&answer("s1")).unwrap();
        assert_eq!(store.records().unwrap(), [young, new]);
        assert_eq!([dead, live, other].map(|p| p.exists()), [false, true, true]);
    }

    #[test]
    fn a_write_drops_the_oldest_past_the_count_or_the_bytes() {
        let fx = Fx::new("count");
        let store = fx.store();
        let kept: Vec<PathBuf> = (0..5).map(|_| store.keep(&answer("s1")).unwrap()).collect();
        let three = store.clone().with_retention(Retention { max_records: 3, ..Retention::default() });
        let new = three.keep(&answer("s1")).unwrap();
        assert_eq!(store.records().unwrap(), [kept[3].clone(), kept[4].clone(), new.clone()]);
        // Room for two records and part of a third.
        let size = std::fs::metadata(&new).unwrap().len();
        let small = store.clone().with_retention(Retention { max_bytes: size * 5 / 2, ..Retention::default() });
        let newer = small.keep(&answer("s1")).unwrap();
        assert_eq!(store.records().unwrap(), [new, newer]);
        // The newest record stays, whatever its size.
        let none = store.clone().with_retention(Retention { max_bytes: 1, ..Retention::default() });
        let last = none.keep(&answer("s1")).unwrap();
        assert_eq!(store.records().unwrap(), [last]);
    }

    #[test]
    fn a_clock_set_back_drops_nothing_while_the_store_is_under_its_caps() {
        let fx = Fx::new("ahead-under");
        let ahead: Vec<PathBuf> = (1..=3).map(|days| fx.ahead(&answer("s1"), days * DAY)).collect();
        let new = fx.store().keep(&answer("s1")).unwrap();
        assert_eq!(fx.store().records().unwrap(), [vec![new], ahead].concat());
    }

    #[test]
    fn past_the_cap_records_dated_ahead_go_first_and_the_one_just_written_stays() {
        let fx = Fx::new("ahead");
        let three = fx.store().with_retention(Retention { max_records: 3, ..Retention::default() });
        let old = fx.aged(&answer("s1"), 200);
        fx.ahead(&answer("s1"), DAY);
        let ahead = fx.ahead(&answer("s1"), 2 * DAY);
        let first = three.keep(&answer("s1")).unwrap();
        assert_eq!(three.records().unwrap(), [old.clone(), first.clone(), ahead]);
        let second = three.keep(&answer("s1")).unwrap();
        assert_eq!(three.records().unwrap(), [old, first, second]);
        // A small step back leaves the records of the last seconds. They
        // sort past the new one, which stays when the count is full.
        let near = fx.ahead(&answer("s1"), 5);
        let third = three.keep(&answer("s1")).unwrap();
        assert_eq!(three.records().unwrap()[1..], [third, near]);
        let one = fx.store().with_retention(Retention { max_records: 1, ..Retention::default() });
        let last = one.keep(&answer("s1")).unwrap();
        assert_eq!(one.records().unwrap(), [last]);
    }

    #[test]
    fn an_answer_never_joins_a_job_dated_ahead() {
        let fx = Fx::new("ahead-join");
        fx.ahead(&pending("s1"), DAY);
        let alone = read(&fx.store().answer(answer("s1")).unwrap()).unwrap();
        assert_eq!((alone.handoff, alone.outcome), (None, answer("s1").outcome));
        // The clock stepped back a little between the job and its answer.
        fx.ahead(&pending("s2"), 5);
        let joined = read(&fx.store().answer(answer("s2")).unwrap()).unwrap();
        assert_eq!(joined.handoff.as_deref(), Some(HANDOFF));
    }

    #[test]
    fn an_answer_that_joins_prunes_as_any_write_does() {
        let fx = Fx::new("join-prune");
        fx.aged(&answer("s1"), 300);
        let young = fx.aged(&answer("s1"), 200);
        fx.aged(&pending("s1"), 10);
        let two = fx.store().with_retention(Retention { max_records: 2, ..Retention::default() });
        let joined = two.answer(answer("s1")).unwrap();
        assert_eq!(two.records().unwrap(), [young, joined]);
    }
}
