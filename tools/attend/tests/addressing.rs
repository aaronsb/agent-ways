// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Who a message is for, and where it lands (ADR-401 `to`, ADR-406 items 2,
//! 7 and 10). A reply goes to its parent's sender as a direct message, a send
//! that names someone is direct, and a send that names no one goes to
//! `#open`. A session reads a tray signal only when its `to` names it or it
//! has no `to`, and an idle session wakes for what is addressed to it and
//! for any post in one of its named channels.
//!
//! The verbs read HOME and the XDG roots from the environment, which is
//! process-wide, so each in-process test holds [`LOCK`] while it points them
//! at its own fixture.

mod common;
use common::Fixture;
use std::path::Path;
use std::time::Duration;
use std::sync::{Mutex, MutexGuard};

static LOCK: Mutex<()> = Mutex::new(());

fn enter(f: &Fixture) -> MutexGuard<'static, ()> {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("HOME", &f.home);
    std::env::set_var("XDG_CACHE_HOME", f.home.join(".cache"));
    std::env::set_var("XDG_CONFIG_HOME", f.home.join("config"));
    std::env::set_var("XDG_DATA_HOME", f.home.join("data"));
    std::env::set_var("XDG_STATE_HOME", f.home.join("state"));
    std::env::set_var("USER", "fixture-human");
    std::env::remove_var("CLAUDE_SESSION_ID");
    attend::install_adapters();
    guard
}

#[cfg(feature = "sensor-peers")]
use common::Peer;

/// Write `line` as signal `id` into `tray`.
fn signal(f: &Fixture, tray: &str, id: &str, line: &str) {
    let dir = f.signals().join(tray);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.signal")), format!("{line}\n")).unwrap();
}

/// The parsed record of signal `id` in `dir`, as an owned (to, body) pair.
fn read(dir: &Path, id: &str) -> (Option<String>, String) {
    let raw = std::fs::read_to_string(dir.join(format!("{id}.signal"))).unwrap_or_else(|e| panic!("{id} in {}: {e}", dir.display()));
    let sig = agent_identity::parse_signal(agent_identity::wire_line(&raw)).expect("parses");
    (sig.to.map(str::to_string), sig.message.to_string())
}

#[cfg_attr(not(feature = "sensor-peers"), allow(dead_code))]
fn files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

fn send(to: Option<&str>, channel: Option<&str>, text: &str) -> Result<attend::verbs::Sent, attend::verbs::SendError> {
    attend::verbs::send::send(&attend::verbs::SendRequest {
        message: text.to_string(),
        to: to.map(str::to_string),
        channel: channel.map(str::to_string),
        re: None,
    })
}

// ── send ─────────────────────────────────────────────────────────────────

/// A send that names no one goes to `#open`, `to = *`.
#[test]
fn an_untargeted_send_goes_to_open() {
    let f = Fixture::new("addr-untargeted");
    let _env = enter(&f);
    let sent = send(None, None, "anyone?").expect("sent");
    assert_eq!(sent.scope, "#open");
    assert_eq!(read(&f.signals().join("_broadcast"), &sent.id), (Some("*".to_string()), "anyone?".to_string()));
}

/// `channel: open` and `#open` reach `#open`; neither is refused as a channel
/// that does not exist.
#[test]
fn open_is_a_channel_name_for_open() {
    let f = Fixture::new("addr-open-channel");
    let _env = enter(&f);
    for name in ["open", "#open"] {
        let sent = send(None, Some(name), "to everyone").unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(sent.scope, "#open", "{name}");
        assert_eq!(read(&f.signals().join("_broadcast"), &sent.id).0.as_deref(), Some("*"), "{name}");
    }
}

/// A send naming a session, by its name or its id, is a direct message in
/// its project's tray with `to` = its session id.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_send_naming_a_session_is_direct() {
    let f = Fixture::new("addr-session");
    let _env = enter(&f);
    let peer = Peer::start(&f, "peer-sess", "peerproj");
    let name = agent_identity::Identity::for_cwd(&peer.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    for to in [name.as_str(), &name.to_lowercase(), "peer-sess"] {
        let sent = send(Some(to), None, "just you").unwrap_or_else(|e| panic!("{to}: {e}"));
        assert_eq!(sent.scope, "directed", "{to}");
        assert_eq!(read(&peer.tray(&f), &sent.id).0.as_deref(), Some("peer-sess"), "{to}");
    }
    assert!(files(&f.signals().join("_broadcast")).is_empty());
}

/// A send naming a person is written to their person tray, whether or not
/// attend-chat is open.
#[test]
fn a_send_naming_a_person_lands_in_the_person_tray() {
    let f = Fixture::new("addr-person");
    let _env = enter(&f);
    let sent = send(Some("fixture-human"), None, "for the operator").expect("sent");
    let tray = attend_groups::person_dir(&f.signals(), "fixture-human");
    assert_eq!(read(&tray, &sent.id), (Some("fixture-human".to_string()), "for the operator".to_string()));
}

/// A send to a project path is for every live session there.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_send_naming_a_project_is_for_every_live_session_there() {
    let f = Fixture::new("addr-project");
    let _env = enter(&f);
    let a = Peer::start(&f, "peer-a", "shared");
    let _b = Peer::start(&f, "peer-b", "shared");
    let sent = send(Some(&a.cwd), None, "both of you").expect("sent");
    let (to, _) = read(&a.tray(&f), &sent.id);
    let mut ids: Vec<&str> = to.as_deref().unwrap().split(',').collect();
    ids.sort();
    assert_eq!(ids, ["peer-a", "peer-b"]);
}

/// A project reached through a symlinked directory is one project: a send
/// naming the real path reaches sessions recorded under the link, and the
/// reverse, and the message lands in the tray they read.
#[cfg(all(feature = "sensor-peers", unix))]
#[test]
fn a_send_naming_a_project_by_another_route_reaches_its_sessions() {
    let f = Fixture::new("addr-symlink");
    let _env = enter(&f);
    let real = f.home.join("real-proj");
    let link = f.home.join("link-proj");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (real, link) = (real.to_string_lossy().into_owned(), link.to_string_lossy().into_owned());
    for (recorded, named) in [(&link, &real), (&real, &link)] {
        let peer = Peer::start_at(&f, "peer-l", recorded);
        let sent = send(Some(named), None, "by another route").unwrap_or_else(|e| panic!("recorded {recorded}, named {named}: {e:?}"));
        let (to, body) = read(&peer.tray(&f), &sent.id);
        assert_eq!((to.as_deref(), body.as_str()), (Some("peer-l"), "by another route"), "recorded {recorded}, named {named}");
        drop(peer);
    }
}

/// A name two live sessions answer to is refused, with both listed.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn an_ambiguous_name_is_refused() {
    let f = Fixture::new("addr-ambiguous");
    let _env = enter(&f);
    let a = Peer::start(&f, "peer-a", "twin");
    let _b = Peer::start(&f, "peer-b", "twin");
    let name = agent_identity::Identity::for_cwd(&a.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    match send(Some(&name), None, "which one?") {
        Err(e @ attend::verbs::SendError::AmbiguousRecipient { .. }) => {
            let why = e.to_string();
            assert!(why.contains("peer-a") && why.contains("peer-b"), "{why}");
        }
        other => panic!("expected ambiguous_recipient: {other:?}"),
    }
    assert!(files(&a.tray(&f)).is_empty());
}

/// Two live sessions in one project: the first holds the bare name, the
/// second `-alpha`. The bare name reaches the first alone, not every
/// session with that nickname, and the suffixed name the second.
///
/// References:
/// - ADR-129, amendment of 2026-11-24: addressing.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_bare_name_reaches_the_bare_session_only() {
    let f = Fixture::new("addr-bare");
    let _env = enter(&f);
    let a = Peer::start(&f, "peer-a", "twin");
    let _b = Peer::start(&f, "peer-b", "twin");
    let registry = attend_instances::Registry::with_base(f.cache().join("instances"));
    assert_eq!(registry.register(&a.cwd, "peer-a").unwrap(), attend_instances::BARE);
    assert_eq!(registry.register(&a.cwd, "peer-b").unwrap(), "alpha", "peer-a is live, so peer-b joins it");
    let name = agent_identity::Identity::for_cwd(&a.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    for (to, id) in [(name.clone(), "peer-a"), (format!("{name}-alpha"), "peer-b"), (name.to_uppercase(), "peer-a")] {
        let sent = send(Some(&to), None, "just you").unwrap_or_else(|e| panic!("--to {to}: {e:?}"));
        assert_eq!(read(&a.tray(&f), &sent.id).0.as_deref(), Some(id), "--to {to}");
    }
}

/// A bare session that names its own nickname is refused: that is itself,
/// and its `-alpha` sibling, which shares the nickname, is not meant.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_send_to_your_own_name_is_refused() {
    let f = Fixture::new("addr-self");
    let _env = enter(&f);
    let sibling = Peer::start(&f, "peer-sib", "proj");
    assert_eq!(sibling.cwd, f.origin);
    // The fixture's record dates its session a day before this process
    // started, so the record alone does not make it live; its heartbeat
    // does, as a listening session's would.
    attend_presence::heartbeat::touch(&f.sid).unwrap();
    let registry = attend_instances::Registry::with_base(f.cache().join("instances"));
    assert_eq!(registry.register(&f.origin, &f.sid).unwrap(), attend_instances::BARE);
    assert_eq!(registry.register(&f.origin, "peer-sib").unwrap(), "alpha");
    let name = agent_identity::Identity::for_cwd(&f.origin, agent_theme::ColorDepth::NoColor).nickname.to_string();
    match send(Some(&name), None, "note to self") {
        Err(e) => {
            assert_eq!(serde_json::to_value(&e).unwrap()["kind"], "to_self", "{e:?}");
            assert!(e.to_string().contains("that is you"), "{e}");
        }
        Ok(sent) => panic!("delivered to {:?}", read(&sibling.tray(&f), &sent.id).0),
    }
    assert!(files(&sibling.tray(&f)).is_empty());
}

/// With no live session holding the bare name, the bare name is no full
/// name: a session with no registry row answers only through its nickname,
/// with every other session that carries it, and two are refused.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_bare_name_no_session_holds_is_ambiguous() {
    let f = Fixture::new("addr-rowless");
    let _env = enter(&f);
    let first = Peer::start(&f, "peer-first", "twin");
    let a = Peer::start(&f, "peer-a", "twin");
    let registry = attend_instances::Registry::with_base(f.cache().join("instances"));
    assert_eq!(registry.register(&a.cwd, "peer-first").unwrap(), attend_instances::BARE);
    assert_eq!(registry.register(&a.cwd, "peer-a").unwrap(), "alpha");
    drop(first);
    // peer-b runs no sensor host, so it has no row.
    let _b = Peer::start(&f, "peer-b", "twin");
    let name = agent_identity::Identity::for_cwd(&a.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    match send(Some(&name), None, "which one?") {
        Err(e @ attend::verbs::SendError::AmbiguousRecipient { .. }) => {
            let why = e.to_string();
            assert!(why.contains("peer-a") && why.contains("peer-b"), "{why}");
        }
        other => panic!("expected ambiguous_recipient: {other:?}"),
    }
    assert!(files(&a.tray(&f)).is_empty());
}

/// A session with no registry row shows as its nickname and a short
/// session id, and that display form reaches it, beside the bare holder.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_rowless_session_is_reached_by_its_display_name() {
    let f = Fixture::new("addr-rowless-name");
    let _env = enter(&f);
    let held = Peer::start(&f, "peer-held", "twin");
    let rowless = Peer::start(&f, "3fa2c0de-0000-4000-8000-000000000001", "twin");
    let registry = attend_instances::Registry::with_base(f.cache().join("instances"));
    assert_eq!(registry.register(&held.cwd, "peer-held").unwrap(), attend_instances::BARE);
    let name = agent_identity::Identity::for_cwd(&held.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    let sent = send(Some(&format!("{name}·3fa2")), None, "just you").expect("sent");
    assert_eq!(read(&rowless.tray(&f), &sent.id).0.as_deref(), Some("3fa2c0de-0000-4000-8000-000000000001"));
    let sent = send(Some(&name), None, "the bare holder").expect("sent");
    assert_eq!(read(&held.tray(&f), &sent.id).0.as_deref(), Some("peer-held"));
}

/// The sender and a peer, neither with a registry row, share the first
/// four characters of their ids. The peer list tells them apart with a
/// longer id, counting the sender, and `--to` takes the name it shows.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_rowless_peer_whose_id_collides_with_the_senders_is_reached_by_its_listed_name() {
    let f = Fixture::new("addr-collide");
    f.set_session_id("3fa2aaaa-0000-4000-8000-000000000001");
    let _env = enter(&f);
    let peer = Peer::start(&f, "3fa2bbbb-0000-4000-8000-000000000002", "proj");
    assert_eq!(peer.cwd, f.origin);
    let name = agent_identity::Identity::for_cwd(&f.origin, agent_theme::ColorDepth::NoColor).nickname.to_string();
    let listed = attend::verbs::peers::peers();
    let shown: Vec<&str> = listed.peers.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(shown, [format!("{name}·3fa2b")], "the peer list counts the sender");
    let sent = send(Some(&format!("{name}·3fa2b")), None, "the listed name").unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(read(&peer.tray(&f), &sent.id).0.as_deref(), Some("3fa2bbbb-0000-4000-8000-000000000002"));
}

/// `·` is hard to type in a shell, so a `.` in its place names the same
/// session: `--to Nick.3fa2` is `--to Nick·3fa2`.
// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_dot_stands_for_the_id_mark_in_a_rowless_name() {
    let f = Fixture::new("addr-dot");
    let _env = enter(&f);
    let rowless = Peer::start(&f, "3fa2c0de-0000-4000-8000-000000000001", "twin");
    let name = agent_identity::Identity::for_cwd(&rowless.cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
    let sent = send(Some(&format!("{name}.3fa2")), None, "typed with a dot").unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(read(&rowless.tray(&f), &sent.id).0.as_deref(), Some("3fa2c0de-0000-4000-8000-000000000001"));
}

/// A name that is no live session and no known person is refused.
#[test]
fn an_unknown_name_is_refused() {
    let f = Fixture::new("addr-unknown");
    let _env = enter(&f);
    assert!(matches!(send(Some("Nobody-here"), None, "hello?"), Err(attend::verbs::SendError::NoRecipient { .. })));
}

// ── reply ────────────────────────────────────────────────────────────────

#[cfg(feature = "sensor-peers")]
mod reply {
    use super::*;
    use sensor_peers::last_inbound::{record, Said};

    fn reply(text: &str) -> Result<attend::verbs::Replied, attend::verbs::SendError> {
        attend::verbs::reply(&attend::verbs::SendRequest { message: text.to_string(), ..Default::default() })
    }

    /// A reply to an `#open` post is a direct message to the poster.
    #[test]
    fn a_reply_to_an_open_post_goes_to_the_poster() {
        let f = Fixture::new("addr-open-poster");
        let _env = enter(&f);
        let peer = Peer::start(&f, "peer-sess", "peerproj");
        signal(&f, "_broadcast", "peer-sess-1-1", &format!("claude:peer-sess|peerproj|{}|to:*|who knows?", peer.cwd));
        record(&f.sid, "peer-sess-1-1", &Said::Open, "claude:peer-sess");
        let sent = reply("I do").expect("a reply").sent;
        assert_eq!(sent.scope, "directed");
        assert_eq!(read(&peer.tray(&f), &sent.id).0.as_deref(), Some("peer-sess"));
        assert_eq!(files(&f.signals().join("_broadcast")), ["peer-sess-1-1.signal"], "the reply did not go to #open");
    }

    /// A reply to a session that has exited is refused, naming the session.
    #[test]
    fn a_reply_to_an_exited_session_is_refused_naming_it() {
        let f = Fixture::new("addr-exited");
        let _env = enter(&f);
        let gone = f.home.join("goneproj").to_string_lossy().into_owned();
        signal(&f, "_broadcast", "gone-sess-1-1", &format!("claude:gone-sess|goneproj|{gone}|still there?"));
        record(&f.sid, "gone-sess-1-1", &Said::Open, "claude:gone-sess");
        match reply("too late") {
            Err(e @ attend::verbs::SendError::SenderExited { .. }) => {
                let name = agent_identity::Identity::for_cwd(&gone, agent_theme::ColorDepth::NoColor).nickname.to_string();
                let why = e.to_string();
                assert!(why.contains(&name), "names the session: {why}");
            }
            other => panic!("expected sender_exited: {other:?}"),
        }
        assert_eq!(files(&f.signals().join("_broadcast")), ["gone-sess-1-1.signal"]);
    }

    /// A reply to a message a session sent before `/clear` replaced its id
    /// goes to the live session that took its slot, through every `/clear`
    /// since. With that session gone too, the reply is refused by name.
    #[test]
    fn a_reply_to_an_id_before_a_clear_goes_to_its_successor() {
        let f = Fixture::new("addr-alias");
        let _env = enter(&f);
        let peer = Peer::start(&f, "peer-new", "peerproj");
        let registry = attend_instances::Registry::with_base(f.cache().join("instances"));
        registry.register(&peer.cwd, "peer-old").unwrap();
        registry.rename(&peer.cwd, "peer-old", "peer-mid").unwrap();
        registry.rename(&peer.cwd, "peer-mid", "peer-new").unwrap();
        signal(&f, "_broadcast", "peer-old-1-1", &format!("claude:peer-old|peerproj|{}|to:*|before the clear", peer.cwd));
        record(&f.sid, "peer-old-1-1", &Said::Open, "claude:peer-old");
        let sent = reply("still here?").expect("a reply").sent;
        assert_eq!(sent.scope, "directed");
        assert_eq!(read(&peer.tray(&f), &sent.id).0.as_deref(), Some("peer-new"));

        let cwd = peer.cwd.clone();
        drop(peer);
        match reply("and now?") {
            Err(e @ attend::verbs::SendError::SenderExited { .. }) => {
                let name = agent_identity::Identity::for_cwd(&cwd, agent_theme::ColorDepth::NoColor).nickname.to_string();
                let why = e.to_string();
                assert!(why.contains(&format!("from {name} (session peer-old)")), "names the session by its bare name: {why}");
            }
            other => panic!("expected sender_exited: {other:?}"),
        }
    }

    /// A reply to a post in a named channel stays in the channel, `to` the
    /// poster.
    #[test]
    fn a_reply_in_a_channel_stays_there_addressed_to_the_poster() {
        let f = Fixture::new("addr-channel");
        let _env = enter(&f);
        attend::verbs::channels::join("deploy", false).expect("join");
        attend_groups::Groups::new(&f.signals(), "peer-sess").join("deploy", false).unwrap();
        attend_presence::heartbeat::touch("peer-sess").unwrap();
        signal(&f, "@deploy", "peer-sess-1-1", "claude:peer-sess|peerproj|/tmp/peerproj|shipping?");
        record(&f.sid, "peer-sess-1-1", &Said::Channel("deploy".to_string()), "claude:peer-sess");
        let sent = reply("ship it").expect("a reply").sent;
        assert_eq!(sent.scope, "channel");
        assert_eq!(read(&f.signals().join("@deploy"), &sent.id).0.as_deref(), Some("peer-sess"));
    }

    /// The last-inbound record's typed sender names the agent, even under a
    /// `from` prefix no reader knows: a reply to it, with the parent's file
    /// gone, reaches the agent's live session by its member id.
    ///
    /// References:
    /// - ADR-420 item 3: readers take the typed fields first.
    #[test]
    fn a_reply_goes_by_the_recorded_typed_sender() {
        const MEMBER: &str = "6a6c93a6-4e04-5393-8b21-fc6fadddd562";
        let f = Fixture::new("addr-typed-sender");
        let _env = enter(&f);
        let peer = Peer::start(&f, MEMBER, "laterproj");
        let typed = agent_identity::Sender { kind: agent_identity::signal::Kind::Agent, id: MEMBER.to_string() };
        sensor_peers::last_inbound::record_sender(&f.sid, "gone-1-1", &Said::Open, &format!("later:{MEMBER}"), Some(&typed));
        let sent = reply("got it").expect("a reply").sent;
        assert_eq!((sent.scope, sent.to.as_str()), ("directed", MEMBER));
        assert_eq!(read(&peer.tray(&f), &sent.id).0.as_deref(), Some(MEMBER));
    }

    /// A reply to a person reached through `#open` is written to their tray
    /// whether or not anything of theirs is live.
    #[test]
    fn a_reply_to_a_person_is_always_written() {
        let f = Fixture::new("addr-person-reply");
        let _env = enter(&f);
        signal(&f, "_broadcast", "aaron-kitty-1-1", "external:aaron@kitty|aaron|/home/aaron|anyone free?");
        record(&f.sid, "aaron-kitty-1-1", &Said::Open, "external:aaron@kitty");
        let sent = reply("me").expect("a reply").sent;
        assert_eq!(read(&attend_groups::person_dir(&f.signals(), "aaron"), &sent.id).0.as_deref(), Some("aaron"));
    }
}

// ── reading and waking ───────────────────────────────────────────────────

/// Two sessions share one project tray (alpha and beta). A direct message to
/// one is not read by the other; an untagged message is read by both.
#[test]
fn a_direct_message_in_a_shared_tray_is_read_only_by_its_recipient() {
    let f = Fixture::new("addr-shared-tray");
    let _env = enter(&f);
    let tray = f.project_tray();
    signal(&f, &tray, "x-1-1", &format!("claude:x|p|/tmp/p|to:{}|for me", f.sid));
    signal(&f, &tray, "x-1-2", "claude:x|p|/tmp/p|to:beta-sess|for beta");
    signal(&f, &tray, "x-1-3", "claude:x|p|/tmp/p|for the project");
    let bodies: Vec<String> = attend::verbs::inbox::list(Default::default()).messages.into_iter().map(|m| m.message).collect();
    assert_eq!(bodies, ["for me", "for the project"]);
    assert!(matches!(attend::verbs::inbox::read("x-1-2"), Err(attend::verbs::inbox::ReadError::NotFound)));
}

/// The drain reads by the same rule.
#[test]
fn the_drain_skips_another_sessions_direct_message() {
    let f = Fixture::new("addr-drain-filter");
    f.ok(&["listen", "on"]);
    let tray = f.project_tray();
    signal(&f, &tray, "x-1-1", &format!("claude:x|p|/tmp/p|to:{}|for me", f.sid));
    signal(&f, &tray, "x-1-2", "claude:x|p|/tmp/p|to:beta-sess|for beta");
    let d: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "--drain", "--json"])).unwrap();
    let bodies: Vec<&str> = d["messages"].as_array().unwrap().iter().map(|m| m["message"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["for me"]);
}

/// The wake drain (`--wake`) delivers nothing and marks nothing while only
/// `#open` posts are pending; once something addressed to the session
/// arrives, it delivers everything pending.
#[test]
fn the_wake_drain_waits_for_an_addressed_message() {
    let f = Fixture::new("addr-wake");
    f.ok(&["listen", "on"]);
    // The cold start is behind us before anything arrives.
    f.ok(&["message", "inbox", "--drain", "--json"]);
    signal(&f, "_broadcast", "x-1-1", "claude:x|p|/tmp/p|to:*|on open");
    let wake = |f: &Fixture| -> serde_json::Value { serde_json::from_str(&f.ok(&["message", "inbox", "--drain", "--json", "--wake"])).unwrap() };
    assert_eq!(wake(&f)["messages"], serde_json::json!([]), "an #open post wakes no one");
    assert_eq!(wake(&f)["messages"], serde_json::json!([]), "and is still pending");
    signal(&f, &f.project_tray(), "x-1-2", &format!("claude:x|p|/tmp/p|to:{}|for me", f.sid));
    let d = wake(&f);
    let bodies: Vec<&str> = d["messages"].as_array().unwrap().iter().map(|m| m["message"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["on open", "for me"]);
}

/// `attend message unread` counts what the session would read, and no more.
#[test]
fn unread_counts_only_what_the_session_reads() {
    let f = Fixture::new("addr-unread");
    f.ok(&["listen", "on"]);
    let tray = f.project_tray();
    signal(&f, &tray, "x-1-1", &format!("claude:x|p|/tmp/p|to:{}|for me", f.sid));
    signal(&f, &tray, "x-1-2", "claude:x|p|/tmp/p|to:beta-sess|for beta");
    let u: serde_json::Value = serde_json::from_str(&f.ok(&["message", "unread", "--json"])).unwrap();
    assert_eq!(u["unread"], 1, "{u}");
}

/// `attend message reply` with no `re`, as `attend_reply` sends it when the agent
/// gives no handle, answers the newest message the drain delivered by the
/// same rule: a person gets a direct message, a live session gets one in
/// its tray, an exited session is refused by name, and nothing reaches
/// `#open`.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_reply_without_re_follows_the_routing_and_never_falls_back_to_open() {
    let f = Fixture::new("addr-reply-no-re");
    f.ok(&["listen", "on"]);
    f.drain("plain");
    let open = f.signals().join("_broadcast");
    let reply = |text: &str| f.attend(&["message", "reply", "--json", "--", text]);
    let open_files = || files(&open).len();

    // An #open post from a person.
    signal(&f, "_broadcast", "aaron-kitty-1-1", "external:aaron@kitty|aaron|/home/aaron|to:*|who is free?");
    assert!(f.drain("plain").contains("who is free?"));
    let out = reply("me");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sent: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((sent["to"].as_str(), sent["re"].as_str()), (Some("aaron"), Some("aaron-kitty-1-1")));
    assert_eq!(read(&attend_groups::person_dir(&f.signals(), "aaron"), sent["id"].as_str().unwrap()).1, "me");
    assert_eq!(open_files(), 1, "only the post itself is in #open");

    // An #open post from a live session.
    let peer = Peer::start(&f, "peer-sess", "peerproj");
    signal(&f, "_broadcast", "peer-sess-1-2", &format!("claude:peer-sess|peerproj|{}|to:*|any ideas?", peer.cwd));
    assert!(f.drain("plain").contains("any ideas?"));
    let out = reply("one idea");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sent: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(sent["to"].as_str(), Some("peer-sess"));
    assert!(peer.tray(&f).join(format!("{}.signal", sent["id"].as_str().unwrap())).is_file());
    assert_eq!(open_files(), 2);

    // An #open post from a session that has exited.
    signal(&f, "_broadcast", "gone-sess-1-3", "claude:gone-sess|goneproj|/tmp/goneproj|to:*|still there?");
    assert!(f.drain("plain").contains("still there?"));
    let out = reply("too late");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("which has exited"), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(open_files(), 3, "nothing fell back to #open");
}

// ── after a /clear ───────────────────────────────────────────────────────

/// `/clear` gives the session a new id. A direct message sent to the old id
/// before the drain read it is still the session's: the drain delivers it,
/// `inbox` lists it, and a reply to a message it sent under the old id
/// still wakes it.
#[test]
fn a_direct_message_to_the_id_before_a_clear_is_still_read() {
    let f = Fixture::new("addr-clear");
    let old = f.sid.clone();
    f.ok(&["listen", "on"]);
    f.drain("plain");
    signal(&f, &f.project_tray(), "x-1-1", &format!("claude:x|p|/tmp/p|to:{old}|sent before the clear"));
    f.set_session_id("sess-addr-clear-new");
    // The new id has had a turn, so its cache is warm (ADR-406 item 2).
    f.last_turn_of("sess-addr-clear-new", Some(Duration::ZERO));
    let listed = f.ok(&["message", "inbox", "--json"]);
    assert!(listed.contains("sent before the clear"), "{listed}");
    let d: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "--drain", "--json", "--wake"])).unwrap();
    let bodies: Vec<&str> = d["messages"].as_array().unwrap().iter().map(|m| m["message"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["sent before the clear"], "{d}");

    // A channel reply to a message the session sent under its old id.
    signal(&f, "_broadcast", "x-1-2", &format!("claude:x|p|/tmp/p|to:*|re:{old}-1791000000000000001-0|answering you"));
    let d: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "--drain", "--json", "--wake"])).unwrap();
    let bodies: Vec<&str> = d["messages"].as_array().unwrap().iter().map(|m| m["message"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["answering you"], "a reply to the old id wakes the new one: {d}");
}

// ── siblings at one project ──────────────────────────────────────────────

/// Alpha and beta work at one project. Alpha's reply to beta's direct
/// message, with no `re`, threads to it and goes to beta.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_reply_to_a_siblings_direct_message_goes_to_the_sibling() {
    let f = Fixture::new("addr-sibling");
    let beta = Peer::start(&f, "beta-sess", "proj");
    assert_eq!(beta.cwd, f.origin);
    f.ok(&["listen", "on"]);
    f.drain("plain");
    signal(&f, &f.project_tray(), "beta-sess-1-1", &format!("claude:beta-sess|proj|{}|to:{}|alpha, a question", f.origin, f.sid));
    assert!(f.drain("plain").contains("alpha, a question"));
    let out = f.attend(&["message", "reply", "--json", "--", "an answer"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sent: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((sent["re"].as_str(), sent["to"].as_str()), (Some("beta-sess-1-1"), Some("beta-sess")));
    assert!(f.signals().join(f.project_tray()).join(format!("{}.signal", sent["id"].as_str().unwrap())).is_file());
}

/// The drain delivers beta's direct message, then a notice from attend
/// that is newer. A reply with no `re` skips the notice and goes to beta.
/// A reply whose `re` names the notice is refused: attend's own notices take
/// no reply, even when the reply names someone with `--to`.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_bare_reply_skips_attends_notice_and_one_naming_it_is_refused() {
    let f = Fixture::new("addr-system-reply");
    let _beta = Peer::start(&f, "beta-sess", "proj");
    f.ok(&["listen", "on"]);
    f.drain("plain");
    let tray = f.project_tray();
    signal(&f, &tray, "beta-sess-1-1", &format!("claude:beta-sess|proj|{}|to:{}|alpha, a question", f.origin, f.sid));
    common::age_file(&f.signals().join(&tray).join("beta-sess-1-1.signal"), Duration::from_secs(5));
    signal(&f, &tray, "git-1-2", &format!("system:git|proj|{}|from_kind:system|from_id:git|to:{}|lane:event|expires:4102444800|branch switched to main", f.origin, f.sid));
    let drained = f.drain("plain");
    assert!(drained.contains("alpha, a question") && drained.contains("branch switched to main"), "{drained}");

    let out = f.attend(&["message", "reply", "--json", "--", "an answer"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sent: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((sent["re"].as_str(), sent["to"].as_str()), (Some("beta-sess-1-1"), Some("beta-sess")));

    for extra in [&[][..], &["--to", "beta-sess"][..]] {
        let mut args = vec!["message", "reply", "--re", "git-1-2"];
        args.extend_from_slice(extra);
        args.extend(["--", "thanks, attend"]);
        let out = f.attend(&args);
        assert_eq!(out.status.code(), Some(1), "{extra:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr).trim(),
            "attend message reply: attend's own notices take no reply; to start a new topic, use attend message send",
            "{extra:?}"
        );
    }
}

/// `attend message inbox` names a notice from attend `attend (<sensor>)`, in
/// its listing and in a single read, JSON and text alike.
#[test]
fn the_inbox_names_attends_notice_as_attend() {
    let f = Fixture::new("addr-system-inbox");
    f.ok(&["listen", "on"]);
    let tray = f.project_tray();
    signal(&f, &tray, "ways-update-1-1", &format!("system:ways-update|proj|{}|from_kind:system|from_id:ways-update|to:{}|lane:message|agent-ways has a newer release", f.origin, f.sid));

    let listed: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "--json"])).unwrap();
    let row = listed["messages"].as_array().unwrap().iter().find(|m| m["id"] == "ways-update-1-1").unwrap_or_else(|| panic!("{listed}"));
    assert_eq!((row["sender"].as_str(), row["message"].as_str()), (Some("attend (ways-update)"), Some("agent-ways has a newer release")));

    let read: serde_json::Value = serde_json::from_str(&f.ok(&["message", "inbox", "ways-update-1-1", "--json"])).unwrap();
    assert_eq!((read["sender"].as_str(), read["from"].as_str()), (Some("attend (ways-update)"), Some("system:ways-update")));
    let text = f.ok(&["message", "inbox", "ways-update-1-1"]);
    assert_eq!(text.lines().next(), Some("From: attend (ways-update)"), "{text}");
    let table = f.ok(&["message", "inbox"]);
    assert!(table.contains("[project] attend (ways-update)\n"), "{table}");
}

// ── channel posts addressed to someone (PR #974 review, O2) ──────────────

/// A channel post whose `to` names alpha is read by every member, beta
/// included: `to` marks attention in a shared room and restricts no one.
/// Like any post in a named channel, it wakes every idle member.
#[test]
fn a_channel_post_addressed_to_one_member_is_read_by_all_and_wakes_all() {
    let f = Fixture::new("addr-channel-to");
    f.ok(&["channel", "join", "room"]);
    f.drain("plain");
    signal(&f, "@room", "x-1-1", "claude:x|p|/tmp/p|to:alpha-sess|alpha, over to you");
    let listed = f.ok(&["message", "inbox", "--json"]);
    assert!(listed.contains("alpha, over to you"), "beta reads it: {listed}");
    let wake = |f: &Fixture| -> serde_json::Value { serde_json::from_str(&f.ok(&["message", "inbox", "--drain", "--json", "--wake"])).unwrap() };
    let d = wake(&f);
    let bodies: Vec<&str> = d["messages"].as_array().unwrap().iter().map(|m| m["message"].as_str().unwrap()).collect();
    assert_eq!(bodies, ["alpha, over to you"], "a post addressed to alpha wakes beta too: {d}");
}

/// A send that names a channel and someone stays in the channel, addressed
/// to them; `#open` likewise.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_send_with_channel_and_to_posts_in_the_channel_addressed() {
    let f = Fixture::new("addr-channel-and-to");
    let _env = enter(&f);
    let peer = Peer::start(&f, "peer-sess", "peerproj");
    attend::verbs::channels::join("room", false).expect("join");
    attend_groups::Groups::new(&f.signals(), "peer-sess").join("room", false).unwrap();
    attend_presence::heartbeat::touch("peer-sess").unwrap();
    let sent = send(Some("peer-sess"), Some("#room"), "you, in the room").expect("sent");
    assert_eq!((sent.scope, sent.to.as_str()), ("channel", "peer-sess"));
    assert_eq!(read(&f.signals().join("@room"), &sent.id).0.as_deref(), Some("peer-sess"));
    let sent = send(Some("peer-sess"), Some("open"), "you, in the open").expect("sent");
    assert_eq!((sent.scope, sent.to.as_str()), ("#open", "peer-sess"));
    assert!(files(&peer.tray(&f)).is_empty(), "nothing went to the tray");
}

/// A channel post addressed to someone outside the channel would reach no
/// one, since only members read it, so it is refused and nothing is written
/// (PR #974 re-check, E1). A member addressee still posts; `#open` has no
/// membership to check.
#[cfg(feature = "sensor-peers")]
#[test]
fn a_channel_post_to_a_non_member_is_refused() {
    let f = Fixture::new("addr-channel-nonmember");
    let _member = Peer::start(&f, "peer-sess", "peerproj");
    let _outsider = Peer::start(&f, "other-sess", "otherproj");
    f.ok(&["channel", "join", "room"]);
    attend_groups::Groups::new(&f.signals(), "peer-sess").join("room", false).unwrap();
    std::fs::create_dir_all(f.cache().join("heartbeat")).unwrap();
    std::fs::write(f.heartbeat("peer-sess"), "").unwrap();
    let room = f.signals().join("@room");
    for (to, who) in [("other-sess", "a session"), ("fixture-human", "a person")] {
        let out = f.attend(&["message", "send", "--channel", "room", "--to", to, "--", "are you there?"]);
        assert_eq!(out.status.code(), Some(1), "{who}: {}", String::from_utf8_lossy(&out.stderr));
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(&format!("@{to} is not in #room; nothing sent")), "{who}: {err}");
        assert!(files(&room).is_empty(), "{who}: nothing written");
    }
    let out = f.attend(&["message", "send", "--channel", "room", "--to", "peer-sess", "--json", "--", "you, in the room"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(files(&room).len(), 1, "a member addressee posts");
    let out = f.attend(&["message", "send", "--channel", "open", "--to", "other-sess", "--", "you, in the open"]);
    assert!(out.status.success(), "#open has no membership: {}", String::from_utf8_lossy(&out.stderr));
}
