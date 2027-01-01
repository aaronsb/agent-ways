// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `agent-ways-codex wake` against a stand-in app server on the Unix socket
//! Codex uses, with a process on a terminal of its own that stands for the
//! Codex TUI. The stand-in answers as Codex 0.180.0's source reads; what the
//! real program does is `tests/fixtures/docker/codex_idle.py`'s to show.
//!
//! `attend/tests/codex_wake.rs` covers what attend does with each answer.
//!
//! References:
//! - ADR-420 item 5: a batch counts as delivered once the harness took it.
//! - ADR-521 item 4: delivery by feature.

#![cfg(target_os = "linux")]

use harness_api::{HarnessKind, MemberId, NativeId, SessionRef, WakeRequest, WakeResult};
use serde_json::{json, Value};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tungstenite::Message;

const THREAD: &str = "01a28fe8-550f-7ad1-8bef-60b072cd1f61";
const SENT: &str = "attend:the-newest-message";

/// What the app server does with `turn/start`.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Start {
    Answers,
    /// The turn starts and the connection closes before the answer.
    ClosesAfter,
    /// The turn starts and the answer never comes.
    SilentAfter,
    /// The connection closes and no turn starts.
    ClosesBefore,
    Refuses,
    /// The user began a turn first: the input joins that one.
    Steers,
}

struct Server {
    start: Start,
    status: &'static str,
    source: &'static str,
    /// The thread's first user message.
    preview: &'static str,
    /// The thread's last turn, before attend's own.
    last: Value,
    /// A Codex from before `thread/turns/list`.
    old: bool,
    /// Whole seconds that pass before a list of turns is answered.
    slow: u64,
    /// The turns a lookup pages through, newest first; `last` when empty.
    turns: Vec<Value>,
    /// The client id and text of each user message in a turn.
    taken: Vec<(Value, String)>,
    methods: Vec<String>,
}

struct World {
    home: PathBuf,
    project: PathBuf,
    server: Arc<Mutex<Server>>,
    tui: Child,
    _pty: OwnedFd,
}

impl Drop for World {
    fn drop(&mut self) {
        self.tui.kill().ok();
        self.tui.wait().ok();
        std::fs::remove_dir_all(&self.home).ok();
    }
}

/// A `codex` on a new terminal, in `project`.
fn tui(home: &std::path::Path, project: &std::path::Path) -> (Child, OwnedFd) {
    let bin = home.join("codex");
    std::os::unix::fs::symlink("/bin/sh", &bin).unwrap();
    let (mut master, mut slave) = (0, 0);
    // SAFETY: openpty fills the two descriptors, and takes null for the rest.
    let opened = unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
    assert_eq!(opened, 0);
    // SAFETY: both are open and owned by nothing else.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let mut c = Command::new(&bin);
    c.args(["-c", "read line; exit"]).current_dir(project).stdin(Stdio::from(slave)).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid and the ioctl are async-signal-safe.
    unsafe {
        c.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    (c.spawn().unwrap(), master)
}

fn serve(listener: UnixListener, server: Arc<Mutex<Server>>, project: String) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { return };
        let (server, project) = (server.clone(), project.clone());
        std::thread::spawn(move || {
            let Ok(mut ws) = tungstenite::accept(stream) else { return };
            while let Ok(message) = ws.read() {
                let Message::Text(text) = message else { continue };
                let call: Value = serde_json::from_str(&text).unwrap();
                let Some(id) = call.get("id").cloned() else { continue };
                let method = call["method"].as_str().unwrap().to_string();
                let params = &call["params"];
                let mut s = server.lock().unwrap();
                s.methods.push(method.clone());
                let result = match method.as_str() {
                    "initialize" => json!({}),
                    "thread/read" => json!({"thread": {
                        "id": THREAD, "sessionId": THREAD, "originator": "codex-tui", "ephemeral": false,
                        "threadSource": s.source, "canAcceptDirectInput": true, "cwd": project, "status": {"type": s.status},
                        "preview": s.preview,
                    }}),
                    "turn/start" => {
                        let text = params["input"][0]["text"].as_str().unwrap().to_string();
                        if !matches!(s.start, Start::ClosesBefore | Start::Refuses) {
                            s.taken.push((params["clientUserMessageId"].clone(), text));
                        }
                        match s.start {
                            Start::Refuses => {
                                let why = json!({"id": id, "error": {"code": -32603, "message": "failed to submit turn input"}});
                                ws.send(Message::text(why.to_string())).unwrap();
                                continue;
                            }
                            Start::ClosesBefore | Start::ClosesAfter => return,
                            Start::SilentAfter => continue,
                            Start::Answers | Start::Steers => json!({"turn": {"id": "turn-1", "status": "inProgress"}}),
                        }
                    }
                    "thread/turns/list" if s.old => {
                        let why = json!({"id": id, "error": {"code": -32600, "message": "Invalid request: unknown variant"}});
                        ws.send(Message::text(why.to_string())).unwrap();
                        continue;
                    }
                    "thread/turns/list" if !s.turns.is_empty() => {
                        std::thread::sleep(std::time::Duration::from_secs(s.slow));
                        let from = params["cursor"].as_str().map_or(0, |c| c.parse().unwrap());
                        let to = (from + params["limit"].as_u64().unwrap() as usize).min(s.turns.len());
                        json!({"data": s.turns[from..to], "nextCursor": (to < s.turns.len()).then(|| to.to_string())})
                    }
                    // A summary leaves out a message that joined a running turn.
                    "thread/turns/list" => {
                        std::thread::sleep(std::time::Duration::from_secs(s.slow));
                        let summary = params["itemsView"] == "summary" && s.start == Start::Steers;
                        let items: Vec<Value> = s.taken.iter().filter(|_| !summary)
                            .map(|(id, text)| json!({"type": "userMessage", "clientId": id, "content": [{"type": "text", "text": text}]})).collect();
                        let turns = if s.taken.is_empty() { s.last.clone() } else { json!([{"id": "turn-1", "status": "inProgress", "items": items}]) };
                        json!({"data": if turns.is_null() { json!([]) } else { turns }, "nextCursor": null})
                    }
                    other => panic!("attend has no use for {other}"),
                };
                ws.send(Message::text(json!({"id": id, "result": result}).to_string())).unwrap();
            }
        });
    }
}

impl World {
    fn new(start: Start) -> World {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let home = std::env::temp_dir().join(format!("cw{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let project = home.join("p");
        let control = home.join("c/app-server-control");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&control).unwrap();
        let project = project.canonicalize().unwrap();
        let server = Arc::new(Mutex::new(Server { start, status: "idle", source: "user", preview: "hello", last: Value::Null, old: false, slow: 0, turns: Vec::new(), taken: Vec::new(), methods: Vec::new() }));
        // A socket's path has room for about 100 bytes, so the folder is
        // named by its descriptor here, and from `home` for the adapter.
        let folder = std::fs::File::open(&control).unwrap();
        let listener = UnixListener::bind(format!("/proc/self/fd/{}/app-server-control.sock", folder.as_raw_fd())).unwrap();
        let (shared, cwd) = (server.clone(), project.to_str().unwrap().to_string());
        std::thread::spawn(move || serve(listener, shared, cwd));
        let (tui, pty) = tui(&home, &project);
        let w = World { home, project, server, tui, _pty: pty };
        for _ in 0..100 {
            if std::fs::read_to_string(format!("/proc/{}/comm", w.tui.id())).is_ok_and(|c| c == "codex\n") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        w
    }

    /// The adapter's answer, or nothing when it could not tell.
    fn ask(&self, attachment: Option<&str>, message: Option<&str>, id: Option<&str>) -> Option<WakeResult> {
        self.heard(attachment, message, id).0
    }

    /// [`World::ask`], with what the adapter wrote to stderr.
    fn heard(&self, attachment: Option<&str>, message: Option<&str>, id: Option<&str>) -> (Option<WakeResult>, String) {
        self.told(attachment, message, id, None, None)
    }

    /// Asks what became of the batch sent at `sent_at`.
    fn asked(&self, sent_at: u64) -> Option<WakeResult> {
        self.told(None, None, Some(SENT), Some(sent_at), None).0
    }

    fn told(&self, attachment: Option<&str>, message: Option<&str>, id: Option<&str>, sent_at: Option<u64>, held: Option<u64>) -> (Option<WakeResult>, String) {
        let native_id = NativeId::new(THREAD).unwrap();
        let member_id = MemberId::derive(HarnessKind::Codex, &native_id);
        let session = SessionRef { harness: HarnessKind::Codex, native_id, member_id, origin: self.project.to_str().unwrap().into() };
        let [attachment, message, id] = [attachment, message, id].map(|v| v.map(str::to_string));
        let request = WakeRequest { session, attachment, message, id, sent_at, held };
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-ways-codex"))
            .arg("wake").env_clear().env("HOME", &self.home).env("CODEX_HOME", "c").current_dir(&self.home)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(&serde_json::to_vec(&request).unwrap()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.success().then(|| serde_json::from_slice(&out.stdout).unwrap()), String::from_utf8(out.stderr).unwrap())
    }

    fn token(&self) -> String {
        match self.ask(None, None, None) {
            Some(WakeResult::Idle(t) | WakeResult::Busy(t)) => t,
            other => panic!("no terminal found: {other:?}"),
        }
    }

    fn wake(&self) -> Option<WakeResult> {
        let token = self.token();
        self.ask(Some(&token), Some("the batch"), Some(SENT))
    }

    fn taken(&self) -> usize {
        self.server.lock().unwrap().taken.len()
    }
}

/// Codex took the batch, whatever became of its answer: submitted, once.
#[test]
fn a_batch_codex_took_is_submitted_whatever_became_of_the_answer() {
    for start in [Start::Answers, Start::ClosesAfter, Start::SilentAfter, Start::Steers] {
        let w = World::new(start);
        assert_eq!(w.wake(), Some(WakeResult::Submitted), "{start:?}");
        let s = w.server.lock().unwrap();
        assert_eq!(s.taken, [(json!(SENT), "the batch".to_string())], "{start:?}");
        assert!(!s.methods.iter().any(|m| m.starts_with("thread/queue")), "{start:?}");
        drop(s);
        // Asked later, by the end of a turn that names no terminal.
        assert_eq!(w.ask(None, None, Some(SENT)), Some(WakeResult::Submitted), "{start:?}");
        assert_eq!(w.taken(), 1, "asking starts nothing");
    }
}

#[test]
fn a_refusal_and_a_lost_request_are_told_apart() {
    let w = World::new(Start::Refuses);
    assert_eq!(w.wake(), Some(WakeResult::Refused));
    let w = World::new(Start::ClosesBefore);
    assert_eq!(w.wake(), None, "nobody knows yet whether it will arrive");
    assert_eq!(w.ask(None, None, Some(SENT)), Some(WakeResult::Absent), "asked later, it did not");
    assert_eq!(w.taken(), 0);
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
}

/// The user ended the last turn: the adapter says so and starts none.
#[test]
fn a_turn_the_user_interrupted_is_told_and_starts_nothing() {
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().last = json!([{"id": "t", "status": "interrupted", "error": null, "completedAt": now() + 1, "items": []}]);
    let token = w.token();
    let end = w.server.lock().unwrap().last[0]["completedAt"].as_u64().unwrap();
    assert_eq!(w.wake(), Some(WakeResult::Interrupted(end)));
    assert_eq!(w.taken(), 0);
    assert_eq!(w.ask(Some(&token), None, None), Some(WakeResult::Idle(token)), "a look alone asks for no turns");
}

/// A turn that completed or failed, or that Codex ended itself, holds nothing
/// back, and neither does one that ended before this terminal began, since
/// nobody can say then who ended it.
#[test]
fn any_other_end_of_the_last_turn_holds_nothing_back() {
    for (last, noted) in [
        (json!({"status": "completed", "error": null, "completedAt": now() + 1}), false),
        (json!({"status": "failed", "error": {"message": "usage limit"}, "completedAt": now() + 1}), false),
        (json!({"status": "interrupted", "error": {"message": "stopped by a review"}, "completedAt": now() + 1}), false),
        (json!({"status": "interrupted", "error": null, "completedAt": null}), false),
        (json!({"status": "interrupted", "error": null, "completedAt": 1000}), true),
    ] {
        let w = World::new(Start::Answers);
        w.server.lock().unwrap().last = json!([last]);
        let token = w.token();
        let (answer, said) = w.heard(Some(&token), Some("the batch"), Some(SENT));
        assert_eq!(answer, Some(WakeResult::Submitted), "{last}");
        assert_eq!(said.contains("cannot be known whether the user interrupted"), noted, "{last}: {said}");
    }
}

/// A Codex that cannot be asked about a batch still wakes and still refuses;
/// only a lost answer stays unknown.
#[test]
fn an_older_codex_is_woken_as_before() {
    for (start, want) in [(Start::Answers, Some(WakeResult::Submitted)), (Start::Refuses, Some(WakeResult::Refused)), (Start::ClosesAfter, None)] {
        let w = World::new(start);
        w.server.lock().unwrap().old = true;
        assert_eq!(w.wake(), want, "{start:?}");
        assert_eq!(w.ask(None, None, Some(SENT)), Some(WakeResult::Unknown), "{start:?}");
    }
}

/// Codex lists no turns of a thread that has none yet, which is nothing to
/// remark on: the first message wakes it.
#[test]
fn a_thread_without_a_turn_is_woken_without_a_remark() {
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().old = true;
    w.server.lock().unwrap().preview = "";
    let token = w.token();
    assert_eq!(w.asked(now()), Some(WakeResult::Absent), "no turn, so none holds a batch");
    assert_eq!(w.heard(Some(&token), Some("the batch"), Some(SENT)), (Some(WakeResult::Submitted), String::new()));
}

fn turn(started: u64, client: Value) -> Value {
    json!({"id": format!("t{started}"), "status": "completed", "startedAt": started, "completedAt": started + 5,
        "items": [{"type": "userMessage", "clientId": client, "content": []}]})
}

/// Many turns may pass before the question. It pages back to the turn that
/// ran when the batch went out, and no further.
#[test]
fn a_question_reaches_back_to_when_the_batch_went_out() {
    let sent = 5000;
    let later = (0..40).rev().map(|n| turn(sent + 100 + 10 * n, json!("the-user")));
    for (at_sending, want) in [(SENT, WakeResult::Submitted), ("the-user", WakeResult::Absent)] {
        let w = World::new(Start::Answers);
        // A batch that joined a running turn sits in one that began before.
        let mut turns: Vec<Value> = later.clone().chain([turn(sent - 30, json!(at_sending))]).collect();
        turns.extend((0..100).map(|n| turn(sent - 1000 - n, json!("the-user"))));
        w.server.lock().unwrap().turns = turns;
        assert_eq!(w.asked(sent), Some(want), "{at_sending}");
        let lists = w.server.lock().unwrap().methods.iter().filter(|m| *m == "thread/turns/list").count();
        assert!(lists < 15, "{lists} pages: the turns before it were read as well");
    }
}

/// Where the turns say nothing of ids, as an older Codex's do, or cannot be
/// read in time, the answer is that nobody knows.
#[test]
fn a_question_the_turns_cannot_answer_is_unknown() {
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().turns = vec![turn(6000, Value::Null), turn(4000, Value::Null)];
    assert_eq!(w.asked(5000), Some(WakeResult::Unknown));
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().turns = vec![turn(4000, json!("the-user"))];
    w.server.lock().unwrap().slow = 6;
    assert_eq!(w.asked(5000), Some(WakeResult::Unknown));
}

/// The list of turns takes longer than Codex's other answers, and does not
/// use up the time the send has.
#[test]
fn a_slow_list_leaves_the_send_its_time() {
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().turns = vec![turn(4000, json!("the-user"))];
    w.server.lock().unwrap().slow = 3;
    assert_eq!(w.wake(), Some(WakeResult::Submitted));
}

/// A rewind takes the interrupted turn away, and the user edits the prompt.
/// The end attend noted holds until a turn ends later.
#[test]
fn a_rewind_does_not_end_the_hold() {
    let esc = now() + 5;
    let done = |at: u64| json!([{"id": "t", "status": "completed", "error": null, "completedAt": at, "items": []}]);
    for (last, held, want) in [
        (done(esc - 60), Some(esc), WakeResult::Interrupted(esc)),
        (json!([]), Some(esc), WakeResult::Interrupted(esc)),
        (done(esc + 60), Some(esc), WakeResult::Submitted),
        (done(esc - 60), None, WakeResult::Submitted),
    ] {
        let w = World::new(Start::Answers);
        w.server.lock().unwrap().last = last.clone();
        let token = w.token();
        assert_eq!(w.told(Some(&token), Some("the batch"), Some(SENT), None, held).0, Some(want), "{last} {held:?}");
    }
    // Rewound to the start, the thread has no turn at all.
    let w = World::new(Start::Answers);
    w.server.lock().unwrap().preview = "";
    let token = w.token();
    assert_eq!(w.told(Some(&token), Some("the batch"), Some(SENT), None, Some(esc)).0, Some(WakeResult::Interrupted(esc)));
    // A hold stands while the turns cannot be read: refused, or too slow.
    for (old, slow) in [(true, 0), (false, 6)] {
        let w = World::new(Start::Answers);
        {
            let mut server = w.server.lock().unwrap();
            (server.old, server.slow, server.last) = (old, slow, done(esc - 60));
        }
        let token = w.token();
        assert_eq!(w.told(Some(&token), Some("the batch"), Some(SENT), None, Some(esc)).0, Some(WakeResult::Interrupted(esc)), "old {old}, slow {slow}");
    }
}

/// Serves until it is killed, for the test below, which needs an app server
/// younger than its terminal.
#[test]
#[ignore = "the app server's process, which another test starts"]
fn app_server_process() {
    let at = std::env::var("WAKE_TEST_SOCKET").unwrap();
    let ended: u64 = std::env::var("WAKE_TEST_ENDED").unwrap().parse().unwrap();
    let last = json!([{"id": "t", "status": "interrupted", "error": null, "completedAt": ended, "items": []}]);
    let server = Server { start: Start::Answers, status: "idle", source: "user", preview: "hello", last, old: false, slow: 0, turns: Vec::new(), taken: Vec::new(), methods: Vec::new() };
    let listener = UnixListener::bind(at).unwrap();
    serve(listener, Arc::new(Mutex::new(server)), std::env::var("WAKE_TEST_PROJECT").unwrap());
}

/// The app server started anew under the open terminal: its shutdown may have
/// ended the turn, so it is not known to be the user's doing.
#[test]
fn a_turn_that_ended_before_the_app_server_began_is_not_known_to_be_the_users() {
    let w = World::new(Start::Answers);
    let token = w.token();
    let control = w.home.join("c/app-server-control");
    std::fs::remove_file(control.join("app-server-control.sock")).unwrap();
    let folder = std::fs::File::open(&control).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let ended = now();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let mut server = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "app_server_process", "--ignored"])
        .env("WAKE_TEST_SOCKET", format!("/proc/{}/fd/{}/app-server-control.sock", std::process::id(), folder.as_raw_fd()))
        .env("WAKE_TEST_PROJECT", &w.project)
        .env("WAKE_TEST_ENDED", ended.to_string())
        .stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    for _ in 0..200 {
        if control.join("app-server-control.sock").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (answer, said) = w.heard(Some(&token), Some("the batch"), Some(SENT));
    server.kill().unwrap();
    server.wait().unwrap();
    assert_eq!(answer, Some(WakeResult::Submitted), "{said}");
    assert!(said.contains("cannot be known whether the user interrupted"), "{said}");
}

/// A thread that is busy, compacting or failed takes no turn from attend,
/// nor does a subagent's, nor one whose terminal closed.
#[test]
fn only_an_idle_thread_with_its_terminal_is_woken() {
    let mut w = World::new(Start::Answers);
    let token = w.token();
    let wake = |w: &World| w.ask(Some(&token), Some("the batch"), Some(SENT));
    for status in ["active", "systemError"] {
        w.server.lock().unwrap().status = status;
        assert_eq!(wake(&w), Some(WakeResult::Busy(token.clone())), "{status}");
    }
    w.server.lock().unwrap().status = "idle";
    w.server.lock().unwrap().source = "subAgent";
    assert_eq!(wake(&w), Some(WakeResult::Gone));
    w.server.lock().unwrap().source = "user";
    w.tui.kill().unwrap();
    w.tui.wait().unwrap();
    assert_eq!(wake(&w), Some(WakeResult::Gone));
    assert_eq!(w.taken(), 0);
}

/// The app server is absent, then back: no answer, then the wake.
#[test]
fn an_absent_app_server_is_no_answer() {
    let w = World::new(Start::Answers);
    let token = w.token();
    let socket = w.home.join("c/app-server-control/app-server-control.sock");
    let aside = w.home.join("aside");
    std::fs::rename(&socket, &aside).unwrap();
    assert_eq!(w.ask(Some(&token), Some("the batch"), Some(SENT)), Some(WakeResult::Absent), "nothing was sent");
    assert_eq!(w.ask(None, None, Some(SENT)), None);
    std::fs::rename(&aside, &socket).unwrap();
    assert_eq!(w.ask(Some(&token), Some("the batch"), Some(SENT)), Some(WakeResult::Submitted));
}
