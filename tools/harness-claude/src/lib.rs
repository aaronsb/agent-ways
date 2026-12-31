// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's adapter.
//!
//! - [`ClaudeCode`] answers Discover for Claude Code: it climbs a process's
//!   ancestry to the Claude Code session record that names it, and binds the
//!   process to that session, whose member id is its session id. It is the
//!   resolver the `attend` binary asks first.
//! - [`ClaudeSessions`] is Claude Code's lifecycle evidence: it reads the
//!   session records and judges each by its process, so attend's registry can
//!   register the sessions that run, end the ones that exited, and reconcile
//!   at an upgrade. The roster reads the registry, never these records.
//! - [`ClaudeUsage`], [`transcript`] and [`claude_dir`] read Claude Code's
//!   transcripts and configuration folder, the optional Usage capability.
//!   [`context_window`] is its answer for a model's window, and [`gauge`] what
//!   `ways context` reads beside the fill.
//! - [`limits`] is what one of its hooks may add and how long it may take.
//!
//! The ancestry walk itself stays in `attend_presence::session`: core crates
//! (enrollment, attend-membership, attend-state) resolve themselves through
//! it and cannot depend on an adapter.
//!
//! References:
//! - ADR-420 item 1: `harness-claude` is Claude Code's adapter, and only a
//!   binary's composition root chooses adapters.
//! - ADR-420 item 2, Discover.
//! - ADR-420 item 3: a Claude Code session's member id is its session id.
//! - ADR-420 item 8: the increments.
//! - ADR-521 item 2: the limits an adapter reports.

pub mod activation;
mod config_dir;
pub mod context_window;
pub mod gauge;
mod lifecycle;
pub mod limits;
pub mod memory_seed;
pub mod session;
pub mod settings;
pub mod transcript;
pub mod usage;

pub use config_dir::{claude_dir, current_config_dir, projection_root, settings_json, transcripts_root, trusted_project_macros};
pub use lifecycle::ClaudeSessions;
pub use usage::ClaudeUsage;

use attend_presence::session::{SessionIdentity, Walk};
use harness_api::{Discover, HarnessKind, MemberId, NativeId, Resolution, SessionRef};
use std::path::PathBuf;

/// Claude Code's resolver, over a set of session-record directories.
pub struct ClaudeCode {
    dirs: Vec<PathBuf>,
    is_claude: fn(u32) -> bool,
}

impl ClaudeCode {
    /// Over the session records of the config directory this process runs
    /// under and of `~/.claude`, stopping the walk at a Claude Code
    /// process.
    pub fn user() -> Self {
        Self::at(claude_sessions::sessions_dirs(), attend_presence::process::is_claude)
    }

    /// Over the records in `dirs`, stopping the walk at a process
    /// `is_claude` names.
    pub fn at(dirs: Vec<PathBuf>, is_claude: fn(u32) -> bool) -> Self {
        Self { dirs, is_claude }
    }

    /// The identity of `pid` when a Claude Code session owns it, with the
    /// fields only this walk knows: the Claude Code process, and whether
    /// the record gave the origin.
    pub fn identity(&self, pid: u32) -> Option<SessionIdentity> {
        self.find(pid).session()
    }

    /// What the record walk found for `pid`: its session, or the other
    /// harness whose process came first in its ancestry, or nothing.
    pub fn find(&self, pid: u32) -> Walk<SessionIdentity> {
        attend_presence::session::owner_in_dirs(&self.dirs, pid, self.is_claude)
    }

    /// The session of `pid`, or the harness that owns it: this resolver's
    /// session, else what `registered` says of the shell's variable, held to
    /// the nearest harness process ([`harness_api::hold_to_nearest`]), so a
    /// variable inherited from an outer harness never answers for it, whether
    /// or not a record or a registration names the session.
    ///
    /// References:
    /// - ADR-420 item 2, Discover: the nearest harness process owns the
    ///   caller.
    pub fn resolve_caller(&self, pid: u32, registered: &dyn Discover) -> Resolution {
        let nearest = match self.find(pid) {
            Walk::Session(identity) => return Self::answer(&identity),
            Walk::Harness(harness) => Some(harness),
            Walk::Root => None,
        };
        harness_api::hold_to_nearest(nearest, registered.resolve(pid))
    }

    /// The Discover answer for a session this resolver found.
    pub fn answer(identity: &SessionIdentity) -> Resolution {
        let bound = NativeId::new(identity.session_id.as_str()).and_then(|native_id| {
            Ok(SessionRef { harness: HarnessKind::ClaudeCode, member_id: MemberId::parse(native_id.as_str())?, native_id, origin: identity.origin_path.clone() })
        });
        match bound {
            Ok(session) => Resolution::Bound(session),
            Err(e) => Resolution::Stale { harness: HarnessKind::ClaudeCode, reason: format!("Claude Code session {}: {e}", identity.session_id) },
        }
    }
}

impl Discover for ClaudeCode {
    fn resolve(&self, pid: u32) -> Resolution {
        self.identity(pid).map_or(Resolution::NoHarness, |i| Self::answer(&i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sessions(tag: &str, sid: &str, pid: u32, cwd: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("harness-claude-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{sid}.json")), format!(r#"{{"sessionId":"{sid}","cwd":"{cwd}","pid":{pid}}}"#)).unwrap();
        Dir(d)
    }

    const SID: &str = "0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60";

    /// A process a Claude Code record names is bound to that session, its
    /// member id its session id and its origin the record's; the identity
    /// keeps the Claude Code process.
    #[test]
    fn a_recorded_process_binds_to_its_session() {
        let pid = std::process::id();
        let d = sessions("bound", SID, pid, "/w/proj/.claude/worktrees/x");
        let claude = ClaudeCode::at(vec![d.0.clone()], |_| false);
        let ident = claude.identity(pid).unwrap();
        assert_eq!((ident.claude_pid, ident.harness), (Some(pid), Some(HarnessKind::ClaudeCode)));
        match claude.resolve(pid) {
            Resolution::Bound(s) => {
                assert_eq!((s.harness, s.member_id.as_str(), s.native_id.as_str(), s.origin.as_str()), (HarnessKind::ClaudeCode, SID, SID, "/w/proj"));
            }
            other => panic!("expected a bound session, got {other:?}"),
        }
    }

    /// No record, no harness: the person's shell is Claude Code's to leave.
    #[test]
    fn a_process_no_record_names_finds_no_harness() {
        let d = sessions("none", SID, u32::MAX, "/w");
        assert_eq!(ClaudeCode::at(vec![d.0.clone()], |_| false).resolve(std::process::id()), Resolution::NoHarness);
    }

    /// A session id that is not UUID-shaped cannot be a member id.
    #[test]
    fn a_session_id_of_another_shape_is_stale() {
        let pid = std::process::id();
        let d = sessions("shape", "sess-1", pid, "/w");
        assert!(matches!(ClaudeCode::at(vec![d.0.clone()], |_| false).resolve(pid), Resolution::Stale { harness: HarnessKind::ClaudeCode, .. }));
    }
}
