// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A candidate's text as the gate sends it: the way's path through the tree,
//! then its description ([`ways_agent_core::judge::way_text`]).
//!
//! The scan reads `description:` from the way file's frontmatter, in the
//! project's `.claude/ways/` first, then the user's ways, then the shipped
//! ways (ADR-143 precedence). A way `a/b/c` lives at `<root>/a/b/c/c.md`; a
//! check, judged as `check:a/b`, at `<root>/a/b/b.check.md`. The corpus is
//! read as it stands now, not as it stood when the request was recorded.

use std::path::{Path, PathBuf};

use ways_agent_core::judge::{way_text, Candidate};

/// The check prefix the command and file lanes put on a check's key.
const CHECK: &str = "check:";

/// The file that holds `id`'s frontmatter under `root`.
fn file_in(root: &Path, id: &str) -> PathBuf {
    let (bare, suffix) = match id.strip_prefix(CHECK) {
        Some(bare) => (bare, ".check.md"),
        None => (id, ".md"),
    };
    let last = bare.rsplit('/').next().unwrap_or(bare);
    root.join(bare).join(format!("{last}{suffix}"))
}

/// The description of `id` as the scan in `project` reads it, or `None`
/// when no root holds the way.
pub fn description(project: &str, id: &str) -> Option<String> {
    let roots = ways_core::paths::ways_roots(Some(Path::new(project)));
    roots.iter().find_map(|root| {
        let content = std::fs::read_to_string(file_in(root, id)).ok()?;
        Some(ways_core::frontmatter::field_in(&content, "description").unwrap_or_default())
    })
}

/// The frontmatter field `name` of `id`, for the tool lane's `tool_name`.
pub fn field(project: &str, id: &str, name: &str) -> Option<String> {
    let roots = ways_core::paths::ways_roots(Some(Path::new(project)));
    roots.iter().find_map(|root| ways_core::frontmatter::field_in(&std::fs::read_to_string(file_in(root, id)).ok()?, name))
}

/// The judge's candidates for `ids`, in order; `Err` names a way no root holds.
pub fn candidates(project: &str, ids: &[String]) -> Result<Vec<Candidate>, String> {
    ids.iter()
        .map(|id| {
            let d = description(project, id).ok_or_else(|| format!("no way file for {id}"))?;
            Ok(Candidate { id: id.clone(), text: way_text(id, &d) })
        })
        .collect()
}
