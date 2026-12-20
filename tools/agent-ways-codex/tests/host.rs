// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The Codex host binary end to end: a fixture payload on stdin, the
//! output and the exit code Codex reads.
//!
//! The ways operation reaches the engine through the `ways` binary that
//! `WAYS_BIN` names. These tests name a stub, or none at all, so they never
//! run the operator's install; `ways-cli/tests/codex_paired.rs` runs the
//! real engine.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run(stdin: &[u8]) -> Output {
    run_with(stdin, "/nonexistent/ways")
}

/// Runs the host with `ways` as the ways engine.
fn run_with(stdin: &[u8], ways: &str) -> Output {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let home = std::env::temp_dir().join(format!("ways-host-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_agent-ways-codex"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("XDG_RUNTIME_DIR", &home)
        .env("WAYS_BIN", ways)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the host starts");
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    std::fs::remove_dir_all(home).unwrap();
    out
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../harness-codex/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// With no engine to reach, the ways operation adds nothing and the host
/// still answers every event.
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

/// The host with a stub engine: the text it returns reaches Codex's output,
/// and its commit runs only once that output is written. A Stop, a re-entered
/// Stop and a finished tool start no engine at all.
#[cfg(unix)]
#[test]
fn the_ways_text_is_rendered_and_its_commit_runs_after_the_write() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("agent-ways-codex-stub-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log");
    let stub = dir.join("ways");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\ncase \"$2\" in\ninject) cat > /dev/null; echo inject >> {log}; printf '%s' '{{\"protocol\":{protocol},\"additional_context\":\"guide\",\"commit\":[{{\"w\":1}}]}}' ;;\ncommit) printf 'commit %s\\n' \"$(cat)\" >> {log} ;;\nesac\n",
            log = log.display(),
            protocol = ways_hooks::PROTOCOL
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ways = stub.to_str().unwrap();

    let out = run_with(&fixture("prompt-submit"), ways);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let written: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(written, serde_json::json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "guide"}}));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "inject\ncommit [{\"w\":1}]\n");

    std::fs::remove_file(&log).unwrap();
    for name in ["stop-initial", "stop-reentry", "post-exec-command"] {
        let out = run_with(&fixture(name), ways);
        assert_eq!(out.status.code(), Some(0), "{name}");
    }
    assert!(!log.exists(), "no engine ran for a Stop or a finished tool");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn protocol_returns_the_adapters_own_spec_and_rejects_skew() {
    let app = std::env::temp_dir().join("app with $paces");
    let user = app.join("someone");
    let home = user.join("custom");
    let query = |version| Command::new(env!("CARGO_BIN_EXE_agent-ways-codex"))
        .env("HOME", &user).env("CODEX_HOME", &home).env("WAYS_ACTIVATION_APP", &app)
        .args(["activation", "spec", "--protocol", version]).output().unwrap();
    let got: harness_api::ActivationSpec = serde_json::from_slice(&query("1").stdout).unwrap();
    assert_eq!(got, harness_codex::activation::spec(&app, &home, &user));
    let bad = query("2");
    assert!(!bad.status.success() && bad.stdout.is_empty());
}
