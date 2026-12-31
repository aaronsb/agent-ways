// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The introspect screens (ADR-504 §9) through the real binary, headless:
//! `--keys` feeds the real key handler and `--snap WxH` prints the frame in
//! the test kit's format. Each test runs `ways` with HOME and every XDG
//! directory in a fixture of its own holding an event log and a transcript.
//! The golden frames of these screens are checked in the unit tests
//! (`cmd::introspect::tests`); these check the wiring: the log is read, the
//! picker opens a session, the transcript is found, and each mode has its
//! CLI form.

#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

const OLD: &str = "aaaaaaaa-0000-4000-8000-000000000001";
const NEW: &str = "bbbbbbbb-0000-4000-8000-000000000002";

/// The `ways` binary, run by a shell whose name is `agent`, which stands in
/// for that agent's process. The nearest agent process decides whose shell
/// this is, and the tests may themselves run under one.
fn ways_under(agent: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("bash");
    cmd.arg0(agent).args(["-c", "\"$0\" \"$@\"; exit $?", env!("CARGO_BIN_EXE_ways")]);
    cmd
}

struct Fx {
    root: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ways-introspect-tui-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The command finds its project from the working directory, whose path
        // is resolved. macOS reaches its temporary folder through a link.
        let root = ways_core::util::strip_verbatim(&std::fs::canonicalize(&root).unwrap());
        let home = root.join("home");
        // Each project has a `.agents` of its own, where the walk up from it
        // ends: a `.git`, or nothing, would let a marker in the shared temp
        // directory above take the project.
        for d in [".config", "my_proj/.agents", "my_proj-2/.agents", ".local/state/agent-ways", ".cache", ".local/share"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        let proj = home.join("my_proj").display().to_string();
        let mut log = String::new();
        for (id, day) in [(OLD, "01"), (NEW, "02")] {
            log += &format!("{{\"ts\":\"2026-07-{day}T10:00:00Z\",\"event\":\"session_start\",\"session\":\"{id}\",\"harness\":\"claude-code\",\"member_id\":\"{id}\",\"project\":\"{proj}\"}}\n");
            log += &format!("{{\"ts\":\"2026-07-{day}T10:00:01Z\",\"event\":\"way_fired\",\"session\":\"{id}\",\"harness\":\"claude-code\",\"member_id\":\"{id}\",\"way\":\"softwaredev/code/testing\",\"trigger\":\"keyword\"}}\n");
            log += &format!("{{\"ts\":\"2026-07-{day}T10:01:00Z\",\"event\":\"way_fired\",\"session\":\"{id}\",\"harness\":\"claude-code\",\"member_id\":\"{id}\",\"way\":\"softwaredev/docs/adr\",\"trigger\":\"file\"}}\n");
        }
        std::fs::write(home.join(".local/state/agent-ways/events.jsonl"), log).unwrap();
        // Claude Code's transcript of the newer session only, in the
        // directory claude-sessions names for the project (`_` becomes `-`).
        let dir = home.join(".claude/projects").join(proj.replace(['/', '_', '.'], "-"));
        std::fs::create_dir_all(&dir).unwrap();
        let turn = |ts: &str, k: u64| {
            format!("{{\"type\":\"assistant\",\"timestamp\":\"{ts}\",\"message\":{{\"model\":\"claude-opus-4-8\",\"usage\":{{\"input_tokens\":{},\"cache_read_input_tokens\":0}}}}}}\n", k * 1000)
        };
        std::fs::write(dir.join(format!("{NEW}.jsonl")), turn("2026-07-02T10:00:00Z", 40) + &turn("2026-07-02T10:01:00Z", 90)).unwrap();
        Fx { root }
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// Append `event` to the log.
    fn log(&self, event: &str) {
        let path = self.home().join(".local/state/agent-ways/events.jsonl");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}{event}\n")).unwrap();
    }

    /// Leave the state a scan does: member `id`'s folder and its epoch.
    fn scan(&self, id: &str, epoch: u64) {
        let dir = self.home().join("runtime/agent-ways/sessions").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("epoch"), epoch.to_string()).unwrap();
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        self.run_as(args, None)
    }

    /// `run`, from inside session `own` when one is named, as Claude Code
    /// sets `CLAUDE_CODE_SESSION_ID` for the commands it runs.
    fn run_as(&self, args: &[&str], own: Option<&str>) -> (String, String, i32) {
        self.run_in("my_proj", args, own)
    }

    /// `run_as`, in the directory `dir` of the home, or at `/`.
    fn run_in(&self, dir: &str, args: &[&str], own: Option<&str>) -> (String, String, i32) {
        let home = self.home();
        let mut cmd = if own == Some(THREAD) { ways_under("codex") } else { Command::new(env!("CARGO_BIN_EXE_ways")) };
        cmd.args(args)
            .current_dir(home.join(dir))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("XDG_RUNTIME_DIR", home.join("runtime"));
        if let Some(id) = own {
            cmd.env(if id == THREAD { "CODEX_THREAD_ID" } else { "CLAUDE_CODE_SESSION_ID" }, id);
        }
        let o = cmd.output().unwrap();
        (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned(), o.status.code().unwrap_or(-1))
    }

    fn snap(&self, args: &[&str]) -> String {
        self.snap_as(args, None)
    }

    fn snap_as(&self, args: &[&str], own: Option<&str>) -> String {
        let (out, err, code) = self.run_as(args, own);
        assert_eq!(code, 0, "ways {}: {err}", args.join(" "));
        assert!(out.starts_with("agent-tui frame "), "not a frame: {out}{err}");
        out.split("\nstyles\n").next().unwrap_or(&out).to_string()
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn the_picker_lists_the_project_s_sessions_and_opens_one() {
    let fx = Fx::new();
    let picker = fx.snap(&["session", "replay", "--depth", "none", "--snap", "100x12"]);
    assert!(picker.contains("2 sessions in"), "{picker}");
    let newest = picker.find("bbbbbbbb-000").expect("the newer session");
    let older = picker.find("aaaaaaaa-000").expect("the older session");
    assert!(newest < older, "newest first: {picker}");
    // The transcript is found for the newer session only.
    let row = |id: &str| picker.lines().find(|l| l.contains(id)).unwrap_or("").to_string();
    assert!(row("bbbbbbbb").contains("transcript") && row("aaaaaaaa").contains("events only"), "{picker}");

    // Enter opens the selected session, at its first frame; the transcript
    // gives the token position and the model's window.
    let replay = fx.snap(&["session", "replay", "--depth", "none", "--keys", "enter right", "--snap", "100x20"]);
    assert!(replay.contains(&format!("Session {NEW}")), "{replay}");
    assert!(replay.contains("epoch 2 · 1000K ctx · 2 ways"), "{replay}");
    assert!(replay.contains("(90K / 1000K)"), "the gauge reads the transcript: {replay}");
    assert!(replay.contains("softwaredev/docs/adr"), "{replay}");

    // Esc goes back to the picker; Down then Enter opens the older one.
    let back = fx.snap(&["session", "replay", "--depth", "none", "--keys", "enter esc down enter", "--snap", "100x20"]);
    assert!(back.contains(&format!("Session {OLD}")), "{back}");
}

/// The log rotates into archives. The picker lists a session whose start sits
/// in an archive beside the one in the live file, and Enter opens it with
/// every fire it had, including the ones archived before a compaction whose
/// `session_start` row is in the live file.
#[test]
fn the_picker_lists_and_opens_a_session_kept_in_an_archive() {
    let fx = Fx::new();
    let state = fx.home().join(".local/state/agent-ways");
    let live = state.join("events.jsonl");
    let log = std::fs::read_to_string(&live).unwrap();
    let (old, new): (Vec<&str>, Vec<&str>) = log.lines().partition(|l| l.contains(OLD));
    // OLD's start and first fire are archived; its compaction and second fire
    // are still in the live file.
    let start = old[0].replace("\"session_start\",", "\"session_start\",\"source\":\"startup\",");
    ways_core::event_archive::append(&state, ways_core::event_archive::EVENTS, 1_782_900_000, format!("{start}\n{}\n", old[1]).as_bytes()).unwrap();
    let compact = old[0].replace("T10:00:00Z", "T10:00:30Z").replace("\"session_start\",", "\"session_start\",\"source\":\"compact\",");
    std::fs::write(&live, format!("{compact}\n{}\n{}\n", old[2], new.join("\n"))).unwrap();

    let scan = format!(r#"{{"kind":"scan","harness":"claude-code","member_id":"{OLD}","session":"{OLD}","turn_start":true}}"#);
    ways_core::event_archive::append(&state, ways_core::event_archive::DECISIONS, 1_782_900_000, format!("{scan}\n").as_bytes()).unwrap();
    std::fs::write(state.join("decisions.jsonl"), format!("malformed\n{scan}\n")).unwrap();
    let (out, _, _) = fx.run(&["session", "list", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(json["sessions"][1]["turns"], 2, "{json}");

    let picker = fx.snap(&["session", "replay", "--depth", "none", "--snap", "100x12"]);
    assert!(picker.contains("2 sessions in"), "{picker}");
    assert!(picker.contains("aaaaaaaa-000"), "the archived session is listed: {picker}");
    assert!(picker.contains("bbbbbbbb-000"), "the live session is listed: {picker}");

    // Three frames: the archived fire, the compaction, the fire after it.
    let opened = fx.snap(&["session", "replay", "--depth", "none", "--keys", "down enter", "--snap", "100x20"]);
    assert!(opened.contains(&format!("Session {OLD}")), "the archived session opens: {opened}");
    assert!(opened.contains("softwaredev/code/testing") && opened.contains(" 1/3|"), "at the fire archived before its compaction: {opened}");
    let last = fx.snap(&["session", "replay", "--depth", "none", "--keys", "down enter right right", "--snap", "100x20"]);
    assert!(last.contains("softwaredev/docs/adr") && last.contains(" 3/3|"), "and on to the fire after it: {last}");
}

/// The newer session's transcript was written as the fixture was made:
/// it is live, marked on its row and counted in the title, and from inside
/// it the row says this session. `list --json` says the same, as data.
#[test]
fn the_list_marks_the_session_being_written_to() {
    let fx = Fx::new();
    let picker = fx.snap_as(&["session", "replay", "--depth", "none", "--snap", "100x12"], Some(NEW));
    assert!(picker.contains("2 sessions in") && picker.contains("· 1 live"), "{picker}");
    let row = |id: &str| picker.lines().find(|l| l.contains(id)).unwrap_or("").to_string();
    assert!(row("bbbbbbbb").contains("● ") && row("bbbbbbbb").contains("this session"), "{picker}");
    assert!(!row("aaaaaaaa").contains('●') && row("aaaaaaaa").contains("events only"), "{picker}");
    // The bottom bar, wide enough for its message, the mouse and the keys.
    let bar = fx.snap_as(&["session", "replay", "--depth", "none", "--snap", "160x12"], Some(NEW));
    assert!(bar.contains("⏎ follow") && bar.contains("● live · written"), "{bar}");

    let (out, err, code) = fx.run(&["session", "list", "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    let s = v["sessions"].as_array().unwrap();
    assert_eq!(s[0]["id"], NEW);
    assert_eq!(s[0]["live"], true);
    assert!(s[0]["last_write"].as_str().is_some_and(|t| t.ends_with('Z')), "{v}");
    assert_eq!((s[1]["live"].as_bool(), s[1]["last_write"].is_null()), (Some(false), true), "no transcript: {v}");
}

/// `ways session live` is the replay screen opened on the session,
/// following, with the project's sessions behind it.
#[test]
fn live_opens_the_replay_following_with_the_list_behind_it() {
    let fx = Fx::new();
    let live = fx.snap(&["session", "live", "--depth", "none", "--snap", "100x20"]);
    assert!(live.contains("1 sessions") && live.contains("2 timeline") && live.contains("● LIVE"), "{live}");
    let back = fx.snap(&["session", "live", "--depth", "none", "--keys", "esc", "--snap", "100x12"]);
    assert!(back.contains("2 sessions in") && back.lines().any(|l| l.contains("▌●") && l.contains("bbbbbbbb")), "the list, on the session followed: {back}");
}

/// Which session `live` opens: the one it runs in, whichever is more active;
/// else the project's most recently active; else, outside any project, the
/// most recently active anywhere. `--project` skips the first.
#[test]
fn live_opens_the_calling_session_then_the_projects_then_any() {
    let fx = Fx::new();
    let home = fx.home();
    for dir in ["elsewhere/.agents", "empty/.agents"] {
        std::fs::create_dir_all(home.join(dir)).unwrap();
    }
    fx.log(&event("03", THREAD, "codex", MEMBER, &home.join("my_proj")));
    fx.log(&event("04", "far", "claude-code", "far", &home.join("elsewhere")));
    // Wide enough for the header to show a project under macOS's long
    // temporary folder.
    let opened = |dir: &str, args: &[&str], own: Option<&str>| {
        let (out, err, code) = fx.run_in(dir, &[&["session", "live", "--depth", "none", "--snap", "200x20"], args].concat(), own);
        assert_eq!(code, 0, "{err}");
        out.split("\nstyles\n").next().unwrap_or(&out).to_string()
    };
    let follows = |frame: &str, id: &str| assert!(frame.contains(&format!("Session {id} ")) && frame.contains("● LIVE"), "not {id}: {frame}");

    // The Claude Code and the Codex session share the project; the Codex one
    // is the more recently active.
    follows(&opened("my_proj", &[], Some(NEW)), NEW);
    follows(&opened("my_proj", &[], Some(THREAD)), THREAD);
    follows(&opened("my_proj", &[], None), THREAD);
    fx.log(&event("05", NEW, "claude-code", NEW, &home.join("my_proj")));
    follows(&opened("my_proj", &[], Some(THREAD)), THREAD);
    follows(&opened("my_proj", &[], None), NEW);
    // A caller the log holds nothing of has nothing to show.
    follows(&opened("my_proj", &[], Some("eeeeeeee-0000-4000-8000-000000000005")), NEW);
    follows(&opened("my_proj", &["--project", "."], Some(THREAD)), NEW);

    fx.log(&event("06", "far", "claude-code", "far", &home.join("elsewhere")));
    follows(&opened("my_proj", &[], None), NEW);
    // In no project: the root of the filesystem, since a marker in the shared
    // temp directory would put any folder of the fixture in one.
    let any = opened("/", &[], None);
    follows(&any, "far");
    assert!(any.contains("home/elsewhere") && !any.contains("sessions"), "its own project, with no list behind it: {any}");
    follows(&opened("/", &[], Some(THREAD)), THREAD);
    let own = opened("my_proj", &[], Some("far"));
    follows(&own, "far");
    assert!(own.contains("home/elsewhere"), "the header names the session's project, not the current one: {own}");
    let none = opened("empty", &[], None);
    assert!(none.contains("No sessions found in ") && none.contains("home/empty"), "{none}");
}

#[test]
fn a_session_opens_directly_and_live_follows_the_newest() {
    let fx = Fx::new();
    let replay = fx.snap(&["session", "replay", "--session", OLD, "--depth", "none", "--snap", "100x20"]);
    assert!(replay.contains(&format!("Session {OLD}")) && replay.contains("1/2"), "{replay}");
    let live = fx.snap(&["session", "live", "--depth", "none", "--snap", "100x20"]);
    assert!(live.contains(&format!("Session {NEW}")) && live.contains("● LIVE") && live.contains("2/2"), "{live}");
    let why = fx.snap(&["session", "live", "--depth", "none", "--keys", "tab", "--snap", "100x20"]);
    assert!(why.contains("why it fired") && why.contains("Trigger"), "{why}");
}

/// A session id that is not ASCII, on the command line or in the log, is
/// shortened by characters: cut by bytes it panicked, and the release
/// build aborts.
#[test]
fn non_ascii_session_ids_do_not_panic() {
    let fx = Fx::new();
    let odd = "aéééééééééééé";
    let log = fx.home().join(".local/state/agent-ways/events.jsonl");
    let proj = fx.home().join("my_proj").display().to_string();
    let mut text = std::fs::read_to_string(&log).unwrap();
    text += &format!("{{\"ts\":\"2026-07-03T10:00:00Z\",\"event\":\"session_start\",\"session\":\"{odd}\",\"harness\":\"claude-code\",\"member_id\":\"{odd}\",\"project\":\"{proj}\"}}\n");
    std::fs::write(&log, text).unwrap();

    let (out, err, code) = fx.run(&["session", "list"]);
    assert_eq!(code, 0, "list: {err}");
    assert!(out.contains("aééééééééééé"), "{out}");
    let (out, err, code) = fx.run(&["session", "fires", "--session", odd]);
    assert_eq!(code, 0, "fires: {err}");
    assert!(out.contains("session aééééééééééé"), "{out}");
    let (out, err, code) = fx.run(&["session", "replay", "--session", "zéééééééééééé", "--snap", "40x10"]);
    assert_eq!(code, 0, "replay: {err}");
    assert!(out.contains("No session matches zéééééééééééé"), "{out}");
}

#[test]
fn without_a_terminal_the_screens_say_so_and_json_needs_none() {
    let fx = Fx::new();
    let (out, err, code) = fx.run(&["session", "replay"]);
    assert_ne!(code, 0, "{out}");
    assert!(err.contains("needs a terminal") && err.contains("replay --json"), "{err}");

    let (out, err, code) = fx.run(&["session", "replay", "--session", NEW, "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).expect("json");
    assert_eq!(v["session"], NEW);
    assert_eq!(v["frames"].as_array().map(Vec::len), Some(2), "{v}");
    assert_eq!(v["summary"]["distinct_ways"], 2, "{v}");

    let (out, err, code) = fx.run(&["session", "list"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Agent") && out.contains("Turns") && out.contains("bbbbbbbb-000"), "{out}");
}

/// The mouse through the real binary (#739): a click selects the older
/// session, a second click on it opens it, and a click on the track's
/// left end seeks to the first frame.
#[test]
fn clicks_open_a_session_and_seek_its_track() {
    let fx = Fx::new();
    let picker = fx.snap(&["session", "replay", "--depth", "none", "--keys", "click:5,4", "--snap", "100x12"]);
    let row = |f: &str, id: &str| f.lines().find(|l| l.contains(id)).unwrap_or("").to_string();
    assert!(row(&picker, "aaaaaaaa").contains('▌'), "one click selects the row: {picker}");
    let opened = fx.snap(&["session", "replay", "--depth", "none", "--keys", "click:5,4 click:5,4 end click:0,3", "--snap", "100x20"]);
    assert!(opened.contains(&format!("Session {OLD}")), "{opened}");
    assert!(opened.contains(" 1/"), "the click on the track's start seeks the first frame: {opened}");
    let (_, err, code) = fx.run(&["session", "replay", "--keys", "click:5", "--snap", "100x12"]);
    assert_ne!(code, 0);
    assert!(err.contains("COLUMN,ROW"), "{err}");
}

const THREAD: &str = "cccccccc-0000-4000-8000-000000000003";
/// The member id of [`THREAD`], the Codex session.
const MEMBER: &str = "dddddddd-0000-4000-8000-000000000004";

/// A fire of `harness`'s session `id` in the project `dir`, on a July day.
fn event(day: &str, id: &str, harness: &str, member: &str, dir: &std::path::Path) -> String {
    format!(
        r#"{{"ts":"2026-07-{day}T10:02:00Z","event":"way_fired","way":"d/resumed","session":"{id}","harness":"{harness}","member_id":"{member}","project":"{}"}}"#,
        dir.display()
    )
}

#[test]
fn mixed_project_history_includes_a_resumed_thread_before_its_first_compaction() {
    let fx = Fx::new();
    let state = fx.home().join(".local/state/agent-ways");
    let project = fx.home().join("my_proj");
    let mut log = std::fs::read_to_string(state.join("events.jsonl")).unwrap();
    log.push_str(&event("03", THREAD, "codex", MEMBER, &project));
    log.push('\n');
    log.push_str(&event("04", "unrelated", "codex", "other", &fx.home().join("my_proj-2")));
    std::fs::write(state.join("events.jsonl"), &log).unwrap();
    let scan = |turn, detached| format!(
        r#"{{"kind":"scan","session":"{THREAD}","harness":"codex","member_id":"{MEMBER}","turn_start":{turn},"detached":{detached}}}"#
    );
    std::fs::write(state.join("decisions.jsonl"), [scan(true, false), scan(false, false), scan(true, true), scan(true, false)].join("\n")).unwrap();
    fx.scan(MEMBER, 47);
    // A same-named file under the other harness must never supply detail.
    let other = fx.home().join(".claude/projects").join(project.to_string_lossy().replace(['/', '_', '.'], "-"));
    std::fs::copy(other.join(format!("{NEW}.jsonl")), other.join(format!("{THREAD}.jsonl"))).unwrap();

    let list = || {
        let (out, err, code) = fx.run(&["session", "list", "--json"]);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    let before = list();
    assert_eq!(before["count"], 3, "{before}");
    let first = &before["sessions"][0];
    assert_eq!(first["id"], THREAD);
    assert_eq!(first["harness"], "codex");
    assert_eq!(first["turns"], 2);
    assert_eq!(first["live"], true, "{first}");
    assert_eq!(first["transcript"], false);
    assert_eq!(before["sessions"][1]["harness"], "claude-code");
    assert!(before["sessions"][1]["turns"].is_null());
    let picker = fx.snap_as(&["session", "replay", "--depth", "none", "--snap", "80x12"], Some(THREAD));
    assert!(picker.lines().any(|l| l.contains("Codex") && l.contains("this session")), "{picker}");
    assert!(picker.contains("Claude Code") && picker.contains("Turns") && picker.contains("10:02:00"), "{picker}");
    let live = fx.snap(&["session", "live", "--depth", "none", "--snap", "100x20"]);
    assert!(live.contains(&format!("Codex · Session {THREAD}")) && live.contains("● LIVE") && live.contains("ctx unknown"), "{live}");
    let (report, err, code) = fx.run(&["session", "subagents", "--json"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&report).unwrap()["session"], THREAD);
    let (out, _, _) = fx.run(&["session", "replay", "--json"]);
    let replay: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(replay["session"], THREAD);
    assert_eq!(replay["project"], project.to_str().unwrap());
    log.push('\n');
    log.push_str(&event("05", THREAD, "codex", MEMBER, &project).replace("way_fired", "session_start"));
    std::fs::write(state.join("events.jsonl"), log).unwrap();
    let after = list();
    assert_eq!(after["count"], 3);
    assert_eq!(after["sessions"][0]["ts"], first["ts"]);
    assert_eq!(after["sessions"][0]["event_count"], 2);
}

/// The session a command detects outside one: the project's most recently
/// active that still runs. A Claude Code session's `epoch` file outlives its
/// transcript, so the newer session, whose transcript is gone, is passed
/// over. A Codex session has no transcript here, and its `epoch` file is
/// enough.
#[test]
fn a_claude_session_whose_transcript_is_gone_is_not_detected() {
    let fx = Fx::new();
    let proj = fx.home().join("my_proj");
    fx.scan(OLD, 1);
    fx.scan(NEW, 1);
    fx.log(&event("03", OLD, "claude-code", OLD, &proj));
    let detected = || {
        let (out, err, code) = fx.run(&["session", "subagents", "--json"]);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["session"].clone()
    };
    assert_eq!(detected(), NEW);
    fx.scan(MEMBER, 1);
    fx.log(&event("04", THREAD, "codex", MEMBER, &proj));
    assert_eq!(detected(), THREAD);
}

/// A session started in one project and resumed in another is in the list of
/// both, each row showing the project it was asked for. The default replay in
/// the later project is the resumed session, whose newest start there is the
/// newest, though it began before the session opened there in between.
#[test]
fn a_session_resumed_in_another_project_is_listed_in_both() {
    let fx = Fx::new();
    let first = fx.home().join("first");
    let later = fx.home().join("my_proj");
    let start = |day, id, dir: &std::path::Path| event(day, id, "claude-code", id, dir).replace("way_fired", "session_start");
    fx.log(&start("03", "moved", &first));
    fx.log(&event("04", "moved", "claude-code", "moved", &first));
    fx.log(&start("05", "between", &later));
    fx.log(&event("05", "between", "claude-code", "between", &later));
    fx.log(&start("06", "moved", &later));
    let json = |args: &[&str]| {
        let (out, err, code) = fx.run(args);
        assert_eq!(code, 0, "{err}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    for dir in [&first, &later] {
        let dir = dir.to_str().unwrap();
        let list = json(&["session", "list", "--json", "--project", dir]);
        let row = list["sessions"].as_array().unwrap().iter().find(|s| s["id"] == "moved").unwrap_or_else(|| panic!("not listed in {dir}: {list}"));
        assert_eq!((row["project"].as_str(), row["event_count"].as_u64()), (Some(dir), Some(3)), "{row}");
        let replay = json(&["session", "replay", "--json", "--project", dir]);
        assert_eq!((replay["session"].as_str(), replay["project"].as_str()), (Some("moved"), Some(dir)));
    }
    let named = json(&["session", "replay", "--json", "--session", "moved"]);
    assert_eq!(named["project"], first.to_str().unwrap(), "named, the project it began in");
}

#[test]
fn the_short_id_opens_one_session_and_refuses_a_collision() {
    let fx = Fx::new();
    let args = ["session", "replay", "--session", &NEW[..12], "--json"];
    let (out, _, code) = fx.run(&args);
    assert_eq!(code, 0);
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["session"], NEW);
    // `ways` reads the session's state, kept under the full id.
    fx.scan(NEW, 1);
    let fired = fx.home().join("runtime/agent-ways/sessions").join(NEW).join("way-epochs/softwaredev/docs/adr");
    std::fs::create_dir_all(&fired).unwrap();
    std::fs::write(fired.join(".value"), "1").unwrap();
    let ways = ["session", "ways", "--session", &NEW[..12], "--json"];
    let (out, err, code) = fx.run(&ways);
    assert_eq!(code, 0, "{err}");
    let listed: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!(listed["ways"][0]["id"], "softwaredev/docs/adr", "{listed}");
    let path = fx.home().join(".local/state/agent-ways/events.jsonl");
    let content = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, content.replace(OLD, "bbbbbbbb-0000-4000-8000-000000000001")).unwrap();
    // A refused prefix lists its matches, on stderr and as JSON.
    let both = ["bbbbbbbb-0000-4000-8000-000000000001", NEW];
    for args in [&args, &ways] {
        let (out, err, code) = fx.run(args);
        assert_ne!(code, 0, "{args:?}");
        assert!(err.contains("ambiguous") && both.iter().all(|id| err.contains(id)), "{err}");
        let refused: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
        assert_eq!((&refused["session"], &refused["matches"]), (&NEW[..12].into(), &both[..].into()), "{refused}");
        assert!(refused["error"].as_str().is_some_and(|e| e.contains("ambiguous")), "{refused}");
    }
    let (out, err, code) = fx.run(&["session", "fires", "--session", &NEW[..12]]);
    assert_ne!(code, 0);
    assert!(out.is_empty() && both.iter().all(|id| err.contains(id)), "the plain form prints no JSON: {out}{err}");
}

/// An id that matches no session says so on every verb that takes
/// `--session`, whether it is cut short as the list prints it or whole. It
/// is no error: the exit code stays 0.
#[test]
fn an_id_that_matches_no_session_says_so() {
    let fx = Fx::new();
    let run = |args: &[&str]| {
        let (out, err, code) = fx.run(&[&["session"], args].concat());
        assert_eq!(code, 0, "{args:?}: {err}");
        (out, err)
    };
    for id in ["zzzzzzzz-zzz", "zzzzzzzz-0000-4000-8000-000000000009"] {
        for verb in ["ways", "replay", "live", "fires"] {
            let (out, _) = run(&[verb, "--session", id]);
            assert!(out.contains(&format!("No session matches {id}")), "{verb}: {out}");
        }
        for args in [&["ways", "--json"][..], &["replay", "--json"], &["dump"], &["fires", "--json"]] {
            let (out, _) = run(&[args, &["--session", id]].concat());
            let v: serde_json::Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{args:?}: {e}: {out}"));
            assert_eq!(v, serde_json::json!({"error": "no session matches this id", "session": id}), "{args:?}");
        }
        // The verbs that change a session's state take the full id.
        let none = format!("no session has the id {id}");
        for args in [&["reset"][..], &["reset", "--confirm"]] {
            let (out, _) = run(&[args, &["--session", id]].concat());
            assert!(out.contains(&none), "{args:?}: {out}");
        }
        // A switch is still written, so the second call reads one: the id
        // names a session no more than before.
        for args in [&["subagents"][..], &["subagents", "off"], &["subagents"], &["subagents", "on"]] {
            let (_, err) = run(&[args, &["--session", id]].concat());
            assert!(err.contains(&none), "{args:?}: {err}");
            let (out, _) = run(&[args, &["--session", id, "--json"]].concat());
            let v: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert!(v["note"].as_str().is_some_and(|n| n.contains(&none)), "{args:?}: {v}");
        }
    }
    let (out, err) = run(&["subagents", "--session", NEW, "--json"]);
    assert!(!out.contains("\"note\"") && err.is_empty(), "a session on record draws no note: {out}{err}");
}

/// A member id opens the session it names, as the native id does: the same
/// answer from every verb, found by the runtime folder and, once that is
/// cleared, by the log.
#[test]
fn a_member_id_opens_the_session_its_native_id_does() {
    let fx = Fx::new();
    let member = harness_api::MemberId::derive(harness_api::HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
    let row = |way: &str, rest: &str| {
        let fired = event("03", THREAD, "codex", &member, &fx.home().join("my_proj")).replace("d/resumed", way);
        fx.log(&fired.replace('}', &format!(",{rest}}}")));
    };
    row("d/semantic", r#""trigger":"semantic:embedding:en","fire_score":"0.7","surface":"the text""#);
    fx.log(&format!(r#"{{"ts":"2026-07-03T10:03:00Z","event":"way_judged","way":"d/held","verdict":"block","p_yes":"0.1","threshold":"0.3","session":"{THREAD}","harness":"codex","member_id":"{member}"}}"#));
    // What the session's hooks leave in its runtime folder.
    fx.scan(&member, 1);
    let dir = fx.home().join("runtime/agent-ways/sessions").join(&member);
    std::fs::write(dir.join("native"), THREAD).unwrap();
    std::fs::write(dir.join("harness"), "codex").unwrap();
    std::fs::create_dir_all(dir.join("way-epochs/d/semantic")).unwrap();
    std::fs::write(dir.join("way-epochs/d/semantic/.value"), "1").unwrap();

    let both = |args: &[&str]| {
        let [by_member, by_native] = [member.as_str(), THREAD].map(|id| fx.run(&[&["session"], args, &["--session", id]].concat()));
        assert_eq!(by_member, by_native, "{args:?}");
        assert_eq!(by_member.2, 0, "{args:?}: {}", by_member.1);
        by_member.0
    };
    let json = |args: &[&str]| serde_json::from_str::<serde_json::Value>(&both(args)).unwrap();
    for folder in ["kept", "cleared"] {
        let replay = json(&["replay", "--json"]);
        assert_eq!((&replay["session"], &replay["summary"]["total_fires"]), (&THREAD.into(), &1.into()), "{folder}: {replay}");
        assert_eq!(json(&["fires", "--json"])["total"], 1, "{folder}");
        assert_eq!(json(&["dump"])["id"], THREAD, "{folder}");
        let ways = json(&["ways", "--json", "--matched"]);
        assert_eq!(ways["judge_blocks"][0]["way"], "d/held", "{folder}: {ways}");
        assert_eq!(ways["ways"].as_array().map(Vec::len), Some(usize::from(folder == "kept")), "{folder}: {ways}");
        for verb in ["replay", "live"] {
            let screen = both(&[verb, "--depth", "none", "--snap", "100x20"]);
            assert!(screen.contains(&format!("Session {THREAD}")), "{folder}: {screen}");
        }
        std::fs::remove_dir_all(fx.home().join("runtime")).ok();
    }
}

/// A session known by its state or its transcript, with no events on
/// record, is not an unknown one: each verb keeps its own message.
#[test]
fn a_session_with_no_events_is_not_an_unknown_one() {
    let fx = Fx::new();
    fx.scan(MEMBER, 1);
    let slug = fx.home().join("my_proj").display().to_string().replace(['/', '_', '.'], "-");
    std::fs::write(fx.home().join(".claude/projects").join(slug).join(format!("{THREAD}.jsonl")), "{}\n").unwrap();
    for id in [MEMBER, THREAD] {
        let (out, _, code) = fx.run(&["session", "replay", "--session", id, "--json"]);
        assert_eq!((code, out.trim()), (0, format!("{{\"error\":\"no events for session\",\"session\":\"{id}\"}}").as_str()));
        let (out, _, _) = fx.run(&["session", "replay", "--session", id, "--snap", "40x10"]);
        assert!(out.contains(&format!("no events for session {}", &id[..12])), "{out}");
        let (out, _, _) = fx.run(&["session", "ways", "--session", id]);
        assert!(out.contains("No ways triggered yet"), "{out}");
        let (out, _, _) = fx.run(&["session", "reset", "--session", id]);
        assert!(!out.contains("no session has the id"), "{out}");
    }
}
