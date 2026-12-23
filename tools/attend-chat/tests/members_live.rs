// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Invite agent and Add agent to chat for real, by the menus on the left
//! column's rows, and the column after each. In its own file, so its own
//! fixture: it invites and enrols alpha in #ops, which `members.rs` reads as
//! the empty channel.

mod support;
#[path = "support/members.rs"]
mod members;

use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton};
use agent_tui::testkit;
use attend_chat::app::Chat;
use members::*;

/// `line` typed into the compose box, then Enter.
fn enter(c: &mut Chat, line: &str) {
    testkit::render_screen(c, W, H);
    let mut keys: Vec<KeyEvent> = line.chars().map(|ch| KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)).collect();
    keys.push(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    testkit::drive(c, &keys);
}

/// The live paths, in one test since each step reads what the last one
/// wrote: Invite agent writes an invitation the column then shows as
/// invited, and Add agent to chat enrols the agent, which the column then
/// shows as participating.
#[test]
fn invite_then_add_for_real() {
    let mut c = chat(false);
    let alpha = name("alpha");
    channel_menu(&mut c, "ops");
    pick(&mut c, "Invite agent ▸");
    pick(&mut c, &alpha);
    assert_eq!(c.status(), format!("invited @{alpha} to #ops — they join themselves"));
    c.refresh();
    let ops = under(&mut c, "ops");
    assert!(ops.iter().any(|r| r.contains(&alpha) && r.contains("◌ invited")), "{ops:#?}");
    // Inviting it again renews the invitation, which is no error.
    enter(&mut c, &format!("/invite @{alpha} #ops"));
    assert_eq!(c.status(), format!("@{alpha} was invited to #ops already; the invitation now dates from now"));
    assert!(rows(&mut c).iter().all(|r| !r.contains("/invite")), "the command is done, the compose box cleared");
    // From alpha's own menu: Add agent to chat ▸, then #ops.
    let (x, y) = member_cell(&mut c, "ops", &alpha);
    click(&mut c, (x, y), MouseButton::Left);
    pick(&mut c, "Add agent to chat ▸");
    let title = rows(&mut c).iter().position(|r| r.contains("pick one: add to channel")).unwrap();
    assert_eq!(title as u16, y + 1, "the picker docks under the row its menu came from: {:#?}", rows(&mut c));
    let channels = picker(&mut c, "add to channel");
    assert!(channels.iter().any(|i| i == "#ops"), "invited, not a member: #ops is offered: {channels:#?}");
    pick(&mut c, "#ops");
    assert_eq!(c.status(), format!("added @{alpha} to #ops"));
    let yaml = std::fs::read_to_string(attend_chat::signal::signals_base().join("_groups.yaml")).unwrap();
    let groups: serde_yaml::Value = serde_yaml::from_str(&yaml).unwrap();
    assert!(groups["ops"]["members"].as_sequence().unwrap().iter().any(|m| m.as_str() == Some(ALPHA_SID)), "{yaml}");
    c.refresh();
    let ops = under(&mut c, "ops");
    assert!(ops.iter().any(|r| r.contains(&alpha) && r.contains('●') && !r.contains("invited")), "participating now: {ops:#?}");
    channel_menu(&mut c, "ops");
    pick(&mut c, "Add agent ▸");
    let add = picker(&mut c, "add to #ops");
    assert!(!add.iter().any(|i| i.starts_with(&alpha)), "a member is not offered again: {add:#?}");
}
