// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A candidate's text as the gate sends it: the way's path through the tree,
//! then its description ([`ways_agent_core::judge::way_text`]).
//!
//! The scan reads `description:` from the way file's frontmatter, in the
//! project's `.claude/ways/` first, then the user's ways, then the shipped
//! ways. A way `a/b/c` lives at `<root>/a/b/c/c.md`; a check, judged as
//! `check:a/b`, at `<root>/a/b/b.check.md`. The corpus is read as it stands
//! now, not as it stood when the request was recorded.
//!
//! References:
//! - ADR-143: the precedence of project, user and shipped ways.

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

/// The way file the scan in `project` reads for `id`, or `None`.
pub fn file(project: &str, id: &str) -> Option<PathBuf> {
    ways_core::paths::ways_roots(Some(Path::new(project))).iter().map(|root| file_in(root, id)).find(|p| p.is_file())
}

/// The longest digest I4 sends, in characters.
pub const DIGEST_CHARS: usize = 400;

/// Variant I4's digest of what `id` says: its first paragraph of prose,
/// then its `##` headings joined by ` · `, both before `## See Also`, cut
/// to [`DIGEST_CHARS`]. The frontmatter, a leading `<!-- … -->` comment
/// and the `# ` title are left out, as are tables, lists, quotes and code.
/// `None` when no root holds the way.
pub fn digest(project: &str, id: &str) -> Option<String> {
    let roots = ways_core::paths::ways_roots(Some(Path::new(project)));
    let content = roots.iter().find_map(|root| std::fs::read_to_string(file_in(root, id)).ok())?;
    Some(digest_of(&content))
}

fn digest_of(content: &str) -> String {
    let body = ways_core::frontmatter::split(content).map_or(content, |(_, body)| body);
    let (mut paragraph, mut headings): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    let (mut fenced, mut in_comment, mut paragraph_done) = (false, false, false);
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            paragraph_done |= !paragraph.is_empty();
            continue;
        }
        if fenced {
            continue;
        }
        if in_comment || t.starts_with("<!--") {
            in_comment = !t.contains("-->");
            continue;
        }
        if let Some(h) = t.strip_prefix("## ") {
            if h.trim().eq_ignore_ascii_case("see also") {
                break;
            }
            headings.push(h.trim());
            paragraph_done |= !paragraph.is_empty();
            continue;
        }
        let prose = !t.is_empty() && !t.starts_with('#') && !t.starts_with('|') && !t.starts_with('>') && !t.starts_with("- ") && !t.starts_with("* ") && !t.chars().next().is_some_and(|c| c.is_ascii_digit() && t.contains(". "));
        if paragraph_done {
            continue;
        }
        if prose {
            paragraph.push(t);
        } else if !paragraph.is_empty() {
            paragraph_done = true;
        }
    }
    let mut out = paragraph.join(" ").replace("**", "");
    if !headings.is_empty() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("Sections: {}.", headings.join(" · ")));
    }
    match out.char_indices().nth(DIGEST_CHARS) {
        Some((at, _)) => format!("{}…", &out[..at]),
        None => out,
    }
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_digest_is_the_first_paragraph_then_the_headings() {
        let way = "---\ndescription: x\n---\n<!-- epistemic: heuristic -->\n# Title\n\n## Where\n\nThe **macro** shows\nthe branch.\n\nMore prose.\n\n| a | b |\n\n## When\n\n```\n## not a heading\n```\n\n## See Also\n\n- x\n\n## After\n";
        assert_eq!(super::digest_of(way), "The macro shows the branch. Sections: Where · When.");
        let long = format!("---\n---\n{}\n", "word ".repeat(200));
        assert_eq!(super::digest_of(&long).chars().count(), super::DIGEST_CHARS + 1);
    }
}
