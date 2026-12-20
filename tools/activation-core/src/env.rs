// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the driver asks of the host: the processes that run, and the
//! harness commands it runs. Both are traits, so a test gives the driver a
//! fake list of processes and a stub program.

use harness_api::activation::Program;
use std::time::Duration;

/// One process, as the running-harness rule sees it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Proc {
    pub pid: u32,
    pub argv: Vec<String>,
}

/// The processes of this user, and the repair's own ancestry.
pub trait Processes {
    /// Every process of the current user; an error when the platform
    /// cannot list them.
    fn list(&self) -> Result<Vec<Proc>, String>;
    /// The repair's own process and its ancestors.
    fn ancestors(&self) -> Vec<u32>;
}

/// The host's processes, through `host-process`.
pub struct HostProcesses;

impl Processes for HostProcesses {
    fn list(&self) -> Result<Vec<Proc>, String> {
        host_process::list_user_processes()
            .map(|ps| ps.into_iter().map(|p| Proc { pid: p.pid, argv: p.argv }).collect())
            .map_err(|e| e.to_string())
    }

    fn ancestors(&self) -> Vec<u32> {
        host_process::ancestors(std::process::id())
    }
}

/// Whether `p` runs one of `programs` and none of `exclude`.
pub fn runs_harness(p: &Proc, programs: &[Program], exclude: &[String]) -> bool {
    let Some((exe, args)) = p.argv.split_first() else { return false };
    let name = host_process::base_name(exe);
    if exclude.iter().any(|rule| {
        rule == &name || rule.split_once(' ').is_some_and(|(program, tail)| {
            name == program && args.iter().map(String::as_str).eq(tail.split_whitespace())
        })
    }) {
        return false;
    }
    programs.iter().any(|prog| host_process::runs_program(&p.argv, &prog.program, &prog.package))
}

/// What a harness command printed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a harness's own command line.
pub trait Runner {
    fn run(&self, program: &str, args: &[String], env: &[(String, String)]) -> Result<Output, String>;
}

/// Runs a command on the host, killed past a timeout.
pub struct SystemRunner {
    pub timeout: Duration,
}

impl Default for SystemRunner {
    fn default() -> Self {
        SystemRunner { timeout: Duration::from_secs(60) }
    }
}

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[String], env: &[(String, String)]) -> Result<Output, String> {
        use std::io::Read;
        let mut cmd = std::process::Command::new(program);
        cmd.args(args).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().map_err(|e| format!("running {program}: {e}"))?;
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let out_reader = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stdout.read_to_string(&mut s);
            s
        });
        let err_reader = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = stderr.read_to_string(&mut s);
            s
        });
        let started = std::time::Instant::now();
        let status = loop {
            match child.try_wait().map_err(|e| format!("waiting for {program}: {e}"))? {
                Some(status) => break status,
                None if started.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("{program} did not finish within {}s", self.timeout.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        };
        Ok(Output { success: status.success(), stdout: out_reader.join().unwrap_or_default(), stderr: err_reader.join().unwrap_or_default() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_harness_process_is_told_from_a_helper_and_an_excluded_one() {
        let programs = [Program { program: "tool".into(), package: "@acme/tool".into() }];
        let p = |argv: &[&str]| Proc { pid: 1, argv: argv.iter().map(|s| s.to_string()).collect() };
        assert!(runs_harness(&p(&["/usr/bin/tool", "run"]), &programs, &[]));
        assert!(runs_harness(&p(&["node", "/x/node_modules/@acme/tool/bin/t.js"]), &programs, &[]));
        assert!(!runs_harness(&p(&["/usr/bin/tool-helper"]), &programs, &[]));
        assert!(!runs_harness(&p(&["/usr/bin/tool"]), &programs, &["tool".into()]));
        let helpers = ["tool daemon updater".into()];
        assert!(!runs_harness(&p(&["/usr/bin/tool", "daemon", "updater"]), &programs, &helpers));
        assert!(runs_harness(&p(&["tool", "daemon"]), &programs, &helpers));
        assert!(runs_harness(&p(&["tool", "daemon updater"]), &programs, &helpers));
        assert!(runs_harness(&p(&["tool", "daemon", "updater", "run"]), &programs, &helpers));
    }

    #[cfg(unix)]
    #[test]
    fn the_system_runner_returns_output_and_stops_a_hung_command() {
        let r = SystemRunner::default();
        let out = r.run("sh", &["-c".into(), "printf \"$X\"; exit 3".into()], &[("X".into(), "hi".into())]).unwrap();
        assert_eq!((out.success, out.stdout.as_str()), (false, "hi"));
        let slow = SystemRunner { timeout: Duration::from_millis(200) };
        assert!(slow.run("sleep", &["5".into()], &[]).unwrap_err().contains("did not finish"));
    }
}
