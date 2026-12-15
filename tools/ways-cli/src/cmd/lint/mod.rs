// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways author lint` — schema-driven validation of way frontmatter,
//! check files, locale stubs, and provenance sidecars.
//!
//! This module is split along natural seams:
//!
//! - [`schema`] loads `frontmatter-schema.yaml` into a [`schema::Schema`]
//!   that every validator reads. Also owns [`schema::is_reserved_field`],
//!   the `x-*` escape hatch.
//! - [`helpers`] is the frontmatter string-level primitives — extract the
//!   raw YAML, pull field names, remove lines, collapse multi-line values.
//! - [`per_file`] runs every lint rule against one way/check file and
//!   accumulates counters. Owns the `--fix` removal logic for foreign
//!   top-level and `when:` sub-fields.
//! - [`scanning`] walks the project's ways directory and hands files to
//!   `per_file`.
//! - [`pattern`] runs the ADR-155 §5 pattern-hygiene rules over the
//!   `pattern:` regex (common words, short unanchored tokens, unbounded `.*`).
//! - [`positive_prose`] runs the ADR-160 §6 rule over the embedded alias
//!   (`description` + `vocabulary`): a contrast construction naming a sibling
//!   corpus item pulls the embedding toward the negated topic.
//! - [`locale_stubs`] validates `*.locales.jsonl` per-language overrides
//!   against the `locale_stub:` schema block.
//! - [`golden`] validates ADR-701 §9 golden-prompt sidecars
//!   (`*.golden.jsonl`, `golden-none.jsonl`) and, in a core root, requires one
//!   per semantic way.
//! - [`requires`] is the ADR-116 scan-macro-to-permissions machinery.
//! - [`corpus`] runs the ADR-701 §3 whole-tree checks: See Also targets
//!   resolve, no symlinks in a root, way file names unique within it.
//! - [`provenance`] validates ADR-110 provenance sidecars.
//! - [`size`] measures a way's delivered body against the hook context cap.
//!
//! Public surface is `run()` — everything else is `pub(super)` within
//! the module.

mod corpus;
mod golden;
mod helpers;
mod locale_stubs;
mod pattern;
mod per_file;
mod positive_prose;
mod provenance;
mod requires;
mod scanning;
mod schema;
mod size;
mod tool_lane;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};


pub fn run(
    path: Option<String>,
    schema: bool,
    check: bool,
    fix: bool,
    all: bool,
    global: bool,
) -> Result<()> {
    // Blast radius is explicit, the way `eslint --fix` gets its scope from the
    // paths you hand it rather than from the flag. `--fix` with no path would
    // rewrite every way in the resolved corpus, which is a surprising amount of
    // mutation for a flag that reads like "tidy this up" — so it refuses, and
    // names both ways forward.
    if fix && path.is_none() && !all {
        eprintln!("`--fix` needs a target.");
        eprintln!();
        eprintln!("  Give it a file or directory:   ways author lint <path> --fix");
        eprintln!("  Or ask for the whole corpus:   ways author lint --fix --all");
        eprintln!();
        eprintln!("Refusing rather than rewriting every way in the corpus by default.");
        // Exit 2, not 1: this command already spends 1 on "lint found errors"
        // (see the `--check` path below), and a caller cannot act correctly on a
        // code that means both "your invocation was wrong" and "the corpus has
        // problems." 2 is also what clap uses for its own argument errors.
        std::process::exit(2);
    }

    let home_ways_dir = crate::paths::shipped_ways_root();

    // Determine the corpus to lint:
    // 1. Explicit path arg wins
    // 2. CLAUDE_PROJECT_DIR .agents/ways/ if it exists (unless --global)
    // 3. Global ways dir (the ~/.claude projection)
    let (scan_dir, is_targeted, project_label) = if let Some(ref p) = path {
        (PathBuf::from(p), true, None)
    } else if !global {
        let project_dir = crate::util::project_root();
        match project_dir {
            Some(pd) if crate::paths::project_ways_dir(Path::new(&pd)).is_dir() => {
                let pw = crate::paths::project_ways_dir(Path::new(&pd));
                (pw, true, Some(pd))
            }
            _ => (home_ways_dir.clone(), false, None),
        }
    } else {
        (home_ways_dir.clone(), false, None)
    };

    // Schema resolution — `ways author lint` stays self-sufficient, with no coupling to
    // make/install. Prefer the schema that ships alongside the corpus being
    // linted, so `ways author lint <repo>/hooks/ways` validates against that repo's own
    // schema with no ~/.claude projection required (make absent ≠ lint broken);
    // fall back to the installed global schema for the projected / --global case.
    let local_schema = scan_dir.join("frontmatter-schema.yaml");
    let schema_path = if local_schema.is_file() {
        local_schema
    } else {
        home_ways_dir.join("frontmatter-schema.yaml")
    };

    if schema {
        let content = std::fs::read_to_string(&schema_path)
            .with_context(|| format!("reading {}", schema_path.display()))?;
        print!("{content}");
        return Ok(());
    }

    let schema_data = schema::load(&schema_path)?;

    eprintln!();
    eprintln!("Way Frontmatter Lint");
    eprintln!("Schema: {}", schema_path.display());
    if let Some(pd) = &project_label {
        eprintln!("Project: {pd}");
    }
    eprintln!();

    let mut errors = 0u32;
    let mut warnings = 0u32;
    let mut fixes = 0u32;

    // Canonical ways root for relpath display and the sub-linters: the corpus
    // actually being scanned (which exists in CI with no projection), not a
    // hard-coded home path that may be absent.
    let ways_dir = scan_dir.clone();

    let file_count = scanning::scan_and_lint(
        &scan_dir,
        &ways_dir,
        &schema_data,
        &mut errors,
        &mut warnings,
        &mut fixes,
        fix,
    )?;

    let stub_count = locale_stubs::lint_locale_stubs(
        &scan_dir,
        &ways_dir,
        &schema_data,
        &mut errors,
        &mut warnings,
        &mut fixes,
        fix,
    )?;

    // ADR-701 §9 golden-prompt sidecars: format everywhere, coverage in core.
    let project = crate::util::project_root().map(PathBuf::from);
    let golden = golden::lint_golden(&scan_dir, &ways_dir, project.as_deref(), &mut errors, &mut warnings);

    // Provenance sidecar validation
    provenance::lint_provenance_sidecars(&scan_dir, &ways_dir, &mut errors)?;

    // ADR-701 §3 corpus checks, run against the ways root that holds the
    // target: errors for the core corpus, warnings for user and project roots.
    corpus::lint_corpus(&scan_dir, project.as_deref(), &mut errors, &mut warnings);

    let label = if is_targeted { "Target" } else { "Global" };
    eprintln!(
        "{label}: scanned {file_count} way files, {stub_count} locale stub files, {} golden sidecar files ({} ways need one)",
        golden.files, golden.required
    );
    eprintln!();
    if fixes > 0 {
        // The FIXED lines above name each change; this is the tally, not the
        // disclosure. Point at the diff, since fixes are writes.
        eprintln!("Fixed: {fixes} issue(s) — review with `git diff`");
    }
    eprintln!("Summary: {errors} errors, {warnings} warnings");

    if check && errors > 0 {
        std::process::exit(1);
    }
    Ok(())
}
