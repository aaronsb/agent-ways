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

struct Fx {
    root: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ways-introspect-tui-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        for d in [".config", "my_proj/.git", ".local/state/agent-ways", ".cache", ".local/share"] {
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

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        self.run_as(args, None)
    }

    /// `run`, from inside session `own` when one is named, as Claude Code
    /// sets `CLAUDE_CODE_SESSION_ID` for the commands it runs.
    fn run_as(&self, args: &[&str], own: Option<&str>) -> (String, String, i32) {
        let home = self.home();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
        cmd.args(args)
            .current_dir(home.join("my_proj"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("CLAUDE_PROJECT_DIR", home.join("my_proj"));
        if let Some(id) = own {
            cmd.env("CLAUDE_CODE_SESSION_ID", id);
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
    assert!(row("bbbbbbbb").contains("yes") && row("aaaaaaaa").contains("gone"), "{picker}");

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
    assert!(row("bbbbbbbb").contains("● bbbbbbbb") && row("bbbbbbbb").contains("this session"), "{picker}");
    assert!(!row("aaaaaaaa").contains('●') && row("aaaaaaaa").contains("gone"), "{picker}");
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
    assert!(back.contains("2 sessions in") && back.contains("▌● bbbbbbbb"), "the list, on the session followed: {back}");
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
    assert!(out.contains("no events for session zééééééééééé"), "{out}");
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
    assert!(out.contains("Transcript") && out.contains("bbbbbbbb-000"), "{out}");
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
