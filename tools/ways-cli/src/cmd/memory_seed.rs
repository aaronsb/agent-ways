// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Memory seeding per ADR-128.
//!
//! Claude Code's auto-memory feature loads `MEMORY.md` unconditionally at
//! session start. Left to its own devices, it accumulates as a silo that
//! short-circuits the friction-enforcing artifacts (ways, ADRs, notes,
//! issues, PRs, commit messages) where project knowledge actually belongs.
//!
//! This module seeds `MEMORY.md` with routing guidance and detects drift
//! (from direct edits, or from Anthropic's periodic memory compaction).
//! On drift, the previous content is preserved as a dated diff file and
//! the seed is rewritten. A review prompt is emitted to stdout so the
//! SessionStart hook surfaces it to the session.
//!
//! **Integrity check**: the canonical seed body is embedded in the binary
//! via `include_str!` at compile time. Verification is byte comparison of
//! the extracted body against the embedded constant — no hashing required.
//! The binary itself is the tamper-evident baseline.

use anyhow::Result;
use std::path::{Path, PathBuf};

const SEED_VERSION: u32 = 2;
const SEED_ID: &str = "claude-code-memory";
const USER_CONTEXT_MARKER: &str = "## User Context";
const USER_CONTEXT_STUB: &str = "<!-- user / feedback / reference entries only -->";

/// Canonical seed body for `seed-version: 2`. The binary physically contains
/// this string; integrity of `MEMORY.md`'s seeded portion is checked by byte
/// comparison against it. A change to the seed's text is a new file and a new
/// `SEED_VERSION`, with the old body kept below, so a seed the previous
/// release wrote upgrades without reading as drift.
///
/// NOTE: this asset lives OUTSIDE `tools/`, so a change to it changes the `ways`
/// binary without touching any `tools/` path. `tools/embedded-assets`, which
/// `ways manage update`'s rebuild classifier reads, lists `hooks/memory-seed/` for
/// exactly this reason; without it a seed edit would ship without a rebuild.
const SEED_BODY_V2: &str = include_str!("../../../../hooks/memory-seed/seed-v2.md");

/// The canonical body of `seed-version: 1`, which names `.claude/ways/`. A
/// `MEMORY.md` that carries it untouched is an earlier release's seed, not
/// drift, and is rewritten to the current version.
const SEED_BODY_V1: &str = include_str!("../../../../hooks/memory-seed/seed-v1.md");

/// Canonical body trimmed of leading/trailing newlines. Using this in both
/// the write path and the verification path means the round-trip through
/// `write_seed` → parse is byte-exact regardless of how the embedded file
/// ships (with or without trailing newline).
fn canonical_body() -> &'static str {
    SEED_BODY_V2.trim_matches('\n')
}

/// The previous version's canonical body, trimmed the same way.
fn previous_body() -> &'static str {
    SEED_BODY_V1.trim_matches('\n')
}

/// What [`reconcile`] found in a project's `MEMORY.md`.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// There was no `MEMORY.md`; a fresh seed was written.
    Seeded,
    /// The seed is the current version, untouched.
    Intact,
    /// The previous version's seed, untouched, was rewritten to the current
    /// one, with its User Context kept.
    Upgraded,
    /// The seed was edited; the old content is kept in the diff file and the
    /// seed rewritten, with its User Context kept.
    Drifted(PathBuf),
}

/// Seed or verify `MEMORY.md` for the given project. Idempotent: returns
/// quietly when the seed is intact; only emits stdout when drift is
/// detected (so the SessionStart pipeline doesn't get noisy on every run).
pub fn apply(project_dir: &str) -> Result<()> {
    let memory_dir = project_memory_dir(project_dir);
    if let Outcome::Drifted(diff_path) = reconcile(&memory_dir)? {
        emit_review_prompt(&memory_dir.join("MEMORY.md"), &diff_path);
    }
    Ok(())
}

/// Seed, verify or upgrade the `MEMORY.md` in `memory_dir`, and say which.
fn reconcile(memory_dir: &Path) -> Result<Outcome> {
    let memory_file = memory_dir.join("MEMORY.md");

    std::fs::create_dir_all(memory_dir)?;

    if !memory_file.is_file() {
        write_seed(&memory_file, None)?;
        return Ok(Outcome::Seeded);
    }

    let content = std::fs::read_to_string(&memory_file)?;
    let parsed = parse_seeded_memory(&content);
    let preserved = |p: &ParsedSeededMemory| {
        if p.user_context.trim().is_empty() {
            None
        } else {
            Some(p.user_context.clone())
        }
    };

    if let Some(p) = &parsed {
        if p.frontmatter_seed.as_deref() == Some(SEED_ID) {
            if p.frontmatter_version == Some(SEED_VERSION) && p.body_bytes == canonical_body() {
                return Ok(Outcome::Intact);
            }
            // The previous release's seed, untouched: a version change, not
            // drift, so no diff file and no review prompt.
            if p.frontmatter_version == Some(SEED_VERSION - 1) && p.body_bytes == previous_body() {
                write_seed(&memory_file, preserved(p).as_deref())?;
                return Ok(Outcome::Upgraded);
            }
        }
    }

    // Drift detected: save diff, re-seed (preserving User Context if present).
    let diff_path = write_drift_diff(memory_dir, &content)?;
    write_seed(&memory_file, parsed.as_ref().and_then(preserved).as_deref())?;
    Ok(Outcome::Drifted(diff_path))
}

fn project_memory_dir(project_dir: &str) -> PathBuf {
    harness_claude::claude_dir().project_dir(project_dir).join("memory")
}

fn write_seed(path: &Path, user_context: Option<&str>) -> Result<()> {
    // `trim()` (both ends) — parsed user context begins with a blank line
    // left over from the previous file's `\n\n{marker}\n\n{user}` layout.
    // Trimming both ends lets the format string insert exactly one blank
    // line before the content regardless of the input shape.
    let user_body = user_context.unwrap_or(USER_CONTEXT_STUB).trim();
    let content = format!(
        "---\nseed: {seed}\nseed-version: {ver}\n---\n\n{body}\n\n{marker}\n\n{user}\n",
        seed = SEED_ID,
        ver = SEED_VERSION,
        body = canonical_body(),
        marker = USER_CONTEXT_MARKER,
        user = user_body,
    );
    std::fs::write(path, content)?;
    Ok(())
}

struct ParsedSeededMemory {
    frontmatter_seed: Option<String>,
    frontmatter_version: Option<u32>,
    /// Body region between frontmatter and `## User Context`, trimmed of
    /// leading/trailing newlines. Byte-compared against `canonical_body()`.
    body_bytes: String,
    /// Raw content from the line after `## User Context` to end of file.
    user_context: String,
}

fn parse_seeded_memory(content: &str) -> Option<ParsedSeededMemory> {
    let (frontmatter, rest) = crate::frontmatter::split(content)?;
    let lines = rest.lines();

    let mut body_lines: Vec<&str> = Vec::new();
    let mut user_context_lines: Vec<&str> = Vec::new();
    let mut in_user_context = false;
    for line in lines {
        if !in_user_context && line == USER_CONTEXT_MARKER {
            in_user_context = true;
            continue;
        }
        if in_user_context {
            user_context_lines.push(line);
        } else {
            body_lines.push(line);
        }
    }

    let body_joined = body_lines.join("\n");
    let body_bytes = body_joined.trim_matches('\n').to_string();

    Some(ParsedSeededMemory {
        frontmatter_seed: crate::frontmatter::field(&frontmatter, "seed"),
        frontmatter_version: crate::frontmatter::field(&frontmatter, "seed-version")
            .and_then(|v| v.parse().ok()),
        body_bytes,
        user_context: user_context_lines.join("\n"),
    })
}

fn write_drift_diff(memory_dir: &Path, current: &str) -> Result<PathBuf> {
    let today = today_date();
    let serial = next_serial_for_date(memory_dir, &today);
    let path = memory_dir.join(format!("MEMORY.diff.{today}.{serial:03}.md"));

    let content = format!(
        "# Memory Drift Diff — {today} #{serial:03}\n\n\
        Captured at SessionStart per ADR-128. The previous `MEMORY.md` content \
        below is preserved verbatim so entries can be triaged against the \
        routing table in `hooks/ways/meta/memory/memory.md` — convert \
        repo-relevant content to ways / ADRs / design notes / issues, discard \
        entries that don't warrant preservation, and re-add only genuine \
        cross-project user facts under `## User Context`.\n\n\
        ## Previous MEMORY.md (full content)\n\n\
        ```markdown\n{current}\n```\n\n\
        ## Canonical v{ver} seeded body (for comparison)\n\n\
        ```markdown\n{canonical}\n```\n",
        today = today,
        serial = serial,
        current = current.trim_end(),
        ver = SEED_VERSION,
        canonical = canonical_body(),
    );
    std::fs::write(&path, content)?;
    Ok(path)
}

fn today_date() -> String {
    agent_fmt::when::utc_date(agent_fmt::when::now_secs())
}

fn next_serial_for_date(memory_dir: &Path, today: &str) -> u32 {
    let prefix = format!("MEMORY.diff.{today}.");
    let count = std::fs::read_dir(memory_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_name()
                        .to_str()
                        .map(|n| n.starts_with(&prefix) && n.ends_with(".md"))
                        .unwrap_or(false)
                })
                .count()
        })
        .unwrap_or(0);
    (count as u32) + 1
}

fn emit_review_prompt(memory_path: &Path, diff_path: &Path) {
    println!();
    println!("⚠️  **Memory seed drift detected.** `MEMORY.md` was modified since");
    println!("the seed was last applied — likely by Claude Code's periodic memory");
    println!("compaction, or by direct edit. A diff has been preserved at:");
    println!();
    println!("    {}", diff_path.display());
    println!();
    println!("Per ADR-128, triage the diff before substantive work. Apply the");
    println!("routing table in `hooks/ways/meta/memory/memory.md` to each entry —");
    println!("convert repo-relevant content to ways/ADRs/design notes/issues,");
    println!("discard entries that don't warrant preservation, and re-add only");
    println!("genuine cross-project user facts under `## User Context` in");
    println!("{}.", memory_path.display());
    println!();
    println!("The seed has been rewritten to its canonical state; any");
    println!("`## User Context` content below the marker was preserved.");
    println!();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_body_is_nonempty() {
        assert!(!SEED_BODY_V2.is_empty());
        assert!(!canonical_body().is_empty());
        // Canonical form has no leading/trailing newlines — prevents hash-like
        // drift from trailing-newline-only edits of the source file.
        assert!(!canonical_body().starts_with('\n'));
        assert!(!canonical_body().ends_with('\n'));
    }

    #[test]
    fn parse_matches_freshly_written_seed() {
        let dir = std::env::temp_dir().join(format!("ways-seed-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("MEMORY.md");

        write_seed(&path, None).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        let parsed = parse_seeded_memory(&content).expect("should parse");

        assert_eq!(parsed.frontmatter_seed.as_deref(), Some(SEED_ID));
        assert_eq!(parsed.frontmatter_version, Some(SEED_VERSION));
        assert_eq!(parsed.body_bytes, canonical_body());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_returns_none_for_non_seed_markdown() {
        let content = "# Not a seed file\n\nJust a regular markdown doc.\n";
        assert!(parse_seeded_memory(content).is_none());
    }

    #[test]
    fn reseed_normalizes_user_context_spacing() {
        // Regression: a preserved user_context captured with a leading
        // blank line would compound with the format's `\n\n{user}` pattern
        // and produce two blank lines between `## User Context` and the
        // first entry. `trim()` on the user_body prevents it.
        let dir = std::env::temp_dir().join(format!("ways-seed-spacing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("MEMORY.md");

        // Simulate the shape produced by a round-trip: user_context starts
        // with a stray newline from the original file.
        let with_leading_blank = "\n- Entry one.\n- Entry two.";
        write_seed(&path, Some(with_leading_blank)).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();

        // Exactly one blank line between the marker and the first entry.
        assert!(after.contains(&format!("{USER_CONTEXT_MARKER}\n\n- Entry one.\n")));
        assert!(!after.contains(&format!("{USER_CONTEXT_MARKER}\n\n\n")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_context_preserved_across_reseed() {
        let dir = std::env::temp_dir().join(format!("ways-seed-test2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("MEMORY.md");

        // Write a "tampered" seed with user-context content below the marker.
        let user_entries = "- Some user memory about their workflow.\n- Another entry.";
        let tampered = format!(
            "---\nseed: {SEED_ID}\nseed-version: 1\n---\n\n# Tampered body\n\n{USER_CONTEXT_MARKER}\n\n{user_entries}\n"
        );
        std::fs::write(&path, tampered).unwrap();

        // Simulate the apply logic: parse, detect drift, re-seed preserving
        // the user context region.
        let content = std::fs::read_to_string(&path).unwrap();
        let parsed = parse_seeded_memory(&content).unwrap();
        assert_ne!(parsed.body_bytes, canonical_body(), "setup expects drift");
        write_seed(&path, Some(&parsed.user_context)).unwrap();

        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains(user_entries), "user context lost");
        assert!(after.contains(canonical_body()), "canonical body not written");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_untouched_previous_seed_upgrades_without_drift() {
        let dir = std::env::temp_dir().join(format!("ways-seed-upgrade-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("MEMORY.md");

        // The file the previous release wrote: version 1, its body as it
        // shipped, and the user's own entries below the marker.
        let user_entries = "- A cross-project user fact.";
        let v1 = format!(
            "---\nseed: {SEED_ID}\nseed-version: 1\n---\n\n{body}\n\n{USER_CONTEXT_MARKER}\n\n{user_entries}\n",
            body = previous_body()
        );
        std::fs::write(&path, v1).unwrap();
        assert_ne!(previous_body(), canonical_body(), "setup expects two versions");

        assert_eq!(reconcile(&dir).unwrap(), Outcome::Upgraded);
        let after = std::fs::read_to_string(&path).unwrap();
        let parsed = parse_seeded_memory(&after).unwrap();
        assert_eq!(parsed.frontmatter_version, Some(SEED_VERSION));
        assert_eq!(parsed.body_bytes, canonical_body());
        assert!(after.contains(user_entries), "user context lost");
        let diffs = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("MEMORY.diff"))
            .count();
        assert_eq!(diffs, 0, "an upgrade writes no diff file");

        // The upgraded seed is intact from then on.
        assert_eq!(reconcile(&dir).unwrap(), Outcome::Intact);

        // An edited version-1 body is still drift, and keeps its diff.
        let edited = format!(
            "---\nseed: {SEED_ID}\nseed-version: 1\n---\n\n{body}\n- an added line\n\n{USER_CONTEXT_MARKER}\n\n{user_entries}\n",
            body = previous_body()
        );
        std::fs::write(&path, edited).unwrap();
        assert!(matches!(reconcile(&dir).unwrap(), Outcome::Drifted(p) if p.is_file()));
        assert!(std::fs::read_to_string(&path).unwrap().contains(user_entries));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
