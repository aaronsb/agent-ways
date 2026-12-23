// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The members tests' fixture and the ways they read and click the left
//! column: three live claudes on attend's roster, #deploy with beta and the
//! operator in it (beta invited there too), #infra with beta in it and gamma
//! invited, and #ops with nobody in it. `members.rs` reads the fixture and
//! `members_live.rs` writes to it, each in its own process on its own copy.
//! It uses `super::support`, which the test file declares.

use agent_theme::ColorDepth;
use agent_tui::ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use agent_tui::testkit;
use agent_tui::theme::{Palette, Shape};
use attend_chat::app::Chat;

pub const ALPHA_SID: &str = "aaaaaaaa-0000-4000-8000-000000000001";
pub const BETA_SID: &str = "bbbbbbbb-0000-4000-8000-000000000002";
pub const GAMMA_SID: &str = "cccccccc-0000-4000-8000-000000000003";
/// Invited to #infra, it exited without listening: no session record, no
/// heartbeat.
pub const GONE_SID: &str = "dddddddd-0000-4000-8000-000000000004";
pub const W: u16 = 120;
pub const H: u16 = 35;

pub fn chat(dry: bool) -> Chat {
    super::support::fixture("members", |base| {
        for (sid, name) in [(ALPHA_SID, "alpha"), (BETA_SID, "beta"), (GAMMA_SID, "gamma")] {
            super::support::pin_alive(sid);
            super::support::hold_name(&format!("claude:{sid}"), &cwd(name));
            super::support::seat(sid, &cwd(name));
        }
        let none = attend_groups::Groups::new(base, "");
        for c in ["deploy", "infra", "ops"] {
            none.create(c, None).unwrap();
        }
        let beta = attend_groups::Groups::new(base, BETA_SID);
        beta.join("deploy", true).unwrap();
        beta.join("infra", true).unwrap();
        attend_groups::Groups::new(base, &attend_chat::signal::human_member_id()).join("deploy", true).unwrap();
        // gamma invited to #infra four minutes ago; beta invited to #deploy,
        // where it is already, which draws it as participating.
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 240;
        std::fs::write(base.join(format!("@infra/{GAMMA_SID}.invite")), format!("by: aaron\nat: {at}\n")).unwrap();
        std::fs::write(base.join(format!("@deploy/{BETA_SID}.invite")), format!("by: aaron\nat: {at}\n")).unwrap();
        std::fs::write(base.join(format!("@infra/{GONE_SID}.invite")), format!("by: aaron\nat: {at}\n")).unwrap();
    });
    Chat::new(None, Palette::default(), Shape::PLAIN).sidebar(true).heartbeat(false).enhanced(true).dry_run(dry)
}

/// The working directory of the claude on `project`: a fixed path, outside
/// the fixture home, whose name changes with the process. The nickname is
/// hashed from it, so a fixed path keeps the three nicknames distinct and
/// short enough for an invited row to show its age, in every run.
pub fn cwd(project: &str) -> String {
    format!("/work/{project}")
}

/// The nickname the chat gives the claude working on `project`.
pub fn name(project: &str) -> String {
    agent_identity::Identity::for_cwd(&cwd(project), ColorDepth::Ansi16).nickname.to_string()
}

pub fn rows(c: &mut Chat) -> Vec<String> {
    testkit::rows(&testkit::render_screen(c, W, H))
}

/// The left column's rows: each frame row up to the column's rule.
pub fn column(c: &mut Chat) -> Vec<String> {
    rows(c).into_iter().map(|r| r.split('│').next().unwrap_or("").to_string()).collect()
}

/// The rows under channel `channel`'s row, up to the next channel's.
pub fn under(c: &mut Chat, channel: &str) -> Vec<String> {
    let col = column(c);
    let at = col.iter().position(|r| r.contains(&format!("#{channel} ")) || r.trim_end().ends_with(&format!("#{channel}"))).unwrap_or_else(|| panic!("no #{channel} row: {col:#?}"));
    col[at + 1..].iter().take_while(|r| !r.contains('#') && !r.trim().is_empty()).cloned().collect()
}

pub fn click(c: &mut Chat, (x, y): (u16, u16), button: MouseButton) {
    testkit::render_screen(c, W, H);
    c.mouse(MouseEvent { kind: MouseEventKind::Down(button), column: x, row: y, modifiers: KeyModifiers::NONE });
}

/// The cell of the row under `channel` that names `who`.
pub fn member_cell(c: &mut Chat, channel: &str, who: &str) -> (u16, u16) {
    let col = column(c);
    let at = col.iter().position(|r| r.contains(&format!("#{channel}"))).unwrap();
    let (y, r) = col.iter().enumerate().skip(at + 1).find(|(_, r)| r.contains(who)).unwrap_or_else(|| panic!("no {who} under #{channel}: {col:#?}"));
    (r[..r.find(who).unwrap()].chars().count() as u16, y as u16)
}

/// The items of the open menu titled `pick one: <title>`.
pub fn picker(c: &mut Chat, title: &str) -> Vec<String> {
    let shown = rows(c);
    let head = format!("pick one: {title}");
    let (y, r) = shown.iter().enumerate().find(|(_, r)| r.contains(&head)).unwrap_or_else(|| panic!("no {head:?}: {shown:#?}"));
    let x = r[..r.find(&head).unwrap()].chars().count().saturating_sub(1);
    shown[y + 1..].iter().take_while(|r| r.chars().nth(x) != Some('└')).map(|r| r.chars().skip(x + 1).take_while(|ch| *ch != '│').collect::<String>().trim().to_string()).collect()
}

/// The channel menu of `channel`, by a right click on its row.
pub fn channel_menu(c: &mut Chat, channel: &str) {
    let col = column(c);
    let (y, r) = col.iter().enumerate().find(|(_, r)| r.contains(&format!("#{channel}"))).unwrap();
    let x = r[..r.find('#').unwrap()].chars().count() as u16;
    click(c, (x, y as u16), MouseButton::Right);
}

/// A click on `item` in the menu open: the first `item` below the title
/// of the newest menu drawn, right of its left edge, where a row of the
/// column beside it can name the same agent.
pub fn pick(c: &mut Chat, item: &str) {
    let shown = rows(c);
    let (top, left) = shown.iter().enumerate().rev().find_map(|(y, r)| r.find("pick one:").map(|x| (y, r[..x].chars().count()))).unwrap_or_else(|| panic!("no menu open: {shown:#?}"));
    let hit = shown.iter().enumerate().skip(top + 1).find_map(|(y, r)| {
        let line: String = r.chars().skip(left).take_while(|ch| *ch != '│').collect();
        line.find(item).map(|x| ((left + line[..x].chars().count()) as u16, y as u16))
    });
    click(c, hit.unwrap_or_else(|| panic!("no {item:?} in the menu: {shown:#?}")), MouseButton::Left);
}
