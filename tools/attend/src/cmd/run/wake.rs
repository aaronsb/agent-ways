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

fn schedule(session: &SessionRef) -> Option<Schedule> {
    use ways_core::settings;
    if !session.harness.registered().scheduled_wake {
        return None;
    }
    let dir = Path::new(&session.origin);
    let root = settings::project_root(dir);
    let layers = settings::layers(root.as_deref().unwrap_or(dir));
    let keys = agent_settings::Registry::new(vec![&settings::SCHEMA]);
    let read = |name: &str| {
        let bound = keys.lookup(name)?;
        agent_settings::load::resolve(bound.spec, &bound.bound, &layers).value
    };
    let key = format!("harnesses.{}.extensions.attend", session.harness);
    if read(&format!("{key}.listening"))?.as_str()? != "active" {
        return None;
    }
    let seconds = |field: &str| read(&format!("{key}.{field}"))?.as_u64();
    Some(Schedule {
        normal: Duration::from_secs(seconds("poll_seconds")?),
        slow: Duration::from_secs(seconds("slow_poll_seconds")?),
        quiet: Duration::from_secs(seconds("quiet_minutes")? * 60),
    })
}

pub(crate) fn start(session: &SessionRef, generation: u64) -> Result<()> {
    if schedule(session).is_none() {
        return Ok(());
    }
    // The hook returns immediately. Keep no pipe to the short-lived hook,
    // and use the adapter's attachment as the lifetime of this host.
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.args([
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
    Ok(())
}

fn invoke(session: &SessionRef, attachment: Option<&str>, message: Option<&str>) -> Result<WakeResult> {
    let host = session.harness.registered().host.ok_or("no wake host")?;
    let path = std::env::current_exe()?.with_file_name(format!("{host}{}", std::env::consts::EXE_SUFFIX));
    let request =
        WakeRequest { session: session.clone(), attachment: attachment.map(str::to_owned), message: message.map(str::to_owned) };
    let bytes = serde_json::to_vec(&request)?;
    let mut child = Command::new(path).arg("wake").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let sent = child.stdin.take().unwrap().write_all(&bytes);
    let output = child.wait_with_output()?;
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
        let schedule = schedule(&session)?;
        // A first hook can run while the app server is still bringing
        // up the thread. Retry a transport error, never an ambiguous TUI.
        let first = invoke(&session, None, None).or_else(|_| {
            std::thread::sleep(Duration::from_secs(1));
            invoke(&session, None, None)
        });
        let attachment = match first.ok()? {
            WakeResult::Busy(t) | WakeResult::Idle(t) => t,
            _ => return None,
        };
        let now = Instant::now();
        Some(Self { session, generation, attachment, schedule, activity: now, next: now, batch: None, failures: 0 })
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
                return Ok(true);
            }
            WakeResult::Idle(_) => {}
            WakeResult::Submitted => return Err("unexpected submission".into()),
        }
        // Give related signals two seconds to arrive as in the Claude mod.
        // Scan again under the lock at submission, with no reservation held
        // over the wait. A Stop in between owns what it already offered.
        let batch = self.batch.take();
        let mut live = true;
        crate::cmd::inbox::wake(session, self.generation, &mut |text| {
            let due = batch.unwrap_or(now + Duration::from_secs(2));
            if now < due {
                self.batch = Some(due);
                return Ok(false);
            }
            match invoke(session, token, Some(text))? {
                WakeResult::Submitted => {
                    self.activity = now;
                    Ok(true)
                }
                WakeResult::Gone => {
                    live = false;
                    Ok(false)
                }
                _ => Ok(false),
            }
        })?;
        Ok(live)
    }
}
