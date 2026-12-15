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

    /// Every record in the directories whose pid this reader can judge: a
    /// record from another pid namespace or host (its `pidDomain`) names a
    /// process this reader does not see, so it is left out. Evidence reads
    /// them only for a session whose recorded process is gone or unknown.
    fn records(&self) -> Vec<SessionRecord> {
        let dirs = self.dirs.clone().unwrap_or_else(claude_sessions::sessions_dirs);
        let own = own_pid_domain();
        dirs.iter()
            .flat_map(|d| claude_sessions::read_session_records(d))
            .filter(|r| r.pid_domain.as_deref().zip(own.as_deref()).is_none_or(|(theirs, ours)| theirs == ours))
            .collect()
    }

    /// The process that runs session `session_id` now, as attend's registry
    /// keeps it for an attachment ([`Lifecycle::exited`] reads it back):
    /// the pid of a record naming the session whose process runs, with the
    /// record's start time, or the host's own start stamp where the record
    /// gives none.
    pub fn process_of(&self, session_id: &str) -> Option<String> {
        self.records().iter().filter(|r| r.session_id == session_id).find(|r| attend_presence::record_process_runs(r.pid, r.started_at_ms)).and_then(stamp)
    }
}

/// The stamp of the process `record` names: `<pid>@<startedAt ms>`, or
/// `<pid>#<start>` with the host's start stamp where the record gives no
/// start time, followed by `|<pid domain>` where the record or this reader
/// names one. `None` when neither start is known.
fn stamp(record: &SessionRecord) -> Option<String> {
    let process = match record.started_at_ms {
        Some(ms) => format!("{}@{ms}", record.pid),
        None => format!("{}#{}", record.pid, attend_presence::process::start_time(record.pid)?),
    };
    Some(match record.pid_domain.clone().or_else(own_pid_domain) {
        Some(domain) => format!("{process}|{domain}"),
        None => process,
    })
}

/// Whether the process `stamp` names still runs, the same one: its pid is
/// held by a process that started when the stamp says. `None`, unknown,
/// when the stamp does not parse, or names a pid domain this reader is not
/// in or cannot name: that pid is another namespace's.
fn stamp_runs(stamp: &str) -> Option<bool> {
    stamp_runs_in(stamp, own_pid_domain().as_deref())
}

/// [`stamp_runs`] for a reader in pid domain `own`.
fn stamp_runs_in(stamp: &str, own: Option<&str>) -> Option<bool> {
    let process = match stamp.split_once('|') {
        Some((process, domain)) if own == Some(domain) => process,
        Some(_) => return None,
        None => stamp,
    };
    if let Some((pid, ms)) = process.split_once('@') {
        return Some(attend_presence::record_process_runs(pid.parse().ok()?, Some(ms.parse().ok()?)));
    }
    let (pid, start) = process.split_once('#')?;
    let pid: u32 = pid.parse().ok()?;
    Some(attend_presence::process::is_running(pid) && attend_presence::process::start_time(pid).as_deref() == Some(start))
}

/// This reader's pid namespace, named as Claude Code names it in a
/// record's `pidDomain`: `linux:<machine id>:pid:[<namespace inode>]`.
/// `None` where it cannot be read, and then no record is left out.
fn own_pid_domain() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let machine = std::fs::read_to_string("/etc/machine-id").ok()?;
        let ns = std::fs::read_link("/proc/self/ns/pid").ok()?;
        Some(format!("linux:{}:{}", machine.trim(), ns.to_string_lossy()))
    }
    #[cfg(not(target_os = "linux"))]
    None
}

impl Lifecycle for ClaudeSessions {
    fn harness(&self) -> HarnessKind {
        HarnessKind::ClaudeCode
    }

    /// Running while the attachment's recorded process (`process`) runs,
    /// the session listens in a Claude Code process that runs, or a record
    /// names it and its process runs (each judged with its start time, so a
    /// pid a later process took does not count). Exited when every record
    /// naming it names a process gone; with no record, when its recorded
    /// process is gone (Claude Code removes a session's record at exit) or
    /// its enrollment names a process of this host that exited. Unknown
    /// otherwise: a session on another host, or one registered with no
    /// process whose record is gone and that never enrolled.
    fn evidence(&self, member_id: &str, process: Option<&str>) -> Evidence {
        let recorded = process.and_then(stamp_runs);
        if recorded == Some(true) || attend_presence::enrollment::process_is_live(member_id) {
            return Evidence::Running;
        }
        let records: Vec<SessionRecord> = self.records().into_iter().filter(|r| r.session_id == member_id).collect();
        if !records.is_empty() {
            let runs = records.iter().any(|r| attend_presence::record_process_runs(r.pid, r.started_at_ms));
            return if runs { Evidence::Running } else { Evidence::Exited };
        }
        if recorded == Some(false) || attend_presence::enrollment::process_has_exited(member_id) {
            return Evidence::Exited;
        }
        Evidence::Unknown
    }

    fn exited(&self, process: &str) -> bool {
        stamp_runs(process) == Some(false)
    }

    /// The sessions whose record names a process that still runs, with the
    /// record's origin. The process is the record's when the record gives
    /// its start time and the process started by then; a record with no
    /// start time, or whose process's start this host cannot read, counts
    /// only when its process is Claude Code, so a pid another program took
    /// does not put a session on the roster. A record with no cwd names no
    /// origin and is left out.
    fn running(&self) -> Vec<Sighting> {
        let mut seen: Vec<Sighting> = Vec::new();
        for r in self.records() {
            let (Some(cwd), Ok(native_id)) = (r.cwd.as_deref(), NativeId::new(r.session_id.as_str())) else { continue };
            let dated = r.started_at_ms.is_some() && attend_presence::process::started_at(r.pid).is_some();
            if seen.iter().any(|s| s.native_id == native_id) || !(dated || (self.is_claude)(r.pid)) || !attend_presence::record_process_runs(r.pid, r.started_at_ms) {
                continue;
            }
            seen.push(Sighting { native_id, origin: attend_presence::session::normalize_origin(cwd), process: stamp(&r) });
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
            ["hc-lifecycle-current", "hc-lifecycle-reused", "hc-lifecycle-undated", "hc-lifecycle-unseen"].iter().map(|id| sessions.evidence(id, None)).collect();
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

    /// Claude Code removes a session's record when it exits. A session it
    /// registered with its process ends once that process is gone, with no
    /// record left to say so, even before its lease lapses, and it has gone
    /// for every sweep; reconciliation writes the end. Its member id and
    /// origin stay recorded.
    #[test]
    fn a_session_whose_record_left_with_its_process_ends() {
        use attend_presence::presence::Mesh;
        use attend_presence::registry::Registry;
        const SID: &str = "3c4d5e6f-7a8b-4c9d-8e0f-1a2b3c4d5e6f";
        let d = dir("record-gone");
        let (sessions, state) = (d.0.join("sessions"), d.0.join("state"));
        std::fs::create_dir_all(&sessions).unwrap();
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let path = sessions.join(format!("{}.json", child.id()));
        let started = UNIX_EPOCH.elapsed().unwrap().as_millis() + 1000;
        std::fs::write(&path, format!(r#"{{"pid":{},"sessionId":"{SID}","cwd":"/w/proj","startedAt":{started}}}"#, child.id())).unwrap();
        let adapters: [Box<dyn Lifecycle>; 1] = [Box::new(ClaudeSessions::at(vec![sessions.clone()], |_| true))];
        let registry = Registry::at(&state, &d.0.join("cache"));
        let mesh = Mesh::new(registry.clone(), &adapters);
        mesh.reconcile();
        let process = registry.lease(&harness_api::MemberId::parse(SID).unwrap()).process;
        let domain = own_pid_domain().map(|d| format!("|{d}")).unwrap_or_default();
        assert_eq!(process, Some(format!("{}@{started}{domain}", child.id())), "registered with its process and its pid domain");
        assert_eq!(mesh.presence(SID), Some(harness_api::Presence::Live));

        child.kill().unwrap();
        child.wait().unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(mesh.presence(SID), Some(harness_api::Presence::Ended), "ended at once, the lease still fresh");
        assert!(mesh.gone(SID) && mesh.has_exited(SID) && !mesh.holds(SID));
        mesh.reconcile();
        assert!(registry.lease(&harness_api::MemberId::parse(SID).unwrap()).ended, "the end is written");
        assert_eq!(registry.read(SID).map(|r| r.origin), Some("/w/proj".to_string()));
    }

    /// A record from another pid namespace names a process this reader
    /// cannot see: it is left out, whatever its pid holds here.
    #[test]
    fn a_record_of_another_pid_domain_is_left_out() {
        let Some(own) = own_pid_domain() else { return };
        let d = dir("domain");
        let pid = std::process::id();
        for (name, sid, domain) in [("a", "here", own.as_str()), ("b", "elsewhere", "linux:other:pid:[1]")] {
            std::fs::write(d.0.join(format!("{name}.json")), format!(r#"{{"pid":{pid},"sessionId":"{sid}","cwd":"/w","pidDomain":"{domain}"}}"#)).unwrap();
        }
        let sessions = ClaudeSessions::at(vec![d.0.clone()], |_| true);
        let seen: Vec<String> = sessions.running().into_iter().map(|s| s.native_id.to_string()).collect();
        assert_eq!(seen, ["here"]);
        assert_eq!(sessions.evidence("elsewhere", None), Evidence::Unknown);
    }

    /// A stamp from another pid domain is unknown here: the reader judges
    /// nothing by it and reconciliation writes no end, though its pid holds
    /// no process in this reader's namespace.
    #[test]
    fn a_stamp_from_another_pid_domain_ends_nothing() {
        use attend_presence::presence::Mesh;
        use attend_presence::registry::Registry;
        const SID: &str = "4d5e6f7a-8b9c-4d0e-8f1a-2b3c4d5e6f7a";
        let mut child = std::process::Command::new("true").spawn().unwrap();
        child.wait().unwrap();
        let stamp = format!("{}@1|linux:another-host:pid:[1]", child.id());
        assert_eq!(stamp_runs_in(&stamp, Some("linux:this-host:pid:[2]")), None);
        assert_eq!(stamp_runs_in(&stamp, None), None, "a reader that cannot name its domain cannot judge one");
        assert_eq!(stamp_runs_in(&format!("{}@1|linux:another-host:pid:[1]", child.id()), Some("linux:another-host:pid:[1]")), Some(false), "the positive control: the same domain judges the exit");

        let d = dir("foreign-stamp");
        let adapters: [Box<dyn Lifecycle>; 1] = [Box::new(ClaudeSessions::at(vec![d.0.join("sessions")], |_| true))];
        let registry = Registry::at(&d.0.join("state"), &d.0.join("cache"));
        registry.register_in(HarnessKind::ClaudeCode, SID, "/w", Some(&stamp)).unwrap();
        let mesh = Mesh::new(registry.clone(), &adapters);
        assert!(!adapters[0].exited(&stamp));
        assert_eq!(adapters[0].evidence(SID, Some(&stamp)), Evidence::Unknown);
        mesh.reconcile();
        assert!(!registry.lease(&harness_api::MemberId::parse(SID).unwrap()).ended, "no end written");
        assert_ne!(mesh.presence(SID), Some(harness_api::Presence::Ended));
    }
}
