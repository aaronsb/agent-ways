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
        #[cfg(unix)]
        let mut cmd = f.under(&["codex"], None, std::path::Path::new(env!("CARGO_BIN_EXE_attend")));
        #[cfg(not(unix))]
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

/// `message inbox --json` gives a typed sender's kind and id, so a reader
/// takes them without parsing `from`.
///
/// References:
/// - ADR-420 item 3: readers take `from_kind` and `from_id` first.
#[test]
fn the_inbox_json_carries_the_typed_sender() {
    let f = Fixture::new("harness-inbox-typed");
    let (member, _) = register(&f, "thread-i");
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-i"))];
    let sent = f.without_session(|| f.attend_with(&["message", "send", "typed hello"], &env));
    assert!(sent.status.success(), "send: {}", String::from_utf8_lossy(&sent.stderr));
    let v: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "--json"])).unwrap();
    let m = v["messages"].as_array().unwrap().iter().find(|m| m["message"] == "typed hello").expect("the post in the inbox");
    assert_eq!(m["from_kind"].as_str(), Some("agent"), "{m}");
    assert_eq!(m["from_id"].as_str(), Some(member.as_str()), "{m}");
    assert_eq!(m["from"].as_str(), Some(format!("codex:{member}").as_str()), "the legacy field is unchanged: {m}");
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
    let mut verbs = vec![&["message", "send", "who am i"][..]];
    // `reply` is compiled only with the peers sensor.
    if cfg!(feature = "sensor-peers") {
        verbs.push(&["message", "reply", "--to", "aaron", "who am i"][..]);
    }
    for args in verbs {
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

/// A Claude Code session wins over a `CODEX_THREAD_ID` its shell inherited,
/// whether that thread registered or not: the send lands as `claude:`.
#[test]
fn a_claude_code_session_wins_over_an_inherited_thread() {
    let f = Fixture::new("harness-claude-wins");
    register(&f, "thread-w");
    for (thread, text) in [("thread-w", "claude with a registered thread"), ("thread-unknown", "claude with an unregistered thread")] {
        let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new(thread))];
        let out = f.attend_with(&["message", "send", text], &env);
        assert!(out.status.success(), "{thread}: {}", String::from_utf8_lossy(&out.stderr));
        let line = open_lines(&f).into_iter().find(|l| l.contains(text)).expect("the post on #open");
        assert!(line.starts_with(&format!("claude:{}|", f.sid)), "{line}");
    }
}

/// An unbound shell acts as the session in no verb: joining a channel is
/// refused before anything is written.
#[test]
fn an_unbound_shell_joins_no_channel() {
    let f = Fixture::new("harness-unbound-join");
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-unknown"))];
    let out = f.without_session(|| f.attend_with(&["channel", "join", "deploy"], &env));
    assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("has not registered"));
    assert!(!attend_groups::load_groups(&f.signals()).contains_key("deploy"), "no channel made");
}

/// With `--json`, a gated verb's refusal is the one JSON document on
/// stdout.
///
/// References:
/// - ADR-185: a refusal is the one JSON document on stdout.
#[test]
fn an_unbound_shells_json_refusal_is_one_document() {
    let f = Fixture::new("harness-unbound-json");
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-unknown"))];
    let out = f.without_session(|| f.attend_with(&["channel", "join", "deploy", "--json"], &env));
    assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!((v["error"]["kind"].as_str(), v["error"]["harness"].as_str()), (Some("unbound_session"), Some("codex")), "{v}");
    assert!(v["message"].as_str().is_some_and(|m| m.contains("has not registered")), "{v}");
}

/// With `--json`, a send from an unbound shell, which its verb refuses,
/// names the harness as the gate's refusal does.
#[test]
fn an_unbound_shells_json_send_refusal_names_the_harness() {
    let f = Fixture::new("harness-unbound-send-json");
    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-unknown"))];
    let out = f.without_session(|| f.attend_with(&["message", "send", "--json", "who am i"], &env));
    assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("one JSON document");
    assert_eq!(v["error"]["kind"].as_str(), Some("unbound_session"), "{v}");
    assert_eq!(v["error"]["harness"].as_str(), Some("codex"), "{v}");
}

/// One agent started from the other's shell inherits its variable. A send is
/// the nearest agent's, or refused with the reason; it is never the other
/// agent's nor, for an agent in the other's shell, the person's. A Claude Code
/// session whose record is still to come, with no Codex above it, sends as it
/// did before the rule.
///
/// References:
/// - ADR-420 item 2, Discover: the nearest harness process owns the caller.
#[cfg(unix)]
#[test]
fn a_nested_agent_sends_as_itself_or_not_at_all() {
    let f = Fixture::new("harness-nested");
    let (member, _) = register(&f, "thread-n");
    let sid = "0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60";
    let attend = std::path::Path::new(env!("CARGO_BIN_EXE_attend"));
    let thread = (THREAD_VAR, OsStr::new("thread-n"));
    let claude = ("CLAUDE_CODE_SESSION_ID", OsStr::new(sid));
    // Who the post is from, or attend's refusal.
    let sender = |chain: &[&str], record: Option<&str>, env: &[(&str, &OsStr)]| {
        let text = format!("from {chain:?} {record:?} {}", env.len());
        let out = f.without_session(|| f.under(chain, record, attend).args(["message", "send", &text]).envs(env.iter().copied()).output().unwrap());
        match open_lines(&f).into_iter().find(|l| l.contains(&text)) {
            Some(line) => line.split('|').next().unwrap().to_string(),
            None => format!("exit {:?}: {}", out.status.code(), String::from_utf8_lossy(&out.stderr)),
        }
    };
    let (as_claude, as_codex) = (format!("claude:{sid}"), format!("codex:{member}"));
    let mut wrong = Vec::new();
    let mut check = |what: &str, got: String, want: &[&str]| {
        if !want.iter().all(|w| got.contains(w)) {
            wrong.push(format!("{what}: {got:?}, not {want:?}"));
        }
    };
    check("Claude Code alone", sender(&["claude"], Some(sid), &[claude]), &[&as_claude]);
    check("Claude Code alone, no record yet", sender(&["claude"], None, &[claude]), &["external:"]);
    check("Claude Code in Codex", sender(&["codex", "claude"], Some(sid), &[claude, thread]), &[&as_claude]);
    check("Claude Code in Codex, no record yet", sender(&["codex", "claude"], None, &[claude, thread]), &["exit Some(3)", "runs under claude-code", "names a codex session"]);
    check("Codex alone", sender(&["codex"], None, &[thread]), &[&as_codex]);
    check("Codex in Claude Code", sender(&["claude", "codex"], None, &[claude, thread]), &[&as_codex]);
    check("Codex in Claude Code, no thread named", sender(&["claude", "codex"], None, &[claude]), &["exit Some(3)", "runs under codex", "CODEX_THREAD_ID is unset"]);
    // It reads none of the thread's mail either.
    let read = f.without_session(|| f.under(&["codex", "claude"], None, attend).args(["message", "inbox"]).envs([claude, thread]).output().unwrap());
    check("Claude Code in Codex, no record yet, reading", format!("exit {:?}", read.status.code()), &["exit Some(3)"]);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// Naming a session to add reads the process scan, which the peers sensor
// carries; the marker test needs a live sensor host.
#[cfg(all(unix, feature = "sensor-peers"))]
mod with_peers {
    use super::*;
    use common::{Host, Peer};
    use std::time::Duration;

    const PEER: &str = "sess-unbound-peer";

    /// An unbound shell cannot add a session to a channel as the operator:
    /// it exits 3, the channel keeps its members, and the session is not
    /// told.
    #[test]
    fn an_unbound_shell_adds_no_one_to_a_channel() {
        let f = Fixture::new("harness-unbound-add");
        attend_groups::Groups::new(&f.signals(), "aaron").create("topic", None).unwrap();
        let peer = Peer::start(&f, PEER, "other");
        let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-unknown"))];
        let out = f.without_session(|| f.attend_with(&["channel", "add", PEER, "topic"], &env));
        assert_eq!(out.status.code(), Some(3), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(attend_groups::Groups::new(&f.signals(), "x").members("topic").unwrap().is_empty(), "no one added");
        assert_eq!(std::fs::read_dir(peer.tray(&f)).map(|d| d.count()).unwrap_or(0), 0, "no one told");
    }

    /// A shell that carries a live sensor host's marker is not bound to the
    /// registered thread its variable names: the registry's resolver finds
    /// no harness for it, as the Claude Code walk does.
    #[test]
    fn a_marked_shell_is_not_bound_to_its_thread() {
        let f = Fixture::new("harness-marked");
        let (member, _) = register(&f, "thread-m");
        let host = Host::start(&f, &f.sid, &[]);
        host.wait_for("the host's sensors", Duration::from_secs(20), || host.stderr().contains("running "));
        let marker = attend_presence::session::marker_value(host.pid());
        let marker_env: [(&str, &OsStr); 2] = [(THREAD_VAR, OsStr::new("thread-m")), (attend_presence::session::SENSOR_HOST_VAR, OsStr::new(&marker))];
        let listed = f.without_session(|| f.attend_with(&["peer", "list", "--json"], &marker_env));
        let v: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap_or_default();
        assert!(listed.status.success(), "{}", String::from_utf8_lossy(&listed.stderr));
        assert_ne!(v["self"]["session_id"].as_str(), Some(member.as_str()), "{v}");
        let bound = f.without_session(|| f.attend_with(&["peer", "list", "--json"], &[(THREAD_VAR, OsStr::new("thread-m"))]));
        let v: serde_json::Value = serde_json::from_slice(&bound.stdout).unwrap();
        assert_eq!(v["self"]["session_id"].as_str(), Some(member.as_str()), "the positive control: unmarked, it binds");
    }
}

/// The attend way's macro finds a registered Codex thread from the id `ways`
/// gives it, where its own environment names none, as in a Codex hook. A thread
/// that never registered gets nothing.
#[cfg(unix)]
#[test]
fn the_attend_ways_macro_finds_a_registered_codex_thread() {
    let f = Fixture::new("harness-macro");
    register(&f, "thread-m");
    let bin = f.home.join("bin");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_attend"), bin.join("attend")).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../hooks/ways/softwaredev/environment/attend/macro.sh");
    let macro_for = |thread: &str| {
        let mut cmd = f.under(&["codex"], None, std::path::Path::new("bash"));
        cmd.arg(script).env("PATH", &path).env("WAYS_HARNESS", "codex").env("CLAUDE_SESSION_ID", thread).env("WAYS_SCOPE", "agent");
        let out = cmd.env_remove("CLAUDE_AGENT_ID").env_remove(THREAD_VAR).output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    let (idle, listening, stranger) = f.without_session(|| {
        let idle = macro_for("thread-m");
        let on = f.attend_with(&["listen", "on"], &[(THREAD_VAR, OsStr::new("thread-m"))]);
        assert!(on.status.success(), "listen on: {}", String::from_utf8_lossy(&on.stderr));
        (idle, macro_for("thread-m"), macro_for("thread-unknown"))
    });
    assert!(idle.starts_with("**Status**: not listening, so nothing is delivered to this session."), "{idle}");
    assert!(listening.starts_with("**Status**: listening. ") && listening.contains("**Channels**: this session hears project, #open"), "{listening}");
    assert_eq!(stranger, "");
}
