// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The roster reads attend's registry alone, through the CLI. A Claude Code
//! session running from before an upgrade is registered and keeps its
//! name; a crashed one leaves the roster and keeps its record; a resume
//! outlives a late end of its old attachment; a Claude Code session and a
//! Codex session in one directory get the bare name and alpha, tagged by
//! harness, and keep them across a restart; a threaded direct message
//! crosses between them both ways; a sweep removes an ended member and
//! keeps an offline one; a tray only a Codex session uses outlives the
//! cleanup while that session is live or offline.
//!
//! References:
//! - ADR-420 item 4: the registry-first amendment and its cutover tests.

mod common;
use common::{age_file, Fixture};
use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

const THREAD_VAR: &str = "CODEX_THREAD_ID";
const CLAUDE_SID: &str = "7c1d2e3f-4a5b-4c6d-8e7f-90a1b2c3d4e5";
const HOUR: Duration = Duration::from_secs(3600);

fn nickname(cwd: &str) -> String {
    agent_identity::Identity::for_cwd(cwd, agent_theme::ColorDepth::NoColor).nickname.to_string()
}

/// A project directory under `home` whose nickname differs from that of
/// `origin`. The nickname comes from a small pool by the path's hash, and a
/// fixture's path holds the process id, so a fixed second directory has the
/// first one's nickname on some runs.
///
/// References:
/// - #1574: a direct message was then refused as one to oneself.
fn named_apart(home: &Path, origin: &str) -> String {
    let taken = nickname(origin);
    (1..).map(|n| home.join(format!("codexproj{n}")).to_string_lossy().into_owned()).find(|dir| nickname(dir) != taken).unwrap()
}

/// The two project directories of a fixture get different nicknames, also
/// for a process id where the first choice has the origin's nickname. The
/// paths are only names here, so every run tests the same ones.
#[test]
fn a_second_project_is_named_apart_from_the_first() {
    let mut collided = 0;
    for pid in 1..=10_000 {
        let home = Path::new("/tmp").join(format!("attend-it-roster-dm-{pid}"));
        let origin = home.join("proj").to_string_lossy().into_owned();
        collided += usize::from(nickname(&home.join("codexproj1").to_string_lossy()) == nickname(&origin));
        assert_ne!(nickname(&named_apart(&home, &origin)), nickname(&origin), "pid {pid}");
    }
    assert!(collided > 0, "no process id here gives the first choice the origin's nickname, so nothing was tested");
}

/// `attend session register --json` for Codex thread `thread` at `cwd`.
fn register_codex(f: &Fixture, thread: &str, cwd: &str) -> serde_json::Value {
    let out = f.attend(&["session", "register", "--harness", "codex", "--session", thread, "--cwd", cwd, "--json"]);
    assert!(out.status.success(), "register: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

/// The durable record of `member` under the fixture's state directory.
fn record(f: &Fixture, member: &str) -> Option<String> {
    std::fs::read_to_string(f.home.join("state").join("attend").join("members").join(member)).ok()
}

/// Date member `member`'s lease and heartbeat `ago` back: its lease lapses.
fn lapse(f: &Fixture, member: &str, ago: Duration) {
    for dir in ["leases", "heartbeat"] {
        let path = f.cache().join(dir).join(member);
        if path.exists() {
            age_file(&path, ago);
        }
    }
}

/// `attend peer list --json`, run as the fixture's own session.
fn peers(f: &Fixture) -> serde_json::Value {
    serde_json::from_str(&f.ok(&["peer", "list", "--json"])).unwrap()
}

/// Each listed peer's `(session_id, name, harness)`, sorted.
fn rows(list: &serde_json::Value) -> Vec<(String, String, String)> {
    let mut out: Vec<(String, String, String)> = list["peers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["session_id"].as_str().unwrap().into(), p["name"].as_str().unwrap().into(), p["harness"].as_str().unwrap_or("-").into()))
        .collect();
    out.sort();
    out
}

/// The name the sensor host gave a session before the upgrade: a row in
/// the instance registry.
fn held_name(f: &Fixture, cwd: &str, sid: &str) -> String {
    attend_instances::Registry::with_liveness(f.cache().join("instances"), |_| true).register(cwd, sid).unwrap()
}

#[cfg(all(unix, feature = "sensor-peers"))]
mod with_peers {
    use super::*;
    use common::Peer;

    /// A Claude Code session that was running before the upgrade has only
    /// its session record and its name: the roster lists it with that name
    /// once reconciliation registers it, and its record is then attend's.
    #[test]
    fn an_upgrade_without_a_restart_keeps_a_running_session_and_its_name() {
        let f = Fixture::new("roster-upgrade");
        let peer = Peer::start(&f, CLAUDE_SID, "upgraded");
        assert_eq!(held_name(&f, &peer.cwd, CLAUDE_SID), attend_instances::BARE);
        assert_eq!(record(&f, CLAUDE_SID), None, "no registry entry before the upgrade's first run");

        let list = peers(&f);
        assert_eq!(rows(&list), [(CLAUDE_SID.to_string(), nickname(&peer.cwd), "claude-code".to_string())], "{list}");
        let held = record(&f, CLAUDE_SID).expect("registered by reconciliation");
        assert!(held.contains("harness claude-code\n") && held.contains(&format!("origin {}\n", peer.cwd)), "{held}");
    }

    /// A session whose process died leaves the roster once its lease
    /// lapses, as ended; its member id and origin stay recorded.
    #[test]
    fn a_crashed_session_leaves_the_roster_and_keeps_its_record() {
        let f = Fixture::new("roster-crash");
        let peer = Peer::start(&f, CLAUDE_SID, "crashed");
        assert_eq!(rows(&peers(&f)).len(), 1, "listed while it runs");
        let cwd = peer.cwd.clone();
        drop(peer);
        lapse(&f, CLAUDE_SID, HOUR);
        assert!(rows(&peers(&f)).is_empty(), "off the roster once its lease lapsed and its process is gone");
        let held = record(&f, CLAUDE_SID).expect("the record survives");
        assert!(held.contains(&format!("origin {cwd}\n")), "{held}");
        let lease = std::fs::read_to_string(f.cache().join("leases").join(CLAUDE_SID)).unwrap();
        assert!(lease.lines().any(|l| l == "ended"), "ended, not offline: {lease}");
    }

    /// A Claude Code session and a Codex session in one directory get the
    /// bare name and alpha, each tagged by harness, and keep both across a
    /// restart of attend that keeps the registry and loses the leases.
    #[test]
    fn a_claude_and_a_codex_session_in_one_origin_keep_their_names_across_an_upgrade() {
        let f = Fixture::new("roster-pair");
        let peer = Peer::start(&f, CLAUDE_SID, "pair");
        assert_eq!(held_name(&f, &peer.cwd, CLAUDE_SID), attend_instances::BARE);
        let codex = register_codex(&f, "thread-pair", &peer.cwd);
        let member = codex["member_id"].as_str().unwrap().to_string();
        let nick = nickname(&peer.cwd);
        assert_eq!(codex["name"].as_str(), Some(format!("{nick}-alpha").as_str()), "{codex}");

        let want = {
            let mut w = vec![(CLAUDE_SID.to_string(), nick.clone(), "claude-code".to_string()), (member.clone(), format!("{nick}-alpha"), "codex".to_string())];
            w.sort();
            w
        };
        assert_eq!(rows(&peers(&f)), want);
        let plain = f.ok(&["peer", "list"]);
        let line = |name: &str| plain.lines().find(|l| l.contains(&format!("{name} ("))).unwrap_or_else(|| panic!("{name} in {plain}")).to_string();
        assert!(line(&format!("{nick}-alpha")).contains("[codex]"), "{plain}");
        assert!(!line(&nick).contains('['), "a Claude Code row reads as before: {plain}");

        // The upgrade: a new attend process, the registry kept, the
        // disposable leases gone.
        std::fs::remove_dir_all(f.cache().join("leases")).unwrap();
        assert_eq!(rows(&peers(&f)), want, "the same names after the upgrade");
    }
}

/// A Claude Code session resumed from another directory takes a new
/// attachment; a late end from the old one ends nothing, and the session
/// stays on the roster at its first origin.
#[test]
fn a_resume_elsewhere_outlives_a_late_end_of_the_old_attachment() {
    let f = Fixture::new("roster-resume");
    let first = f.home.join("first");
    let elsewhere = f.home.join("elsewhere");
    for d in [&first, &elsewhere] {
        std::fs::create_dir_all(d).unwrap();
    }
    let register = |cwd: &Path| -> serde_json::Value {
        serde_json::from_str(&f.ok(&["session", "register", "--harness", "claude-code", "--session", CLAUDE_SID, "--cwd", &cwd.to_string_lossy(), "--json"])).unwrap()
    };
    assert_eq!(register(&first)["generation"], 1);
    let resumed = register(&elsewhere);
    assert_eq!((resumed["generation"].as_u64(), resumed["origin"].as_str()), (Some(2), Some(first.to_string_lossy().as_ref())));
    let end: serde_json::Value = serde_json::from_str(&f.ok(&["session", "end", "--harness", "claude-code", "--session", CLAUDE_SID, "--generation", "1", "--json"])).unwrap();
    assert_eq!(end["ended"], false, "{end}");
    if cfg!(feature = "sensor-peers") {
        let list = peers(&f);
        let row = list["peers"].as_array().unwrap().iter().find(|p| p["session_id"] == CLAUDE_SID).unwrap_or_else(|| panic!("listed: {list}"));
        assert_eq!(row["cwd"].as_str(), Some(first.to_string_lossy().as_ref()));
    }
}

/// `attend channel prune --json`: the member ids it removed.
fn pruned(f: &Fixture) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(&f.ok(&["channel", "prune", "--json"])).unwrap();
    let mut ids: Vec<String> = v["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|c| c["members"].as_array().into_iter().flatten().filter_map(|r| r["member_id"].as_str().map(str::to_string)))
        .collect();
    ids.sort();
    ids
}

/// A sweep removes a member whose session ended and keeps one that is
/// only offline.
#[test]
fn a_sweep_keeps_an_offline_member_and_removes_an_ended_one() {
    let f = Fixture::new("roster-sweep");
    let offline = register_codex(&f, "thread-away", &f.origin)["member_id"].as_str().unwrap().to_string();
    let ended = register_codex(&f, "thread-done", &f.origin)["member_id"].as_str().unwrap().to_string();
    for m in [&offline, &ended] {
        attend_groups::Groups::new(&f.signals(), m).join("deploy", true).unwrap();
    }
    lapse(&f, &offline, HOUR);
    f.ok(&["session", "end", "--harness", "codex", "--session", "thread-done"]);
    assert_eq!(pruned(&f), std::slice::from_ref(&ended));
    let members = attend_groups::Groups::new(&f.signals(), "x").members("deploy").unwrap();
    assert_eq!(members, [offline], "the offline member stays");
}

/// The membership sweep a channel listing runs keeps an idle Codex
/// session, offline, in its channels, and drops one that ended.
#[test]
fn a_channel_listing_keeps_an_offline_member_and_drops_an_ended_one() {
    let f = Fixture::new("roster-listing");
    let offline = register_codex(&f, "thread-idle", &f.origin)["member_id"].as_str().unwrap().to_string();
    let ended = register_codex(&f, "thread-gone", &f.origin)["member_id"].as_str().unwrap().to_string();
    for m in [&offline, &ended] {
        attend_groups::Groups::new(&f.signals(), m).join("deploy", true).unwrap();
    }
    lapse(&f, &offline, HOUR);
    f.ok(&["session", "end", "--harness", "codex", "--session", "thread-gone"]);
    f.ok(&["channel"]);
    let members = attend_groups::Groups::new(&f.signals(), "x").members("deploy").unwrap();
    assert_eq!(members, [offline], "the offline member stays; the ended one goes");
}

/// A tray that only a Codex session uses, with no Claude Code project
/// directory behind it, survives cleanup while the session is live, and
/// while it is offline; once the session ends, cleanup reaps it.
#[test]
fn a_codex_only_tray_survives_cleanup_while_its_session_is_live_or_offline() {
    let f = Fixture::new("roster-tray");
    let project = f.home.join("codexonly");
    std::fs::create_dir_all(&project).unwrap();
    let project = project.to_string_lossy().into_owned();
    let member = register_codex(&f, "thread-tray", &project)["member_id"].as_str().unwrap().to_string();
    let tray = f.signals().join(attend_presence::key::attend_key(&project));
    std::fs::create_dir_all(&tray).unwrap();
    std::fs::write(tray.join("m-1.signal"), format!("claude:{}|proj|{}|to:{member}|for codex\n", f.sid, f.origin)).unwrap();
    let cleanup = || f.ok(&["message", "cleanup"]);

    cleanup();
    assert!(tray.join("m-1.signal").exists(), "live");
    lapse(&f, &member, HOUR);
    cleanup();
    assert!(tray.join("m-1.signal").exists(), "offline");
    f.ok(&["session", "end", "--harness", "codex", "--session", "thread-tray"]);
    cleanup();
    assert!(!tray.exists(), "ended");
}

/// A threaded direct message crosses between a Claude Code session and a
/// Codex session both ways: each send and reply is directed to the other's
/// exact member id and threads under the message it answers.
///
/// References:
/// - #1480: assert the destination as well as `re`, both ways.
#[cfg(all(unix, feature = "sensor-peers"))]
#[test]
fn a_threaded_direct_message_crosses_both_ways() {
    let f = Fixture::new("roster-dm");
    let codex_dir = named_apart(&f.home, &f.origin);
    std::fs::create_dir_all(&codex_dir).unwrap();
    let codex = register_codex(&f, "thread-dm", &codex_dir);
    let (member, codex_name) = (codex["member_id"].as_str().unwrap().to_string(), codex["name"].as_str().unwrap().to_string());
    let mut claude = common::Claude::start(&f, CLAUDE_SID);
    held_name(&f, &f.origin, CLAUDE_SID);
    let claude_name = nickname(&f.origin);
    assert_ne!(codex_name, claude_name, "each name reaches one session");
    // The Claude shell's attend writes stdout and stderr to one file: the
    // JSON document is its last line.
    let json = |out: &str| -> serde_json::Value { serde_json::from_str(out.lines().last().unwrap_or_default()).unwrap_or_else(|e| panic!("{e}: {out}")) };
    let directed = |v: &serde_json::Value, to: &str, re: Option<&str>| {
        assert_eq!((v["scope"].as_str(), v["to"].as_str(), v["re"].as_str()), (Some("directed"), Some(to), re), "{v}");
    };

    let ping = json(&claude.attend(&["message", "send", "--to", &codex_name, "--json", "ping from claude"]));
    directed(&ping, &member, None);
    let ping_id = ping["id"].as_str().unwrap();

    let env: [(&str, &OsStr); 1] = [(THREAD_VAR, OsStr::new("thread-dm"))];
    let pong = f.without_session(|| f.attend_with(&["message", "reply", "--re", ping_id, "--json", "pong from codex"], &env));
    assert!(pong.status.success(), "codex reply: {}", String::from_utf8_lossy(&pong.stderr));
    let pong = json(&String::from_utf8_lossy(&pong.stdout));
    directed(&pong, CLAUDE_SID, Some(ping_id));
    let pong_id = pong["id"].as_str().unwrap();

    let again = json(&claude.attend(&["message", "reply", "--re", pong_id, "--json", "again from claude"]));
    directed(&again, &member, Some(pong_id));
    let to_claude = f.without_session(|| f.attend_with(&["message", "send", "--to", &claude_name, "--json", "a new topic"], &env));
    assert!(to_claude.status.success(), "codex send: {}", String::from_utf8_lossy(&to_claude.stderr));
    directed(&json(&String::from_utf8_lossy(&to_claude.stdout)), CLAUDE_SID, None);
}
