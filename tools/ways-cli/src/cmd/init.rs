// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Initialize a project's `.agents/` folder: `ways/`, `ways.yaml`, a
//! `.gitignore` and the way template. Nothing under `.claude/`.
//!
//! References:
//! - ADR-519 item 1: `ways init` creates `.agents/` with `ways.yaml` and `ways/`.

use anyhow::Result;
use std::path::PathBuf;

const GITIGNORE_CONTENT: &str = "\
# Developer-local files (not committed) go below.
/handoff.wrap.md

# ways/ and ways.yaml ARE committed (shared team knowledge)
";

const TEMPLATE_CONTENT: &str = "---
# Template placeholder — this file's frontmatter is intentionally empty so it
# never matches at runtime. Copy this file to your new way's location and
# replace the frontmatter with the fields shown in \"Canonical Frontmatter\"
# below.
---
# Way Template

Starting point for authoring a new way. When the scaffolder
(`ways author template <path> --description \"...\" --vocabulary \"...\"`) doesn't fit,
copy this file to `.agents/ways/{domain}/{wayname}/{wayname}.md` and edit.

## Canonical Frontmatter

```yaml
---
description: what this way covers, in natural language users would say
vocabulary: space-separated keywords users would say when this matters
refire: 0.15
scope: agent
---
```

**Required for fire-bearing ways:** `description`, `vocabulary`, `refire`.
**Common:** `scope: agent` (default); `subagent` or `teammate` for scoped ways.

## Other Trigger Types

| Field | Matches against |
|---|---|
| `pattern:` | User prompts (regex) |
| `files:` | File paths — Edit/Write hooks (regex) |
| `commands:` | Bash commands (regex) |
| `tool_name:` | Tool names on the tools the hooks wire (regex), with `tool_event:` the hook events it fires on (default `[PreToolUse]`) |
| `trigger:` | State conditions: `session-start`, `context-threshold`, `file-exists` |

Semantic matching (`description` + `vocabulary`) is additive with regex triggers — either channel can fire the way.

## Refire Cadence (ADR-126)

`refire:` controls re-disclosure — how quickly the way becomes eligible to fire again after a fire. The value is a fraction of the session's context window, resolved at fire time against the operator's model. Way files stop encoding host-specific token counts.

| Intent | Numeric | Preset name |
|---|---|---|
| Static-heavy payload | `0.4` | `rare` |
| Load-bearing guidance | `0.15` | `normal` |
| Event handler, fires often relative to the window | `0.05` | `frequent` |
| Disclose once per context window | `1.0` | `once` |

The value sets the wait before the first refire. In each agent thread every later refire waits `refire_backoff` times longer than the one before (default 2), and compaction grants one fire in the new window.

Numeric values between presets are valid — e.g., `refire: 0.2` sits between `normal` and `rare` and is what the PR #70 1M-Opus-tuned ways migrated to (ADR-126).

Numeric form pins the cadence to today's model. Preset form tracks the project's `refire_presets` config for portability across model generations.

## Writing the Body

- Be directive: \"Use conventional commits\" not \"It is recommended to use...\"
- Include the *why* — an agent that understands the reason applies better judgment at the edges.
- Aim for ~40 lines; decompose into a progressive-disclosure tree if >80 lines or >2 sub-topics.
- Use tables for dense, scannable signal. Skip preambles.

## Testing

- `ways author lint <way>` — validate frontmatter against the schema
- `ways author suggest <way>` — find vocabulary gaps
";

pub fn run(project: Option<&str>) -> Result<()> {
    run_in(&harness_claude::claude_dir(), project)
}

/// [`run`] with the Claude Code config dir `claude`, which `MEMORY.md` is
/// seeded under. A test passes one of its own.
fn run_in(claude: &claude_sessions::ClaudeDir, project: Option<&str>) -> Result<()> {
    let project_dir = project
        .map(|s| s.to_string())
        .unwrap_or_else(crate::util::project_dir);

    let root = PathBuf::from(&project_dir);
    if let Some(why) = refusal(&root, &ways_core::util::home_dir()) {
        eprintln!("ways init: {}: {why}; nothing created", root.display());
        return Ok(());
    }
    let agents_dir = ways_core::paths::project_agents_dir(&root);
    let ways_dir = ways_core::paths::project_ways_dir(&root);
    let config = ways_core::settings::project_file(&root);
    let gitignore = agents_dir.join(".gitignore");
    let template = ways_dir.join("_template.md");

    if !ways_dir.is_dir() {
        std::fs::create_dir_all(&ways_dir)?;
    }

    if !config.exists() {
        std::fs::write(&config, ways_core::settings::PROJECT_HEADER)?;
        eprintln!("Created .agents/ways.yaml");
    }

    if !gitignore.is_file() {
        std::fs::write(&gitignore, GITIGNORE_CONTENT)?;
        eprintln!("Created .agents/.gitignore");
    }

    if !template.is_file() {
        std::fs::write(&template, TEMPLATE_CONTENT)?;
        eprintln!("Created project ways template: {}", template.display());
    }

    // ADR-128: seed MEMORY.md with routing guidance, detect drift, preserve
    // diffs. Idempotent — only emits output when drift is detected.
    harness_claude::memory_seed::apply(claude, &project_dir)?;

    Ok(())
}

/// Whether `ways init` sets up `root`: it is a project root as
/// [`ways_core::util::is_project_root`] decides. It already has a
/// `.agents/`, or it is a git checkout (a `.git` directory, or a worktree's
/// `.git` file), and it is not the home directory. A `.claude/` alone does
/// not qualify.
pub fn qualifies(root: &std::path::Path) -> bool {
    ways_core::util::is_project_root(root)
}

/// Why `ways init` declines `root`, or `None` when it sets it up. The home
/// directory `home` is never a project, because its `.agents/` holds the
/// user's own skills, which Codex reads.
///
/// References:
/// - ADR-519 item 1: `.agents/` is the project root; the home directory is
///   never one.
pub fn refusal(root: &std::path::Path, home: &std::path::Path) -> Option<&'static str> {
    if ways_core::util::is_home(root, home) {
        Some("the home directory is never a project: its .agents/ holds the user's own skills")
    } else if !qualifies(root) {
        Some("neither .agents/ nor .git here")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ways-init-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_checkout_gets_agents_and_nothing_under_claude() {
        let top = scratch("git");
        let (d, claude) = (top.join("repo"), claude_sessions::ClaudeDir::at(top.join("home/.claude")));
        std::fs::create_dir_all(d.join(".git")).unwrap();
        run_in(&claude, Some(d.to_str().unwrap())).unwrap();
        assert!(d.join(".agents/ways/_template.md").is_file());
        assert!(d.join(".agents/ways.yaml").is_file());
        assert!(d.join(".agents/.gitignore").is_file());
        assert!(!d.join(".claude").exists(), "init writes nothing under .claude/");
        assert!(claude.project_dir(d.to_str().unwrap()).join("memory/MEMORY.md").is_file(), "the seed is in the test's own home");
        let _ = std::fs::remove_dir_all(&top);
    }

    #[test]
    fn the_gitignore_keeps_the_shared_handoff_out_of_commits() {
        let d = scratch("handoff");
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&d).args(args).output().unwrap();
        assert!(git(&["init", "-q"]).status.success());
        std::fs::create_dir_all(d.join(".agents")).unwrap();
        for (name, text) in [(".gitignore", GITIGNORE_CONTENT), ("ways.yaml", ""), ("handoff.wrap.md", "note\n")] {
            std::fs::write(d.join(".agents").join(name), text).unwrap();
        }
        let status = String::from_utf8(git(&["status", "--short", "--untracked-files=all"]).stdout).unwrap();
        assert!(!status.contains("handoff.wrap.md"), "{status}");
        assert!(status.contains(".agents/ways.yaml"), "the shared files still show: {status}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_dotclaude_alone_does_not_qualify() {
        let d = scratch("claude");
        std::fs::create_dir_all(d.join(".claude")).unwrap();
        assert!(!qualifies(&d));
        std::fs::create_dir_all(d.join(".agents")).unwrap();
        assert!(qualifies(&d));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_home_directory_is_refused_even_with_agents_skills() {
        let d = scratch("home");
        std::fs::create_dir_all(d.join(".agents/skills/foo")).unwrap();
        let why = refusal(&d, &d).expect("home is refused");
        assert!(why.contains("home directory"), "{why}");
        assert_eq!(refusal(&d, &d.join("elsewhere")), None, "the same folder away from home qualifies");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// scripts/migrate-to-agents replaces a destination that holds the stub
    /// this command writes, comparing it with copies kept beside the script
    /// so it runs without `ways`. The copies must match these bytes, or the
    /// script would skip a stub it should replace.
    ///
    /// References:
    /// - ADR-519 item 1: the script replaces a destination byte-identical
    ///   to the stub `ways init` writes.
    #[test]
    fn the_migration_script_carries_these_stubs() {
        // Read at run time, so the copies are no compile-time asset of `ways`.
        let stubs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/migrate-to-agents.stubs");
        for (name, stub) in [("ways.yaml", ways_core::settings::PROJECT_HEADER), ("_template.md", TEMPLATE_CONTENT)] {
            let copy = std::fs::read_to_string(stubs.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(copy == stub, "the script's copy of the {name} stub differs from what `ways init` writes");
        }
    }
}
