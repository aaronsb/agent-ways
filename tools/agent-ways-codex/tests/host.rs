// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The Codex host binary end to end: a fixture payload on stdin, the
//! output and the exit code Codex reads.
//!
//! The shared operations are still a placeholder that returns an empty
//! output, so every event writes nothing but a Stop, which writes `{}`.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-ways-codex"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the host starts");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    child.wait_with_output().unwrap()
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../harness-codex/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn every_fixture_runs_and_only_a_stop_writes() {
    for name in ["session-start", "prompt-submit", "pre-exec-command", "post-exec-command", "pre-apply-patch", "stop-initial", "stop-reentry"] {
        let out = run(&fixture(name));
        assert_eq!(out.status.code(), Some(0), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        let expected = if name.starts_with("stop") { "{}\n" } else { "" };
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{name}");
    }
}

#[test]
fn a_payload_it_cannot_decode_exits_one_with_the_reason_on_stderr() {
    let out = run(br#"{"session_id":"t","cwd":"/c","hook_event_name":"SessionEnd"}"#);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("agent-ways-codex: ") && stderr.contains("SessionEnd"), "{stderr}");
}
