// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's config directory, as the ways engine sees it.

use claude_sessions::ClaudeDir;
use std::path::PathBuf;

/// Claude Code's config directory as agent-ways sees it: `~/.claude`, the
/// projection root (`ways_core::paths::projection_root`). Owned by Claude
/// Code; [`claude_sessions`] locates its projects, transcripts and session
/// records.
pub fn claude_dir() -> ClaudeDir {
    ClaudeDir::at(ways_core::paths::projection_root())
}

/// Claude Code's per-project transcript root (`~/.claude/projects`). Owned
/// by Claude Code; agent-ways is a read-only consumer. The directory name a
/// project gets is [`claude_sessions::project_slug`].
pub fn transcripts_root() -> PathBuf {
    claude_dir().projects_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transcripts resolve under `~/.claude`, not XDG: they are Claude
    /// Code's, and the ways path taxonomy must not relocate them.
    #[test]
    fn transcripts_stay_under_the_projection() {
        assert!(transcripts_root().parent().unwrap().ends_with(".claude"));
        assert_eq!(claude_dir().root(), ways_core::paths::projection_root());
    }
}
