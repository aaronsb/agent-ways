// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Presence on the attend mesh: who this session is, and whether a session
//! is alive.
//!
//! - [`session`]: the canonical identity tuple `(sessionId ∩ origin_path)`
//!   (issue #378, ADR-171).
//! - [`heartbeat`]: the per-session liveness file.
//! - [`alive`]: the one predicate for "is this member live", and [`gone`]
//!   for "has this session gone for good", both through [`presence`].
//! - [`presence`]: the roster, and live, offline and ended, from the
//!   registry and the adapters a binary installs.
//! - [`enrollment`]: whether a session enrolled in attend (#720).
//! - [`cache`]: attend's cache root, under `XDG_CACHE_HOME`, and its
//!   durable root under `XDG_STATE_HOME`.
//! - [`key`]: the name of a project's tray and instance registry.
//! - [`registry`]: attend's record of every registered session, of any
//!   harness, and the generic resolver for a harness's tool shell.
//! - [`process`]: a pid's parent and command line.
//!
//! Formerly the `attend-session` and `attend-heartbeat` crates (#701,
//! ADR-505), which every consumer depended on together.

pub mod cache;
pub mod enrollment;
pub mod heartbeat;
pub mod key;
pub mod presence;
pub mod process;
pub mod registry;
pub mod session;

/// Serializes the tests that point `HOME` or `XDG_CACHE_HOME` elsewhere.
#[cfg(test)]
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether `member_id` is a live member of the mesh: a registered session
/// whose presence is live ([`presence::Mesh::alive`]), or another id in
/// `running`, with a heartbeat within [`heartbeat::DEFAULT_GRACE`] (a
/// person in attend-chat heartbeats the username; a session on another host
/// has only its heartbeat), or listening in a process that still runs
/// ([`enrollment::process_is_live`]). Pass an empty set where no scan is at
/// hand.
///
/// References:
/// - ADR-420 item 4: liveness asks the registry, which asks the adapters.
pub fn alive(member_id: &str, running: &std::collections::HashSet<String>) -> bool {
    presence::Mesh::user().alive(member_id, running)
}

/// Whether `member_id` is known to have exited: a registered session that
/// ended, or another id that is not [`alive`] and whose process this host
/// saw exit, by its adapter's records or its enrollment. A session this
/// host knows nothing of (one on another host, or one that never listened)
/// has not exited. A quiet session that has not exited may still read what
/// is sent to it later; one that has exited never will.
pub fn has_exited(member_id: &str) -> bool {
    presence::Mesh::user().has_exited(member_id)
}

/// How much later than its record's `startedAt` a session's process may
/// have started and still be the record's: Claude Code writes the record
/// once it is up, and a `/clear` rewrites it later still, so only a
/// process that started well after the record is a later one.
const RECORD_SLACK: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether the process a session record names still runs: a process holds
/// its pid and, where the record and this host both give a start time,
/// started no later than the record's `startedAt` and [`RECORD_SLACK`]. A
/// process that started later was given the pid after the record's exited.
pub fn record_process_runs(pid: u32, started_at_ms: Option<u64>) -> bool {
    if !process::is_running(pid) {
        return false;
    }
    let recorded = started_at_ms.map(|ms| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms));
    match (recorded, process::started_at(pid)) {
        (Some(recorded), Some(began)) => began <= recorded + RECORD_SLACK,
        _ => true,
    }
}

/// Days a delete's mark stands before cleanup removes the message it marks
/// (ADR-404 D3e), and for as long, after its last heartbeat, a session this
/// host cannot judge holds its mail ([`gone`]).
pub const MARK_REAP_DAYS: u64 = 7;

/// How long a session this host cannot judge, with no session record here,
/// holds its mail after its last heartbeat. Its process may run on another
/// host, or under a host name this one no longer has, so only its
/// heartbeat speaks for it (ADR-406 item 12); the window is the one after
/// which cleanup removes a marked message.
pub const UNJUDGED_HOLD: std::time::Duration = std::time::Duration::from_secs(MARK_REAP_DAYS * 86_400);

/// Whether session `id` has gone: a registered session that ended, never
/// an offline one, or another id that exited ([`has_exited`]), or that
/// nothing here speaks for and whose last heartbeat, if any, is older than
/// [`UNJUDGED_HOLD`]. attend's tombstone accepts only a session that has
/// gone, attend-chat offers Tombstone… for the same sessions, and the
/// membership sweeps remove only such a member.
///
/// References:
/// - ADR-404 D3e: tombstone and its offer.
/// - ADR-420 item 4: a sweep removes a member whose session has ended, not
///   one that is offline.
pub fn gone(id: &str) -> bool {
    presence::Mesh::user().gone(id)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// `HOME`, `XDG_CACHE_HOME` and `XDG_STATE_HOME` in a fresh directory,
    /// and no `CLAUDE_CONFIG_DIR`, for `f`.
    fn with_home(f: impl FnOnce(&Path)) {
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("attend-presence-lib-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(root.join(".claude/sessions")).unwrap();
        let saved: Vec<_> = ["HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME", "CLAUDE_CONFIG_DIR"].iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::set_var("HOME", &root);
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("XDG_STATE_HOME", root.join("state"));
        std::env::remove_var("CLAUDE_CONFIG_DIR");
        f(&root);
        for (k, v) in saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        std::fs::remove_dir_all(&root).ok();
    }

    fn record(home: &Path, name: &str, pid: u32, session: &str, started: Option<SystemTime>) {
        let started = started.map(|t| format!(r#","startedAt":{}"#, t.duration_since(UNIX_EPOCH).unwrap().as_millis())).unwrap_or_default();
        std::fs::write(home.join(".claude/sessions").join(format!("{name}.json")), format!(r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w"{started}}}"#)).unwrap();
    }

    /// The process key an add records for another session is that
    /// session's only while the record's pid is still its Claude Code
    /// process (ADR-404 D1): pid 1 runs, and is no Claude Code process.
    #[test]
    fn an_add_keys_only_a_claude_code_process_its_record_still_names() {
        with_home(|home| {
            record(home, "a", 1, "not-claude", Some(SystemTime::now()));
            assert_eq!(crate::session::claude_key_of("not-claude"), None);
        });
    }

    /// Another session's earlier id is found by the process its record
    /// names, Claude Code or not, as the session finds it from inside.
    #[test]
    fn a_sessions_process_key_is_its_records_whatever_the_process_runs() {
        with_home(|home| {
            let pid = std::process::id();
            record(home, "a", pid, "this-test", Some(SystemTime::now()));
            let key = format!("{pid}-{}@{}", crate::process::start_time(pid).unwrap(), crate::process::host_name());
            assert_eq!(crate::session::process_key_of("this-test"), Some(key));
            assert_eq!(crate::session::claude_key_of("this-test"), None, "this test is no Claude Code process");
            assert_eq!(crate::session::process_key_of("nobody"), None);
        });
    }

    /// With no adapter to judge it, an id the registry does not hold has
    /// gone when nothing here speaks for it and its heartbeat, if any, is
    /// past the hold. The record-based judgement is the Claude Code
    /// adapter's (`harness_claude`).
    #[test]
    fn an_unjudged_session_has_gone_once_its_heartbeat_is_past_the_hold() {
        with_home(|_| {
            assert!(crate::gone("never-seen"), "no record, no heartbeat");
            crate::heartbeat::touch("away").unwrap();
            let file = std::fs::File::options().write(true).open(crate::heartbeat::heartbeat_path("away")).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
            assert!(!crate::gone("away"), "heartbeat within the hold: another host may hold it");
            file.set_modified(SystemTime::now() - crate::UNJUDGED_HOLD - Duration::from_secs(60)).unwrap();
            assert!(crate::gone("away"), "heartbeat past the hold");
        });
    }

    /// A session whose record held only its exited process stays gone
    /// once the sweep prunes that record: the prune takes its heartbeat
    /// too, so the heartbeat's hold does not speak for it.
    #[test]
    fn a_pruned_record_takes_its_heartbeat_and_the_session_stays_gone() {
        with_home(|_| {
            let mut child = std::process::Command::new("true").spawn().unwrap();
            child.wait().unwrap();
            let dir = crate::enrollment::records_dir();
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("left"), format!("claude {}-1@{}\n", child.id(), crate::process::host_name())).unwrap();
            crate::heartbeat::touch("left").unwrap();
            let file = std::fs::File::options().write(true).open(crate::heartbeat::heartbeat_path("left")).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
            assert!(crate::gone("left"), "its process exited");
            crate::enrollment::prune_exited(|_| false);
            assert!(!dir.join("left").exists(), "the record is pruned");
            assert!(crate::gone("left"), "and the session is still gone");
        });
    }
}
