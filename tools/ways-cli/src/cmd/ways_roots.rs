// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Where a machine's ways live (ADR-143): the shipped corpus, the user's own
//! root, and each project's `.agents/ways/`. `ways corpus` embeds what this
//! finds and the settings screens list it, so the two never disagree about
//! which ways a project has.

use std::path::{Path, PathBuf};

/// A project's own ways: `<project>/.agents/ways/`, when it exists. The
/// project is the invocation's root; nothing above it is searched.
pub fn project_ways(project: &Path) -> Option<PathBuf> {
    Some(ways_core::paths::project_ways_dir(project)).filter(|p| p.is_dir())
}

/// The ways of a project Claude Code knows, found from a session's working
/// directory: the nearest `.agents/ways/` at or above it, below the home
/// directory. A session may have started in a subdirectory.
pub fn session_project_ways(dir: &Path) -> Option<PathBuf> {
    let home = crate::util::home_dir();
    let mut at = dir.to_path_buf();
    while at != Path::new("/") && at != home {
        if let Some(ways) = project_ways(&at) {
            return Some(ways);
        }
        at = at.parent()?.to_path_buf();
    }
    None
}

/// Every project Claude Code has a transcript directory for, with its ways
/// directory, as `(project path, ways dir)`. `progress` hears each step as
/// a line: the directory read, each encoded name before it is resolved
/// (resolving probes the filesystem, and an unreachable mount stalls there),
/// and what was skipped and why.
pub fn known_project_ways(progress: &dyn Fn(&str)) -> Vec<(String, PathBuf)> {
    known_project_ways_in(&harness_claude::transcripts_root(), progress)
}

/// [`known_project_ways`] under the transcripts directory `root`.
pub fn known_project_ways_in(root: &Path, progress: &dyn Fn(&str)) -> Vec<(String, PathBuf)> {
    progress(&format!("enumerating projects: {}", root.display()));
    let entries = match std::fs::read_dir(root) {
        Ok(e) => e,
        Err(e) => {
            progress(&format!("  cannot read {}: {e}", root.display()));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(e) => e,
            Err(e) => {
                progress(&format!("  unreadable entry skipped: {e}"));
                continue;
            }
        };
        match entry.file_type() {
            Ok(t) if t.is_dir() => {}
            Ok(_) => continue,
            Err(e) => {
                progress(&format!("  {} skipped: {e}", entry.file_name().to_string_lossy()));
                continue;
            }
        }
        let encoded = entry.file_name().to_string_lossy().to_string();
        progress(&format!("  resolving {encoded}"));
        let Some(project) = claude_sessions::resolve_project_path(root, &encoded) else {
            progress("    unresolved — skipped");
            continue;
        };
        if let Some(ways) = session_project_ways(Path::new(&project)) {
            out.push((project, ways));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_s_ways_are_found_at_or_above_it_and_a_project_s_at_its_root() {
        let base = std::env::temp_dir().join(format!("ways-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("proj/.agents/ways/a")).unwrap();
        std::fs::create_dir_all(base.join("proj/src/deep")).unwrap();
        assert_eq!(project_ways(&base.join("proj")), Some(base.join("proj/.agents/ways")));
        assert_eq!(project_ways(&base.join("proj/src")), None, "a project's root is not searched above");
        assert_eq!(session_project_ways(&base.join("proj/src/deep")), Some(base.join("proj/.agents/ways")));
        std::fs::create_dir_all(base.join("old/.claude/ways/a")).unwrap();
        assert_eq!(project_ways(&base.join("old")), None, "gen2 reads no .claude/ways");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
