// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One definition of the ways roots (#797).
//!
//! Every reader of the shipped ways reads the app copy under
//! `$XDG_DATA_HOME/agent-ways/hooks/ways`, and none reads `~/.claude`. Each
//! test runs the real binary in a fixture whose app copy holds one way. Most
//! fixtures also keep a gen1 projection at `~/.claude/hooks/ways`, a link to a
//! tree holding another way, which every reader must ignore.
//!
//! References:
//! - ADR-519 item 1: agent-ways keeps nothing of its own in `~/.claude`.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The live way sits only in the app copy; the leftover way only in the gen1
/// projection.
const LIVE: &str = "dev/newway";
const LEFTOVER: &str = "stale/oldway";

struct Fx {
    root: PathBuf,
}

impl Fx {
    /// A fixture with the app copy and a gen1 projection beside it.
    fn new(name: &str) -> Fx {
        let fx = Self::bare(name);
        let gen1 = fx.home().join("gen1/hooks/ways");
        Self::way(&gen1, LEFTOVER, "zebra");
        std::fs::copy(schema(), gen1.join("frontmatter-schema.yaml")).unwrap();
        std::fs::create_dir_all(fx.home().join(".claude/hooks")).unwrap();
        std::os::unix::fs::symlink(&gen1, fx.home().join(".claude/hooks/ways")).unwrap();
        fx
    }

    /// A fixture with the app copy and no `~/.claude` at all.
    fn bare(name: &str) -> Fx {
        let root = std::env::temp_dir().join(format!("ways-one-roots-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        for d in ["config", "cache", "state", "runtime", "proj"] {
            std::fs::create_dir_all(home.join(d)).unwrap();
        }
        let fx = Fx { root };
        let app = fx.app().join("hooks/ways");
        Self::way(&app, LIVE, "giraffe");
        std::fs::copy(schema(), app.join("frontmatter-schema.yaml")).unwrap();
        fx
    }

    /// The app folder, `$XDG_DATA_HOME/agent-ways`.
    fn app(&self) -> PathBuf {
        self.home().join(".local/share/agent-ways")
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn way(root: &Path, id: &str, word: &str) {
        let leaf = id.rsplit('/').next().unwrap();
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "---\ndescription: the {leaf} way\nvocabulary: {word}\nrefire: 0.15\npattern: {word}\nrequires: [\"Bash({leaf}:*)\"]\n---\n# {leaf}\n"
        );
        std::fs::write(dir.join(format!("{leaf}.md")), text).unwrap();
    }

    /// Run the binary with `args` in the fixture; stdout and stderr together.
    fn ways(&self, args: &[&str]) -> String {
        let out = self.output(args);
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
    }

    /// `ways status --json`, parsed.
    fn status(&self) -> serde_json::Value {
        let out = self.output(&["status", "--json"]);
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("status --json: {e}\n{}", String::from_utf8_lossy(&out.stderr)))
    }

    fn output(&self, args: &[&str]) -> std::process::Output {
        let home = self.home();
        Command::new(env!("CARGO_BIN_EXE_ways"))
            .args(args)
            .current_dir(home.join("proj"))
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_RUNTIME_DIR", home.join("runtime"))
            .env_remove("CLAUDE_PROJECT_DIR")
            .env_remove("CLAUDE_CONFIG_DIR")
            .output()
            .expect("run ways")
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn schema() -> PathBuf {
    // Read at run time: a test binary reused from another checkout keeps the
    // path it was built at.
    std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())).join("../../hooks/ways/frontmatter-schema.yaml")
}

fn sees_app_only(out: &str, what: &str) {
    assert!(out.contains("newway"), "{what} must see the app copy:\n{out}");
    assert!(!out.contains("oldway"), "{what} must not see the gen1 projection:\n{out}");
}

#[test]
fn show_resolves_a_way_from_the_app() {
    let fx = Fx::new("show");
    assert!(fx.ways(&["show", "way", LIVE, "--session", "s1"]).contains("# newway"));
    assert!(!fx.ways(&["show", "way", LEFTOVER, "--session", "s1"]).contains("# oldway"));
}

#[test]
fn scan_matches_ways_from_the_app() {
    let fx = Fx::new("scan");
    let out = fx.ways(&["scan", "prompt", "--query", "giraffe zebra", "--session", "s2"]);
    assert!(out.contains("# newway"), "scan must fire the app's way:\n{out}");
    assert!(!out.contains("# oldway"), "scan must not fire the gen1 projection's way:\n{out}");
}

#[test]
fn lint_global_reads_the_app() {
    let fx = Fx::new("lint");
    let out = fx.ways(&["author", "lint", "--global"]);
    assert!(out.contains("scanned 1 way files"), "{out}");
    assert!(out.contains(".local/share/agent-ways/hooks/ways/frontmatter-schema.yaml"), "schema read from the app:\n{out}");
}

#[test]
fn permissions_audit_reads_the_app() {
    let fx = Fx::new("perm");
    sees_app_only(&fx.ways(&["author", "permissions", "--global"]), "permissions");
}

#[test]
fn corpus_builds_from_the_app() {
    let fx = Fx::new("corpus");
    fx.ways(&["corpus", "--quiet"]);
    let jsonl = std::fs::read_to_string(fx.home().join("cache/agent-ways/user/ways-corpus.jsonl")).unwrap();
    sees_app_only(&jsonl, "corpus");
}

#[test]
fn settings_screens_list_the_apps_ways() {
    let fx = Fx::new("tui");
    let out = fx.ways(&["settings", "ways", "--depth", "none", "--snap", "100x40", "--keys", "down down down down down down down down right"]);
    assert!(out.contains("▸ dev"), "the settings tab must list the app's domain:\n{out}");
    assert!(!out.contains("stale"), "the settings tab must not list the gen1 projection:\n{out}");
}

#[test]
fn the_engine_finds_the_shipped_ways_with_no_dot_claude() {
    let fx = Fx::bare("nodotclaude");
    assert!(!fx.home().join(".claude").exists());
    let status = fx.status();
    assert_eq!(status["ways"]["builtin"]["total"], 1, "{status:#}");
    assert!(fx.ways(&["show", "way", LIVE, "--session", "s3"]).contains("# newway"));
    let out = fx.ways(&["scan", "prompt", "--query", "giraffe", "--session", "s4"]);
    assert!(out.contains("# newway"), "scan must fire the app's way:\n{out}");
    fx.ways(&["corpus", "--quiet"]);
    let jsonl = std::fs::read_to_string(fx.home().join("cache/agent-ways/user/ways-corpus.jsonl")).unwrap();
    assert!(jsonl.contains("newway"), "{jsonl}");
}

#[test]
fn the_engine_finds_way_embed_in_the_apps_bin() {
    let fx = Fx::bare("embedbin");
    let way_embed = |fx: &Fx| fx.status()["binaries"]["way_embed"].clone();
    let exec = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    // A gen1 link in ~/.claude/bin is not where the engine looks.
    exec(&fx.home().join(".claude/bin/way-embed"));
    assert_eq!(way_embed(&fx), serde_json::Value::Null);
    let installed = fx.app().join("bin/way-embed");
    exec(&installed);
    assert_eq!(way_embed(&fx), serde_json::json!(installed.display().to_string()));
}

impl Fx {
    /// Run the binary in the fixture and return its exit code.
    fn ways_status(&self, args: &[&str]) -> Option<i32> {
        self.output(args).status.code()
    }
}

#[test]
fn template_global_writes_the_personal_root_not_the_shipped_ways() {
    let fx = Fx::new("template");
    let out = fx.ways(&["author", "template", "mine/newone", "-d", "a personal way", "--global"]);
    let personal = fx.home().join("config/agent-ways/ways/mine/newone/newone.md");
    assert!(personal.is_file(), "template --global must write {}:\n{out}", personal.display());
    let golden = personal.with_file_name("newone.golden.jsonl");
    assert!(
        !golden.exists(),
        "a personal root has no golden requirement, so template must not write {}:\n{out}",
        golden.display()
    );
    assert!(
        !fx.home().join("gen1/hooks/ways/mine").exists(),
        "template --global must not write through the gen1 projection:\n{out}"
    );
    assert!(
        !fx.home().join(".local/share/agent-ways/hooks/ways/mine").exists(),
        "template --global must not write into the app copy:\n{out}"
    );
}

#[test]
fn lint_check_fails_a_fire_bearing_way_without_refire() {
    let fx = Fx::new("norefire");
    let root = fx.home().join("config/agent-ways/ways");
    let dir = root.join("mine/bare");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("bare.md"), "---\ndescription: a bare way\nvocabulary: bare\npattern: \\bbare\\b\n---\n# bare\n").unwrap();
    let path = root.to_str().unwrap();
    let out = fx.ways(&["author", "lint", path]);
    assert!(out.contains("ERROR") && out.contains("no `refire:` field"), "{out}");
    assert_eq!(fx.ways_status(&["author", "lint", "--check", path]), Some(1), "{out}");
}

#[test]
fn lint_check_requires_a_golden_sidecar_in_a_core_root() {
    let fx = Fx::new("coregolden");
    // A root holding frontmatter-schema.yaml is a core root (paths::is_core_root).
    let root = fx.home().join("corecheck");
    let dir = root.join("mine/sem");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(schema(), root.join("frontmatter-schema.yaml")).unwrap();
    std::fs::write(
        dir.join("sem.md"),
        "---\ndescription: a semantic way\nvocabulary: semantic\nrefire: 0.15\n---\n# sem\n",
    )
    .unwrap();
    let path = root.to_str().unwrap();
    let out = fx.ways(&["author", "lint", "--check", path]);
    assert!(out.contains("ERROR") && out.contains("no `sem.golden.jsonl`"), "{out}");
    assert_eq!(fx.ways_status(&["author", "lint", "--check", path]), Some(1), "{out}");

    std::fs::write(
        dir.join("sem.golden.jsonl"),
        "{\"kind\":\"direct\",\"prompt\":\"a semantic prompt\"}\n{\"kind\":\"situational\",\"prompt\":\"a situation\"}\n",
    )
    .unwrap();
    let out = fx.ways(&["author", "lint", "--check", path]);
    assert_eq!(fx.ways_status(&["author", "lint", "--check", path]), Some(0), "{out}");
}
