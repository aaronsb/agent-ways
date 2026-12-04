// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Removing members from a channel from the CLI: `attend channel remove`,
//! the operator's `/kick` open to agents (#406), and `attend channel
//! prune`, which removes every session that has ended. Neither asks.
//!
//! An ended session here is an agent member no session record names and
//! no heartbeat speaks for: one that ended and was swept, still listed by
//! its id.

mod common;
use common::Fixture;

const ENDED_A: &str = "6607d598-ba7f-4c98-80bf-000000000001";
const ENDED_B: &str = "b579211c-50da-48ff-b201-000000000002";
/// An agent session with a fresh heartbeat: quiet, perhaps, but not ended.
const LIVE: &str = "c0ffee00-0000-4000-8000-000000000003";

/// `#topic` with two ended sessions, the person `aaron`, and the fixture's
/// own session in it.
fn topic(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    attend_groups::Groups::new(&f.signals(), "aaron").join("topic", true).unwrap();
    for sid in [ENDED_A, ENDED_B] {
        attend_groups::Groups::new(&f.signals(), sid).join("topic", true).unwrap();
    }
    f.ok(&["channel", "join", "topic"]);
    f
}

fn members(f: &Fixture, channel: &str) -> Vec<String> {
    attend_groups::load_groups(&f.signals()).remove(channel).map(|e| e.members).unwrap_or_default()
}

fn err(f: &Fixture, args: &[&str]) -> String {
    let out = f.attend(args);
    assert!(!out.status.success(), "attend {args:?} should refuse: {}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn an_ended_session_is_removed_by_its_id_prefix_as_the_listing_shows_it() {
    let f = topic("remove-prefix");
    let out = f.ok(&["channel", "remove", "session 6607d598", "#topic"]);
    assert_eq!(out.trim(), "[attend] removed session 6607d598 from #topic");
    let left = members(&f, "topic");
    assert!(!left.iter().any(|m| m == ENDED_A), "{left:?}");
    assert!(left.iter().any(|m| m == ENDED_B) && left.iter().any(|m| m == "aaron") && left.contains(&f.sid), "only that member goes: {left:?}");
    // With no channel named, the one this session is in.
    f.ok(&["channel", "remove", ENDED_B]);
    assert!(!members(&f, "topic").iter().any(|m| m == ENDED_B));
}

#[test]
fn remove_refuses_what_it_cannot_name_or_must_not_touch() {
    let f = topic("remove-refuse");
    assert!(err(&f, &["channel", "remove", "Nobody", "topic"]).contains("no member of #topic is named Nobody"));
    assert!(err(&f, &["channel", "remove", ENDED_A, "open"]).contains("#open is the base channel"));
    assert!(err(&f, &["channel", "remove", ENDED_A, "elsewhere"]).contains("#elsewhere: no such channel"));
    assert_eq!(members(&f, "topic").len(), 4, "nothing removed");
}

#[test]
fn an_agent_may_not_remove_a_human() {
    let f = topic("remove-human");
    f.set_session_id("1111aaaa-0000-4000-8000-000000000009");
    f.ok(&["channel", "join", "topic"]);
    assert!(err(&f, &["channel", "remove", "aaron", "topic"]).contains("agents cannot kick a human member"));
    assert!(members(&f, "topic").iter().any(|m| m == "aaron"));
}

#[test]
fn prune_removes_the_ended_sessions_and_keeps_the_rest() {
    let f = topic("prune");
    attend_groups::Groups::new(&f.signals(), ENDED_A).join("other", true).unwrap();
    attend_groups::Groups::new(&f.signals(), LIVE).join("topic", true).unwrap();
    std::fs::create_dir_all(f.heartbeat(LIVE).parent().unwrap()).unwrap();
    std::fs::write(f.heartbeat(LIVE), "").unwrap();
    let dry = f.ok(&["channel", "prune", "topic", "--dry-run"]);
    assert_eq!(dry.trim(), "[attend] would remove 2 ended sessions from #topic: session 6607d598, session b579211c");
    assert_eq!(members(&f, "topic").len(), 5, "a dry run removes nothing");
    let out = f.ok(&["channel", "prune"]);
    assert!(out.contains("removed 1 ended session from #other: session 6607d598"), "every channel: {out}");
    assert!(out.contains("removed 2 ended sessions from #topic"), "{out}");
    let mut left = members(&f, "topic");
    left.sort();
    let mut want = vec!["aaron".to_string(), f.sid.clone(), LIVE.to_string()];
    want.sort();
    assert_eq!(left, want, "the person, this session and a live agent stay");
    assert_eq!(f.ok(&["channel", "prune"]).trim(), "[attend] no ended sessions in any channel");
}

#[test]
fn prune_reports_as_json() {
    let f = topic("prune-json");
    let doc: serde_json::Value = serde_json::from_str(&f.ok(&["channel", "prune", "topic", "--json"])).unwrap();
    let ids: Vec<&str> = doc["channels"][0]["members"].as_array().unwrap().iter().map(|m| m["member_id"].as_str().unwrap()).collect();
    assert_eq!((doc["dry_run"].as_bool(), doc["channels"][0]["name"].as_str(), ids), (Some(false), Some("topic"), vec![ENDED_A, ENDED_B]));
}
