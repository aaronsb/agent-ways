// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Every shipped way fits in one hook output of every harness.
//!
//! The engine never cuts a way: under an adapter's byte budget, a way that
//! does not fit whole is held on every match, so the agent never sees it
//! (`ContextBudget` in `cmd/show/mod.rs`). `ways author lint` checks the
//! larger character cap of Claude Code, so a way can pass lint and still
//! never reach a harness with a smaller budget.
//!
//! The first test measures the text in each file. A macro adds to that text
//! when the way fires, so the macro tests run the macros that print the most
//! and measure macro, body and check together, on fixture projects and on
//! this repository.
//!
//! References:
//! - ADR-420 item 6: each harness's hook output carries its own size limit,
//!   read from the adapter.

use std::path::{Path, PathBuf};

/// The byte budget each adapter that sets one gives a hook event. A new
/// adapter with a budget adds a row.
const ADAPTER_BUDGETS: &[usize] = &[harness_codex::BUDGET_BYTES];

/// Room kept for what the engine puts around a way: the separator after an
/// earlier lane's text, the blank line between a macro's output and the
/// body, and the newline before a check's sections.
const HEADROOM: usize = 100;

/// The most bytes a way may deliver, its check included.
fn limit() -> usize {
    ADAPTER_BUDGETS.iter().min().expect("an adapter sets a budget") - HEADROOM
}

fn checkout() -> PathBuf {
    // Read at run time: a test binary reused from another checkout keeps the
    // path it was built at.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
    PathBuf::from(manifest).join("../..").canonicalize().unwrap()
}

/// The body of the way or check file at `path`, or `None` for a file with
/// no frontmatter, which is not a way.
fn body(path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(path).unwrap();
    ways_core::frontmatter::split(&content)?;
    Some(ways_core::frontmatter::body_text(&content))
}

/// The bytes of the check beside the way `file`, 0 without one. The first
/// match of a check delivers the check and its way as one unit, so the pair
/// has to fit.
fn check_bytes(file: &Path) -> usize {
    let check = file.with_extension("check.md");
    if check.is_file() { body(&check).map_or(0, |b| b.len()) } else { 0 }
}

/// Every way file under `dir`: a markdown file with frontmatter that is not
/// a check.
fn way_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            way_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") && !path.to_string_lossy().ends_with(".check.md") && body(&path).is_some() {
            out.push(path);
        }
    }
}

#[test]
fn every_shipped_way_fits_the_smallest_adapter_budget() {
    let root = checkout().join("hooks/ways");
    let mut files = Vec::new();
    way_files(&root, &mut files);
    assert!(files.len() > 100, "found only {} ways under {}", files.len(), root.display());
    let limit = limit();
    let over: Vec<String> = files
        .iter()
        .filter_map(|file| {
            let (way, check) = (body(file).unwrap().len(), check_bytes(file));
            let id = file.parent().unwrap().strip_prefix(&root).unwrap().display();
            (way + check > limit).then(|| format!("  {id}: {} bytes (body {way}, check {check})", way + check))
        })
        .collect();
    assert!(
        over.is_empty(),
        "{} of {} ways are over {limit} bytes, so a harness with the smallest hook budget never shows them. \
         Shorten each one, or move a section to a child way:\n{}",
        over.len(),
        files.len(),
        over.join("\n")
    );
}

#[cfg(unix)]
mod macros {
    use super::*;
    use std::process::Command;

    /// A scratch folder, removed when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("way-sizes-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// What `script` prints for `project`, trimmed as the engine trims it.
    /// `ways` on its PATH is the binary under test.
    fn run(script: &Path, args: &[&str], project: &Path) -> String {
        let bin = Path::new(env!("CARGO_BIN_EXE_ways")).parent().unwrap().to_path_buf();
        let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
        let mut cmd = Command::new("bash");
        cmd.arg(script).args(args).current_dir(project).env("PATH", path).env("CLAUDE_PROJECT_DIR", project).env_remove("ADR_UNIVERSAL_TOOL");
        match project.join("docs/scripts/adr").is_file() {
            true => cmd.env("WAYS_ADR_TOOL", "docs/scripts/adr"),
            false => cmd.env_remove("WAYS_ADR_TOOL"),
        };
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{}: {}", script.display(), String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// Fails when way `id` with its macro's `output` and its check is over
    /// the limit.
    fn assert_fits(id: &str, state: &str, output: &str) {
        let file = checkout().join("hooks/ways").join(id).join(format!("{}.md", id.rsplit('/').next().unwrap()));
        let (way, check) = (body(&file).unwrap().len(), check_bytes(&file));
        let total = output.len() + way + check;
        assert!(total <= limit(), "{id}, {state}: {total} bytes, over {} (macro {}, body {way}, check {check})", limit(), output.len());
    }

    fn macro_of(id: &str) -> PathBuf {
        checkout().join("hooks/ways").join(id).join("macro.sh")
    }

    /// A git project with a copy of the shipped ADR tool at `version`, an
    /// adr.yaml that starts with `contract`, and 50 records that all sit in
    /// one domain, which draws the vocabulary notice.
    fn adr_project(scratch: &Scratch, name: &str, version: &str, contract: &str, record: &str) -> PathBuf {
        let dir = scratch.0.join(name);
        let tool = std::fs::read_to_string(checkout().join("hooks/ways/documentation/adr/adr-tool")).unwrap();
        let stamped: Vec<String> =
            tool.lines().map(|l| if l.starts_with("TOOL_VERSION = ") { format!("TOOL_VERSION = \"{version}\"") } else { l.to_string() }).collect();
        write(&dir.join("docs/scripts/adr"), &(stamped.join("\n") + "\n"));
        write(
            &dir.join("docs/architecture/adr.yaml"),
            &format!("{contract}domains:\n  core: {{range: [100, 199], name: Core, description: Core, folder: core}}\ncapabilities:\n  ingest: x\n  search: y\n"),
        );
        for n in 100..150 {
            write(&dir.join(format!("docs/architecture/core/ADR-{n}-r.md")), &format!("---\n{record}date: 2025-01-01\n---\n\n# ADR-{n}: r\n"));
        }
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&dir).status().unwrap().success());
        dir
    }

    #[test]
    fn the_adr_way_fits_in_every_state_of_the_project_s_tool() {
        let scratch = Scratch::new("adr");
        let bare = scratch.0.join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(&bare).status().unwrap().success());
        let v0 = "status: Accepted\n";
        let v1 = "contract: adr/v1\nkind: evidence\ncapability: ingest\nstatus: accepted\n";
        // Each version differs from the shipped tool's, so each state with a
        // tool also carries the notice about an older or a newer copy.
        let states = [
            ("no tool", bare, "ADR Tooling Available"),
            ("a v0 tool", adr_project(&scratch, "v0", "1.2.0", "", v0), "Record format (adr/v0)"),
            ("a v1 tool, no contract", adr_project(&scratch, "undeclared", "99.0.0", "", v0), "Adopting it is a decision"),
            ("records ahead of adr.yaml", adr_project(&scratch, "ahead", "99.0.0", "", v1), "declares no contract"),
            ("an unknown contract", adr_project(&scratch, "unknown", "99.0.0", "contract: adr/v9\n", v1), "does not know"),
            ("a v0 tool under adr/v1", adr_project(&scratch, "behind", "1.2.0", "contract: adr/v1\n", v1), "cannot enforce it"),
            ("adr/v1", adr_project(&scratch, "v1", "2.0.0", "contract: adr/v1\n", v1), "ADR Tooling (adr/v1)"),
        ];
        for (state, project, marker) in &states {
            let output = run(&macro_of("documentation/adr"), &[], project);
            assert!(output.contains(marker), "{state}: the macro did not reach that state:\n{output}");
            assert_fits("documentation/adr", state, &output);
        }
        let (_, v1_project, _) = &states[6];
        let format = run(&macro_of("documentation/adr/record"), &[], v1_project);
        assert!(format.contains("Record Format (adr/v1)"), "{format}");
        assert_fits("documentation/adr/record", "adr/v1", &format);
    }

    #[test]
    fn the_way_health_macro_stays_short_however_many_ways_there_are() {
        let scratch = Scratch::new("health");
        let root = scratch.0.join("app/hooks/ways");
        let script = root.join("meta/knowledge/optimization/macro.sh");
        write(&script, &std::fs::read_to_string(macro_of("meta/knowledge/optimization")).unwrap());
        let project = scratch.0.join("project");
        for n in 0..60 {
            let way = format!("---\ndescription: way {n}\nvocabulary: giraffe\nrefire: 0.15\n---\n# Way\n\nzebra zebra otter otter\n");
            let id = format!("a-domain-with-a-long-name/a-parent-way/a-child-way-{n:02}");
            write(&root.join(&id).join("way.md"), &way);
            write(&project.join(".agents/ways").join(&id).join("way.md"), &way);
        }
        let output = run(&script, &[], &project);
        assert!(output.contains("120 of 120 ways match by meaning"), "{output}");
        assert!(output.contains("a-child-way-00"), "{output}");
        assert_fits("meta/knowledge/optimization", "120 ways", &output);

        // The command it names prints the ways it left out.
        assert!(output.contains("macro.sh --all"), "{output}");
        let all = run(&script, &["--all"], &project);
        assert_eq!(all.matches("a-child-way-").count(), 120, "{all}");
    }

    #[test]
    fn the_longest_macros_fit_in_this_repository() {
        let here = checkout();
        for (id, marker) in [
            ("documentation/adr", "ADR Tooling (adr/v1)"),
            ("documentation/adr/record", "Record Format (adr/v1)"),
            ("meta/knowledge/optimization", "Current Way Health"),
        ] {
            let output = run(&macro_of(id), &[], &here);
            assert!(output.contains(marker), "{id}: {output}");
            assert_fits(id, "this repository", &output);
        }
    }
}
