// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Scheduled wake for adapters without an in-process timer. The hook starts
//! the existing sensor host for its attachment. A sensor cue or a timer
//! triggers the same eligibility scan. Only the adapter touches the harness.
use attend_presence::{
    enrollment,
    registry::{Registry, Renew},
};
use harness_api::{SessionRef, WakeRequest, WakeResult};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Schedule {
    normal: Duration,
    slow: Duration,
    quiet: Duration,
}

fn schedule(harness: harness_api::HarnessKind, dir: &Path) -> Option<Schedule> {
    if !harness.registered().wakes_through_host() {
        return None;
    }
    let read = |name: &str| crate::util::option(Some(harness), dir, name);
    if !crate::util::enabled(Some(harness), dir) || read("attend.listening")?.as_str()? != "active" {
        return None;
    }
    let seconds = |name: &str| read(name)?.as_u64();
    Some(Schedule {
        normal: Duration::from_secs(seconds("attend.poll_seconds")?),
        slow: Duration::from_secs(seconds("attend.slow_poll_seconds")?),
        quiet: Duration::from_secs(seconds("attend.quiet_minutes")? * 60),
    })
}

pub(crate) fn start(session: &SessionRef, generation: u64) -> Result<()> {
    if schedule(session.harness, Path::new(&session.origin)).is_none() {
        return Ok(());
    }
    launch(session, generation, None)
}

/// An enabled MCP integration can see a terminal before the first hook.
/// Serialize discovery with the hook. Only a new session gets enrolled.
pub fn discover(harness: harness_api::HarnessKind) -> Result<()> {
    probe(harness, &std::env::current_dir()?, None).map(|_| ())
}

fn adapter(harness: harness_api::HarnessKind) -> Result<std::path::PathBuf> {
    let host = harness.registered().host.ok_or("no adapter")?;
    Ok(std::env::current_exe()?.with_file_name(format!("{host}{}", std::env::consts::EXE_SUFFIX)))
}

/// A harness daemon may cache the MCP inventory between launches. The live
/// chat roster can ask adapters for new terminals even when no server starts.
/// Keep this work off the UI thread and out of dry-run snapshots.
pub fn watch_startups() {
    for d in harness_api::DESCRIPTORS.iter().filter(|d| d.wakes_through_host()) {
        std::thread::spawn(move || {
            let Ok(path) = adapter(d.harness) else { return };
            let mut handled = std::collections::HashSet::<String>::new();
            loop {
                let candidates = Command::new(&path)
                    .arg("candidates")
                    .stdin(Stdio::null())
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| serde_json::from_slice::<Vec<harness_api::Candidate>>(&o.stdout).ok())
                    .unwrap_or_default();
                handled.retain(|token| candidates.iter().any(|c| &c.attachment == token));
                for c in candidates {
                    if !handled.contains(&c.attachment) && probe(d.harness, &c.origin, Some(&c.attachment)).unwrap_or(false) {
                        handled.insert(c.attachment);
                    }
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
}

fn probe(harness: harness_api::HarnessKind, cwd: &Path, pin: Option<&str>) -> Result<bool> {
    use agent_settings::writer::Lock;
    use attend_presence::registry::member_id;
    if !cwd.is_absolute() || !harness.registered().wakes_through_host() || !crate::util::enabled(Some(harness), cwd) {
        return Ok(true);
    }
    let output = Command::new(adapter(harness)?).current_dir(cwd).arg("discover").args(pin).stdin(Stdio::null()).output()?;
    if !output.status.success() {
        return Err(io::Error::other("adapter discovery unavailable").into());
    }
    let Some(found) = serde_json::from_slice::<Option<harness_api::Discovery>>(&output.stdout)? else { return Ok(false) };
    if pin.is_some_and(|token| found.attachment != token) {
        return Ok(false);
    }
    let registry = Registry::user();
    let id = member_id(harness, &found.native_id)?;
    let path = attend_presence::cache::state_dir().join(format!("{id}.offers"));
    let _lock = Lock::acquire(&path)?;
    let existing = registry.read(id.as_str());
    let process = found.process.as_ref().and_then(attend_presence::process::TerminalSessions::stamp);
    let origin = cwd.to_str().ok_or("invalid cwd")?;
    if let Some(prior) = &existing {
        // A resume keeps the enrollment, including an explicit opt-out.
        // A roster refresh and MCP startup can discover the same process.
        if !found.resumed || prior.origin != origin || process.is_none()
            || !enrollment::is_enrolled(id.as_str()) || enrollment::is_finished(id.as_str())
        {
            return Ok(true);
        }
    }
    let (record, generation, attached) = registry
        .ensure(harness, found.native_id.as_str(), origin, process.as_deref())
        .map_err(|e| e.to_string())?;
    if !attached {
        return Ok(true);
    }
    let session = record.session();
    if existing.is_none() {
        let ident = attend_presence::session::identity_of(&harness_api::Resolution::Bound(session.clone()), std::process::id());
        crate::util::enroll_as(&ident, enrollment::Source::Listen, None)?;
    }
    crate::verbs::session::registered(record, generation).map_err(|e| e.to_string())?;
    // Like the first SessionStart, discovery makes the session addressable
    // and eligible for delivery at Stop. Only an active schedule may start
    // a host that can submit a turn while the terminal is idle.
    if schedule(harness, cwd).is_some() {
        launch(&session, generation, Some(found.attachment))?;
    }
    Ok(true)
}

fn launch(session: &SessionRef, generation: u64, attachment: Option<String>) -> Result<()> {
    // The hook returns immediately. Keep no pipe to the short-lived hook,
    // and use the adapter's attachment as the lifetime of this host.
    let mut cmd = Command::new(std::env::current_exe()?.with_file_name(format!("attend{}", std::env::consts::EXE_SUFFIX)));
    // The MCP server is shared, so its environment cannot identify a
    // sender. Only the dedicated host inherits the verified session.
    for d in harness_api::DESCRIPTORS {
        cmd.env_remove(d.session_var);
    }
    cmd.env(session.harness.registered().session_var, session.native_id.as_str());
    let reap = attachment.is_some();
    cmd.env_remove("ATTEND_WAKE_ATTACHMENT");
    if let Some(token) = attachment {
        cmd.env("ATTEND_WAKE_ATTACHMENT", token);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd
        .args([
            "sensor",
            "host",
            "--session",
            session.member_id.as_str(),
            "--cwd",
            &session.origin,
            "--generation",
            &generation.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if reap {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

/// The mark that the user interrupted the session's last turn, holding when it
/// ended. The host makes it, and it stays, for a new host too, until a look
/// sees a turn run, a turn ends, or the harness has one that ended later. The
/// hook takes it away at the end of a turn, which can come and go between two
/// looks.
fn hold_mark(sid: &str) -> std::path::PathBuf {
    attend_presence::cache::state_dir().join(format!("{sid}.held"))
}

/// When the turn the user interrupted ended, while its mark stands.
fn held_since(sid: &str) -> Option<u64> {
    std::fs::read_to_string(hold_mark(sid)).ok()?.trim().parse().ok()
}

/// A turn of `sid` ran, so nothing holds its messages back.
pub(crate) fn release(sid: &str) {
    let _ = std::fs::remove_file(hold_mark(sid));
}

/// How many lines a session's wake log keeps.
const NOTES: usize = 100;

/// Keep `line` in the session's wake log, `<member id>.wake-log` beside its
/// seen-set: the host of a scheduled harness has no terminal to write to. A
/// line said again right away is kept once.
pub(crate) fn note(session: &SessionRef, line: &str) {
    crate::emit::log(line);
    let path = attend_presence::cache::state_dir().join(format!("{}.wake-log", session.member_id));
    let held = std::fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<&str> = held.lines().collect();
    if line.trim().is_empty() || lines.last().is_some_and(|l| l.split_once(' ').is_some_and(|(_, said)| said == line)) {
        return;
    }
    let new = format!("{} {line}", sensor_trait::epoch_secs());
    lines.push(&new);
    let kept = lines[lines.len().saturating_sub(NOTES)..].join("\n");
    let _ = agent_settings::writer::write_atomic(&path, format!("{kept}\n"));
}

/// Whether the harness holds the batch that went out as `id` at `sent_at`;
/// `None` when it answers that it cannot say. An error means it could not be
/// asked.
///
/// References:
/// - ADR-420 item 5: a batch counts as delivered once the harness took it.
pub(crate) fn arrived(session: &SessionRef, id: &str, sent_at: Option<u64>) -> Result<Option<bool>> {
    let question = WakeRequest { session: session.clone(), attachment: None, message: None, id: Some(id.into()), sent_at, held: None };
    Ok(match call(&question)? {
        WakeResult::Submitted => Some(true),
        WakeResult::Absent => Some(false),
        _ => None,
    })
}

/// Look at the session, or with `batch`, a framed text and its id, start a
/// turn with it.
fn invoke(session: &SessionRef, attachment: Option<&str>, batch: Option<(&str, &str)>) -> Result<WakeResult> {
    let held = batch.and_then(|_| held_since(session.member_id.as_str()));
    let (message, id) = batch.map(|(text, id)| (text.to_owned(), id.to_owned())).unzip();
    call(&WakeRequest { session: session.clone(), attachment: attachment.map(str::to_owned), message, id, sent_at: None, held })
}

fn call(request: &WakeRequest) -> Result<WakeResult> {
    let session = &request.session;
    let path = adapter(session.harness)?;
    let bytes = serde_json::to_vec(request)?;
    let mut child = Command::new(path).arg("wake").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let sent = child.stdin.take().unwrap().write_all(&bytes);
    let output = child.wait_with_output()?;
    for line in String::from_utf8_lossy(&output.stderr).lines() {
        note(session, line);
    }
    sent?;
    if !output.status.success() {
        return Err(io::Error::other("wake transport unavailable").into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

pub(super) struct Driver {
    session: SessionRef,
    generation: u64,
    attachment: String,
    schedule: Schedule,
    activity: Instant,
    next: Instant,
    batch: Option<Instant>,
    /// The user interrupted the last turn: no message goes out until then,
    /// or until a turn runs or has ended ([`hold_mark`]).
    held: Option<Instant>,
    failures: u8,
}

impl Driver {
    pub(super) fn open(id: &str, generation: u64, cwd: &str) -> Option<Self> {
        let registry = Registry::user();
        let session = registry.read(id)?.session();
        let lease = registry.lease(&session.member_id);
        if session.origin != cwd
            || lease.ended
            || lease.generation != generation
            || !enrollment::is_enrolled(id)
            || enrollment::is_finished(id)
        {
            return None;
        }
        let schedule = schedule(session.harness, Path::new(&session.origin))?;
        // A first hook can run while the app server is still bringing
        // up the thread. Retry a transport error, never an ambiguous TUI.
        let pin = std::env::var("ATTEND_WAKE_ATTACHMENT").ok();
        let first = invoke(&session, pin.as_deref(), None).or_else(|_| {
            std::thread::sleep(Duration::from_secs(1));
            invoke(&session, pin.as_deref(), None)
        });
        let attachment = match first.ok()? {
            WakeResult::Busy(t) | WakeResult::Idle(t) => t,
            _ => return None,
        };
        let now = Instant::now();
        Some(Self { session, generation, attachment, schedule, activity: now, next: now, batch: None, held: None, failures: 0 })
    }

    pub(super) fn tick(&mut self, cue: bool) -> bool {
        let now = Instant::now();
        let sid = self.session.member_id.as_str();
        let registry = Registry::user();
        let lease = registry.lease(&self.session.member_id);
        if lease.ended || lease.generation != self.generation || !enrollment::is_enrolled(sid) || enrollment::is_finished(sid) {
            return false;
        }
        if !cue && now < self.next {
            return true;
        }
        self.next = now + self.schedule.normal;
        match self.check(now) {
            Ok(false) => {
                let _ = registry.end(self.session.harness, self.session.native_id.as_str(), Some(self.generation));
                return false;
            }
            Ok(true) if self.batch.is_none() => self.failures = 0,
            Ok(true) => {}
            Err(_) => {
                self.failures += 1;
                // Stop after repeated transport failures. The next turn
                // still has the inbox and no missing ack marked it read.
                return self.failures < 3;
            }
        }
        if !matches!(registry.renew(self.session.harness, self.session.native_id.as_str(), self.generation), Ok(Renew::Renewed)) {
            return false;
        }
        let _ = attend_presence::heartbeat::touch(self.session.member_id.as_str());
        let interval = if self.activity.elapsed() >= self.schedule.quiet { self.schedule.slow } else { self.schedule.normal };
        self.next = self.batch.unwrap_or(now + interval);
        true
    }

    fn check(&mut self, now: Instant) -> Result<bool> {
        let session = &self.session;
        let token = Some(self.attachment.as_str());
        match invoke(session, token, None)? {
            WakeResult::Gone => return Ok(false),
            WakeResult::Busy(_) => {
                self.activity = now;
                self.batch = None;
                self.held = None;
                release(session.member_id.as_str());
                return Ok(true);
            }
            WakeResult::Idle(_) => {}
            WakeResult::Submitted | WakeResult::Refused | WakeResult::Absent | WakeResult::Unknown | WakeResult::Interrupted(_) => return Err("unexpected submission".into()),
        }
        // Switched off, attend still looks whether the terminal is there, so
        // its host ends with it, and sends nothing.
        if let Some(off) = crate::util::switched_off(Some(session.harness), Path::new(&session.origin)) {
            if let Some(line) = &off.diagnostic {
                note(session, line);
            }
            self.batch = None;
            return Ok(true);
        }
        // A hold is asked about again only so often, since the harness may
        // read the whole thread for it. A turn that runs or ended ends it.
        if self.held.is_some_and(|until| now < until) && hold_mark(session.member_id.as_str()).exists() {
            return Ok(true);
        }
        // Give related signals two seconds to arrive as in the Claude mod.
        // Scan again under the lock at submission, with no reservation held
        // over the wait. A Stop in between owns what it already offered.
        let batch = self.batch.take();
        let mut live = true;
        let mut failed = None;
        crate::cmd::inbox::wake(session, self.generation, &mut |text, id| {
            let due = batch.unwrap_or(now + Duration::from_secs(2));
            if now < due {
                self.batch = Some(due);
                return Ok(false);
            }
            match invoke(session, token, Some((text, id)))? {
                WakeResult::Submitted => {
                    release(session.member_id.as_str());
                    self.activity = now;
                    Ok(true)
                }
                WakeResult::Gone => {
                    live = false;
                    Ok(false)
                }
                // The messages stay pending, for the end of the user's next turn.
                WakeResult::Interrupted(end) => {
                    self.held = std::fs::write(hold_mark(session.member_id.as_str()), end.to_string()).is_ok().then(|| now + self.schedule.slow);
                    Ok(false)
                }
                WakeResult::Refused => {
                    failed = Some("the harness refused the turn");
                    Ok(false)
                }
                // Nothing went out, so nothing is in doubt.
                WakeResult::Absent => {
                    failed = Some("the wake failed before it was sent");
                    Ok(false)
                }
                WakeResult::Unknown => Err("nobody knows whether the wake arrived".into()),
                _ => Ok(false),
            }
        })?;
        if let Some(why) = failed {
            return Err(why.into());
        }
        Ok(live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::HarnessKind;

    /// The schedule of a Codex session in a project whose settings are
    /// `text`. The project's file decides every key a case names, whatever
    /// the user's holds.
    fn codex(name: &str, text: &str) -> Option<[u64; 3]> {
        let dir = std::env::temp_dir().join(format!("attend-schedule-{name}-{}", std::process::id()));
        std::fs::create_dir_all(dir.join(".agents")).unwrap();
        std::fs::write(dir.join(".agents/ways.yaml"), text).unwrap();
        let s = schedule(HarnessKind::Codex, &dir);
        std::fs::remove_dir_all(&dir).unwrap();
        s.map(|s| [s.normal, s.slow, s.quiet].map(|d| d.as_secs()))
    }

    /// Codex's former names still schedule its wake, the core names do the
    /// same and win, and Claude Code's former name starts nothing in Codex.
    ///
    /// References:
    /// - ADR-521 item 1: former names are read as their core names.
    #[test]
    fn a_codex_schedule_reads_the_core_names_and_its_own_former_ones() {
        const FORMER: &str = "harnesses:\n  codex:\n    extensions:\n      attend: {listening: active, poll_seconds: 1, slow_poll_seconds: 2, quiet_minutes: 3}\n";
        // Where no host can wake Codex, off Linux, nothing is scheduled.
        if !HarnessKind::Codex.registered().wakes_through_host() {
            assert_eq!(codex("former", FORMER), None);
            return;
        }
        assert_eq!(codex("former", FORMER), Some([1, 2, 180]));
        assert_eq!(codex("core", "attend: {listening: active, poll_seconds: 4, slow_poll_seconds: 5, quiet_minutes: 6}\n"), Some([4, 5, 360]));
        assert_eq!(codex("both", &format!("attend: {{listening: dormant}}\n{FORMER}")), None, "the core name wins");
        let claude = format!("mods: {{attend: {{listening: active}}}}\n{}", FORMER.replace("active", "dormant"));
        assert_eq!(codex("claude", &claude), None);
    }
}
