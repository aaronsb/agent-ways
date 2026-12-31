// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `≡` → Settings ▸ through the shell's real mouse and key handlers: the
//! settings listed with their values and layers, the place a mod key is
//! written to chosen (the user, the chat's project, a live agent's, or one
//! typed), the value picked, and each write reaching the right file as
//! `ways settings set` writes it. Its own test binary and one test, since
//! the steps share the files and the working directory.

mod support;

use std::path::Path;

use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use agent_tui::testkit;
use agent_tui::theme::{Palette, Shape};
use attend_chat::app::Chat;
use attend_chat::signal::{Channel, Signal};

const AGENT: &str = "aaaaaaaa-0000-4000-8000-000000000007";
const SIZE: (u16, u16) = (120, 35);

fn rows(c: &mut Chat) -> Vec<String> {
    testkit::rows(&testkit::render_screen(c, SIZE.0, SIZE.1))
}

fn shown(c: &mut Chat) -> String {
    rows(c).join("\n")
}

fn click_on(c: &mut Chat, text: &str) {
    let buf = testkit::render_screen(c, SIZE.0, SIZE.1);
    let (x, y) = testkit::find(&buf, text).unwrap_or_else(|| panic!("no {text:?} on the screen: {:#?}", testkit::rows(&buf)));
    c.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE });
}

fn keys(c: &mut Chat, keys: &[KeyCode]) {
    testkit::render_screen(c, SIZE.0, SIZE.1);
    testkit::drive(c, &keys.iter().map(|k| KeyEvent::new(*k, KeyModifiers::NONE)).collect::<Vec<_>>());
}

fn typed(c: &mut Chat, text: &str) {
    keys(c, &text.chars().map(KeyCode::Char).collect::<Vec<_>>());
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The rows on the screen that hold `text`.
fn lines_with(c: &mut Chat, text: &str) -> Vec<String> {
    rows(c).into_iter().filter(|r| r.contains(text)).collect()
}

/// Open Settings ▸ from `≡`.
fn open_settings(c: &mut Chat) {
    click_on(c, "≡");
    click_on(c, "Settings ▸");
}

#[test]
fn settings_list_choose_a_place_and_write_to_its_file() {
    let root = support::fixture("settings-view", |_| support::pin_alive(AGENT));
    let home = root.join("home");
    let proj = home.join("work/proj");
    let other = home.join("work/other");
    std::fs::create_dir_all(proj.join(".git")).unwrap();
    std::fs::create_dir_all(proj.join("src")).unwrap();
    std::fs::create_dir_all(other.join(".git")).unwrap();
    std::fs::create_dir_all(other.join("deep")).unwrap();
    std::env::set_current_dir(proj.join("src")).unwrap();

    let mut c = Chat::new(None, Palette::default(), Shape::PLAIN).sidebar(true).heartbeat(false).enhanced(true).question_arm(std::time::Duration::ZERO);
    // A live agent working in the other project.
    c.push(Signal {
        id: "s-1".into(),
        from: format!("claude:{AGENT}"),
        project: "other".into(),
        cwd: other.display().to_string(),
        reply_to: None,
        message: "working in other".into(),
        ts: 1_790_949_000,
        channel: Channel::Open,
        tray: String::new(),
        beside_post: false,
        sender: None,
    });

    // The list: every setting with its value and the layer it comes from.
    open_settings(&mut c);
    let s = shown(&mut c);
    for line in [
        "attend.listening = dormant (default)",
        "attend.keepwarm = on (default)",
        "attend.chat.tabs.jump = auto (default)",
        "attend.chat.mouse = true (default)",
        "attend.chat.sidebar_key = f3 (default)",
    ] {
        assert!(s.contains(line), "{line}: {s}");
    }

    // A mod key asks where to write it: the user, the chat's project, the
    // live agent's project, or another.
    click_on(&mut c, "attend.listening =");
    let s = shown(&mut c);
    for place in ["user: not set", "project ~/work/proj: not set", "project ~/work/other: not set", "Another project…"] {
        assert!(s.contains(place), "{place}: {s}");
    }
    click_on(&mut c, "project ~/work/proj:");
    let marked = lines_with(&mut c, "● ");
    let marked: Vec<String> = marked.into_iter().filter(|r| r.contains("current")).collect();
    assert!(marked.len() == 1 && marked[0].contains("dormant"), "the value in effect is marked: {marked:#?}");
    // The picker names the agents it reaches.
    assert!(shown(&mut c).contains("attend.listening · project proj · Claude Code"), "{}", shown(&mut c));
    click_on(&mut c, "active");
    let file = proj.join(".agents/ways.yaml");
    // A write that starts an agent asks first.
    assert!(shown(&mut c).contains("attend.listening = active? may start turns in Claude Code"), "{}", shown(&mut c));
    assert!(!file.exists(), "asked before anything is written");
    keys(&mut c, &[KeyCode::Char('y')]);
    assert_eq!(read(&file), format!("{}attend:\n  listening: active\n", ways_core::settings::PROJECT_HEADER));
    assert!(!ways_core::paths::user_config().exists(), "the user file is not touched");
    assert!(c.status() == "attend.listening = active · proj/.agents/ways.yaml", "{}", c.status());
    open_settings(&mut c);
    assert!(shown(&mut c).contains("attend.listening = active (project)"), "the new value, from the project: {}", shown(&mut c));

    // To the user file.
    click_on(&mut c, "attend.keepwarm =");
    click_on(&mut c, "user: not set");
    click_on(&mut c, "off");
    assert_eq!(read(&ways_core::paths::user_config()), "attend:\n  keepwarm: off\n");
    open_settings(&mut c);
    assert!(shown(&mut c).contains("attend.keepwarm = off (user)"), "{}", shown(&mut c));

    // To the live agent's project, which the chat does not run in.
    click_on(&mut c, "attend.listening =");
    click_on(&mut c, "project ~/work/other:");
    click_on(&mut c, "active");
    keys(&mut c, &[KeyCode::Char('y')]);
    assert!(read(&other.join(".agents/ways.yaml")).contains("listening: active"), "{}", read(&other.join(".agents/ways.yaml")));
    open_settings(&mut c);

    // A chat key is the user file's alone: no place to choose, and it
    // applies at once.
    click_on(&mut c, "attend.chat.tabs.jump =");
    assert!(!shown(&mut c).contains("user: not set"), "no layer picker: {}", shown(&mut c));
    click_on(&mut c, " alt ");
    assert!(read(&attend_config::user_path()).contains("jump: alt"), "{}", read(&attend_config::user_path()));
    assert!(c.status().starts_with("attend.chat.tabs.jump = alt · "), "{}", c.status());
    keys(&mut c, &[KeyCode::Esc]);
    assert!(rows(&mut c).last().unwrap().contains("Alt+0-9"), "applied at once: {:?}", rows(&mut c).last());
    open_settings(&mut c);
    assert!(shown(&mut c).contains("attend.chat.tabs.jump = alt (user)"), "{}", shown(&mut c));

    // Unset here removes the key from the place's file.
    click_on(&mut c, "attend.listening =");
    click_on(&mut c, "project ~/work/proj: active");
    click_on(&mut c, "Unset here");
    assert!(!read(&file).contains("listening"), "{}", read(&file));
    assert!(c.status().contains("dormant (default) in effect"), "{}", c.status());
    open_settings(&mut c);

    // Another project, typed: a directory no project encloses is refused
    // inside the dialog; one a project encloses goes on to its values.
    click_on(&mut c, "attend.keepwarm =");
    click_on(&mut c, "Another project…");
    typed(&mut c, &home.join("loose").display().to_string());
    keys(&mut c, &[KeyCode::Enter]);
    assert!(shown(&mut c).contains("no project encloses that directory"), "{}", shown(&mut c));
    keys(&mut c, &[KeyCode::Backspace; 200]);
    // `~` is the home directory, as a shell reads it.
    typed(&mut c, "~/work/other/deep");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(shown(&mut c).contains("attend.keepwarm · project other"), "{}", shown(&mut c));
    keys(&mut c, &[KeyCode::Up, KeyCode::Enter]);
    assert!(read(&other.join(".agents/ways.yaml")).contains("keepwarm: on"), "{}", read(&other.join(".agents/ways.yaml")));

    // Another writer holds the file's lock: the write gives up after a
    // bounded wait, and the bar says why.
    let held = agent_settings::writer::Lock::acquire(&file).unwrap();
    open_settings(&mut c);
    click_on(&mut c, "attend.listening =");
    click_on(&mut c, "project ~/work/proj:");
    click_on(&mut c, "active");
    keys(&mut c, &[KeyCode::Char('y')]);
    drop(held);
    assert!(c.status().contains("another writer holds it") && c.status().contains("nothing written"), "{}", c.status());
    assert!(!read(&file).contains("listening"), "{}", read(&file));

    // The continuity policy's keys are listed with the rest; a choice is
    // picked, a number or a list is typed in an entry dialog.
    //
    // References:
    // - ADR-414 item 8: the keepalive policy's keys are settings a project sets.
    // - ADR-417 item 1: those keys move under `attend.continuity`.
    open_settings(&mut c);
    let s = shown(&mut c);
    for line in [
        "attend.continuity.keepalive = true (default)",
        "attend.continuity.max_keepalives = 8 (default)",
        "attend.continuity.windows = daily 00:00-24:00 (default)",
        "attend.continuity.wrap = transcript (default)",
        "attend.continuity.after_wrap = lapse (default)",
        "attend.continuity.after_wrap_keepalives = 0 (default)",
        "attend.continuity.wrap_skill = wrap stay (default)",
        "attend.continuity.relay = off (default)",
        "attend.continuity.relay_at_pct = 75 (default)",
        "attend.continuity.hard_at_pct = 85 (default)",
        "attend.continuity.max_relays = 5 (default)",
    ] {
        assert!(s.contains(line), "{line}: {s}");
    }
    click_on(&mut c, "attend.continuity.wrap =");
    click_on(&mut c, "project ~/work/proj:");
    click_on(&mut c, "send");
    assert!(read(&file).contains("continuity:\n    wrap: send"), "{}", read(&file));

    // Relay is a choice, written to the project's file like the rest.
    open_settings(&mut c);
    click_on(&mut c, "attend.continuity.relay =");
    click_on(&mut c, "project ~/work/proj:");
    click_on(&mut c, "   on ");
    // Relay starts turns, so it asks as listening does.
    assert!(shown(&mut c).contains("attend.continuity.relay = on? may start turns in Claude Code"), "{}", shown(&mut c));
    keys(&mut c, &[KeyCode::Char('y')]);
    assert!(read(&file).contains("relay: on"), "{}", read(&file));

    // A number out of range is refused inside the dialog, which keeps it.
    open_settings(&mut c);
    click_on(&mut c, "attend.continuity.max_keepalives =");
    click_on(&mut c, "project ~/work/proj:");
    // The dialog's title is cut at its frame, so only the key's name and the
    // separator before the place are asserted.
    assert!(shown(&mut c).contains("attend.continuity.max_keepalives · "), "the entry dialog: {}", shown(&mut c));
    keys(&mut c, &[KeyCode::Backspace; 4]);
    typed(&mut c, "99");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(shown(&mut c).contains("99 is outside"), "refused in the dialog: {}", shown(&mut c));
    keys(&mut c, &[KeyCode::Backspace; 4]);
    typed(&mut c, "4");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(read(&file).contains("max_keepalives: 4"), "{}", read(&file));

    // A list is typed with its entries separated by commas.
    open_settings(&mut c);
    click_on(&mut c, "attend.continuity.windows =");
    click_on(&mut c, "project ~/work/proj:");
    keys(&mut c, &[KeyCode::Backspace; 40]);
    typed(&mut c, "Mon-Fri 08:00-19:00, Sat 10:00-14:00");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(read(&file).contains("windows:\n      - Mon-Fri 08:00-19:00\n      - Sat 10:00-14:00"), "{}", read(&file));
    open_settings(&mut c);
    assert!(shown(&mut c).contains("attend.continuity.windows = Mon-Fri 08:00-19:00, Sat 10:00-14:00 (project)"), "{}", shown(&mut c));

    // An empty entry removes the key from the place's file.
    click_on(&mut c, "attend.continuity.windows =");
    click_on(&mut c, "project ~/work/proj:");
    keys(&mut c, &[KeyCode::Backspace; 60]);
    keys(&mut c, &[KeyCode::Enter]);
    assert!(!read(&file).contains("windows"), "{}", read(&file));

    // `[]` writes an empty list, which overrides a lower layer; the dialog
    // says so.
    open_settings(&mut c);
    click_on(&mut c, "attend.continuity.windows =");
    click_on(&mut c, "project ~/work/proj:");
    assert!(shown(&mut c).contains("[] writes empty"), "the dialog's hint: {}", shown(&mut c));
    keys(&mut c, &[KeyCode::Backspace; 60]);
    typed(&mut c, "[]");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(read(&file).contains("windows: []"), "{}", read(&file));
    open_settings(&mut c);
    click_on(&mut c, "attend.continuity.timezone =");
    click_on(&mut c, "project ~/work/proj:");
    typed(&mut c, "\"\"");
    keys(&mut c, &[KeyCode::Enter]);
    assert!(read(&file).contains("timezone: \"\""), "{}", read(&file));

    // With Codex enrolled too, a pick that reaches both agents and replaces
    // the value one of them had asks first, and writes on yes alone.
    let user = "targets:\n  - path: ~/.claude\n    harness: claude-code\n  - path: ~/.codex\n    harness: codex\n";
    std::fs::write(ways_core::paths::user_config(), user).unwrap();
    let held = "harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: dormant\n";
    std::fs::write(&file, held).unwrap();
    let pick = |c: &mut Chat| {
        open_settings(c);
        click_on(c, "attend.listening =");
        click_on(c, "project ~/work/proj:");
        assert!(shown(c).contains("project proj · Claude Code and Codex"), "{}", shown(c));
        click_on(c, "active");
    };
    pick(&mut c);
    let s = shown(&mut c);
    assert!(s.contains("attend.listening = active? may start turns in Claude Code and Codex · replaces Codex's dormant"), "{s}");
    assert_eq!(read(&file), held, "asked before anything is written");
    keys(&mut c, &[KeyCode::Char('n')]);
    assert_eq!(read(&file), held);
    pick(&mut c);
    keys(&mut c, &[KeyCode::Char('y')]);
    assert_eq!(read(&file), "attend:\n  listening: active\n");
    assert!(c.status().contains("removed harnesses.codex.extensions.attend.listening: dormant (Codex)"), "{}", c.status());

    // With `attend.chat.confirm` off each of these still asks: a value typed
    // over one that Claude Code had under a former name, a start, and an
    // unset that uncovers the user's active.
    let ways = ways_core::paths::user_config();
    let claude = "targets:\n  - path: ~/.claude\n    harness: claude-code\n";
    std::fs::write(attend_config::user_path(), "chat:\n  confirm: false\n").unwrap();
    let mut c = Chat::new(None, Palette::default(), Shape::PLAIN).sidebar(true).heartbeat(false).enhanced(true).question_arm(std::time::Duration::ZERO).confirm(false);
    let mut asks = |user: &str, project: &str, (key, place): (&str, &str), pick: &dyn Fn(&mut Chat), said: &str, after: &str| {
        std::fs::write(&ways, format!("{claude}{user}")).unwrap();
        std::fs::write(&file, project).unwrap();
        for (answer, want) in [('n', project), ('y', after)] {
            open_settings(&mut c);
            click_on(&mut c, &format!("{key} ="));
            click_on(&mut c, place);
            pick(&mut c);
            assert!(shown(&mut c).contains(said), "{}", shown(&mut c));
            assert_eq!(read(&file), project, "asked before anything is written");
            keys(&mut c, &[KeyCode::Char(answer)]);
            assert_eq!(read(&file), want, "{key} {answer}: {}", c.status());
        }
    };
    let here = "project ~/work/proj:";
    let four = |c: &mut Chat| {
        keys(c, &[KeyCode::Backspace; 4]);
        typed(c, "4");
        keys(c, &[KeyCode::Enter]);
    };
    let former = "mods:\n  attend:\n    continuity:\n      max_keepalives: 3\n";
    asks("", former, ("attend.continuity.max_keepalives", here), &four, "max_keepalives = 4? reaches Claude Code · replaces Claude Code's 3", "attend:\n  continuity:\n    max_keepalives: 4\n");
    let start = "attend.listening = active? may start turns in Claude Code";
    asks("", "attend:\n  listening: dormant\n", ("attend.listening", here), &|c| click_on(c, "active"), start, "attend:\n  listening: active\n");
    let uncover = "unset attend.listening? may start turns in Claude Code";
    asks("attend:\n  listening: active\n", "attend:\n  listening: dormant\n", ("attend.listening", here), &|c| click_on(c, "Unset here"), uncover, "");
}
