// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A member row whose session the column does not know: one that ended and
//! was swept, still in the channel's membership, drawn by its session id.
//! Its menu offers Remove from the channel, which asks first, and with
//! `attend.chat.confirm` off removes it on the pick. In its own file, so
//! its own fixture: #fleet with the operator and two such sessions in it.

mod support;

use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use agent_tui::testkit;
use agent_tui::theme::{Palette, Shape};
use attend_chat::app::Chat;

/// Ended sessions, with no sessions record and no heartbeat.
const ASKED_SID: &str = "6607d598-0000-4000-8000-000000000001";
const AT_ONCE_SID: &str = "b579211c-0000-4000-8000-000000000002";
const W: u16 = 120;
const H: u16 = 35;

fn chat() -> Chat {
    support::fixture("stale-members", |base| {
        attend_groups::Groups::new(base, "").create("fleet", None).unwrap();
        attend_groups::Groups::new(base, &attend_chat::signal::human_member_id()).join("fleet", true).unwrap();
        for sid in [ASKED_SID, AT_ONCE_SID] {
            attend_groups::Groups::new(base, sid).join("fleet", true).unwrap();
        }
    });
    Chat::new(None, Palette::default(), Shape::PLAIN).sidebar(true).heartbeat(false).enhanced(true)
}

fn rows(c: &mut Chat) -> Vec<String> {
    testkit::rows(&testkit::render_screen(c, W, H))
}

/// The left column's rows: each frame row up to the column's rule.
fn column(c: &mut Chat) -> Vec<String> {
    rows(c).into_iter().map(|r| r.split('│').next().unwrap_or("").to_string()).collect()
}

/// The cell of the row under #fleet that names `who`, if drawn: the rows
/// up to the first blank one, so the status line is never taken for one.
fn member_cell(c: &mut Chat, who: &str) -> Option<(u16, u16)> {
    let col = column(c);
    let at = col.iter().position(|r| r.contains("#fleet"))?;
    let (y, r) = col.iter().enumerate().skip(at + 1).take_while(|(_, r)| !r.trim().is_empty()).find(|(_, r)| r.contains(who))?;
    Some((r[..r.find(who).unwrap()].chars().count() as u16, y as u16))
}

fn click(c: &mut Chat, (x, y): (u16, u16)) {
    testkit::render_screen(c, W, H);
    c.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x, row: y, modifiers: KeyModifiers::NONE });
}

/// The items of the open menu titled `pick one: <title>`.
fn picker(c: &mut Chat, title: &str) -> Vec<String> {
    let shown = rows(c);
    let head = format!("pick one: {title}");
    let (y, r) = shown.iter().enumerate().find(|(_, r)| r.contains(&head)).unwrap_or_else(|| panic!("no {head:?}: {shown:#?}"));
    let x = r[..r.find(&head).unwrap()].chars().count().saturating_sub(1);
    shown[y + 1..].iter().take_while(|r| r.chars().nth(x) != Some('└')).map(|r| r.chars().skip(x + 1).take_while(|ch| *ch != '│').collect::<String>().trim().to_string()).collect()
}

fn enter(c: &mut Chat) {
    testkit::render_screen(c, W, H);
    testkit::drive(c, &[KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)]);
}

/// The bottom row: the status line, or a question with its answers.
fn bar(c: &mut Chat) -> String {
    rows(c).last().cloned().unwrap_or_default()
}

/// The status line and every row of the screen, for a failure's message.
fn screen(c: &mut Chat) -> String {
    let status = c.status().to_string();
    format!("{status}\n{}", rows(c).join("\n"))
}

#[test]
fn an_unknown_members_row_offers_remove_and_asks_first() {
    let mut c = chat();
    let at = member_cell(&mut c, &ASKED_SID[..8]).unwrap_or_else(|| panic!("the session is drawn under #fleet: {:#?}", column(&mut c)));
    click(&mut c, at);
    let items = picker(&mut c, &format!("@{}", &ASKED_SID[..8]));
    assert_eq!(items, ["Remove from #fleet"], "Remove is all an unknown member offers");
    enter(&mut c);
    let shown = bar(&mut c);
    assert!(shown.contains("from #fleet?") && shown.contains(" y remove "), "asked first: {shown}");
    testkit::render_screen(&mut c, W, H);
    // Yes is inert for a moment after the question is shown; no is not.
    testkit::drive(&mut c, &[KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)]);
    let shown = screen(&mut c);
    assert!(shown.starts_with("kept\n"), "{shown}");
    let groups = std::fs::read_to_string(attend_chat::signal::signals_base().join("_groups.yaml")).unwrap();
    assert!(groups.contains(ASKED_SID), "kept in the membership: {groups}");
}

#[test]
fn with_confirm_off_an_unknown_member_is_removed_on_the_pick() {
    let mut c = chat().confirm(false);
    let at = member_cell(&mut c, &AT_ONCE_SID[..8]).unwrap_or_else(|| panic!("the session is drawn under #fleet: {:#?}", column(&mut c)));
    click(&mut c, at);
    picker(&mut c, &format!("@{}", &AT_ONCE_SID[..8]));
    enter(&mut c);
    assert!(c.status().starts_with("kicked @") && c.status().contains("from #fleet"), "removed, nothing asked: {}", screen(&mut c));
    assert!(member_cell(&mut c, &AT_ONCE_SID[..8]).is_none(), "its row is gone: {:#?}", column(&mut c));
    let groups = std::fs::read_to_string(attend_chat::signal::signals_base().join("_groups.yaml")).unwrap();
    assert!(!groups.contains(AT_ONCE_SID), "out of the membership: {groups}");
}

/// The operator's own row, when the column does not list the operator,
/// offers Leave and never Remove, and its pick asks to leave the channel.
/// It is answered no, so the operator stays for the other tests here.
#[test]
fn the_operators_unknown_row_offers_leave() {
    let mut c = chat();
    let at = member_cell(&mut c, "aaron").unwrap_or_else(|| panic!("the operator is drawn under #fleet: {:#?}", column(&mut c)));
    click(&mut c, at);
    assert_eq!(picker(&mut c, "@aaron"), ["Leave #fleet"]);
    enter(&mut c);
    let shown = bar(&mut c);
    assert!(shown.contains("leave #fleet?") && shown.contains(" y leave "), "asks to leave: {shown}");
    testkit::render_screen(&mut c, W, H);
    testkit::drive(&mut c, &[KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE)]);
    assert!(screen(&mut c).starts_with("kept\n"), "{}", screen(&mut c));
}
