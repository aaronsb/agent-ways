// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways hook <event>` as settings.json names it: Claude Code reads exit 2
//! from a prompt or Stop hook as "block", so a Claude Code event exits 0
//! whatever fails, and says why on stderr. `inject`, which another
//! harness's host calls and reads the status of, exits 1 on its own error.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("ways-hook-exit-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// `ways hook <args>` with `stdin` on its standard input, in a sandbox of
/// its own.
fn hook(dir: &Dir, args: &[&str], stdin: &[u8]) -> Output {
    hook_with(dir, args, stdin, &[])
}

/// [`hook`] with `env` set besides.
fn hook_with(dir: &Dir, args: &[&str], stdin: &[u8], env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
    cmd.envs(env.iter().copied());
    cmd.arg("hook").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (var, sub) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_RUNTIME_DIR", "run"),
    ] {
        cmd.env(var, dir.0.join(sub));
    }
    for var in ["CLAUDE_PROJECT_DIR", "CLAUDE_AGENT_ID", "CLAUDE_CONFIG_DIR", "WAYS_AGENT_SOCK", "WAYS_HOOK_TEST_PANIC"] {
        if !env.iter().any(|(k, _)| *k == var) {
            cmd.env_remove(var);
        }
    }
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn an_unknown_event_exits_0_and_says_why() {
    let dir = scratch("unknown");
    let out = hook(&dir, &["no-such-event"], b"{}");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no-such-event"), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stdout.is_empty());
}

#[test]
fn a_missing_event_exits_0() {
    let dir = scratch("missing");
    let out = hook(&dir, &[], b"{}");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn an_event_that_fails_exits_0_and_says_why() {
    // A payload that is not UTF-8 fails the read before anything runs.
    let dir = scratch("failing");
    for event in ["prompt", "stop", "state"] {
        let out = hook(&dir, &[event], &[0xff, 0xfe, 0x00]);
        assert_eq!(out.status.code(), Some(0), "{event}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stderr).contains("ways hook:"), "{event}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(out.stdout.is_empty(), "{event}");
    }
}

/// A debug build panics on `WAYS_HOOK_TEST_PANIC`, after the hook installs
/// its panic handler.
#[cfg(debug_assertions)]
#[test]
fn a_panic_exits_0_and_says_why() {
    let dir = scratch("panic");
    let out = hook_with(&dir, &["prompt"], b"{}", &[("WAYS_HOOK_TEST_PANIC", "1")]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{err}");
    assert!(err.contains("WAYS_HOOK_TEST_PANIC is set"), "{err}");
    assert!(out.stdout.is_empty());
}

#[test]
fn inject_reports_its_own_failure_to_its_host_never_with_2() {
    let dir = scratch("inject");
    let out = hook(&dir, &["inject"], b"not a call");
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
}
