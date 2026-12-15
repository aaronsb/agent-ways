// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's lifecycle evidence: which of its sessions run, and which
//! this host saw exit.
//!
//! Claude Code writes a record per running session under its config
//! directory's `sessions/` ([`claude_sessions::sessions_dirs`], which
//! honours `CLAUDE_CONFIG_DIR`). attend's roster reads attend's registry;
//! this adapter is what registers Claude Code's sessions there from those
//! records ([`Lifecycle::running`]) and corroborates their liveness with
//! the process each record names ([`Lifecycle::evidence`]), so a Claude
//! Code session's liveness is what it was before the registry held it.
//!
//! References:
//! - ADR-420 item 1: the record readers are Claude Code's adapter.
//! - ADR-420 item 4: the adapter registers from its harness's files and
//!   corroborates; the roster never reads them.

use claude_sessions::SessionRecord;
use harness_api::{Evidence, HarnessKind, Lifecycle, NativeId, Sighting};
use std::path::PathBuf;

/// Claude Code's sessions, over a set of session-record directories.
pub struct ClaudeSessions {
    /// The directories; `None` for [`claude_sessions::sessions_dirs`] as
    /// the environment names them at each read.
    dirs: Option<Vec<PathBuf>>,
    is_claude: fn(u32) -> bool,
}

impl ClaudeSessions {
    /// Over the records of the config directory this process runs under
    /// and of `~/.claude`, found at each read.
    pub fn user() -> Self {
        Self { dirs: None, is_claude: attend_presence::process::is_claude }
    }

    /// Over the records in `dirs`, taking a process `is_claude` names for
    /// Claude Code.
    pub fn at(dirs: Vec<PathBuf>, is_claude: fn(u32) -> bool) -> Self {
        Self { dirs: Some(dirs), is_claude }
    }

    /// Every record in the directories. A roster build asks for evidence
    /// only of a member whose lease has lapsed, since reconciliation renews
    /// the lease of each session it sees running, so this is read for few.
    fn records(&self) -> Vec<SessionRecord> {
        let dirs = self.dirs.clone().unwrap_or_else(claude_sessions::sessions_dirs);
        dirs.iter().flat_map(|d| claude_sessions::read_session_records(d)).collect()
    }
}

impl Lifecycle for ClaudeSessions {
    fn harness(&self) -> HarnessKind {
        HarnessKind::ClaudeCode
    }

    /// Running while the session listens in a Claude Code process that
    /// runs, or a record names it and its process runs (judged with the
    /// record's start time, so a pid a later process took does not count).
    /// Exited when every record naming it names a process gone, or, with no
    /// record, its enrollment names a process of this host that exited.
    /// Unknown otherwise: a session on another host, or one whose record
    /// Claude Code removed and that never enrolled.
    fn evidence(&self, member_id: &str) -> Evidence {
        if attend_presence::enrollment::process_is_live(member_id) {
            return Evidence::Running;
        }
        let records: Vec<SessionRecord> = self.records().into_iter().filter(|r| r.session_id == member_id).collect();
        if !records.is_empty() {
            let runs = records.iter().any(|r| attend_presence::record_process_runs(r.pid, r.started_at_ms));
            return if runs { Evidence::Running } else { Evidence::Exited };
        }
        if attend_presence::enrollment::process_has_exited(member_id) {
            return Evidence::Exited;
        }
        Evidence::Unknown
    }

    /// The sessions whose record names a process that still runs, with the
    /// record's origin. The process is the record's when the record gives
    /// its start time and the process started by then; a record with no
    /// start time counts only when its process is Claude Code, so a pid
    /// another program took does not put a session on the roster. A record
    /// with no cwd names no origin and is left out.
    fn running(&self) -> Vec<Sighting> {
        let mut seen: Vec<Sighting> = Vec::new();
        for r in self.records() {
            let (Some(cwd), Ok(native_id)) = (r.cwd.as_deref(), NativeId::new(r.session_id.as_str())) else { continue };
            let vouched = r.started_at_ms.is_some() || (self.is_claude)(r.pid);
            if seen.iter().any(|s| s.native_id == native_id) || !vouched || !attend_presence::record_process_runs(r.pid, r.started_at_ms) {
                continue;
            }
            seen.push(Sighting { native_id, origin: attend_presence::session::normalize_origin(cwd) });
        }
        seen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir(tag: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("harness-claude-lifecycle-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn record(d: &Dir, name: &str, pid: u32, session: &str, started: Option<SystemTime>) {
        let started = started.map(|t| format!(r#","startedAt":{}"#, t.duration_since(UNIX_EPOCH).unwrap().as_millis())).unwrap_or_default();
        std::fs::write(d.0.join(format!("{name}.json")), format!(r#"{{"pid":{pid},"sessionId":"{session}","cwd":"/w/proj/.claude/worktrees/x"{started}}}"#)).unwrap();
    }

    const DAY: Duration = Duration::from_secs(24 * 3600);

    /// A record's process is judged with the record's start time: a pid a
    /// later process took is an exit, a record with no start time is
    /// judged by its pid, and a session no record names is unknown here.
    ///
    /// Review of #998, finding 3, moved here from attend-presence.
    #[test]
    fn a_record_is_judged_by_its_pid_and_start_time() {
        let d = dir("judged");
        let pid = std::process::id();
        record(&d, "a", pid, "hc-lifecycle-current", Some(SystemTime::now()));
        record(&d, "b", pid, "hc-lifecycle-reused", Some(SystemTime::now() - DAY));
        record(&d, "c", pid, "hc-lifecycle-undated", None);
        let sessions = ClaudeSessions::at(vec![d.0.clone()], |_| false);
        let judged: Vec<Evidence> =
            ["hc-lifecycle-current", "hc-lifecycle-reused", "hc-lifecycle-undated", "hc-lifecycle-unseen"].iter().map(|id| sessions.evidence(id)).collect();
        assert_eq!(judged, [Evidence::Running, Evidence::Exited, Evidence::Running, Evidence::Unknown]);
    }

    /// The running sessions are those whose record names a process that
    /// still runs, each once, with its origin normalized; a reused pid is
    /// left out, and so is a process that is not Claude Code when the
    /// record gives no start time to judge it by.
    #[test]
    fn running_sessions_are_live_claude_code_processes() {
        let d = dir("running");
        let pid = std::process::id();
        record(&d, "a", pid, "current", Some(SystemTime::now()));
        record(&d, "b", pid, "reused", Some(SystemTime::now() - DAY));
        record(&d, "c", pid, "undated", None);
        record(&d, "d", u32::MAX, "exited", None);
        let running = |is_claude: fn(u32) -> bool| -> Vec<(String, String)> {
            ClaudeSessions::at(vec![d.0.clone(), d.0.clone()], is_claude).running().into_iter().map(|s| (s.native_id.to_string(), s.origin)).collect()
        };
        assert_eq!(running(|_| true), [("current".to_string(), "/w/proj".to_string()), ("undated".to_string(), "/w/proj".to_string())]);
        assert_eq!(running(|_| false), [("current".to_string(), "/w/proj".to_string())], "an undated record of a process that is not Claude Code");
    }
}
