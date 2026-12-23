// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Each channel's members under its row in the left column (ADR-405,
//! amendment of 2026-10-15): participating members drawn as their Agents
//! rows are, invited ones set back and marked `◌ invited` with `●` or `○`; a member row
//! opens its agent's menu; Add agent and Invite agent offer the agents each
//! can take. The fixture is in `support/members.rs`. The tests here share
//! one copy of it and run at once, so none writes a membership or an
//! invitation another reads; the test that does is in `members_live.rs`.

mod support;
#[path = "support/members.rs"]
mod members;

use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton};
use agent_tui::testkit;
use attend_chat::app::Chat;
use members::*;

fn press(c: &mut Chat, code: KeyCode) {
    testkit::render_screen(c, W, H);
    testkit::drive(c, &[KeyEvent::new(code, KeyModifiers::NONE)]);
}

#[test]
fn every_channel_lists_its_members_under_its_row_invited_ones_marked_apart() {
    let mut c = chat(true);
    let (beta, gamma) = (name("beta"), name("gamma"));
    let deploy = under(&mut c, "deploy");
    assert!(deploy.iter().any(|r| r.contains(&beta) && r.contains('●') && !r.contains("invited")), "beta participates in #deploy: {deploy:#?}");
    assert!(deploy.iter().any(|r| r.contains("aaron")), "the operator, a human member, is listed: {deploy:#?}");
    assert_eq!(deploy.iter().filter(|r| r.contains(&beta)).count(), 1, "beta invited where it already is: listed once, participating: {deploy:#?}");
    let infra = under(&mut c, "infra");
    assert!(infra.iter().any(|r| r.contains(&beta) && !r.contains("invited")), "beta is in two channels and listed under both: {infra:#?}");
    let invited = infra.iter().find(|r| r.contains(&gamma)).unwrap_or_else(|| panic!("gamma under #infra: {infra:#?}"));
    assert!(invited.contains("◌ invited ●"), "invited, marked apart, and live: {invited}");
    assert!(invited.contains("4m"), "with the invitation's age: {invited}");
    let ops = under(&mut c, "ops");
    assert!(ops.is_empty(), "an empty channel has no rows under it: {ops:#?}");
    let agents = column(&mut c);
    assert!(agents.iter().any(|r| r.contains(&name("alpha"))), "an agent in no channel keeps its Agents row");
}

#[test]
fn a_member_row_opens_its_agents_menu_by_a_click_or_enter() {
    let mut c = chat(true);
    let gamma = name("gamma");
    let at = member_cell(&mut c, "infra", &gamma);
    click(&mut c, at, MouseButton::Left);
    let shown = rows(&mut c);
    assert!(shown.iter().any(|r| r.contains(&format!("pick one: @{gamma}"))), "the click opens gamma's menu: {shown:#?}");
    let title = shown.iter().position(|r| r.contains("pick one:")).unwrap();
    assert_eq!(title as u16, at.1 + 1, "docked on the line under the member row: {shown:#?}");
    press(&mut c, KeyCode::Esc);
    // The keyboard is on the row clicked; Enter opens the same menu.
    press(&mut c, KeyCode::Enter);
    assert!(rows(&mut c).iter().any(|r| r.contains(&format!("pick one: @{gamma}"))), "{:#?}", rows(&mut c));
    pick(&mut c, "Who is this");
    assert!(c.status().contains("invited to #infra by aaron"), "Who is this names the inviter: {}", c.status());
}

/// The column's refresh prunes the invitation of a session that has gone,
/// so it is not listed as invited.
#[test]
fn an_invitation_to_a_session_that_has_gone_is_pruned_and_not_listed() {
    let mut c = chat(false);
    let infra = under(&mut c, "infra");
    assert!(!infra.iter().any(|r| r.contains("dddddddd")), "{infra:#?}");
    let invite = attend_chat::signal::signals_base().join(format!("@infra/{GONE_SID}.invite"));
    assert!(!invite.exists(), "the invitation is pruned");
}

/// A member row's menu removes the agent from the row's own channel,
/// whichever channel is shown.
#[test]
fn a_member_rows_remove_is_for_its_own_channel() {
    let mut c = chat(true);
    let beta = name("beta");
    testkit::render_screen(&mut c, W, H);
    testkit::drive(&mut c, &[KeyEvent::new(KeyCode::Char('3'), KeyModifiers::CONTROL)]);
    assert_eq!(c.foreground(), &attend_chat::tabs::Tab::Channel("infra".into()));
    let at = member_cell(&mut c, "deploy", &beta);
    click(&mut c, at, MouseButton::Left);
    let items = picker(&mut c, &format!("@{beta}"));
    assert!(items.iter().any(|i| i == "Remove from #deploy"), "{items:#?}");
    assert!(!items.iter().any(|i| i == "Remove from #infra"), "{items:#?}");
}

#[test]
fn add_offers_invited_agents_and_invite_leaves_them_out() {
    let mut c = chat(true);
    let (alpha, beta, gamma) = (name("alpha"), name("beta"), name("gamma"));
    channel_menu(&mut c, "infra");
    let items = picker(&mut c, "#infra");
    assert!(items.iter().any(|i| i == "Add agent ▸") && items.iter().any(|i| i == "Invite agent ▸"), "{items:#?}");
    pick(&mut c, "Invite agent ▸");
    let invite = picker(&mut c, "invite to #infra");
    assert!(invite.iter().any(|i| i.starts_with(&alpha)), "{invite:#?}");
    assert!(!invite.iter().any(|i| i.starts_with(&gamma) || i.starts_with(&beta)), "neither the invited agent nor a member: {invite:#?}");
    press(&mut c, KeyCode::Esc);
    press(&mut c, KeyCode::Esc);
    channel_menu(&mut c, "infra");
    pick(&mut c, "Add agent ▸");
    let add = picker(&mut c, "add to #infra");
    assert!(add.iter().any(|i| i.starts_with(&alpha)) && add.iter().any(|i| i.starts_with(&gamma)), "adding an invited agent spends its invitation: {add:#?}");
    assert!(!add.iter().any(|i| i.starts_with(&beta)), "a member is not offered: {add:#?}");
    pick(&mut c, &format!("{gamma} "));
    assert_eq!(c.status(), "dry run: nothing added", "the pick adds; a dry run writes nothing");
}
