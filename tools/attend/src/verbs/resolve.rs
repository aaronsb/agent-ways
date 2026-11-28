// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `peer resolve`: the live sessions a target names, by session id, by
//! agent name, or by a path, with the operator's member id. A supervisor
//! resolves its worker with it before it starts watching.

use crate::verbs::peers::{self, Agent};
use crate::verbs::send::{sessions_named, LiveSession, Named};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Which rule matched the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchedBy {
    /// A full session id.
    Id,
    /// A full agent name or a bare nickname, as `message send --to` takes it.
    Name,
    /// A directory: the sessions working at or under its repository root.
    Path,
}

/// A session the target names.
#[derive(Debug, Clone, Serialize)]
pub struct ResolvedSession {
    pub session_id: String,
    /// The name peers see it by, as `attend peer list` shows it.
    pub name: String,
    pub nickname: String,
    pub cwd: String,
    /// What the peers sensor reads it doing, or `finished <age> ago`.
    pub status: String,
    /// When it was marked finished, in seconds since the epoch; `None` when
    /// it has not finished.
    pub finished: Option<u64>,
    /// Whether its Claude Code process runs. The peer list holds only
    /// sessions whose process runs, so a listed session is live; a session
    /// whose process exited is not listed and is not returned.
    pub live: bool,
}

/// What `peer resolve` found.
#[derive(Debug, Clone, Serialize)]
pub struct Resolved {
    /// The operator's member id, which a message to the operator goes to.
    pub operator: String,
    /// The target as given.
    pub target: String,
    /// The rule that matched; `None` when nothing matched.
    pub matched_by: Option<MatchedBy>,
    /// For a target read as a path: the directory sessions were matched at
    /// or under, which is the repository root when the path is inside a
    /// repository and the directory itself otherwise. `None` for an id or a
    /// name, and for a target that is no directory.
    pub root: Option<String>,
    /// Whether `root` is a repository root.
    pub repo: bool,
    /// The sessions matched, in the peer list's order. Empty when none.
    pub sessions: Vec<ResolvedSession>,
}

/// The live sessions `target` names, other than this one. The target is
/// tried first as a session id, then as an agent name, through the
/// matcher `message send --to` uses, and last as a path, when it names a
/// directory: `~` is the home directory, and a relative path is read from
/// the current directory. A path inside a repository stands for the
/// repository root, and every session whose working directory is that
/// root or under it matches. A name that several sessions carry matches
/// them all, for the caller to choose from.
pub fn resolve(target: &str) -> Resolved {
    let listed = peers::peers().peers;
    let sessions: Vec<LiveSession> = listed
        .iter()
        .filter_map(|a| {
            Some(LiveSession { id: a.session_id.clone()?, cwd: a.cwd.clone(), nickname: a.nickname.clone(), name: a.name.clone() })
        })
        .collect();
    let mut out = Resolved {
        operator: agent_identity::signal::human_member_id(),
        target: target.to_string(),
        matched_by: None,
        root: None,
        repo: false,
        sessions: Vec::new(),
    };
    let to = target.trim();
    if to.is_empty() {
        return out;
    }
    let ids: Vec<String> = match sessions_named(&sessions, to) {
        Some((how, matched)) => {
            out.matched_by = Some(if how == Named::Id { MatchedBy::Id } else { MatchedBy::Name });
            matched.into_iter().map(|s| s.id.clone()).collect()
        }
        None => {
            let Some((root, repo)) = path_root(to) else { return out };
            let ids: Vec<String> = listed
                .iter()
                .filter(|a| Path::new(&attend_presence::session::canonical_dir(&a.cwd)).starts_with(&root))
                .filter_map(|a| a.session_id.clone())
                .collect();
            out.matched_by = (!ids.is_empty()).then_some(MatchedBy::Path);
            out.root = Some(root.to_string_lossy().into_owned());
            out.repo = repo;
            ids
        }
    };
    out.sessions = listed.iter().filter(|a| a.session_id.as_ref().is_some_and(|id| ids.contains(id))).map(session).collect();
    out
}

/// The directory a path target stands for, canonical, and whether it is a
/// repository root: the root of the repository the path is in, else the
/// directory itself. `None` when the target names no directory.
fn path_root(target: &str) -> Option<(PathBuf, bool)> {
    let dir = std::fs::canonicalize(expand_home(target)).ok().filter(|p| p.is_dir())?;
    match ways_core::handoff::repo_root(&dir) {
        Some(root) => Some((std::fs::canonicalize(&root).unwrap_or(root), true)),
        None => Some((dir, false)),
    }
}

/// `target` with a leading `~` or `~/` as the home directory.
fn expand_home(target: &str) -> PathBuf {
    match target.strip_prefix('~') {
        Some("") => claude_sessions::home_dir(),
        Some(rest) if rest.starts_with('/') => claude_sessions::home_dir().join(rest.trim_start_matches('/')),
        _ => PathBuf::from(target),
    }
}

fn session(a: &Agent) -> ResolvedSession {
    ResolvedSession {
        session_id: a.session_id.clone().unwrap_or_default(),
        name: a.name.clone(),
        nickname: a.nickname.clone(),
        cwd: a.cwd.clone(),
        status: a.status.clone(),
        finished: a.finished,
        live: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tilde_is_the_home_directory() {
        let home = claude_sessions::home_dir();
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~/work/app"), home.join("work/app"));
        assert_eq!(expand_home("~other/app"), PathBuf::from("~other/app"));
        assert_eq!(expand_home("./app"), PathBuf::from("./app"));
    }
}
