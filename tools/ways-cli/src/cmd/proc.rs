// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Running a child process under a time limit. Used for the `claude` CLI
//! calls of a repair ([`super::mcp_register`], [`super::attend_mod`]), for way
//! macros ([`super::show`]) and for the `attend` call of the pre-compact hook
//! ([`super::hook`]).

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::clock::{Clock, SystemClock};

/// Why [`output_within`] gave no stdout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProcError {
    /// The command could not be started, or could not be waited on.
    Spawn(String),
    /// It ran past its limit and was killed.
    TimedOut(Duration),
    /// It exited non-zero: its stderr, or its exit code when stderr was empty.
    Failed(String),
}

impl std::fmt::Display for ProcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Spawn(e) | Self::Failed(e) => f.write_str(e),
            Self::TimedOut(limit) => write!(f, "timed out after {}s", limit.as_secs_f64()),
        }
    }
}

/// Run `cmd` with stdin closed and its output captured, killing it once
/// `limit` has passed: on Unix its whole process group, so what it started
/// dies with it. Its stdout on success.
///
/// The child runs in a process group of its own. A Ctrl-C at the terminal
/// then stops `ways` and not the child, which finishes on its own: for a
/// `claude` call, one short local edit of Claude Code's plugin or MCP config
/// that a signal mid-write could leave half done. The cost is the other
/// side: when `ways` itself is killed before `limit` (Claude Code timing out
/// or cancelling the hook that runs a macro), the child's group is not
/// signalled and the child runs on as an orphan. On Windows only the direct
/// child is killed at the limit.
///
/// A busy executable is waited out by [`retry_if_busy`]. `limit` bounds the
/// child's own run, so it starts once the child has started; the tries before
/// that, 80 ms of waiting at most, come on top of it.
pub(crate) fn output_within(cmd: Command, limit: Duration) -> Result<String, ProcError> {
    output_within_on(&SystemClock, cmd, limit)
}

/// [`output_within`], waiting out a busy executable on `clock`.
fn output_within_on(clock: &dyn Clock, mut cmd: Command, limit: Duration) -> Result<String, ProcError> {
    use std::io::Read;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = retry_if_busy_on(clock, || cmd.spawn()).map_err(|e| ProcError::Spawn(e.to_string()))?;
    // Read both pipes on threads, so a child that fills one never blocks.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait().map_err(|e| ProcError::Spawn(e.to_string()))? {
            Some(status) => break status,
            None if Instant::now() >= deadline => {
                #[cfg(unix)]
                let _ = Command::new("kill")
                    .args(["-KILL", "--", &format!("-{}", child.id())])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProcError::TimedOut(limit));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    if status.success() {
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    } else {
        let e = String::from_utf8_lossy(&stderr).trim().to_string();
        Err(ProcError::Failed(if e.is_empty() { format!("exit {}", status.code().unwrap_or(-1)) } else { e }))
    }
}

/// Run `spawn`, trying again a few times while the executable is busy. A file
/// written a moment ago, by this process or a parallel one, refuses to exec
/// with ETXTBSY while a forked child still holds its write handle. That clears
/// in milliseconds, so a few short retries tell it apart from a broken binary.
pub(crate) fn retry_if_busy<T>(spawn: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    retry_if_busy_on(&SystemClock, spawn)
}

/// [`retry_if_busy`], waiting between tries on `clock`.
fn retry_if_busy_on<T>(clock: &dyn Clock, mut spawn: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const TRIES: u32 = 5;
    let mut tries = 1;
    loop {
        match spawn() {
            Err(e) if tries < TRIES && e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                tries += 1;
                clock.sleep(Duration::from_millis(20));
            }
            other => return other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A busy binary is tried again a bounded number of times.
    #[test]
    fn a_busy_binary_is_retried_a_few_times() {
        let busy = || std::io::Error::from(std::io::ErrorKind::ExecutableFileBusy);
        let mut n = 0;
        let r = retry_if_busy(|| {
            n += 1;
            if n < 3 { Err(busy()) } else { Ok(n) }
        });
        assert_eq!(r.unwrap(), 3);
        let mut n = 0;
        let r: std::io::Result<()> = retry_if_busy(|| {
            n += 1;
            Err(busy())
        });
        assert!(r.is_err());
        assert_eq!(n, 5, "unbounded or no retry");
        let mut n = 0;
        let r: std::io::Result<()> = retry_if_busy(|| {
            n += 1;
            Err(std::io::ErrorKind::NotFound.into())
        });
        assert!(r.is_err());
        assert_eq!(n, 1, "retried an error that is not busy");
    }

    /// A program still open for writing refuses to start, and
    /// `output_within` runs it once the writer has closed it. The writer
    /// closes at the first wait, on a clock the test advances; later waits
    /// really sleep, for a parallel test whose fork holds the descriptor a
    /// little longer. Only Linux refuses to exec such a file, and its kernels
    /// 6.11.0 to 6.11.10 and 6.12.0 to 6.12.1 do not: the test fails there.
    ///
    /// References:
    /// - #1570: a stub written a moment ago failed the hook that ran it.
    #[cfg(target_os = "linux")]
    #[test]
    fn output_within_waits_out_a_busy_program() {
        use crate::clock::ManualClock;
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-proc-busy-{}", std::process::id())));
        let bin = dir.join("stub");
        std::fs::write(&bin, "#!/bin/sh\necho ran\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let writer = std::fs::File::options().append(true).open(&bin).unwrap();
        let busy = Command::new(&bin).spawn().expect_err("the open writer keeps the program busy, except on Linux 6.11.0 to 6.11.10 and 6.12.0 to 6.12.1");
        assert_eq!(busy.kind(), std::io::ErrorKind::ExecutableFileBusy);
        let clock = ManualClock::new().at_first_sleep(move || drop(writer)).really_sleeping_after_the_first();
        let out = output_within_on(&clock, Command::new(&bin), Duration::from_secs(5));
        assert_eq!(out.as_deref(), Ok("ran\n"));
        assert!(clock.elapsed() >= Duration::from_millis(20), "waited for the writer: {:?}", clock.elapsed());
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_call_is_killed_at_its_limit() {
        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 5"]);
        let started = Instant::now();
        let limit = Duration::from_millis(200);
        assert_eq!(output_within(slow, limit), Err(ProcError::TimedOut(limit)));
        assert!(started.elapsed() < Duration::from_secs(3), "killed, not waited out");
        let mut fine = Command::new("sh");
        fine.args(["-c", "echo out; echo err >&2"]);
        assert_eq!(output_within(fine, Duration::from_secs(5)).unwrap(), "out\n");
        let mut failing = Command::new("sh");
        failing.args(["-c", "echo why >&2; exit 3"]);
        assert_eq!(output_within(failing, Duration::from_secs(5)), Err(ProcError::Failed("why".into())));
        assert_eq!(ProcError::TimedOut(Duration::from_secs(60)).to_string(), "timed out after 60s");
    }

    /// What the timed-out call started dies with it: its process group is
    /// killed, not only the direct child.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_timeout_kills_what_the_call_started() {
        let pidfile = std::env::temp_dir().join(format!("ways-output-within-{}", std::process::id()));
        let mut slow = Command::new("sh");
        slow.args(["-c", &format!("sleep 30 & echo $! > {}; wait", pidfile.display())]);
        // The deadline outlasts the shell's start on a loaded runner, so the
        // pidfile exists when the kill lands; it does not lengthen the wait
        // beyond the deadline itself.
        assert!(matches!(output_within(slow, Duration::from_secs(3)), Err(ProcError::TimedOut(_))));
        let pid = std::fs::read_to_string(&pidfile).unwrap().trim().to_string();
        std::fs::remove_file(&pidfile).ok();
        // Reaped by init once killed; the poll ends as soon as it is gone,
        // and gives a slow runner 10 s to get there. A killed process reads
        // `Z` until it is reaped and `X` while it is being reaped.
        let alive = || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z ") && !s.contains(") X "));
        for _ in 0..500 {
            if !alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(), "the grandchild {pid} outlived the timeout");
    }
}
