// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Sessions of any harness through the CLI: `attend session register`
//! gives a Codex thread a member id and the next name in its directory, a
//! resume elsewhere keeps both, its tool shell sends as that member under
//! `codex:`, a late end from an older attachment ends nothing, and a shell
//! of a thread that never registered cannot send as the person at the
//! machine.
//!
//! References:
//! - ADR-420 items 2 to 4.

mod common;
use common::Fixture;
use std::ffi::OsStr;

const THREAD_VAR: &str = "CODEX_THREAD_ID";

/// `attend session register --json` for a Codex thread at `cwd`.
fn register_at(f: &Fixture, thread: &str, cwd: &str) -> serde_json::Value {
    let out = f.attend(&["session", "register", "--harness", "codex", "--session", thread, "--cwd", cwd, "--json"]);
    assert!(out.status.success(), "register: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn register(f: &Fixture, thread: &str) -> (String, String) {
    let v = register_at(f, thread, &f.origin);
    (v["member_id"].as_str().unwrap().to_string(), v["name"].as_str().unwrap().to_string())
}

/// The fixture's Claude Code session holds the bare name in its directory,
/// as its sensor host's registration leaves it, and is live by heartbeat.
fn claude_holds_the_bare_name(f: &Fixture) {
    let hb = f.heartbeat(&f.sid);
    std::fs::create_dir_all(hb.parent().unwrap()).unwrap();
    std::fs::write(&hb, "").unwrap();
    let registry = attend_instances::Registry::with_liveness(f.cache().join("instances"), |_| true);
    assert_eq!(registry.register(&f.origin, &f.sid).unwrap(), attend_instances::BARE);
}

fn nickname(f: &Fixture) -> String {
    agent_identity::Identity::for_cwd(&f.origin, agent_theme::ColorDepth::NoColor).nickname.to_string()
}

fn codex_id(thread: &str) -> String {
    harness_api::MemberId::derive(harness_api::HarnessKind::Codex, &harness_api::NativeId::new(thread).unwrap()).to_string()
}

/// Every line written to `#open`.
fn open_lines(f: &Fixture) -> Vec<String> {
    let open = f.signals().join(attend_groups::BROADCAST_DIR);
    std::fs::read_dir(&open).map(|d| d.flatten().map(|e| std::fs::read_to_string(e.path()).unwrap()).collect()).unwrap_or_default()
}

#[test]
fn a_registered_codex_thread_takes_the_next_name_and_sends_as_itself() {
    let f = Fixture::new("harness-register");
    claude_holds_the_bare_name(&f);
    let (member, name) = register(&f, "thread-1");
    assert_eq!(member, codex_id("thread-1"));
    assert!(attend_groups::is_agent_member(&member), "UUID-shaped: {member}");
    assert_eq!(name, format!("{}-alpha", nickname(&f)), "the allocator hands the second live session alpha");

    // From a Codex tool shell no Claude Code session owns, elsewhere on disk.
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-1"))];
    let (whoami, sent) = f.without_session(|| {
        let mut cmd = f.command();
        cmd.current_dir(&f.home).env(THREAD_VAR, "thread-1");
        let whoami = cmd.args(["peer", "whoami", "--machine"]).output().unwrap();
        (whoami, f.attend_with(&["message", "send", "hello from codex"], &env))
    });
    let whoami = String::from_utf8_lossy(&whoami.stdout);
    assert!(whoami.contains(&format!("session_id={member}\n")), "{whoami}");
    assert!(whoami.contains(&format!("origin_path={}\n", f.origin)), "the origin is the registered one, not the shell's cwd: {whoami}");
    assert!(sent.status.success(), "send: {}", String::from_utf8_lossy(&sent.stderr));

    let line = open_lines(&f).into_iter().find(|l| l.contains("hello from codex")).expect("the post on #open");
    assert!(line.starts_with(&format!("codex:{member}|")), "{line}");
    assert!(line.contains(&format!("|from_kind:agent|from_id:{member}|")), "{line}");
}

/// A resume registered from another directory keeps the member id, the
/// first origin and the name.
#[test]
fn a_resume_from_another_directory_keeps_the_id_origin_and_name() {
    let f = Fixture::new("harness-resume");
    let (member, name) = register(&f, "thread-r");
    let elsewhere = f.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let again = register_at(&f, "thread-r", &elsewhere.to_string_lossy());
    assert_eq!((again["member_id"].as_str(), again["origin"].as_str(), again["name"].as_str()), (Some(member.as_str()), Some(f.origin.as_str()), Some(name.as_str())));
    assert_eq!(again["generation"], 2);
}

/// Two Codex threads in one directory get the bare name and alpha.
#[test]
fn two_codex_sessions_in_one_directory_get_bare_and_alpha() {
    let f = Fixture::new("harness-two");
    let (_, first) = register(&f, "thread-a");
    let (_, second) = register(&f, "thread-b");
    assert_eq!((first, second), (nickname(&f), format!("{}-alpha", nickname(&f))));
}

/// The binding lives under the state directory: a cleared cache keeps the
/// member's origin, though the registration comes from elsewhere.
#[test]
fn the_origin_survives_a_cleared_cache() {
    let f = Fixture::new("harness-cache");
    let (member, _) = register(&f, "thread-c");
    std::fs::remove_dir_all(f.cache()).unwrap();
    let again = register_at(&f, "thread-c", "/elsewhere");
    assert_eq!((again["member_id"].as_str(), again["origin"].as_str()), (Some(member.as_str()), Some(f.origin.as_str())));
}

/// A late end from the first attachment leaves the resumed session
/// sending; an end of the current one stops it.
#[test]
fn a_late_end_from_an_older_attachment_ends_nothing() {
    let f = Fixture::new("harness-late-end");
    register(&f, "thread-e");
    assert_eq!(register(&f, "thread-e").0, codex_id("thread-e"));
    let end = |generation: Option<&str>| {
        let mut args = vec!["session", "end", "--harness", "codex", "--session", "thread-e", "--json"];
        args.extend(generation.map(|g| ["--generation", g]).into_iter().flatten());
        serde_json::from_str::<serde_json::Value>(&f.ok(&args)).unwrap()
    };
    assert_eq!(end(Some("1"))["ended"], false);
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-e"))];
    let sent = f.without_session(|| f.attend_with(&["message", "send", "still here"], &env));
    assert!(sent.status.success(), "the resumed session still sends: {}", String::from_utf8_lossy(&sent.stderr));
    assert_eq!(end(Some("2"))["ended"], true);
    let refused = f.without_session(|| f.attend_with(&["message", "send", "gone"], &env));
    assert_eq!(refused.status.code(), Some(3), "an ended session's shell is refused");
}

#[test]
fn an_unregistered_codex_thread_cannot_send_as_the_operator() {
    let f = Fixture::new("harness-unbound");
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-unknown"))];
    for args in [&["message", "send", "who am i"][..], &["message", "reply", "--to", "aaron", "who am i"][..]] {
        let out = f.without_session(|| f.attend_with(args, &env));
        assert_eq!(out.status.code(), Some(3), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stderr).contains("has not registered"));
    }
    assert!(open_lines(&f).is_empty(), "nothing posted");
    assert!(!f.signals().exists() || walk(&f.signals()).iter().all(|l| !l.contains("who am i")), "nothing written anywhere");
}

/// A Claude Code session registers under its own session id.
#[test]
fn a_claude_code_session_registers_under_its_own_id() {
    let f = Fixture::new("harness-claude");
    let sid = "0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60";
    let out = f.ok(&["session", "register", "--harness", "claude-code", "--session", sid, "--cwd", &f.origin, "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["member_id"].as_str(), v["harness"].as_str()), (Some(sid), Some("claude-code")));
}

#[test]
fn a_registration_with_a_relative_cwd_or_an_unknown_harness_is_refused() {
    let f = Fixture::new("harness-refused");
    let rel = f.attend(&["session", "register", "--harness", "codex", "--session", "t", "--cwd", "proj"]);
    assert_eq!(rel.status.code(), Some(3));
    let unknown = f.attend(&["session", "register", "--harness", "gemini", "--session", "t", "--cwd", &f.origin]);
    assert_eq!(unknown.status.code(), Some(3));
}

/// The text of every file under `dir`.
fn walk(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![std::fs::read_to_string(e.path()).unwrap_or_default()] })
                .collect()
        })
        .unwrap_or_default()
}
