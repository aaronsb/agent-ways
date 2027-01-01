// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What attend hands to a Codex session, through the real host and the real
//! Stop hook, with a stand-in for Codex's adapter: no message is lost or
//! delivered twice, whatever becomes of the answer to a wake, and a session
//! that is dormant or has attend switched off is started by nothing.
//!
//! A message reaches one session by its address, which the peers sensor
//! reads, so a build without it has none of these cases.
//!
//! `agent-ways-codex/tests/wake.rs` runs the real adapter against a
//! stand-in app server.
//!
//! References:
//! - ADR-420 item 5: a batch counts as delivered once the harness took it.
//! - ADR-521 items 3 and 4: attend's own switch, and delivery by feature.

#![cfg(all(target_os = "linux", feature = "sensor-peers"))]

mod common;
use common::Fixture;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const THREAD: &str = "01a28fe8-550f-7ad1-8bef-60b072cd1f61";

/// The adapter's stand-in. `state` is what the thread is doing (idle, busy,
/// interrupted, gone, down), and `answer` what becomes of a wake: `ok`, `refused`, `lost`
/// (nothing arrived and no answer came) or `arrived` (Codex took it and the
/// answer was lost), or `unsent` (it failed before it sent). `lookup` is how a
/// question about a batch goes: `ok`, `error`, or `unknown`. A turn it takes is a line of `turns`, and `said` is what
/// it writes to stderr.
const ADAPTER: &str = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 1
req=$(cat)
state=$(cat state)
answer=$(cat answer)
lookup=$(cat lookup)
printf '%s\n' "$1 $req" >> requests
cat said >&2
[ "$state" = down ] && exit 1
id=$(printf %s "$req" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
case $req in
*'"message":null'*)
    [ -n "$id" ] && [ "$lookup" = error ] && exit 1
    [ -n "$id" ] && [ "$lookup" = unknown ] && { echo '"unknown"'; exit; }
    if [ -n "$id" ] && grep -qF "\"id\":\"$id\"" turns; then echo '"submitted"'; exit; fi
    [ -n "$id" ] && { echo '"absent"'; exit; } ;;
*)
    [ "$state" = interrupted ] && { echo '{"interrupted":100}'; exit; }
    if [ "$state" = idle ]; then
        case $answer in
        ok) printf '%s\n' "$req" >> turns; echo '"submitted"'; exit ;;
        refused) echo '"refused"'; exit ;;
        lost) exit 1 ;;
        unsent) echo '"absent"'; exit ;;
        arrived) printf '%s\n' "$req" >> turns; exit 1 ;;
        esac
    fi ;;
esac
[ "$state" = interrupted ] && state=idle
[ "$state" = gone ] && { echo '"gone"'; exit; }
printf '{"%s":"1:1"}\n' "$state"
"#;

struct Codex {
    f: Fixture,
    app: PathBuf,
    member: String,
    generation: u64,
    host: Option<Child>,
    /// What the last hook wrote to stderr.
    stderr: std::cell::RefCell<String>,
}

impl Drop for Codex {
    fn drop(&mut self) {
        self.stop_host();
        self.set("state", "gone");
    }
}

impl Codex {
    /// A registered, listening Codex session whose project's settings are
    /// `settings`, with no host yet.
    fn new(tag: &str, settings: &str) -> Codex {
        let f = Fixture::new(&format!("codex-{tag}"));
        let app = f.home.join("app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_attend"), app.join("attend")).unwrap();
        let adapter = app.join("agent-ways-codex");
        std::fs::write(&adapter, ADAPTER).unwrap();
        std::fs::set_permissions(&adapter, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(PathBuf::from(&f.origin).join(".agents")).unwrap();
        let mut c = Codex { f, app, member: String::new(), generation: 0, host: None, stderr: Default::default() };
        for (name, text) in [("state", "idle"), ("answer", "ok"), ("turns", ""), ("requests", ""), ("said", ""), ("lookup", "ok")] {
            c.set(name, text);
        }
        // The host is this test's own child, so SessionStart starts none.
        let out = c.attend(&["session", "register", "--harness", "codex", "--session", THREAD, "--cwd", &c.f.origin.clone(), "--json"]);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        c.member = v["member_id"].as_str().unwrap().into();
        c.generation = v["generation"].as_u64().unwrap();
        // A session with attend off takes no request to listen.
        c.attend(&["listen", "on"]);
        c.project(settings);
        c
    }

    fn set(&self, name: &str, text: &str) {
        let at = self.app.join(name);
        std::fs::write(at.with_extension("new"), text).unwrap();
        std::fs::rename(at.with_extension("new"), at).unwrap();
    }

    fn project(&self, settings: &str) {
        std::fs::write(PathBuf::from(&self.f.origin).join(".agents/ways.yaml"), settings).unwrap();
    }

    fn command(&self) -> Command {
        let mut c = self.f.command_from(&self.app.join("attend"));
        c.env("CODEX_HOME", self.f.home.join(".codex"));
        c
    }

    /// attend from this thread's own tool shell.
    fn attend(&self, args: &[&str]) -> String {
        self.f.without_session(|| {
            let mut c = self.f.under(&["codex"], None, &self.app.join("attend"));
            let out = c.env("CODEX_HOME", self.f.home.join(".codex")).env("CODEX_THREAD_ID", THREAD).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap()
        })
    }

    /// A direct message to the session from the fixture's Claude Code one.
    fn send(&self, text: &str) {
        let out = self.f.attend(&["message", "send", "--to", &self.member, "--", text]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    }

    fn start_host(&mut self) {
        let (generation, member, origin) = (self.generation.to_string(), self.member.clone(), self.f.origin.clone());
        let mut c = self.command();
        c.env("CODEX_THREAD_ID", THREAD).args(["sensor", "host", "--session", &member, "--cwd", &origin, "--generation", &generation]);
        self.host = Some(c.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap());
    }

    /// Waits for the host to end by itself.
    fn host_ends(&mut self, whose: &str) {
        let end = Instant::now() + Duration::from_secs(30);
        while self.host.as_mut().unwrap().try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "{whose} still runs");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn stop_host(&mut self) {
        if let Some(mut h) = self.host.take() {
            h.kill().ok();
            h.wait().ok();
        }
    }

    /// Runs the hook for `kind`, acknowledged as the hook host does once
    /// Codex has the text, and returns that text.
    fn hook(&self, kind: serde_json::Value, turn: Option<&str>) -> Option<String> {
        let mut child = self.command().args(["session", "hook"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let event = serde_json::json!({"session_id": THREAD, "cwd": self.f.origin, "turn_id": turn, "kind": kind});
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{}", serde_json::json!({"harness": "codex", "budget": 7500, "event": event})).unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        stdin.write_all(b"offered\n").unwrap();
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        *self.stderr.borrow_mut() = String::from_utf8(out.stderr).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    fn stop(&self, turn: &str) -> String {
        self.hook(serde_json::json!({"event": "stop", "stop_hook_active": false}), Some(turn)).unwrap_or_default()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.app.join(name)).unwrap()
    }

    /// Each turn a wake started, as the request that carried it.
    fn turns(&self) -> Vec<String> {
        self.read("turns").lines().map(str::to_string).collect()
    }

    /// Wakes that carried a message, whatever became of them.
    fn tried(&self) -> usize {
        self.read("requests").lines().filter(|l| l.starts_with("wake ") && !l.contains("\"message\":null")).count()
    }

    /// What attend noted of its wakes, a line each.
    fn notes(&self) -> String {
        std::fs::read_to_string(self.f.state_file(&self.member).with_extension("wake-log")).unwrap_or_default()
    }

    fn checks(&self) -> usize {
        self.read("requests").lines().count()
    }

    fn wait(&self, what: &str, mut ok: impl FnMut(&Codex) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !ok(self) {
            assert!(Instant::now() < end, "{what}; requests:\n{}", self.read("requests"));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Lets the host look at the session `n` more times.
    fn polls(&self, n: usize) {
        let from = self.checks();
        self.wait("the host polls", |c| c.checks() >= from + n);
    }
}

const ACTIVE: &str = "attend: {listening: active, poll_seconds: 1, slow_poll_seconds: 2}\n";

#[test]
fn an_idle_session_gets_two_quick_messages_in_one_turn_and_no_message_twice() {
    let mut c = Codex::new("idle", ACTIVE);
    c.start_host();
    c.polls(1);
    c.send("one-of-two");
    c.send("two-of-two");
    c.wait("a turn starts", |c| !c.turns().is_empty());
    c.polls(4);
    let turns = c.turns();
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert!(turns[0].contains("one-of-two") && turns[0].contains("two-of-two"), "{turns:?}");
    assert_eq!(c.stop("t1"), "", "Stop repeats nothing");
}

#[test]
fn a_busy_session_is_left_alone_and_the_end_of_its_turn_delivers_once() {
    let mut c = Codex::new("busy", ACTIVE);
    c.set("state", "busy");
    c.start_host();
    c.send("while-busy");
    c.polls(4);
    c.send("still-busy");
    assert_eq!(c.tried(), 0, "a busy session is asked for no turn");
    let text = c.stop("t1");
    assert!(text.contains("while-busy") && text.contains("still-busy"), "{text}");
    c.set("state", "idle");
    c.polls(4);
    assert_eq!(c.turns(), Vec::<String>::new(), "no turn for what Stop delivered");
}

/// Codex took the batch and its answer never came: the end of that turn
/// repeats nothing, nor does a later poll, and a new message still arrives.
#[test]
fn a_batch_that_arrived_without_an_answer_is_not_delivered_again() {
    for by_stop in [true, false] {
        let mut c = Codex::new(if by_stop { "arrived-stop" } else { "arrived-poll" }, ACTIVE);
        c.set("answer", "arrived");
        c.start_host();
        c.send("sent-once");
        c.wait("the batch goes out", |c| c.turns().len() == 1);
        c.set("answer", "ok");
        if by_stop {
            assert_eq!(c.stop("t1"), "", "the turn it started already holds it");
        }
        c.polls(4);
        assert_eq!(c.turns().len(), 1, "{:?}", c.turns());
        assert_eq!(c.stop("t2"), "");
        c.send("a-later-one");
        c.wait("a later message arrives", |c| c.turns().len() == 2);
        let last = &c.turns()[1];
        assert!(last.contains("a-later-one") && !last.contains("sent-once"), "{last}");
    }
}

/// attend ended between the wake and its record: the next host asks before
/// it sends anything.
#[test]
fn a_host_that_ended_after_the_wake_leaves_word_of_it() {
    let mut c = Codex::new("ended-host", ACTIVE);
    c.set("answer", "arrived");
    c.start_host();
    c.send("sent-once");
    c.wait("the batch goes out", |c| c.turns().len() == 1);
    c.stop_host();
    c.set("answer", "ok");
    c.start_host();
    c.polls(4);
    assert_eq!(c.turns().len(), 1, "{:?}", c.turns());
}

#[test]
fn a_batch_that_never_arrived_is_sent_again() {
    let mut c = Codex::new("lost", ACTIVE);
    c.set("answer", "lost");
    c.start_host();
    c.send("lost-at-first");
    c.wait("the batch goes out", |c| c.tried() > 0);
    c.set("answer", "ok");
    c.wait("it is sent again", |c| c.turns().len() == 1);
    c.polls(3);
    assert_eq!(c.turns().len(), 1);
    // The same at the end of a turn that began meanwhile.
    c.set("answer", "lost");
    let tried = c.tried();
    c.send("lost-again");
    c.wait("the batch goes out", |c| c.tried() > tried);
    c.set("state", "busy");
    c.set("answer", "ok");
    assert!(c.stop("t2").contains("lost-again"));
    c.set("state", "idle");
    c.polls(3);
    assert_eq!(c.turns().len(), 1);
}

/// The adapter failed before it sent: nothing is in doubt, so nothing is
/// asked, and the batch goes out at the next look.
#[test]
fn a_wake_that_was_never_sent_is_tried_again_without_a_question() {
    let mut c = Codex::new("unsent", ACTIVE);
    c.set("answer", "unsent");
    c.set("lookup", "error");
    c.start_host();
    c.send("first-message");
    c.wait("the batch goes out", |c| c.tried() > 0);
    c.set("answer", "ok");
    c.wait("it is sent again", |c| c.turns().len() == 1);
    assert!(!c.read("requests").lines().any(|l| l.contains("\"message\":null") && l.contains("\"id\":\"attend:")));
    assert!(!c.stop("t1").contains("first-message"));
}

/// The question fails while the session idles: the batch waits, and the end
/// of a turn delivers it with a word that it may be a repeat.
#[test]
fn a_question_that_fails_while_idle_sends_nothing_again() {
    let mut c = Codex::new("ask-fails", ACTIVE);
    c.set("answer", "arrived");
    c.set("lookup", "error");
    c.start_host();
    c.send("in-doubt");
    c.wait("the batch goes out", |c| c.turns().len() == 1);
    c.set("answer", "ok");
    c.host_ends("a host whose questions fail");
    assert_eq!(c.turns().len(), 1, "{:?}", c.turns());
    let text = c.stop("t1");
    assert!(text.contains("in-doubt") && text.contains("may have reached you before"), "{text}");
    assert_eq!(c.stop("t2"), "");
}

/// A Codex that can never say whether a batch arrived does not end the host:
/// that batch waits for the end of a turn, and the next message still wakes.
#[test]
fn a_batch_nobody_can_know_about_waits_and_the_next_message_wakes() {
    let mut c = Codex::new("ask-unknown", ACTIVE);
    c.set("answer", "lost");
    c.set("lookup", "unknown");
    c.start_host();
    c.send("in-doubt");
    c.wait("the batch goes out", |c| c.tried() > 0);
    c.set("answer", "ok");
    c.polls(5);
    assert_eq!(c.turns().len(), 0, "{:?}", c.turns());
    c.send("a-later-one");
    c.wait("the next message wakes the session", |c| c.turns().len() == 1);
    assert!(!c.turns()[0].contains("in-doubt"));
    assert!(c.notes().contains("may be a repeat"), "{}", c.notes());
    let text = c.stop("t1");
    assert!(text.contains("in-doubt") && !text.contains("a-later-one") && text.contains("may have reached you before"), "{text}");
    assert_eq!(c.stop("t2"), "");
}

/// A wake settled before any delivery leaves the cold start its rule: what
/// was in #open before the session listened stays held back.
#[test]
fn a_question_answered_on_a_cold_session_leaves_its_backlog_held_back() {
    let mut c = Codex::new("ask-cold", ACTIVE);
    c.f.put("_broadcast", "other-1-old-open", "old open talk", Duration::from_secs(600));
    c.set("answer", "arrived");
    c.start_host();
    c.send("the-first");
    c.wait("the batch goes out", |c| c.turns().len() == 1);
    c.set("answer", "ok");
    // The idle host asks, and delivers nothing that would settle the rest.
    c.polls(4);
    assert_eq!(c.turns().len(), 1);
    for turn in ["t1", "t2"] {
        assert_eq!(c.stop(turn), "", "nothing old is delivered as new");
    }
}

#[test]
fn a_refused_batch_stays_pending_for_the_end_of_a_turn() {
    let mut c = Codex::new("refused", ACTIVE);
    c.set("answer", "refused");
    c.start_host();
    c.send("refused-once");
    c.wait("the batch goes out", |c| c.tried() > 0);
    assert!(c.stop("t1").contains("refused-once"));
    assert_eq!(c.stop("t2"), "");
}

/// The app server is gone: the host gives up, and the end of a turn, which
/// cannot ask what became of the batch, delivers it.
#[test]
fn an_absent_app_server_leaves_the_end_of_a_turn() {
    let mut c = Codex::new("absent", ACTIVE);
    c.set("answer", "lost");
    c.start_host();
    c.send("no-server");
    c.wait("the batch goes out", |c| c.tried() > 0);
    c.set("state", "down");
    c.host_ends("a host with no app server");
    let text = c.stop("t1");
    assert!(text.contains("no-server") && text.contains("may have reached you before"), "{text}");
    assert!(c.notes().contains("may be a repeat"), "{}", c.notes());
    assert_eq!(c.stop("t2"), "");
}

/// The user pressed Esc: a waiting message starts no turn, also after the
/// host started anew, and goes with the end of the user's next turn, once.
#[test]
fn after_esc_a_message_waits_for_the_users_next_turn() {
    let mut c = Codex::new("esc", ACTIVE);
    c.set("state", "interrupted");
    c.start_host();
    c.send("after-esc");
    c.wait("a wake is tried", |c| c.tried() > 0);
    c.polls(5);
    assert!(c.read("requests").lines().any(|l| l.contains("\"held\":100")), "the adapter is told which end holds the messages");
    c.stop_host();
    c.set("requests", "");
    c.start_host();
    c.wait("the new host tries too", |c| c.tried() > 0);
    assert!(c.read("requests").lines().filter(|l| !l.contains("\"message\":null")).all(|l| l.contains("\"held\":100")), "also by a new host");
    c.polls(3);
    assert_eq!(c.turns(), Vec::<String>::new());
    c.set("state", "busy");
    let text = c.stop("t1");
    assert!(text.contains("after-esc") && !text.contains("may have reached you before"), "{text}");
    // The user's turn ended, so the hold did too.
    c.set("state", "idle");
    c.polls(3);
    assert_eq!(c.turns().len(), 0, "{:?}", c.turns());
    c.set("requests", "");
    c.send("a-later-one");
    c.wait("the next message wakes the session", |c| c.turns().len() == 1);
    assert!(!c.turns()[0].contains("after-esc"));
    assert!(!c.read("requests").contains("\"held\":100"), "the end of the user's turn released it");
}

/// A hold ends although no poll saw the turn that ended it.
#[test]
fn a_turn_no_poll_saw_still_ends_the_hold() {
    let mut c = Codex::new("esc-short", ACTIVE);
    c.set("state", "interrupted");
    c.start_host();
    c.send("held");
    c.wait("a wake is tried", |c| c.tried() > 0);
    c.set("state", "idle");
    c.wait("the message arrives", |c| c.turns().len() == 1);
}

/// The user's turn began and ended between two looks: its end says so, and
/// the next message does not wait for the hold to run out.
#[test]
fn the_end_of_the_users_turn_ends_the_hold() {
    let mut c = Codex::new("esc-stop", "attend: {listening: active, poll_seconds: 1, slow_poll_seconds: 3600}\n");
    c.set("state", "interrupted");
    c.start_host();
    c.send("held");
    c.wait("a wake is tried", |c| c.tried() > 0);
    c.polls(3);
    assert_eq!(c.tried(), 1, "held, the thread is not read again at each look");
    c.set("state", "idle");
    assert!(c.stop("t1").contains("held"));
    c.send("right-after");
    c.wait("the next message wakes the session", |c| c.turns().len() == 1);
}

/// What the adapter could not know is kept beside the session's other state,
/// one line for a thing it says again and again.
#[test]
fn what_the_adapter_could_not_know_is_noted_once() {
    let mut c = Codex::new("notes", ACTIVE);
    c.set("said", "wake: it cannot be known who ended the turn\n");
    c.start_host();
    c.polls(4);
    let notes = c.notes();
    assert_eq!(notes.matches("who ended the turn").count(), 1, "{notes}");
}

#[test]
fn a_dormant_session_is_started_by_nothing_and_still_delivers_at_stop() {
    let mut c = Codex::new("dormant", "attend: {listening: dormant, poll_seconds: 1}\n");
    c.start_host();
    c.send("quiet-please");
    c.host_ends("the host of a dormant session");
    assert_eq!(c.checks(), 0, "and the adapter is asked nothing");
    assert!(c.stop("t1").contains("quiet-please"));
}

/// attend off for one agent, by the settings file of its home: Codex gets
/// nothing at Stop or while idle, and Claude Code keeps its delivery.
#[test]
fn switched_off_for_codex_attend_hands_it_nothing_and_leaves_claude_code_alone() {
    let mut c = Codex::new("off-one", ACTIVE);
    let home = c.f.home.join(".codex");
    let own = c.f.home.join("config/agent-ways/targets").join(ways_core::util::encode_project_key(&home)).join("config.yaml");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::write(&own, "attend: {enabled: false}\n").unwrap();
    let user = c.f.home.join("config/agent-ways/config.yaml");
    std::fs::write(&user, format!("targets:\n  - {{path: {}, harness: codex}}\n", home.display())).unwrap();
    c.start_host();
    c.send("nobody-home");
    c.host_ends("the host of a session with attend off");
    assert_eq!((c.checks(), c.stop("t1").as_str()), (0, ""));

    c.f.attend(&["listen", "on", "--host", "mod"]);
    let another = |text: &str| c.f.attend_in_process("another-claude", Some(Duration::ZERO), &["message", "send", "--", text]);
    another("for-claude");
    let drained = String::from_utf8(c.f.attend(&["message", "inbox", "--drain", "--format", "json"]).stdout).unwrap();
    assert!(drained.contains("for-claude"), "{drained}");

    // Off for the project: no agent there gets anything.
    c.project("attend: {enabled: false, listening: active, poll_seconds: 1}\n");
    std::fs::remove_file(&own).unwrap();
    another("for-claude-too");
    for format in ["json", "hook"] {
        let drained = String::from_utf8(c.f.attend(&["message", "inbox", "--drain", "--format", format]).stdout).unwrap();
        assert!(!drained.contains("for-claude-too"), "{drained}");
    }
    assert_eq!(c.stop("t2"), "");
    // Nothing was marked read: switched on again, it all arrives.
    c.project(ACTIVE);
    assert!(c.stop("t3").contains("nobody-home"));
}

/// The switch reaches a host that already runs, both ways.
#[test]
fn a_running_host_follows_the_switch() {
    let mut c = Codex::new("off-running", ACTIVE);
    c.start_host();
    c.polls(1);
    c.project("attend: {enabled: false, listening: active, poll_seconds: 1}\n");
    c.polls(2);
    c.send("held-back");
    c.polls(4);
    assert_eq!((c.tried(), c.stop("t1").as_str()), (0, ""), "off, nothing goes out");
    c.project(ACTIVE);
    c.wait("on again, the message arrives", |c| c.turns().len() == 1);
    // Off, the host still ends with its terminal.
    c.project("attend: {enabled: false, listening: active, poll_seconds: 1}\n");
    c.set("state", "gone");
    c.host_ends("the host of a closed terminal");
}

/// A settings file that does not parse closes every switch in it, attend's
/// among them. The hook says so in one line, and nothing is lost.
#[test]
fn a_file_that_does_not_parse_stops_delivery_and_says_so() {
    let mut c = Codex::new("off-broken", ACTIVE);
    c.start_host();
    c.polls(1);
    c.project("attend:\n  listening: [active\n");
    c.send("behind-a-typo");
    c.polls(3);
    assert_eq!((c.tried(), c.stop("t1").as_str()), (0, ""));
    let said = c.stderr.borrow().clone();
    let lines: Vec<&str> = said.lines().filter(|l| l.contains("ways.yaml:")).collect();
    assert_eq!(lines.len(), 1, "{said}");
    assert!(lines[0].starts_with("[attend] settings: ") && lines[0].contains("/.agents/ways.yaml:"), "{said}");
    assert_eq!(c.notes().matches("ways.yaml:").count(), 1, "{}", c.notes());
    c.project(ACTIVE);
    assert!(c.stop("t2").contains("behind-a-typo"));
}

/// A session that starts with attend off joins no roster and gets no host.
#[test]
fn switched_off_a_new_session_is_not_registered() {
    let c = Codex::new("off-start", "attend: {enabled: false, listening: active, poll_seconds: 1}\n");
    let start = serde_json::json!({"event": "session-start", "source": "startup"});
    let mut child = c.command().args(["session", "hook"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let event = serde_json::json!({"session_id": "another-thread", "cwd": c.f.origin, "turn_id": null, "kind": start});
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{}", serde_json::json!({"harness": "codex", "budget": 7500, "event": event})).unwrap();
    stdin.write_all(b"offered\n").unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let id = harness_api::MemberId::derive(harness_api::HarnessKind::Codex, &harness_api::NativeId::new("another-thread").unwrap());
    let peers = String::from_utf8(c.f.attend(&["peer", "list", "--json"]).stdout).unwrap();
    assert!(!peers.contains(&id.to_string()), "{peers}");
}
