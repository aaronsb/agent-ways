// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The post-tool scan: reactive firing through each way's `postcheck.sh`
//! (ADR-123 Decision 5), on PostToolUse and PostToolUseFailure.
//!
//! A way requests firing when its postcheck, fed the hook payload on stdin,
//! exits 0. The requests then pass the same gate predictive firing uses
//! (`show::way_scored`), so a reactive way is shown once to its agent
//! thread like any other, and they share one context budget.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::cmd::show::{self, ContextBudget};
use crate::clock::{Clock, SystemClock};
use crate::session;

/// A way's postcheck, by way id.
#[derive(Debug, PartialEq, Eq)]
pub struct Postcheck {
    pub way_id: String,
    pub script: PathBuf,
    /// Whether it may run. A project-local postcheck is project code, so it
    /// runs only for a trusted project, as a project-local macro does; an
    /// untrusted one still shadows the same id in later roots.
    pub runs: bool,
}

/// A ways root and whether its postchecks may run.
pub struct Root {
    pub dir: PathBuf,
    pub runs: bool,
}

/// The ways roots in precedence order (ADR-143): project, user, core. The
/// project root's postchecks run only when the project is listed in
/// `harness_claude::trusted_project_macros()`, the gate project macros pass.
pub fn roots(project_dir: &str) -> Vec<Root> {
    let project_root = crate::paths::project_ways_dir(Path::new(project_dir));
    let trusted = show::is_project_trusted(project_dir);
    crate::paths::ways_roots(Some(Path::new(project_dir)))
        .into_iter()
        .map(|dir| {
            let runs = if dir == project_root { trusted } else { true };
            Root { dir, runs }
        })
        .collect()
}

/// Every executable `postcheck.sh` under `roots`, one per way id: a way in an
/// earlier root shadows the same id in a later one, as it does for the way
/// itself. Sorted by way id, so the fire order does not follow walk order.
pub fn find(roots: &[Root]) -> Vec<Postcheck> {
    let mut found: std::collections::BTreeMap<String, (PathBuf, bool)> = Default::default();
    for Root { dir: root, runs } in roots.iter().filter(|r| r.dir.is_dir()) {
        let mut here: Vec<(String, PathBuf)> = ways_core::scanner::files(root)
            .filter(|p| p.file_name().is_some_and(|n| n == "postcheck.sh"))
            .filter(|p| show::is_executable(p))
            .filter_map(|p| {
                let way_dir = p.parent()?.strip_prefix(root).ok()?;
                Some((crate::util::path_to_id(way_dir), p))
            })
            .filter(|(id, _)| !id.is_empty())
            .collect();
        here.sort();
        for (id, script) in here {
            found.entry(id).or_insert((script, *runs));
        }
    }
    found.into_iter().map(|(way_id, (script, runs))| Postcheck { way_id, script, runs }).collect()
}

/// How long the postchecks of one hook call may run, together. A postcheck
/// still running then is killed and counts as no request; those that
/// finished keep their answers.
pub const DEADLINE: Duration = Duration::from_secs(3);

/// Run every postcheck that may run, at once, with the payload on stdin; the
/// ids of those that exit 0 within [`DEADLINE`], in the order given. A
/// postcheck sees `CLAUDE_SESSION_ID`, `WAYS_SESSIONS_ROOT` and
/// `WAYS_SESSION_DIR`; its output is discarded.
pub fn requests(checks: &[Postcheck], payload: &str, session_id: &str) -> Vec<String> {
    // The judge and the ways come after the postchecks, inside the same hook
    // deadline, so the postchecks leave them their share.
    requests_within(checks, payload, session_id, crate::hook_deadline::within(DEADLINE, AFTER_POSTCHECKS))
}

/// What the postchecks leave of the hook's deadline for the judge and the
/// ways they ask for.
const AFTER_POSTCHECKS: Duration = Duration::from_secs(5);

fn requests_within(checks: &[Postcheck], payload: &str, session_id: &str, deadline: Duration) -> Vec<String> {
    let root = session::sessions_root();
    let dir = crate::cmd::show::session_dir_var(session_id);
    let payload: Arc<str> = Arc::from(payload);
    let started = Instant::now();
    let mut running: Vec<(usize, Child)> = Vec::new();
    for (i, c) in checks.iter().enumerate().filter(|(_, c)| c.runs) {
        let Some(mut child) = spawn(&c.script, session_id, &root, dir.as_deref()) else { continue };
        if let Some(mut stdin) = child.stdin.take() {
            // Written from its own thread: a payload larger than the pipe
            // buffer would otherwise block on a postcheck that never reads.
            // A postcheck that exits or is killed closes the pipe, and the
            // write ends with an error, which is not one; under the default
            // SIGPIPE a bare write would end `ways` instead.
            let payload = Arc::clone(&payload);
            std::thread::spawn(move || {
                let _ = agent_fmt::write_to_child(&mut stdin, payload.as_bytes());
            });
        }
        running.push((i, child));
    }
    let mut fired = vec![false; checks.len()];
    while !running.is_empty() {
        running.retain_mut(|(i, child)| match child.try_wait() {
            Ok(Some(status)) => {
                fired[*i] = status.success();
                false
            }
            Ok(None) => true,
            Err(_) => false,
        });
        if running.is_empty() {
            break;
        }
        if started.elapsed() >= deadline {
            for (_, child) in &mut running {
                kill(child);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    checks.iter().zip(fired).filter(|(_, f)| *f).map(|(c, _)| c.way_id.clone()).collect()
}

fn spawn(script: &Path, session_id: &str, root: &str, dir: Option<&str>) -> Option<Child> {
    // Unix runs the script by its shebang, in its own process group so a
    // deadline kill reaches what it started; Windows has no shebang, so bash.
    #[cfg(unix)]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new(script);
        c.process_group(0);
        c
    };
    #[cfg(not(unix))]
    let mut cmd = {
        let mut c = Command::new("bash");
        c.arg(script);
        c
    };
    match dir {
        Some(dir) => cmd.env("WAYS_SESSION_DIR", dir),
        None => cmd.env_remove("WAYS_SESSION_DIR"),
    };
    cmd.env("CLAUDE_SESSION_ID", session_id)
        .env("WAYS_SESSIONS_ROOT", root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spawn_unbusy(&SystemClock, &mut cmd).ok()
}

/// Spawns `cmd`, trying again while the kernel says its executable is busy.
/// Linux refuses to exec a file some process still has open for writing, and
/// a child forked by another thread between a writer's open and close holds
/// that descriptor until its own exec. The busy state lasts microseconds, so
/// a script written a moment ago, by an editor or by a test, runs on the
/// next try and not as a failed check. Only Linux returns ETXTBSY (macOS
/// execs the file), so elsewhere the first spawn is the only one.
fn spawn_unbusy(clock: &dyn Clock, cmd: &mut Command) -> std::io::Result<Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                clock.sleep(Duration::from_millis(2));
            }
            other => return other,
        }
    }
}

/// Kill a postcheck past the deadline, its process group first on Unix, and
/// reap it.
fn kill(child: &mut Child) {
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// The post-tool scan for one hook call: the context it injects, empty when
/// nothing fired. A way that fails on the fire path (a malformed file) is
/// skipped; the other requests still fire.
pub fn scan(payload: &str, session_id: &str, project_dir: &str) -> String {
    let mut checks = find(&roots(project_dir));
    checks.retain(|c| show::when_holds(&c.way_id, project_dir));
    let mut context = String::new();
    let mut budget = ContextBudget::hook();
    let ids = requests(&checks, payload, session_id);
    let event: serde_json::Value = serde_json::from_str(payload).unwrap_or_default();
    let hook_event = event["hook_event_name"].as_str().unwrap_or("PostToolUse");
    let tool = event["tool_name"].as_str().unwrap_or("a");
    // The requests pass the relevance judge before any fire is recorded, as
    // every lane's candidates do (#1287).
    crate::cmd::scan::judge_postchecks(session_id, project_dir, hook_event, tool, ids, |id| {
        let Ok(shown) = show::way_scored(id, session_id, "postcheck", None, None, None, Some(&mut budget)) else {
            return "error";
        };
        if !shown.body.is_empty() {
            context.push_str(&shown.body);
            context.push_str("\n\n");
            budget.charge("\n\n");
        }
        shown.outcome.as_str()
    });
    context.trim_end().to_string()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(root: &Path, way: &str, body: &str, mode: u32) -> PathBuf {
        let dir = root.join(way);
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("postcheck.sh");
        // Written beside its name and renamed into place, with its mode set
        // before the rename, so the name never holds a half-written script.
        let tmp = dir.join(".postcheck.sh.tmp");
        std::fs::write(&tmp, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode)).unwrap();
        std::fs::rename(&tmp, &p).unwrap();
        p
    }

    /// A script some thread still has open for writing cannot be exec'd
    /// (ETXTBSY). Renaming a temp file into place does not change that, since
    /// the inode is the same one a concurrent fork can hold open, so the
    /// spawn waits the busy state out. The writer closes at the first wait,
    /// on a clock the test advances; later waits really sleep, so the
    /// retries span the real time production gives them.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_script_busy_for_a_moment_still_runs() {
        use crate::clock::ManualClock;
        let base = std::env::temp_dir().join(format!("ways-postcheck-busy-{}", std::process::id()));
        let p = script(&base, "busy", "exit 0", 0o755);
        let writer = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        let mut direct = Command::new(&p);
        assert_eq!(direct.spawn().unwrap_err().kind(), std::io::ErrorKind::ExecutableFileBusy, "the script is busy while it is open for writing");
        let clock = ManualClock::new().at_first_sleep(move || drop(writer)).really_sleeping_after_the_first();
        let mut cmd = Command::new(&p);
        let status = spawn_unbusy(&clock, &mut cmd).expect("spawned once the writer closed").wait().unwrap();
        assert!(status.success());
        // At least one wait; another test thread forking at the same moment can hold the
        // descriptor a little longer, which is the race the retry is for.
        assert!(clock.elapsed() >= Duration::from_millis(2), "waited for the writer: {:?}", clock.elapsed());
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn find_takes_one_postcheck_per_way_by_precedence() {
        let base = std::env::temp_dir().join(format!("ways-postcheck-find-{}", std::process::id()));
        let (project, core) = (base.join("project"), base.join("core"));
        let shadow = script(&project, "dom/shared", "exit 0", 0o755);
        script(&core, "dom/shared", "exit 0", 0o755);
        let only_core = script(&core, "dom/b/deep", "exit 0", 0o755);
        script(&core, "dom/plain", "exit 0", 0o644); // not executable
        let root = |dir: PathBuf, runs| Root { dir, runs };
        let got = find(&[root(project, false), root(base.join("absent"), true), root(core, true)]);
        assert_eq!(
            got,
            vec![
                Postcheck { way_id: "dom/b/deep".into(), script: only_core, runs: true },
                // An untrusted project's postcheck shadows, and does not run.
                Postcheck { way_id: "dom/shared".into(), script: shadow, runs: false },
            ]
        );
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn requests_are_the_postchecks_that_exit_zero_on_the_payload() {
        let base = std::env::temp_dir().join(format!("ways-postcheck-run-{}", std::process::id()));
        let log = base.join("seen");
        let checks = vec![
            Postcheck { way_id: "a".into(), script: script(&base, "a", "grep -q Edit", 0o755), runs: true },
            Postcheck { way_id: "b".into(), script: script(&base, "b", "exit 1", 0o755), runs: true },
            Postcheck { way_id: "d".into(), script: script(&base, "d", &format!("touch {}", base.join("d-ran").display()), 0o755), runs: false },
            // Reads no stdin and records what it was given.
            Postcheck {
                way_id: "c".into(),
                script: script(&base, "c", &format!("echo \"$CLAUDE_SESSION_ID $WAYS_SESSIONS_ROOT $WAYS_SESSION_DIR\" > {}", log.display()), 0o755),
                runs: true,
            },
        ];
        let got = requests(&checks, r#"{"tool_name":"Edit"}"#, "sess-x");
        assert_eq!(got, vec!["a".to_string(), "c".to_string()]);
        assert_eq!(
            std::fs::read_to_string(&log).unwrap().trim(),
            format!("sess-x {} {}", session::sessions_root(), session::session_dir("sess-x").display())
        );
        assert!(!base.join("d-ran").exists(), "a postcheck that may not run is never spawned");
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn a_hung_postcheck_is_killed_at_the_deadline_and_the_rest_answer() {
        let base = std::env::temp_dir().join(format!("ways-postcheck-hang-{}", std::process::id()));
        let checks = vec![
            Postcheck { way_id: "fast".into(), script: script(&base, "fast", "exit 0", 0o755), runs: true },
            Postcheck { way_id: "hung".into(), script: script(&base, "hung", "sleep 8; exit 0", 0o755), runs: true },
            // Never reads stdin; a 1 MB payload must not block the writer.
            Postcheck { way_id: "deaf".into(), script: script(&base, "deaf", "sleep 0.2; exit 0", 0o755), runs: true },
        ];
        let big = "x".repeat(1 << 20);
        let t = Instant::now();
        let got = requests_within(&checks, &big, "s", Duration::from_millis(800));
        assert!(t.elapsed() < Duration::from_secs(3), "took {:?}", t.elapsed());
        assert_eq!(got, vec!["fast".to_string(), "deaf".to_string()]);
        std::fs::remove_dir_all(&base).ok();
    }

    /// `ways` runs with the default SIGPIPE, which the test harness does not.
    /// The test reruns itself in a child that sets it, and the child feeds a
    /// payload larger than the pipe buffer to a postcheck that exits unread.
    #[test]
    fn a_postcheck_that_exits_unread_does_not_end_ways_under_the_default_sigpipe() {
        const CHILD: &str = "WAYS_TEST_POSTCHECK_SIGPIPE";
        let name = "cmd::hook::post_tool::tests::a_postcheck_that_exits_unread_does_not_end_ways_under_the_default_sigpipe";
        if std::env::var_os(CHILD).is_some() {
            agent_fmt::exit_quietly_on_closed_pipe();
            let base = std::env::temp_dir().join(format!("ways-postcheck-sigpipe-{}", std::process::id()));
            let checks = vec![Postcheck { way_id: "deaf".into(), script: script(&base, "deaf", "exit 0", 0o755), runs: true }];
            let got = requests_within(&checks, &"x".repeat(1 << 20), "s", Duration::from_secs(5));
            // The writer thread outlives the postcheck: give its write time
            // to meet the closed pipe.
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_dir_all(&base).ok();
            assert_eq!(got, vec!["deaf".to_string()]);
            return;
        }
        use std::os::unix::process::ExitStatusExt;
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads", "1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert_eq!(out.status.signal(), None, "the child ended by a signal: {:?}", out.status);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"), "the child ran the test");
    }
}
