// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's config directory, as the ways engine sees it.

use claude_sessions::ClaudeDir;
use std::path::PathBuf;

/// The default projection is fixed even under a relocated config directory.
pub fn projection_root() -> PathBuf {
    ways_core::config::default_home(harness_api::HarnessKind::ClaudeCode).expect("Claude Code declares a default home")
}

/// The active home follows the variable in Claude Code's descriptor.
pub fn current_config_dir() -> PathBuf {
    ways_core::config::current_home(harness_api::HarnessKind::ClaudeCode).expect("Claude Code declares a default home")
}

/// Claude Code's settings file. agent-ways *reads* it and surgically merges the
/// hooks block + ways permissions; it does not own it. The one shared-write seam.
pub fn settings_json() -> PathBuf {
    projection_root().join("settings.json")
}

/// The trusted-project-macros list: `~/.claude/trusted-project-macros`. The
/// projects whose own macros may run; `ways show` reads it and `ways
/// author permissions` reports it.
pub fn trusted_project_macros() -> PathBuf {
    projection_root().join("trusted-project-macros")
}

/// Claude Code's config directory as agent-ways sees it: `~/.claude`, the
/// projection root ([`projection_root`]). Owned by Claude
/// Code; [`claude_sessions`] locates its projects, transcripts and session
/// records.
pub fn claude_dir() -> ClaudeDir {
    ClaudeDir::at(projection_root())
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
        assert_eq!(claude_dir().root(), projection_root());
    }

    #[test]
    fn trusted_project_macros_lives_in_the_projection() {
        let p = trusted_project_macros();
        assert!(p.ends_with(".claude/trusted-project-macros"), "{}", p.display());
    }

    #[test]
    fn projection_is_dotclaude() {
        assert!(projection_root().ends_with(".claude"));
    }

    #[test]
    fn claude_owned_surfaces_stay_under_projection() {
        // settings.json must resolve under ~/.claude, not XDG — it is Claude
        // Code's, and the taxonomy must not relocate it.
        assert!(settings_json().ends_with("settings.json"));
        assert!(settings_json().parent().unwrap().ends_with(".claude"));
    }
}
