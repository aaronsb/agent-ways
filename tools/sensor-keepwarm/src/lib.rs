// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Keepwarm: one wake per idle stretch, so the
//! session's prompt cache is read before its hour lapses instead of
//! rewritten after.
//!
//! The transcript is the clock and the scorecard. `ways context --json
//! --session <id>` hands the sensor the last assistant usage entries;
//! the newest one's timestamp is the idle clock, and the first entry
//! after a wake carries the verdict (a cache read with a small write
//! means the wake kept the cache; a write of a tenth or more of the read
//! means the cache was already gone).
//!
//! Two files under attend's cache dir, both keyed by session id:
//! - the arm file, written by `attend keepwarm on|off` and by the
//!   sensor's auto-arm after a paid cold write; read every poll
//! - the ledger, written by the sensor and read by `attend keepwarm
//!   status` for the card
//!
//! The pure decision lives in [`State::step`]. [`check_once`] runs it for
//! `attend keepwarm check`, which the attend mod polls, and carries the
//! state between calls in the ledger's cursor; it settles a step's outcome
//! through [`settle`].
//!
//! References:
//! - ADR-182: the wake, its clock, its verdict and arming.
//! - ADR-406 item 13: the mod polls the check.

pub mod background;
pub mod brief;
pub mod policy;
pub mod windows;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The main conversation's cache tier is one hour.
pub const TTL_SECS: u64 = 60 * 60;
/// The wake fires this far into an idle stretch: ten minutes of margin
/// for the poll interval, the governor, and the turn itself.
pub const PING_AFTER_SECS: u64 = 50 * 60;
/// A paid cold write arms this much of a window when none covers it.
pub const AUTO_WARM_SECS: u64 = 3 * 60 * 60;
/// `attend keepwarm on` with no window.
pub const DEFAULT_WINDOW_SECS: u64 = 6 * 60 * 60;
/// Below this context size a cold rewrite is cheap and the wake is not.
pub const BIG_TOKENS: u64 = 50_000;
/// A cold write is only scored against a prior context above this.
pub const MISS_FLOOR_TOKENS: u64 = 20_000;
/// The wake gate counts a cache lapsed this long before its tier's TTL: a
/// transcript line is written up to tens of seconds after the request
/// that refreshed the cache.
pub const GATE_MARGIN_SECS: u64 = 120;
/// The five-minute cache tier's TTL.
pub const TTL_5M_SECS: u64 = 5 * 60;
/// How long `ways context` may run before its reading counts as unknown.
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// The size of a fresh start from the handoff: the median context at the
/// first edit of 75 sessions that started from one, measured on 2026-11-27.
/// An armed exit with a sufficient handoff prices its purchase at this many
/// tokens written at the one-hour rate.
///
/// References:
/// - ADR-418 item 5 and its probe findings: the fresh start is 171k tokens.
pub const FRESH_START_TOKENS: u64 = 171_000;

// ── Prices ─────────────────────────────────────────────────────

/// Dollars per million tokens: cache read, 1-hour cache write, output.
///
/// Keepwarm prices two things with this table: a ping, which is one cache
/// read of the whole context, and a cold write of it, which is what a
/// lapsed cache costs on the next turn. The ratio of the two decides how
/// many pings are worth paying before a fresh start from the handoff is
/// cheaper.
///
/// These are the Claude API list prices as read on 2026-11-27, and they
/// go stale when prices change; the date says when they were last right.
/// The 1-hour write is twice the base input rate. A cache read is a tenth
/// of it on most models, a twentieth on Opus 5.5 and Sonnet 5.5, and a
/// fortieth on Fable 5.1 and Fable 5.2.
///
/// References:
/// - ADR-418: the stay-warm rule built on the read-to-write ratio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    pub read: f64,
    pub write_1h: f64,
    pub output: f64,
}

/// Longer family names first: a model id matches the first row it contains.
const PRICES: &[(&str, Price)] = &[
    ("fable-5-2", Price { read: 0.2, write_1h: 16.0, output: 40.0 }),
    ("fable-5-1", Price { read: 0.25, write_1h: 20.0, output: 50.0 }),
    ("fable-5", Price { read: 1.0, write_1h: 20.0, output: 50.0 }),
    ("opus-5-5", Price { read: 0.2, write_1h: 8.0, output: 20.0 }),
    ("opus-5", Price { read: 0.5, write_1h: 10.0, output: 25.0 }),
    ("opus-4", Price { read: 0.5, write_1h: 10.0, output: 25.0 }),
    ("sonnet-5-5", Price { read: 0.1, write_1h: 4.0, output: 10.0 }),
    ("sonnet-5", Price { read: 0.2, write_1h: 4.0, output: 10.0 }),
    ("sonnet", Price { read: 0.3, write_1h: 6.0, output: 15.0 }),
    // Haiku 5.5 at the <=100K-prompt rate card ($0.10/$0.50 per MTok input/output);
    // prompts over 100K bill at 5x, so this row understates a long main session.
    ("haiku-5", Price { read: 0.01, write_1h: 0.2, output: 0.5 }),
    ("haiku", Price { read: 0.1, write_1h: 2.0, output: 5.0 }),
];

pub fn price_of(model: &str) -> Option<Price> {
    let m = model.to_lowercase().replace(['.', ' '], "-");
    PRICES.iter().find(|(family, _)| m.contains(family)).map(|(_, p)| *p)
}

pub fn fmt_usd(usd: Option<f64>) -> String {
    match usd {
        None => "n/a".to_string(),
        Some(u) if u >= 100.0 => format!("${u:.0}"),
        Some(u) => format!("${u:.2}"),
    }
}

pub fn fmt_tok(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1e6)
    } else if n >= 1000 {
        format!("{}k", (n + 500) / 1000)
    } else {
        n.to_string()
    }
}

/// `6h00m`, `35m`, `2d 3h`.
pub fn fmt_duration(secs: u64) -> String {
    let total = (secs + 30) / 60;
    let h = total / 60;
    let m = total % 60;
    if h >= 48 {
        format!("{}d {}h", h / 24, h % 24)
    } else if h > 0 {
        format!("{h}h{m:02}m")
    } else {
        format!("{m}m")
    }
}

/// `6h`, `90m`, `2h30m` to seconds.
pub fn parse_duration(text: &str) -> Option<u64> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let (hours, rest) = match t.split_once('h') {
        Some((h, rest)) => (Some(h.parse::<u64>().ok()?), rest),
        None => (None, t),
    };
    let minutes = match rest {
        "" => None,
        r => Some(r.strip_suffix('m')?.parse::<u64>().ok()?),
    };
    if hours.is_none() && minutes.is_none() {
        return None;
    }
    Some(hours.unwrap_or(0) * 3600 + minutes.unwrap_or(0) * 60)
}

// ── Files ──────────────────────────────────────────────────────

/// Written by the CLI and by the sensor's auto-arm. A deadline of zero
/// is disarmed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArmFile {
    pub deadline: u64,
    pub armed_at: u64,
    pub window_secs: u64,
    /// Armed by the sensor after a paid cold write, not by the operator. The
    /// keepalive policy ignores such a window (ADR-414 item 5): it would
    /// otherwise wake the session past the count the operator set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Miss {
    pub at: u64,
    pub tokens: u64,
    pub usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PingRecord {
    pub at: u64,
    pub read: u64,
    pub write: u64,
    pub usd: Option<f64>,
    pub warm: bool,
}

/// Written by the sensor after every change, read by the status card.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub misses: Vec<Miss>,
    pub last_ping: Option<PingRecord>,
    pub stopped: Option<String>,
    pub pinged_at: Option<u64>,
    pub updated_at: u64,
    /// Where the last step left the clock, for [`check_once`] to resume
    /// from. The sensor writes it and does not read it: a restarted sensor
    /// baselines afresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
    /// The keepalive policy's count and marks (ADR-414 item 7). Absent in a
    /// ledger written before the policy, which reads as a fresh count.
    #[serde(default, skip_serializing_if = "policy::Policy::is_empty")]
    pub policy: policy::Policy,
}

/// The part of [`State`] a step reads back: the idle clock, the context
/// and model it last saw, and the deadline it last knew.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    pub last_seen_at: u64,
    pub ctx: u64,
    pub model: String,
    pub deadline: u64,
}

/// Holds `session_id`'s keepwarm files for one read-step-write: two
/// processes on one session id take turns, so a keepalive or a wrap is
/// never decided twice. Released when the value drops.
pub fn lock_session(dir: &Path, session_id: &str) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(format!("{session_id}.lock")))?;
    f.lock()?;
    Ok(f)
}

pub fn arm_path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{session_id}.arm.json"))
}

pub fn ledger_path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{session_id}.ledger.json"))
}

pub fn read_arm(dir: &Path, session_id: &str) -> Option<ArmFile> {
    let text = std::fs::read_to_string(arm_path(dir, session_id)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_arm(dir: &Path, session_id: &str, arm: &ArmFile) -> std::io::Result<()> {
    let text = serde_json::to_string(arm).map_err(std::io::Error::other)?;
    write_atomic(dir, &arm_path(dir, session_id), &text)
}

/// Write through a temp file and rename, so a reader never sees a torn file
/// and two writers never interleave bytes.
fn write_atomic(dir: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn read_ledger(dir: &Path, session_id: &str) -> Option<Ledger> {
    let text = std::fs::read_to_string(ledger_path(dir, session_id)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_ledger(dir: &Path, session_id: &str, ledger: &Ledger) -> std::io::Result<()> {
    let text = serde_json::to_string(ledger).map_err(std::io::Error::other)?;
    write_atomic(dir, &ledger_path(dir, session_id), &text)
}

// ── Reading ────────────────────────────────────────────────────

/// One assistant message's usage, from `ways context --json`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct UsageEntry {
    #[serde(default)]
    pub at_epoch: u64,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_creation: u64,
    #[serde(default)]
    pub output: u64,
    /// The cache tier this request wrote at, `1h` or `5m`.
    #[serde(default)]
    pub tier: String,
}

impl UsageEntry {
    /// The context the API saw on this request.
    pub fn context(&self) -> u64 {
        self.input + self.cache_read + self.cache_creation
    }

    /// How long the cache this request refreshed lives: five minutes on the
    /// `5m` tier, else the main conversation's hour.
    pub fn ttl_secs(&self) -> u64 {
        if self.tier == "5m" {
            TTL_5M_SECS
        } else {
            TTL_SECS
        }
    }
}

/// The slice of `ways context --json` the sensor reads.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Reading {
    #[serde(default)]
    pub tokens_used: u64,
    #[serde(default)]
    pub model: String,
    /// How `tokens_used` was had: `api` from the transcript's API usage, or
    /// an estimate (`bytes`) where the transcript holds none.
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub usage_tail: Vec<UsageEntry>,
}

impl Reading {
    pub fn last_at(&self) -> u64 {
        self.usage_tail.last().map(|u| u.at_epoch).unwrap_or(0)
    }
}

/// Whether the prompt cache has lapsed at `now` (ADR-406 item 2). The clock
/// is keepwarm's, the newest assistant turn in the transcript, against that
/// turn's own tier, less [`GATE_MARGIN_SECS`]. A reading that cannot be
/// had, or that holds no turn, counts as lapsed. The wake gate,
/// [`wake_gate_lapsed`], first sets apart a session with no turn yet.
pub fn cache_lapsed(reading: Option<&Reading>, now: u64) -> bool {
    match reading.and_then(|r| r.usage_tail.last()) {
        Some(last) if last.at_epoch > 0 => now.saturating_sub(last.at_epoch) >= last.ttl_secs().saturating_sub(GATE_MARGIN_SECS),
        _ => true,
    }
}

/// The wake gate's judgment on a session that has a transcript: its
/// [`Reading`], or `None` when `ways context` gave none. A session with no
/// assistant turn yet has no cache to lose, so it is wakeable: its reading
/// has no usage tail and a count that came from no API usage (`ways`
/// estimates one from the file's bytes, as for a transcript a local command
/// such as `/mcp` wrote before the first prompt). A missing reading leaves
/// its last activity unknown, which counts as lapsed, and a reading with a
/// turn is judged by [`cache_lapsed`].
pub fn wake_gate_lapsed(reading: Option<&Reading>, now: u64) -> bool {
    match reading {
        Some(r) if r.usage_tail.is_empty() && r.method != "api" => false,
        r => cache_lapsed(r, now),
    }
}

/// The wake gate on session `session_id`, read now. A session whose
/// transcript does not exist yet has had no turn, so it is wakeable;
/// otherwise [`wake_gate_lapsed`] judges its reading.
pub fn session_cache_lapsed(session_id: &str, working_dir: &str, now: u64) -> bool {
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR");
    if !has_transcript(config_dir.as_deref().map(Path::new), &claude_sessions::home_dir(), working_dir, session_id) {
        return false;
    }
    wake_gate_lapsed(read_context(session_id, working_dir).as_ref(), now)
}

/// Whether session `session_id` has a transcript under the config directory
/// Claude Code runs it in (`config_dir`, its `CLAUDE_CONFIG_DIR`) or under
/// `home`'s `.claude`. The project directory `working_dir` names is looked in
/// first; the scan of every project is the fallback.
fn has_transcript(config_dir: Option<&Path>, home: &Path, working_dir: &str, session_id: &str) -> bool {
    let configured = config_dir.filter(|d| !d.as_os_str().is_empty()).map(claude_sessions::ClaudeDir::at);
    configured
        .into_iter()
        .chain(std::iter::once(claude_sessions::ClaudeDir::at(home.join(".claude"))))
        .any(|dir| dir.find_transcript(Some(working_dir), session_id).is_some())
}

/// Run `ways context --json --session <id>` and parse it. `None` when it
/// fails, prints something else, or runs past [`READ_TIMEOUT`], in which
/// case it is killed: a hung `ways` never stalls the caller, and never
/// outlives it by more than the timeout.
pub fn read_context(session_id: &str, working_dir: &str) -> Option<Reading> {
    serde_json::from_slice(&context_json(session_id, working_dir, READ_TIMEOUT)?).ok()
}

/// The bytes `ways context --json --session <id>` printed from
/// `working_dir`, or `None` when it fails or runs past `timeout`, in which
/// case it is killed.
pub fn context_json(session_id: &str, working_dir: &str, timeout: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = spawn_probe(
        Command::new("ways")
            .args(["context", "--json", "--session", session_id])
            .current_dir(working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .ok()?;
    // Read on a thread, so a reading larger than the pipe's buffer cannot
    // hold the child open past the deadline.
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).ok().map(|_| out)
    });
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                child.kill().ok();
                child.wait().ok();
                return None;
            }
        }
    };
    let out = reader.join().ok()??;
    status.success().then_some(out)
}

/// Starts `cmd`, one spawn at a time across the process. On macOS std
/// makes a pipe with `pipe()` and sets close-on-exec on each end only
/// afterwards, so a child another thread spawns between the two inherits
/// both ends, and the pipe's reader then waits for that child's exit too.
/// `attend keepwarm brief` runs its probes side by side, and its git, gh
/// and `ways context` probes start through here, so each of their pipes is
/// close-on-exec before the next of those spawns begins. The
/// lock is held across each spawn only, never across the child's run or the
/// pause between tries.
///
/// A program that is busy is tried again a few times, for up to 80 ms: a file
/// written a moment ago refuses to exec with ETXTBSY while a forked child
/// elsewhere still holds its write handle.
///
/// References:
/// - #1410: a brief's probe lost to a pipe end leaked into a sibling.
pub fn spawn_probe(cmd: &mut Command) -> std::io::Result<std::process::Child> {
    spawn_pausing(cmd, || std::thread::sleep(Duration::from_millis(20)))
}

/// [`spawn_probe`], with `pause` run between two tries.
fn spawn_pausing(cmd: &mut Command, mut pause: impl FnMut()) -> std::io::Result<std::process::Child> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let mut tries = 1;
    loop {
        let spawned = {
            let _one = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            cmd.spawn()
        };
        match spawned {
            Err(e) if tries < 5 && e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                tries += 1;
                pause();
            }
            other => return other,
        }
    }
}

// ── State and the decision ─────────────────────────────────────

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub deadline: u64,
    pub baselined: bool,
    pub last_seen_at: u64,
    /// How long the cache the last request refreshed lives, from that
    /// request's tier; zero before a request is seen. Read it through
    /// [`State::ttl`].
    pub last_ttl: u64,
    pub ctx: u64,
    pub model: String,
    pub pinged_at: Option<u64>,
    pub misses: Vec<Miss>,
    pub last_ping: Option<PingRecord>,
    pub stopped: Option<String>,
    pub policy: policy::Policy,
}

/// What one poll decided. `arm_write` is a new deadline for the arm file
/// (zero disarms); `changed` means the ledger should be rewritten.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub observations: Vec<(f64, String)>,
    pub logs: Vec<String>,
    pub arm_write: Option<u64>,
    /// `arm_write` is the sensor's own arm after a paid cold write.
    pub auto_arm: bool,
    pub changed: bool,
}

impl State {
    /// A state that remembers what the last run recorded, so a self-reload
    /// mid-stretch neither wakes twice nor forgets the card.
    pub fn from_ledger(ledger: Option<Ledger>) -> Self {
        let mut s = State::default();
        if let Some(l) = ledger {
            s.misses = l.misses;
            s.last_ping = l.last_ping;
            s.stopped = l.stopped;
            s.pinged_at = l.pinged_at;
            s.policy = l.policy;
        }
        s
    }

    /// A state that picks up where the last step left it, so a one-shot
    /// check scores and wakes as the sensor's loop would. Without a cursor
    /// the first step baselines, as a sensor's first poll does.
    pub fn resume(ledger: Option<Ledger>) -> Self {
        let cursor = ledger.as_ref().and_then(|l| l.cursor.clone());
        let mut s = State::from_ledger(ledger);
        if let Some(c) = cursor {
            s.baselined = true;
            s.last_seen_at = c.last_seen_at;
            s.ctx = c.ctx;
            s.model = c.model;
            s.deadline = c.deadline;
        }
        s
    }

    /// The cache lifetime of the last request: its tier's TTL, or the hour
    /// before a request is seen.
    ///
    /// References:
    /// - ADR-406 item 2: the cache lapses on the newest turn's own tier.
    pub fn ttl(&self) -> u64 {
        if self.last_ttl == 0 { TTL_SECS } else { self.last_ttl }
    }

    /// Takes the clock and the tier from the reading's newest request, when
    /// it is the one the state last saw.
    fn see_tier(&mut self, reading: &Reading) {
        if let Some(last) = reading.usage_tail.last().filter(|l| l.at_epoch > 0 && l.at_epoch == self.last_seen_at) {
            self.last_ttl = last.ttl_secs();
        }
    }

    pub fn is_cold(&self, now: u64) -> bool {
        self.last_seen_at > 0 && now.saturating_sub(self.last_seen_at) >= self.ttl()
    }

    pub fn cold_usd(&self) -> Option<f64> {
        price_of(&self.model).map(|p| self.ctx as f64 * p.write_1h / 1e6)
    }

    pub fn warm_usd(&self) -> Option<f64> {
        price_of(&self.model).map(|p| self.ctx as f64 * p.read / 1e6)
    }

    fn disarm(&mut self, out: &mut Outcome, why: Option<String>) {
        self.deadline = 0;
        self.pinged_at = None;
        self.stopped = why;
        out.arm_write = Some(0);
        out.changed = true;
    }

    /// One poll. `arm` is the arm file as it is on disk right now.
    pub fn step(&mut self, reading: &Reading, arm: Option<&ArmFile>, now: u64) -> Outcome {
        self.step_with(reading, arm, now, true)
    }

    /// [`State::step`], with the three-hour arm after a paid cold write
    /// (ADR-182 item 4) only when `auto_arm`: the keepalive policy keeps
    /// every stretch warm on its own, so where it runs the write arms
    /// nothing (ADR-414 item 5).
    pub fn step_with(&mut self, reading: &Reading, arm: Option<&ArmFile>, now: u64, auto_arm: bool) -> Outcome {
        let mut out = Outcome::default();

        // The arm file is the operator's word. A fresh deadline clears a
        // stop; a cleared file disarms.
        let file_deadline = arm.map(|a| a.deadline).unwrap_or(0);
        if file_deadline != self.deadline {
            if file_deadline > now {
                self.stopped = None;
            } else {
                // Operator `off`: no wake is pending any more, and no stop
                // reason belongs to a window the operator closed.
                self.pinged_at = None;
                self.stopped = None;
            }
            self.deadline = file_deadline;
            out.changed = true;
        }

        if !self.baselined {
            self.baselined = true;
            self.last_seen_at = reading.last_at();
            self.see_tier(reading);
            self.ctx = reading.tokens_used;
            self.model = reading.model.clone();
            // A wake recorded before a restart whose turn has since landed:
            // the verdict is lost with the old process, the stretch is over.
            if matches!(self.pinged_at, Some(p) if self.last_seen_at >= p) {
                self.pinged_at = None;
                out.changed = true;
            }
            out.logs.push(format!(
                "baseline: {} tokens, last request {} ago, {}",
                fmt_tok(self.ctx),
                fmt_duration(now.saturating_sub(self.last_seen_at)),
                if self.deadline > now { format!("armed for {}", fmt_duration(self.deadline - now)) } else { "off".to_string() },
            ));
            return out;
        }

        let cutoff = self.last_seen_at;
        for entry in reading.usage_tail.iter().filter(|u| u.at_epoch > cutoff) {
            let prior = self.ctx;
            if !entry.model.is_empty() {
                self.model = entry.model.clone();
            }
            let price = price_of(&self.model);

            // A paid cold write rewrites the prefix: a write of half the prior
            // context or more, with a read under half of it. A large tool
            // result appended to a warm prefix writes a lot and reads the
            // whole prior context, so it does not score.
            let rewrote = prior > MISS_FLOOR_TOKENS
                && entry.cache_creation >= prior / 2
                && entry.cache_read < prior / 2;
            if rewrote {
                let usd = price.map(|p| entry.cache_creation as f64 * p.write_1h / 1e6);
                self.misses.push(Miss { at: entry.at_epoch, tokens: entry.cache_creation, usd });
                out.changed = true;
                let mut line = format!("cold write of {} tokens paid ({})", fmt_tok(entry.cache_creation), fmt_usd(usd));
                // Only a context the floor can serve is worth holding warm.
                // The window runs from the write, not from when it was
                // scored: a check that resumes after hours away scores an
                // old write, whose window may already have run out.
                let until = entry.at_epoch + AUTO_WARM_SECS;
                if auto_arm && entry.context() >= BIG_TOKENS && until > now && self.deadline < until {
                    self.deadline = until;
                    self.stopped = None;
                    out.arm_write = Some(self.deadline);
                    out.auto_arm = true;
                    line.push_str(&format!(", keeping the cache warm for {} so it is not paid again today", fmt_duration(until - now)));
                }
                out.logs.push(line);
            }

            // The first request after a wake carries the verdict. Warm means
            // it read at least half the prior context from cache; what it
            // wrote does not matter, since a real turn landing in the same
            // window can append a large tool result to a warm prefix.
            if let Some(pinged) = self.pinged_at {
                if entry.at_epoch >= pinged {
                    let warm = prior > 0 && entry.cache_read >= prior / 2;
                    let usd = price.map(|p| {
                        (entry.cache_read as f64 * p.read
                            + entry.cache_creation as f64 * p.write_1h
                            + entry.input as f64 * p.write_1h / 2.0
                            + entry.output as f64 * p.output)
                            / 1e6
                    });
                    self.last_ping = Some(PingRecord {
                        at: entry.at_epoch,
                        read: entry.cache_read,
                        write: entry.cache_creation,
                        usd,
                        warm,
                    });
                    self.pinged_at = None;
                    out.changed = true;
                    if warm {
                        out.logs.push(format!("wake read {} tokens from cache ({})", fmt_tok(entry.cache_read), fmt_usd(usd)));
                    } else {
                        let why = format!(
                            "the wake read {} and wrote {} tokens ({}), the cache was already gone",
                            fmt_tok(entry.cache_read),
                            fmt_tok(entry.cache_creation),
                            fmt_usd(usd),
                        );
                        out.logs.push(format!("stopped: {why}"));
                        self.disarm(&mut out, Some(why));
                    }
                }
            }

            self.ctx = entry.context();
            self.last_seen_at = entry.at_epoch;
        }
        // A state resumed from the ledger carries no tier until it reads one.
        self.see_tier(reading);
        if reading.tokens_used > 0 {
            self.ctx = reading.tokens_used;
        }

        if self.deadline > 0 && now >= self.deadline {
            out.logs.push("window ended".to_string());
            self.disarm(&mut out, None);
        }

        // A wake that produced no turn inside the margin: the cache has
        // lapsed and the next real message pays. Stop rather than wake
        // a session that is not listening.
        if let Some(pinged) = self.pinged_at {
            if now.saturating_sub(pinged) > TTL_SECS - PING_AFTER_SECS {
                let why = "the wake produced no turn within ten minutes".to_string();
                out.logs.push(format!("stopped: {why}"));
                self.disarm(&mut out, Some(why));
            }
        }

        // The cache lapses on the last request's own tier. On the
        // five-minute tier it lapses before the wake's fifty minutes, so
        // the window stops there rather than wake a cold cache.
        //
        // References:
        // - ADR-406 item 2: the cache lapses on the newest turn's own tier.
        if self.deadline > now && self.pinged_at.is_none() && self.last_seen_at > 0 {
            let idle = now.saturating_sub(self.last_seen_at);
            let ttl = self.ttl();
            if idle >= ttl {
                let why = format!("the cache lapsed {} ago, before a wake could fire", fmt_duration(idle - ttl));
                out.logs.push(format!("stopped: {why}"));
                self.disarm(&mut out, Some(why));
            } else if idle >= PING_AFTER_SECS && self.ctx >= BIG_TOKENS {
                self.pinged_at = Some(now);
                out.changed = true;
                out.observations.push((3.0, wake_line(idle, ttl, self.ctx)));
            }
        }

        out
    }

    pub fn ledger(&self, now: u64) -> Ledger {
        Ledger {
            misses: self.misses.clone(),
            last_ping: self.last_ping.clone(),
            stopped: self.stopped.clone(),
            pinged_at: self.pinged_at,
            updated_at: now,
            policy: self.policy.clone(),
            cursor: self.baselined.then(|| Cursor {
                last_seen_at: self.last_seen_at,
                ctx: self.ctx,
                model: self.model.clone(),
                deadline: self.deadline,
            }),
        }
    }
}

/// The `keepwarm:` wake line (ADR-182), the agent contract the three
/// synchronized guidance files describe: `idle` into a stretch whose cache
/// lives `ttl`, on a context of `ctx` tokens.
pub fn wake_line(idle: u64, ttl: u64, ctx: u64) -> String {
    format!(
        "keepwarm: {} idle, the prompt cache lapses in {} on {} tokens. Reply with one word and no tools.",
        fmt_duration(idle),
        fmt_duration(ttl.saturating_sub(idle)),
        fmt_tok(ctx),
    )
}

// ── The card ───────────────────────────────────────────────────

/// The state the card reads: the transcript as it is now, the arm file, and
/// what the ledger recorded.
pub fn card_state(reading: &Reading, arm: Option<&ArmFile>, ledger: Option<&Ledger>) -> State {
    let mut s = State {
        baselined: true,
        last_seen_at: reading.last_at(),
        ctx: reading.tokens_used,
        model: reading.model.clone(),
        deadline: arm.map(|a| a.deadline).unwrap_or(0),
        ..State::default()
    };
    s.see_tier(reading);
    if let Some(l) = ledger {
        s.misses = l.misses.clone();
        s.last_ping = l.last_ping.clone();
        s.stopped = l.stopped.clone();
        s.pinged_at = l.pinged_at;
        s.policy = l.policy.clone();
    }
    s
}

/// The card's verdict on the prompt cache: `unknown` before the session's
/// first request, else `cold` once the last request's tier TTL has passed
/// (an hour, or five minutes on the short tier) and `warm` before that.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CacheState {
    Warm,
    Cold,
    Unknown,
}

/// The card's verdict on `s`'s cache at `now`.
pub fn cache_state(s: &State, now: u64) -> CacheState {
    if s.last_seen_at == 0 {
        CacheState::Unknown
    } else if s.is_cold(now) {
        CacheState::Cold
    } else {
        CacheState::Warm
    }
}

/// When `s`'s cache lapses, as the card counts it: the last request plus
/// its tier's TTL. `None` before the first request.
///
/// References:
/// - ADR-406 item 2: the cache lapses on the newest turn's own tier.
pub fn lapses_at(s: &State) -> Option<u64> {
    (s.last_seen_at > 0).then(|| s.last_seen_at + s.ttl())
}

/// When an armed window's next wake falls, as the card shows it: fifty
/// idle minutes after the last request. `None` with no window armed, no
/// request yet, a wake that still waits for its turn, or a cache that
/// lapses before the wake (the five-minute tier).
pub fn window_wake_at(s: &State, now: u64) -> Option<u64> {
    (s.deadline > now && s.pinged_at.is_none() && s.last_seen_at > 0 && PING_AFTER_SECS < s.ttl()).then(|| s.last_seen_at + PING_AFTER_SECS)
}

/// The lines `attend keepwarm status` prints.
pub fn card(reading: &Reading, arm: Option<&ArmFile>, ledger: Option<&Ledger>, now: u64) -> Vec<String> {
    let s = card_state(reading, arm, ledger);
    let mut lines = Vec::new();
    lines.push(format!("model       {}", if s.model.is_empty() { "not seen yet" } else { &s.model }));
    match (cache_state(&s, now), lapses_at(&s)) {
        (CacheState::Warm, Some(at)) => lines.push(format!("state       warm, {} left", fmt_duration(at.saturating_sub(now)))),
        (CacheState::Cold, _) => lines.push(format!("state       COLD, last request {} ago", fmt_duration(now.saturating_sub(s.last_seen_at)))),
        _ => lines.push("state       no request yet this session".to_string()),
    }
    lines.push(format!("context     {} tokens", s.ctx));
    lines.push(format!("cold cost   {} to re-write it (warm turn {})", fmt_usd(s.cold_usd()), fmt_usd(s.warm_usd())));
    let keepwarm = if s.deadline > now {
        let next = if s.pinged_at.is_some() {
            " · waiting for the wake's turn".to_string()
        } else if let Some(at) = window_wake_at(&s, now) {
            format!(" · wake in {}", fmt_duration(at.saturating_sub(now)))
        } else {
            String::new()
        };
        let last = s.last_ping.as_ref().map(|p| format!(" · last wake read {} {}", fmt_tok(p.read), fmt_usd(p.usd))).unwrap_or_default();
        format!("armed, {} left{next}{last}", fmt_duration(s.deadline - now))
    } else if let Some(why) = &s.stopped {
        format!("stopped, {why}")
    } else {
        format!("not armed (attend keepwarm on arms it for {})", fmt_duration(DEFAULT_WINDOW_SECS))
    };
    lines.push(format!("keepwarm    {keepwarm}"));
    lines.extend(policy::armed::card_line(&s, now));
    lines.extend(policy::hold::card_line(&s.policy));
    if let Some(p) = price_of(&s.model) {
        let pings = (p.write_1h / p.read).floor() as u64;
        lines.push(format!(
            "rewrite     up to {pings} wakes at the read rate cost one cold rewrite of this whole context, about {} of idle at one wake per {}",
            fmt_duration(pings * PING_AFTER_SECS),
            fmt_duration(PING_AFTER_SECS),
        ));
    }
    let paid = s.misses.iter().filter_map(|m| m.usd).fold(0.0_f64, |a, b| a + b);
    lines.push(format!(
        "session     {} cold write{} paid, {}",
        s.misses.len(),
        if s.misses.len() == 1 { "" } else { "s" },
        fmt_usd(Some(paid)),
    ));
    lines
}

// ── Settling a step ────────────────────────────────────────────

/// Apply what one step decided: log it on stderr, write a new arm deadline,
/// and rewrite the ledger when the step changed it.
pub fn settle(dir: &Path, session_id: &str, state: &State, arm_before: Option<&ArmFile>, out: &Outcome, now: u64) {
    for line in &out.logs {
        eprintln!("[attend] keepwarm: {line}");
    }
    if let Some(deadline) = out.arm_write {
        // The operator may have armed or disarmed while `ways context`
        // ran. Their word is newer than this step's, so write only if the
        // file still says what the step started from.
        let started_from = arm_before.map(|a| a.deadline).unwrap_or(0);
        let on_disk = read_arm(dir, session_id).map(|a| a.deadline).unwrap_or(0);
        if on_disk != started_from {
            eprintln!("[attend] keepwarm: arm file changed during the poll, leaving it");
        } else {
            let file = ArmFile { deadline, armed_at: now, window_secs: deadline.saturating_sub(now), auto: out.auto_arm && deadline > 0 };
            if let Err(e) = write_arm(dir, session_id, &file) {
                eprintln!("[attend] keepwarm: could not write the arm file: {e}");
            }
        }
    }
    if out.changed {
        if let Err(e) = write_ledger(dir, session_id, &state.ledger(now)) {
            eprintln!("[attend] keepwarm: could not write the ledger: {e}");
        }
    }
}

/// Run the keepwarm judgment once for `session_id`, as one sensor poll
/// would, and return the `keepwarm:` wake line when one is due. The state
/// between calls is the ledger's cursor, so successive checks see the
/// same rules as the sensor's loop: the arm window, the wake at 50 idle
/// minutes on a large context, disarm when no turn follows a wake, and the
/// auto-arm after a paid cold write. `None` when no wake is due or the
/// transcript cannot be read.
pub fn check_once(session_id: &str, dir: &Path, working_dir: &str, now: u64) -> Option<String> {
    let Some(reading) = read_context(session_id, working_dir) else {
        eprintln!("[attend] keepwarm: could not read the session transcript through `ways context`");
        return None;
    };
    let _lock = lock_session(dir, session_id).ok();
    let mut state = State::resume(read_ledger(dir, session_id));
    let arm = read_arm(dir, session_id);
    let mut out = state.step(&reading, arm.as_ref(), now);
    // The cursor moves with every step, and the next check reads it back.
    out.changed = true;
    settle(dir, session_id, &state, arm.as_ref(), &out, now);
    out.observations.into_iter().next().map(|(_, line)| line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haiku_5_5_and_4_5_are_priced_differently() {
        let new = price_of("claude-haiku-5-5").unwrap();
        let old = price_of("claude-haiku-4-5").unwrap();
        assert_eq!((new.read, new.write_1h, new.output), (0.01, 0.2, 0.5));
        assert_eq!((old.read, old.write_1h, old.output), (0.1, 2.0, 5.0));
    }

    fn entry(at: u64, read: u64, write: u64) -> UsageEntry {
        UsageEntry { at_epoch: at, model: "claude-fable-5-1".into(), input: 20, cache_read: read, cache_creation: write, output: 5, tier: "1h".into() }
    }

    fn reading(entries: Vec<UsageEntry>) -> Reading {
        let tokens_used = entries.last().map(|e| e.context()).unwrap_or(0);
        Reading { tokens_used, model: "claude-fable-5-1".into(), method: "api".into(), usage_tail: entries }
    }

    fn armed(deadline: u64) -> ArmFile {
        ArmFile { deadline, armed_at: 0, window_secs: DEFAULT_WINDOW_SECS, auto: false }
    }

    /// A baselined state at t=1000 with a 200k context and one request on record.
    fn warm_state() -> (State, Reading) {
        let r = reading(vec![entry(1000, 200_000, 500)]);
        let mut s = State::default();
        let out = s.step(&r, None, 1000);
        assert!(out.observations.is_empty());
        assert!(s.baselined);
        (s, r)
    }

    /// The wake gate's clock: the newest turn, its tier's TTL less the
    /// margin back or more, is a lapsed cache; a missing reading or one with
    /// no turn counts as lapsed.
    #[test]
    fn the_cache_lapses_a_margin_before_the_tier_ttl_and_unknown_is_lapsed() {
        let r = reading(vec![entry(900, 200_000, 0), entry(1000, 200_000, 500)]);
        assert!(!cache_lapsed(Some(&r), 1000 + PING_AFTER_SECS));
        assert!(!cache_lapsed(Some(&r), 1000 + TTL_SECS - GATE_MARGIN_SECS - 1));
        assert!(cache_lapsed(Some(&r), 1000 + TTL_SECS - GATE_MARGIN_SECS));
        assert!(cache_lapsed(Some(&reading(Vec::new())), 1000));
        assert!(cache_lapsed(None, 1000));
    }

    /// The wake gate: a session with no turn yet has no cache to lose and
    /// is wakeable; a reading that cannot be had still counts as lapsed, and
    /// a reading with a turn is judged by its clock.
    #[test]
    fn the_wake_gate_wakes_a_session_with_no_turn_yet() {
        // What `ways context --json` prints for a transcript a local command
        // such as `/mcp` wrote before the first prompt: no API usage, the
        // context estimated from the file's bytes.
        let none: Reading =
            serde_json::from_str(r#"{"tokens_used":56,"model":"unknown","method":"bytes","usage_tail":[]}"#).unwrap();
        assert!(!wake_gate_lapsed(Some(&none), 1000));
        assert!(wake_gate_lapsed(None, 1000));
        let r = reading(vec![entry(1000, 200_000, 500)]);
        assert!(!wake_gate_lapsed(Some(&r), 1000 + PING_AFTER_SECS));
        assert!(wake_gate_lapsed(Some(&r), 1000 + TTL_SECS));
        // A count from API usage with no tail to date it: a turn ran, and
        // its clock is unknown.
        let api = Reading { method: "api".into(), ..none };
        assert!(wake_gate_lapsed(Some(&api), 1000));
    }

    /// A transcript is found under the config directory Claude Code runs
    /// the session in, or under `~/.claude`, in the session's own project
    /// directory or, failing that, any.
    #[test]
    fn a_transcript_is_found_under_claude_config_dir_or_home() {
        let root = std::env::temp_dir().join(format!("kw-has-transcript-{}", std::process::id()));
        let (config, home) = (root.join("config"), root.join("home"));
        let put = |base: &Path, project: &str, sid: &str| {
            let dir = base.join("projects").join(claude_sessions::project_slug(project));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{sid}.jsonl")), "").unwrap();
        };
        put(&config, "/work/a", "in-config");
        put(&home.join(".claude"), "/work/a", "in-home");
        put(&home.join(".claude"), "/work/elsewhere", "moved");
        assert!(has_transcript(Some(&config), &home, "/work/a", "in-config"));
        assert!(!has_transcript(None, &home, "/work/a", "in-config"), "only CLAUDE_CONFIG_DIR holds it");
        assert!(has_transcript(Some(&config), &home, "/work/a", "in-home"));
        assert!(has_transcript(None, &home, "/work/a", "moved"), "the scan finds it outside the project");
        assert!(!has_transcript(Some(&config), &home, "/work/a", "none"));
        std::fs::remove_dir_all(&root).ok();
    }

    /// A turn on the five-minute tier lapses on its own clock; the newest
    /// turn's tier decides.
    #[test]
    fn a_five_minute_tier_turn_lapses_on_its_own_clock() {
        let mut short = entry(1000, 200_000, 500);
        short.tier = "5m".into();
        let r = reading(vec![entry(900, 200_000, 0), short.clone()]);
        assert!(!cache_lapsed(Some(&r), 1000 + TTL_5M_SECS - GATE_MARGIN_SECS - 1));
        assert!(cache_lapsed(Some(&r), 1000 + TTL_5M_SECS - GATE_MARGIN_SECS));
        let mut long = entry(1100, 200_000, 500);
        long.tier = "1h".into();
        let r = reading(vec![short, long]);
        assert!(!cache_lapsed(Some(&r), 1100 + 30 * 60));
    }

    /// The tier comes from `ways context --json`.
    #[test]
    fn the_tier_is_read_from_the_usage_entry() {
        let r: Reading = serde_json::from_str(r#"{"usage_tail":[{"at_epoch":5,"tier":"5m"}]}"#).unwrap();
        assert_eq!(r.usage_tail[0].ttl_secs(), TTL_5M_SECS);
    }

    /// A state resumed from the ledger steps as the one that wrote it would:
    /// the wake fires on the resumed clock, not after a fresh baseline.
    #[test]
    fn a_resumed_state_steps_as_the_one_that_wrote_the_ledger() {
        let (mut s, r) = warm_state();
        s.step(&r, Some(&armed(1000 + DEFAULT_WINDOW_SECS)), 1000);
        let mut resumed = State::resume(Some(s.ledger(1000)));
        let at = 1000 + PING_AFTER_SECS;
        assert_eq!(
            resumed.step(&r, Some(&armed(1000 + DEFAULT_WINDOW_SECS)), at),
            s.step(&r, Some(&armed(1000 + DEFAULT_WINDOW_SECS)), at),
        );
        assert_eq!(resumed, s);
        assert!(!State::resume(None).baselined);
    }

    #[test]
    fn prices_match_family_longest_first() {
        assert_eq!(price_of("claude-fable-5-2").unwrap(), Price { read: 0.2, write_1h: 16.0, output: 40.0 });
        assert_eq!(price_of("claude-opus-5-5").unwrap(), Price { read: 0.2, write_1h: 8.0, output: 20.0 });
        assert_eq!(price_of("claude-sonnet-5-5").unwrap(), Price { read: 0.1, write_1h: 4.0, output: 10.0 });
        assert_eq!(price_of("Claude Opus 5.5").unwrap().write_1h, 8.0);
        assert_eq!(price_of("claude-opus-5").unwrap().read, 0.5);
        assert_eq!(price_of("claude-fable-5-1").unwrap().read, 0.25);
        assert_eq!(price_of("claude-fable-5").unwrap().read, 1.0);
        assert_eq!(price_of("claude-sonnet-5").unwrap().write_1h, 4.0);
        assert_eq!(price_of("claude-sonnet-4-6").unwrap().write_1h, 6.0);
        assert!(price_of("gpt-9").is_none());
    }

    #[test]
    fn durations_parse_and_format() {
        assert_eq!(parse_duration("6h"), Some(21_600));
        assert_eq!(parse_duration("90m"), Some(5_400));
        assert_eq!(parse_duration("2h30m"), Some(9_000));
        assert_eq!(parse_duration("always"), None);
        assert_eq!(parse_duration(""), None);
        assert_eq!(fmt_duration(21_600), "6h00m");
        assert_eq!(fmt_duration(35 * 60), "35m");
        assert_eq!(fmt_duration(50 * 3600), "2d 2h");
    }

    #[test]
    fn unarmed_session_never_wakes() {
        let (mut s, r) = warm_state();
        let out = s.step(&r, None, 1000 + PING_AFTER_SECS + 60);
        assert!(out.observations.is_empty());
        assert_eq!(out.arm_write, None);
    }

    #[test]
    fn armed_session_wakes_once_at_fifty_minutes() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        assert!(s.step(&r, Some(&arm), 1000 + PING_AFTER_SECS - 120).observations.is_empty());
        let now = 1000 + PING_AFTER_SECS + 30;
        let out = s.step(&r, Some(&arm), now);
        assert_eq!(out.observations.len(), 1);
        assert_eq!(out.observations[0].0, 3.0);
        assert!(out.observations[0].1.starts_with("keepwarm: 51m idle, the prompt cache lapses in 10m on 201k tokens."));
        assert!(out.observations[0].1.ends_with("Reply with one word and no tools."));
        assert_eq!(s.pinged_at, Some(now));
        // The next poll with no new turn stays silent.
        assert!(s.step(&r, Some(&arm), now + 60).observations.is_empty());
    }

    #[test]
    fn small_context_is_not_worth_a_wake() {
        let r = reading(vec![entry(1000, 30_000, 100)]);
        let mut s = State::default();
        s.step(&r, None, 1000);
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        assert!(s.step(&r, Some(&arm), 1000 + PING_AFTER_SECS + 30).observations.is_empty());
    }

    #[test]
    fn warm_verdict_keeps_the_window_and_resets_the_clock() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(pinged + 20, 200_600, 60)]);
        let out = s.step(&r2, Some(&arm), pinged + 80);
        assert_eq!(s.pinged_at, None);
        assert!(s.last_ping.as_ref().unwrap().warm);
        assert_eq!(s.last_seen_at, pinged + 20);
        assert_eq!(out.arm_write, None);
        assert!(out.logs.iter().any(|l| l.starts_with("wake read 201k tokens from cache")));
        // A second idle stretch wakes again.
        let out = s.step(&r2, Some(&arm), pinged + 20 + PING_AFTER_SECS + 10);
        assert_eq!(out.observations.len(), 1);
    }

    #[test]
    fn cold_verdict_stops_and_disarms() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        // The wake's turn rewrote the whole prefix.
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(pinged + 20, 0, 200_600)]);
        let out = s.step(&r2, Some(&arm), pinged + 80);
        assert_eq!(out.arm_write, Some(0));
        assert_eq!(s.deadline, 0);
        assert!(s.stopped.as_ref().unwrap().contains("the cache was already gone"));
        // That rewrite is also a scored cold write.
        assert_eq!(s.misses.len(), 1);
        assert_eq!(s.misses[0].tokens, 200_600);
    }

    #[test]
    fn a_paid_cold_write_arms_three_hours() {
        let (mut s, _) = warm_state();
        let back = 1000 + TTL_SECS + 600;
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(back, 0, 200_700)]);
        let out = s.step(&r2, None, back + 30);
        assert_eq!(s.misses.len(), 1);
        assert_eq!(s.misses[0].usd.map(|u| (u * 100.0).round() / 100.0), Some(4.01));
        assert_eq!(out.arm_write, Some(back + AUTO_WARM_SECS), "the window runs from the write");
        assert!(out.logs[0].contains("cold write of 201k tokens paid ($4.01), keeping the cache warm for 3h00m"), "{:?}", out.logs);
    }

    /// A write scored after its window ran out is scored and arms nothing.
    #[test]
    fn a_cold_write_scored_after_its_window_arms_nothing() {
        let (mut s, _) = warm_state();
        let back = 1000 + TTL_SECS + 600;
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(back, 0, 200_700)]);
        let out = s.step(&r2, None, back + AUTO_WARM_SECS + 60);
        assert_eq!(s.misses.len(), 1);
        assert_eq!(out.arm_write, None);
    }

    #[test]
    fn a_large_tool_result_on_a_warm_prefix_is_not_a_cold_write() {
        // The reviewer's case from a real transcript: 24k written, 24k read.
        let r = reading(vec![entry(1000, 23_805, 100)]);
        let mut s = State::default();
        s.step(&r, None, 1000);
        let r2 = reading(vec![entry(1000, 23_805, 100), entry(1300, 23_805, 24_000)]);
        let out = s.step(&r2, None, 1400);
        assert!(s.misses.is_empty());
        assert_eq!(out.arm_write, None);
    }

    #[test]
    fn a_small_context_cold_write_is_scored_but_not_auto_armed() {
        let r = reading(vec![entry(1000, 30_000, 100)]);
        let mut s = State::default();
        s.step(&r, None, 1000);
        let back = 1000 + TTL_SECS + 600;
        let r2 = reading(vec![entry(1000, 30_000, 100), entry(back, 0, 30_120)]);
        let out = s.step(&r2, None, back + 30);
        assert_eq!(s.misses.len(), 1);
        assert_eq!(out.arm_write, None);
    }

    #[test]
    fn a_coincident_turn_with_a_big_write_still_reads_warm() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        // A real turn lands with the wake and appends a 40k tool result.
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(pinged + 20, 200_600, 40_000)]);
        s.step(&r2, Some(&arm), pinged + 80);
        assert!(s.last_ping.as_ref().unwrap().warm);
        assert_eq!(s.deadline, 1000 + DEFAULT_WINDOW_SECS);
    }

    #[test]
    fn operator_off_clears_a_pending_wake_without_a_stop_reason() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        assert!(s.pinged_at.is_some());
        s.step(&r, None, pinged + 60);
        assert_eq!(s.pinged_at, None);
        // Well past the margin, nothing fires.
        let out = s.step(&r, None, pinged + TTL_SECS);
        assert_eq!(s.stopped, None);
        assert_eq!(out.arm_write, None);
    }

    #[test]
    fn a_restart_mid_stretch_remembers_the_pending_wake() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        let ledger = s.ledger(pinged);
        // New process, same stretch, no turn yet: no second wake.
        let mut s2 = State::from_ledger(Some(ledger.clone()));
        let out = s2.step(&r, Some(&arm), pinged + 120);
        assert!(out.observations.is_empty());
        let out = s2.step(&r, Some(&arm), pinged + 180);
        assert!(out.observations.is_empty());
        assert_eq!(s2.pinged_at, Some(pinged));
        // New process after the wake's turn landed: the stretch is over.
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(pinged + 20, 200_600, 60)]);
        let mut s3 = State::from_ledger(Some(ledger));
        s3.step(&r2, Some(&arm), pinged + 200);
        assert_eq!(s3.pinged_at, None);
        assert_eq!(s3.misses.len(), 0);
    }

    #[test]
    fn a_growing_context_is_not_a_cold_write() {
        let (mut s, _) = warm_state();
        let r2 = reading(vec![entry(1000, 200_000, 500), entry(1300, 200_500, 40_000)]);
        s.step(&r2, None, 1400);
        assert!(s.misses.is_empty());
        assert_eq!(s.ctx, 240_520);
    }

    #[test]
    fn arm_file_rules_the_deadline() {
        let (mut s, r) = warm_state();
        let arm = armed(5000);
        s.step(&r, Some(&arm), 1100);
        assert_eq!(s.deadline, 5000);
        let out = s.step(&r, None, 1200);
        assert_eq!(s.deadline, 0);
        assert!(out.changed);
        // Window end clears the file.
        s.step(&r, Some(&arm), 1300);
        let out = s.step(&r, Some(&arm), 5000);
        assert_eq!(out.arm_write, Some(0));
        assert!(out.logs.iter().any(|l| l == "window ended"));
    }

    #[test]
    fn a_wake_with_no_turn_stops_after_the_margin() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let pinged = 1000 + PING_AFTER_SECS + 30;
        s.step(&r, Some(&arm), pinged);
        let out = s.step(&r, Some(&arm), pinged + TTL_SECS - PING_AFTER_SECS + 5);
        assert_eq!(out.arm_write, Some(0));
        assert!(s.stopped.as_ref().unwrap().contains("no turn"));
    }

    #[test]
    fn a_lapse_while_attend_was_down_stops_instead_of_waking_cold() {
        let (mut s, r) = warm_state();
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let out = s.step(&r, Some(&arm), 1000 + TTL_SECS + 120);
        assert!(out.observations.is_empty());
        assert_eq!(out.arm_write, Some(0));
        assert!(s.stopped.as_ref().unwrap().starts_with("the cache lapsed 2m ago"));
    }

    #[test]
    fn card_reads_warm_armed_and_the_rewrite_line() {
        let r = reading(vec![entry(1000, 200_000, 500)]);
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        let lines = card(&r, Some(&arm), None, 1600);
        assert_eq!(lines[0], "model       claude-fable-5-1");
        assert_eq!(lines[1], "state       warm, 50m left");
        assert_eq!(lines[2], "context     200520 tokens");
        assert_eq!(lines[3], "cold cost   $4.01 to re-write it (warm turn $0.05)");
        assert_eq!(lines[4], "keepwarm    armed, 5h50m left · wake in 40m");
        assert!(lines[5].starts_with("rewrite     up to 80 wakes at the read rate cost one cold rewrite of this whole context, about 2d 18h of idle"));
        assert_eq!(lines[6], "session     0 cold writes paid, $0.00");
        let cold = card(&r, None, None, 1000 + TTL_SECS + 3600);
        assert_eq!(cold[1], "state       COLD, last request 2h00m ago");
        assert_eq!(cold[4], "keepwarm    not armed (attend keepwarm on arms it for 6h00m)");
    }

    /// The card's clock is the last request's tier: five minutes on the
    /// short tier, an hour on the long one.
    ///
    /// References:
    /// - ADR-406 item 2: the cache lapses on the newest turn's own tier.
    #[test]
    fn the_card_s_lapse_is_the_last_request_plus_its_tier() {
        let mut short = entry(1000, 200_000, 500);
        short.tier = "5m".into();
        let r = reading(vec![short]);
        let s = card_state(&r, None, None);
        assert_eq!(lapses_at(&s), Some(1000 + TTL_5M_SECS));
        assert_eq!(cache_state(&s, 1000 + TTL_5M_SECS - 1), CacheState::Warm);
        assert_eq!(cache_state(&s, 1000 + TTL_5M_SECS), CacheState::Cold);
        assert_eq!(card(&r, None, None, 1000 + 60)[1], "state       warm, 4m left");
        assert_eq!(card(&r, None, None, 1000 + 20 * 60)[1], "state       COLD, last request 20m ago");

        let r = reading(vec![entry(1000, 200_000, 500)]);
        let s = card_state(&r, None, None);
        assert_eq!(lapses_at(&s), Some(1000 + TTL_SECS));
        assert_eq!(cache_state(&s, 1000 + TTL_SECS - 1), CacheState::Warm);
        assert_eq!(card(&r, None, None, 1000 + 60)[1], "state       warm, 59m left");
    }

    /// A state stepped or resumed from the ledger takes the tier from the
    /// reading's newest request.
    #[test]
    fn a_stepped_or_resumed_state_reads_the_tier_of_the_last_request() {
        let mut short = entry(1300, 200_000, 500);
        short.tier = "5m".into();
        let (mut s, _) = warm_state();
        assert_eq!(s.ttl(), TTL_SECS);
        let r = reading(vec![entry(1000, 200_000, 500), short]);
        s.step(&r, None, 1400);
        assert_eq!((s.ttl(), lapses_at(&s)), (TTL_5M_SECS, Some(1300 + TTL_5M_SECS)));
        let mut resumed = State::resume(Some(s.ledger(1400)));
        resumed.step(&r, None, 1500);
        assert_eq!(resumed.ttl(), TTL_5M_SECS);
    }

    /// On the five-minute tier the cache lapses before the wake's fifty
    /// minutes: an armed window stops there rather than wake a cold cache,
    /// and the card shows no wake.
    #[test]
    fn an_armed_window_on_the_five_minute_tier_stops_instead_of_waking_cold() {
        let mut short = entry(1000, 200_000, 500);
        short.tier = "5m".into();
        let r = reading(vec![short]);
        let mut s = State::default();
        s.step(&r, None, 1000);
        let arm = armed(1000 + DEFAULT_WINDOW_SECS);
        assert!(s.step(&r, Some(&arm), 1000 + 60).observations.is_empty());
        assert_eq!(window_wake_at(&s, 1000 + 60), None);
        let out = s.step(&r, Some(&arm), 1000 + PING_AFTER_SECS + 30);
        assert!(out.observations.is_empty());
        assert_eq!(out.arm_write, Some(0));
        assert!(s.stopped.as_ref().unwrap().starts_with("the cache lapsed 46m ago"), "{:?}", s.stopped);
    }

    /// A program still open for writing refuses to start (ETXTBSY). The probe
    /// tries again until it is closed, a bounded number of times, and leaves
    /// the lock free between tries, so a sibling probe starts meanwhile.
    ///
    /// Linux 6.11.0 to 6.11.10 and 6.12.0 to 6.12.1 run a file that is open
    /// for writing, so this test cannot pass there.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_busy_program_is_tried_again_without_holding_back_a_sibling() {
        use std::os::unix::fs::PermissionsExt;
        const KERNEL: &str = "the program is open for writing, so it is busy (Linux 6.11.0 to 6.11.10 and 6.12.0 to 6.12.1 run it all the same)";
        let dir = std::env::temp_dir().join(format!("kw-busy-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("probe");
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let writer = std::fs::OpenOptions::new().append(true).open(&program).unwrap();

        // Never closed: it gives up, after four pauses that really sleep.
        let started = std::time::Instant::now();
        let err = spawn_probe(&mut Command::new(&program)).expect_err(KERNEL);
        assert_eq!(err.kind(), std::io::ErrorKind::ExecutableFileBusy, "{KERNEL}");
        assert!(started.elapsed() >= Duration::from_millis(80), "gave up after {:?}", started.elapsed());

        // Closed in the first pause, once a sibling has started. Another
        // test's fork can hold the handle a moment longer, so later pauses
        // sleep.
        let mut writer = Some(writer);
        let mut child = spawn_pausing(&mut Command::new(&program), || {
            if writer.is_some() {
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || tx.send(spawn_probe(&mut Command::new("true")).and_then(|mut c| c.wait()).is_ok()));
                assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(true), "a sibling probe starts during the pause");
                writer = None;
            }
            std::thread::sleep(Duration::from_millis(20));
        })
        .expect("started once the writer closed");
        assert!(child.wait().unwrap().success());
        assert!(writer.is_none(), "{KERNEL}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn arm_and_ledger_round_trip_through_files() {
        let dir = std::env::temp_dir().join(format!("keepwarm-test-{}", std::process::id()));
        let arm = ArmFile { deadline: 42, armed_at: 1, window_secs: 41, auto: false };
        write_arm(&dir, "sid", &arm).unwrap();
        assert_eq!(read_arm(&dir, "sid"), Some(arm));
        let ledger = Ledger { misses: vec![Miss { at: 1, tokens: 2, usd: Some(0.5) }], ..Ledger::default() };
        write_ledger(&dir, "sid", &ledger).unwrap();
        assert_eq!(read_ledger(&dir, "sid"), Some(ledger));
        assert_eq!(read_arm(&dir, "other"), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reading_parses_ways_context_json() {
        let json = r#"{"tokens_used":193679,"model":"claude-fable-5-1","method":"api","usage_tail":[{"at":"2026-09-17T20:41:38.049Z","at_epoch":1789677698,"model":"claude-fable-5-1","input":32,"cache_read":193679,"cache_creation":486,"output":445,"tier":"1h"}]}"#;
        let r: Reading = serde_json::from_str(json).unwrap();
        assert_eq!(r.last_at(), 1789677698);
        assert_eq!(r.usage_tail[0].context(), 194_197);
    }
}
