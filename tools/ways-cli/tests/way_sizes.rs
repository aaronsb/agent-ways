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
//! when the way fires, so the macro tests run every shipped macro on a large
//! fixture project, the ones with more to say in other states there too, and
//! some on this repository, and measure macro, body and check together.
//!
//! References:
//! - ADR-420 item 6: each harness's hook output carries its own size limit,
//!   read from the adapter.

mod common;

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
        run_with(script, args, project, &[], &[])
    }

    /// [`run`] with the folders `shims` ahead of the rest of PATH and the
    /// variables `vars` set.
    fn run_with(script: &Path, args: &[&str], project: &Path, shims: &[&Path], vars: &[(&str, String)]) -> String {
        let bin = Path::new(env!("CARGO_BIN_EXE_ways")).parent().unwrap();
        let system = std::env::var_os("PATH").unwrap();
        let path = std::env::join_paths(shims.iter().copied().chain([bin]).map(Path::to_path_buf).chain(std::env::split_paths(&system))).unwrap();
        let mut cmd = Command::new("bash");
        cmd.arg(script).args(args).current_dir(project).env("PATH", path).env("CLAUDE_PROJECT_DIR", project).env_remove("ADR_UNIVERSAL_TOOL");
        cmd.env("XDG_RUNTIME_DIR", common::runtime_dir());
        cmd.envs(vars.iter().map(|(k, v)| (*k, v)));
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
        fits(id, state, output).unwrap();
    }

    /// The size of way `id` with its macro's `output` and its check, as an
    /// error when it is over the limit.
    fn fits(id: &str, state: &str, output: &str) -> Result<(), String> {
        let file = checkout().join("hooks/ways").join(id).join(format!("{}.md", id.rsplit('/').next().unwrap()));
        let (way, check) = (body(&file).unwrap().len(), check_bytes(&file));
        let total = output.len() + way + check;
        let line = format!("{id}, {state}: {total} bytes of {} (macro {}, body {way}, check {check})", limit(), output.len());
        println!("{line}");
        if total <= limit() { Ok(()) } else { Err(line) }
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

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn write_program(path: &Path, text: &str) {
        use std::os::unix::fs::PermissionsExt;
        write(path, text);
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The ids of the shipped ways that have a macro.
    fn ways_with_a_macro() -> Vec<String> {
        let root = checkout().join("hooks/ways");
        let mut files = Vec::new();
        way_files(&root, &mut files);
        let dirs = files.iter().map(|f| f.parent().unwrap()).filter(|d| **d != root && d.join("macro.sh").is_file());
        dirs.map(|d| d.strip_prefix(&root).unwrap().to_str().unwrap().to_string()).collect()
    }

    /// A project large in everything a macro lists: 120 make targets with
    /// long names, a `help` that documents three of them and no safe default
    /// goal, 60 long files at long paths, 50
    /// records, a README that 30 commits by four authors left behind, and,
    /// for this session, 60 markdown files that both markdown ways report.
    /// `gh` and `attend` are stand-ins: a team's repository with nothing set
    /// up, and a session in 12 channels. Returns the project, the stand-ins'
    /// folder and the macro's variables.
    fn large_project(scratch: &Scratch) -> (PathBuf, PathBuf, Vec<(&'static str, String)>) {
        const SESSION: &str = "0b1e6a52-7c1f-4a55-9d0e-3f2f7f1f9a10";
        let contract = "contract: adr/v1\nkind: decision\ncapability: ingest\nstatus: proposed\n";
        let project = adr_project(scratch, "large", "2.0.0", "contract: adr/v1\n", contract).canonicalize().unwrap();
        let targets: String = (0..120).map(|n| format!("build-the-service-component-number-{n:03}:\n\t@true\n")).collect();
        let documented: String = (0..3).map(|n| format!("\t@echo 'build-the-service-component-number-{n:03}  {}'\n", "what it does ".repeat(50))).collect();
        write(&project.join("Makefile"), &format!("{targets}help:\n{documented}"));
        write(&project.join("README.md"), "# Large\n");
        let long = "let line = 1;\n".repeat(900);
        for n in 0..60 {
            let text = if n % 2 == 0 { &long[..] } else { &long[..14 * 600] };
            write(&project.join(format!("services/a-service-with-a-long-name/src/components/some-feature-area/module_number_{n:02}.rs")), text);
        }
        git(&project, &["add", "-A"]);
        for n in 0..30 {
            let author = format!("user.name=Author {}", n % 4);
            git(&project, &["-c", &author, "-c", "user.email=a@example.com", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "change"]);
        }

        let home = scratch.0.join("home");
        let claude = home.join(".claude/projects").join(claude_sessions::project_slug(&project.to_string_lossy()));
        write(&claude.join("memory/MEMORY.md"), &"- a line\n".repeat(200));
        let usage = r#"{"type":"assistant","message":{"model":"claude-opus-4-8","usage":{"cache_read_input_tokens":800000,"cache_creation_input_tokens":0,"input_tokens":0}}}"#;
        write(&claude.join(format!("{SESSION}.jsonl")), &format!("{usage}\n"));

        let session = scratch.0.join("session");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let ranges: String = (0..40).map(|n| format!("{}-{}", n * 10, n * 10 + 5)).collect::<Vec<_>>().join(", ");
        let pending = |fields: &str| (0..60).map(|n| format!("{now}\tdocs/explanation/a-section-with-a-long-name/page-number-{n:02}.md\t{fields}\n")).collect::<String>();
        write(&session.join("markdown-density/pending"), &pending("1500\t30\t20\t25"));
        write(&session.join("markdown-reflow/pending"), &pending(&ranges));

        let shims = scratch.0.join("shims");
        write_program(
            &shims.join("gh"),
            r#"#!/bin/sh
case "$*" in
  *community/profile*) echo '{"files":{}}' ;;
  *contributors*) echo '[{"login":"first-author"},{"login":"second-author"},{"login":"third-author"},{"login":"fourth-author"}]' ;;
  *labels*) echo '[]' ;;
  *graphql*) echo false ;;
  *protection*) echo 'HTTP 404' >&2; exit 1 ;;
  "config get"*) echo first-author ;;
  *) echo '{"description":null,"topics":[],"permissions":{"push":true,"admin":true},"full_name":"an-organization/a-repository"}' ;;
esac
"#,
        );
        let channels: Vec<String> = (0..12).map(|n| format!(r#"{{"name":"a-channel-for-wave-{n:02}"}}"#)).collect();
        write_program(
            &shims.join("attend"),
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n  listen*) echo '{{\"resolved\":true,\"listening\":true,\"host\":\"cli\"}}' ;;\n  channel*) echo '[{}]' ;;\n  *) echo '{{\"unread\":12}}' ;;\nesac\n",
                channels.join(",")
            ),
        );
        let vars = vec![
            ("HOME", home.to_str().unwrap().to_string()),
            ("CLAUDE_SESSION_ID", SESSION.to_string()),
            ("WAYS_SESSION_DIR", session.to_str().unwrap().to_string()),
            ("WAYS_SCOPE", "agent".to_string()),
            ("WAYS_CONTEXT_USED", "800000".to_string()),
            ("WAYS_CONTEXT_REMAINING", "200000".to_string()),
            ("WAYS_CONTEXT_PCT_REMAINING", "20".to_string()),
        ];
        (project, shims, vars)
    }

    /// The core posture's macro is left out: the engine cuts that text to the
    /// budget and never withholds it, and tests/session-start-cap-test.sh
    /// measures it.
    #[test]
    fn every_shipped_macro_fits_on_a_large_project() {
        let scratch = Scratch::new("every");
        let (project, shims, vars) = large_project(&scratch);
        let ids = ways_with_a_macro();
        assert!(ids.len() >= 20, "found only {ids:?}");
        let mut over = Vec::new();
        for id in &ids {
            let output = run_with(&macro_of(id), &[], &project, &[&shims], &vars);
            assert!(!output.is_empty(), "{id}: the macro printed nothing, so the fixture does not reach it");
            if let Err(size) = fits(id, "a large project", &output) {
                over.push(size);
            }
        }
        assert!(over.is_empty(), "{}", over.join("\n"));
    }

    /// A locale in which bash counts a multibyte character as one.
    const UTF8: &str = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };

    /// The make targets a list leaves out are counted, and the command it
    /// names prints them all, also when `make help` documents only a few.
    #[test]
    fn a_long_target_list_names_the_rest() {
        let scratch = Scratch::new("targets");
        let (project, shims, vars) = large_project(&scratch);
        let output = run_with(&macro_of("softwaredev/environment/makefile"), &[], &project, &[&shims], &vars);
        let shown = output.matches("build-the-service-component-number-").count();
        assert!(shown > 10 && shown < 120, "{shown} shown: {output}");
        assert!(output.contains(&format!("{} more targets are not shown.", 121 - shown)), "{output}");
        let command = output.lines().find(|l| l.contains("more targets")).unwrap().split('`').nth(1).unwrap();
        let all = Command::new("bash").args(["-c", command]).current_dir(&project).output().unwrap();
        assert_eq!(String::from_utf8(all.stdout).unwrap().matches("build-the-service").count(), 120, "{command}");

        // The longest `make help` shown whole, and one line more, which is not.
        for (lines, whole) in [(34, true), (35, false)] {
            let help: String = (0..lines).map(|n| format!("\t@echo 'target-{n:02}  what this target does, in a few words'\n")).collect();
            write(&project.join("Makefile"), &format!("all:\n\t@true\nhelp:\n{help}"));
            let output = run_with(&macro_of("softwaredev/environment/makefile"), &[], &project, &[&shims], &vars);
            assert_eq!(output.contains("what this target does"), whole, "{lines} lines: {output}");
            assert_eq!(output.contains("`make help` describes the documented ones."), !whole, "{lines} lines: {output}");
            assert_fits("softwaredev/environment/makefile", &format!("make help prints {lines} lines"), &output);
        }

        // 1,250 characters in 3,750 bytes: the limit is on bytes.
        write(&project.join("Makefile"), &format!("all:\n\t@true\nhelp:\n\t@echo '{}'\n", "构建服务的".repeat(250)));
        let mut utf8 = vars.clone();
        utf8.push(("LC_ALL", UTF8.to_string()));
        let output = run_with(&macro_of("softwaredev/environment/makefile"), &[], &project, &[&shims], &utf8);
        assert_fits("softwaredev/environment/makefile", "make help in Chinese", &output);
        assert!(output.contains("**Available targets**: `all help`"), "{output}");
    }

    /// The markdown ways name every file while there is room, count the rest
    /// and say how to find them. Names in Chinese take three bytes a
    /// character, and the way still fits.
    #[test]
    fn the_markdown_ways_name_the_files_or_say_how_to_find_them() {
        let scratch = Scratch::new("markdown");
        let (project, shims, mut vars) = large_project(&scratch);
        vars.push(("LC_ALL", UTF8.to_string()));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        for (kind, fields) in [("density", "1500\t30\t20\t25"), ("reflow", "1-4, 6-9")] {
            let id = format!("documentation/markdown/{kind}");
            for (files, name) in [(40, "docs/a-page-number"), (150, "docs/说明文档的章节名称")] {
                let pending: String = (0..files).map(|n| format!("{now}\t{name}-{n:03}.md\t{fields}\n")).collect();
                write(&scratch.0.join(format!("session/markdown-{kind}/pending")), &pending);
                let output = run_with(&macro_of(&id), &[], &project, &[&shims], &vars);
                assert_fits(&id, &format!("{files} files"), &output);
                let named = output.matches(name).count();
                if files == 40 {
                    assert_eq!(named, files, "{id}: {output}");
                    continue;
                }
                assert!(named < files && output.contains(&format!("- and {} more", files - named)), "{id}, {named} named: {output}");
                // The command it names finds a file in a new folder.
                write(&project.join(format!("{name}-149.md")), "text\n");
                let last = output.lines().last().unwrap();
                let find = Command::new("bash").args(["-c", last.split('`').nth(1).unwrap()]).current_dir(&project).output().unwrap();
                assert!(String::from_utf8(find.stdout).unwrap().contains("-149.md"), "{last}");
            }
        }
    }

    /// With no score to rank by, the health macro says so, and prints no
    /// table of zeros.
    #[test]
    fn the_way_health_macro_says_when_the_scores_are_unavailable() {
        let scratch = Scratch::new("unscored");
        let project = scratch.0.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let shims = scratch.0.join("shims");
        write_program(&shims.join("ways"), "#!/bin/sh\necho 'error: unknown command' >&2\nexit 2\n");
        let output = run_with(&macro_of("meta/knowledge/optimization"), &[], &project, &[&shims], &[]);
        assert!(output.contains("The scores are unavailable"), "{output}");
        assert!(!output.contains("highest gap ratio") && !output.contains(" embed"), "{output}");

        // One way that cannot be scored is counted and left out.
        write_program(
            &shims.join("ways"),
            &format!("#!/bin/sh\ncase \"$*\" in *delivery/merge/merge.md) exit 2 ;; esac\nexec '{}' \"$@\"\n", env!("CARGO_BIN_EXE_ways")),
        );
        let output = run_with(&macro_of("meta/knowledge/optimization"), &[], &project, &[&shims], &[]);
        assert!(output.contains("gave no counts for 1 of them") && output.contains("highest gap ratio"), "{output}");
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
