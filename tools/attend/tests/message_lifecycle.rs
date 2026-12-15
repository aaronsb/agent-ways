// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One message through its whole life: sent, delivered once by the
//! Stop-hook drain, recorded in the session's seen-set, never delivered
//! again, and then deletable for everyone by `attend message delete`, since
//! the one session that received it has read it (ADR-404 D3e).
//!
//! Written before the #701 restructuring and kept green through it: the
//! delivery semantics it pins are the ones the consolidation must not move.
//! The receiving session joins a channel first, which enrols it (#720).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SESSION: &str = "lifecycle-session";

fn fixture() -> PathBuf {
    let d = std::env::temp_dir().join(format!("attend-lifecycle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join(".claude").join("sessions")).unwrap();
    d
}

/// A session record naming this test process: every attend started from here
/// resolves to [`SESSION`], whose ancestry includes this pid.
fn become_session(home: &Path) {
    let pid = std::process::id();
    std::fs::write(
        home.join(".claude").join("sessions").join(format!("{pid}.json")),
        format!(r#"{{"pid":{pid},"sessionId":"{SESSION}","cwd":"/tmp/lifecycle-project"}}"#),
    )
    .unwrap();
}

fn attend(home: &Path, args: &[&str]) -> Output {
    attend_with(home, &home.join(".cache"), &home.join("state"), args)
}

/// [`attend`] with the cache and state homes named apart from `home`.
fn attend_with(home: &Path, cache: &Path, state: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_attend"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", cache)
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("USER", "lifecycle-human")
        .env_remove("CLAUDE_SESSION_ID")
        .output()
        .expect("run attend")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn ok(o: &Output) {
    assert!(o.status.success(), "stderr: {}", String::from_utf8_lossy(&o.stderr));
}

fn signal_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.ends_with(".signal"))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn send_deliver_once_seen_then_deletable() {
    let home = fixture();
    let durable = home.join("state").join("attend");
    let broadcast = durable.join("signals").join("_broadcast");

    // Send. No session record yet, so the sender is the human at a terminal
    // and the message is someone else's when the session drains.
    ok(&attend(&home, &["message", "send", "lifecycle hello"]));
    let files = signal_files(&broadcast);
    assert_eq!(files.len(), 1, "one signal on #open: {files:?}");
    let key = files[0].clone();

    // The receiving session enrols by joining a channel.
    become_session(&home);
    ok(&attend(&home, &["channel", "join", "lifecycle"]));

    // Deliver: the drain shows it once and records it.
    let first = attend(&home, &["message", "inbox", "--drain", "--format", "plain"]);
    ok(&first);
    let out = stdout(&first);
    assert!(out.contains("lifecycle hello"), "first drain must deliver: {out}");
    assert!(out.contains("1 message(s) drained"), "{out}");

    // Seen-set: the session's state names the signal by its filename.
    let state = std::fs::read_to_string(durable.join("state").join(format!("{SESSION}.state")))
        .expect("the drain writes the session's state");
    assert!(state.contains(&format!("seen_signal: {key}")), "seen-set: {state}");

    // Once: the next drain has nothing for it.
    let second = attend(&home, &["message", "inbox", "--drain", "--format", "plain"]);
    ok(&second);
    let out = stdout(&second);
    assert!(!out.contains("lifecycle hello"), "second drain must not redeliver: {out}");
    assert!(out.contains("no pending messages"), "{out}");

    // Deletable: the session has read it, so a delete would mark it once it
    // is past the grace floor; the dry run marks nothing.
    let aged = std::time::SystemTime::now() - std::time::Duration::from_secs(600);
    std::fs::File::options().write(true).open(broadcast.join(&key)).unwrap().set_modified(aged).unwrap();
    let dry = attend(&home, &["message", "delete", "--open", "--dry-run", "--json"]);
    ok(&dry);
    let report = stdout(&dry);
    assert!(report.contains(r#""marked":1"#) && report.contains(r#""held":[]"#), "read by every live session, so deletable: {report}");
    // The signal itself is durable: reading never deletes it.
    assert_eq!(signal_files(&broadcast), vec![key]);

    std::fs::remove_dir_all(&home).ok();
}

/// The message store and the seen-sets are attend's durable data: a sent
/// message and a drain's seen-set land under `$XDG_STATE_HOME/attend`, and
/// neither lands under `$XDG_CACHE_HOME/attend`, which still holds what
/// attend rebuilds (the enrollment record).
///
/// References:
/// - ADR-519 item 2: attend's durable data lives in the state directory.
#[test]
fn a_sent_message_and_a_drains_seen_set_land_under_the_state_directory() {
    let root = std::env::temp_dir().join(format!("attend-state-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, cache, state) = (root.join("home"), root.join("xdg-cache"), root.join("xdg-state"));
    std::fs::create_dir_all(home.join(".claude").join("sessions")).unwrap();
    let run = |args: &[&str]| attend_with(&home, &cache, &state, args);

    ok(&run(&["message", "send", "state-store hello"]));
    let broadcast = state.join("attend").join("signals").join("_broadcast");
    let files = signal_files(&broadcast);
    assert_eq!(files.len(), 1, "the sent message lands under the state directory: {files:?}");

    become_session(&home);
    ok(&run(&["channel", "join", "state-store"]));
    let drained = run(&["message", "inbox", "--drain", "--format", "plain"]);
    ok(&drained);
    assert!(stdout(&drained).contains("state-store hello"), "{}", stdout(&drained));
    let seen = std::fs::read_to_string(state.join("attend").join("state").join(format!("{SESSION}.state")))
        .expect("the drain writes its seen-set under the state directory");
    assert!(seen.contains(&format!("seen_signal: {}", files[0])), "seen-set: {seen}");

    let cached = cache.join("attend");
    assert!(cached.join("enrolled").exists(), "the cache still holds what attend rebuilds");
    for store in ["signals", "state"] {
        assert!(!cached.join(store).exists(), "nothing of {store}/ lands under the cache");
    }
    assert!(!home.join(".cache").exists() && !home.join(".local").exists(), "no fallback root is written");
    std::fs::remove_dir_all(&root).ok();
}

/// `--as-person` makes the caller the person at the terminal even when the
/// process runs under a Claude Code session: a `--dm` delete then reaches
/// the person's thread with the agent, not the session's (attend-chat may
/// be started from a session's shell).
#[test]
fn as_person_reaches_the_persons_dm_thread_under_a_session() {
    let home = std::env::temp_dir().join(format!("attend-as-person-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".claude").join("sessions")).unwrap();
    become_session(&home);
    let agent = "aaaaaaaa-0000-4000-8000-00000000000a";
    let tray = home.join("state/attend/signals/_people/lifecycle-human");
    std::fs::create_dir_all(&tray).unwrap();
    let dm = tray.join("m-1784732645000000000-1.signal");
    std::fs::write(&dm, format!("claude:{agent}|other|/work/other|from_kind:agent|from_id:{agent}|to:lifecycle-human|for the person\n")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&dm)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(600))
        .unwrap();
    let as_session = attend(&home, &["message", "delete", "--dm", agent, "--dry-run", "--json"]);
    ok(&as_session);
    assert!(stdout(&as_session).contains(r#""marked":0"#), "the session's thread holds nothing: {}", stdout(&as_session));
    let as_person = attend(&home, &["message", "delete", "--dm", agent, "--as-person", "--dry-run", "--json"]);
    ok(&as_person);
    assert!(stdout(&as_person).contains(r#""marked":1"#), "the person's thread holds the DM: {}", stdout(&as_person));
    std::fs::remove_dir_all(&home).ok();
}

/// `--as-person` names whose thread `--dm` reaches, and nothing else: it is
/// refused without `--dm`, where it would otherwise be ignored, and the help
/// leaves it out, as attend-chat's convenience rather than an option to
/// reach for.
#[test]
fn as_person_is_refused_without_dm_and_hidden_from_the_help() {
    let home = std::env::temp_dir().join(format!("attend-as-person-bare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let bare = attend(&home, &["message", "delete", "--open", "--as-person", "--dry-run", "--json"]);
    assert!(!bare.status.success(), "refused: {}", stdout(&bare));
    let err = String::from_utf8_lossy(&bare.stderr);
    assert!(err.contains("--dm"), "the refusal names what it needs: {err}");
    let help = attend(&home, &["message", "delete", "--help"]);
    ok(&help);
    assert!(!stdout(&help).contains("--as-person"), "hidden: {}", stdout(&help));
    assert!(stdout(&help).contains("--dm"), "the help itself is read: {}", stdout(&help));
    std::fs::remove_dir_all(&home).ok();
}
