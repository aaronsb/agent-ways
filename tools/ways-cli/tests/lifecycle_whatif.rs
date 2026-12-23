// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The lifecycle convention (ADR-511) on the verbs other than `update`
//! (`tests/update_whatif.rs` has that one): without `--commit` a verb prints
//! what it would change and changes nothing; with `--commit` it applies; the
//! hidden `reconcile` applies with no flag, because another release's
//! updater and the installer call it so.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Fx {
    root: PathBuf,
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Fx {
    fn new(name: &str) -> Fx {
        let root = std::env::temp_dir().join(format!("ways-lifecycle-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The target verbs record a resolved path. macOS reaches its
        // temporary folder through a link.
        let root = ways_core::util::strip_verbatim(&std::fs::canonicalize(&root).unwrap());
        for d in ["home/.config", "home/.local/share", "home/.local/state", "home/.claude", "cache", "project", "other"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let src = root.join("src");
        write(&src.join("skills/wrap/SKILL.md"), "---\nx\n");
        write(&src.join("hooks/ways/meta/a.md"), "---\nx\n");
        write(&src.join("hooks/check-config-updates.sh"), "#!/bin/sh\n");
        write(
            &src.join("settings.json"),
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"{app}/hooks/ways/check-setup.sh"}]}]}}"#,
        );
        Fx { root }
    }

    fn src(&self) -> PathBuf {
        self.root.join("src")
    }

    fn command(&self, args: &[&str]) -> Command {
        let home = self.root.join("home");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
        cmd.args(args)
            .current_dir(self.root.join("project"))
            .env("PWD", self.root.join("project"))
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("PATH", "/usr/bin:/bin")
            .env("NO_COLOR", "1");
        for var in ["CLAUDE_PROJECT_DIR", "CLAUDE_CONFIG_DIR", "CLAUDE_SESSION_ID", "WAYS_CLAUDE_BIN", "XDG_BIN_HOME", "CLICOLOR_FORCE", "FORCE_COLOR"] {
            cmd.env_remove(var);
        }
        cmd
    }

    fn ways(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// `ways` with no `claude` to run: a step that would call it reports
    /// instead.
    fn ways_without_claude(&self, args: &[&str]) -> Output {
        self.command(args).env("WAYS_CLAUDE_BIN", self.root.join("no-claude")).output().unwrap()
    }

    /// Every path under `dir`, with each symlink's target.
    fn tree(&self, dir: &Path) -> Vec<(PathBuf, Option<PathBuf>)> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                out.push((p.clone(), std::fs::read_link(&p).ok()));
                if p.is_dir() && std::fs::read_link(&p).is_err() {
                    out.extend(self.tree(&p));
                }
            }
        }
        out.sort();
        out
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn repair_reports_until_commit_and_reconcile_still_applies() {
    let fx = Fx::new("repair");
    let src = fx.src();
    let dest = fx.root.join("other");
    let (s, d) = (src.to_str().unwrap(), dest.to_str().unwrap());

    let before = fx.tree(&dest);
    let out = fx.ways(&["manage", "repair", "--source", s, "--dest", d]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(fx.tree(&dest), before, "the default changes nothing");
    let t = text(&out);
    assert!(t.contains("ways manage repair: what-if") && t.contains("would link skills") && t.contains("`ways manage repair --commit`"), "{t}");
    assert!(!t.contains('\x1b'), "plain in a pipe");
    assert!(t.contains(&format!("── settings.json — {d}")) && t.contains("+ add       SessionStart:"), "the merge is previewed: {t}");
    assert!(!dest.join("settings.json").exists(), "and not written");

    let out = fx.ways(&["manage", "repair", "--commit", "--source", s, "--dest", d]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(std::fs::read_link(dest.join("skills")).is_ok(), "--commit links: {}", text(&out));

    // The fixed name applies with no flag, and reports with --dry-run.
    let fresh = fx.root.join("home/.claude");
    let f = fresh.to_str().unwrap();
    let out = fx.ways(&["reconcile", "--dry-run", "--source", s, "--dest", f]);
    assert!(out.status.success() && std::fs::read_link(fresh.join("skills")).is_err(), "{}", text(&out));
    let out = fx.ways(&["reconcile", "--source", s, "--dest", f]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(std::fs::read_link(fresh.join("skills")).is_ok(), "reconcile applies with no flag: {}", text(&out));
}

#[test]
fn target_verbs_report_until_commit() {
    let fx = Fx::new("target");
    let src = fx.src();
    // The app the target verbs project from is $XDG_DATA_HOME/agent-ways.
    let app = fx.root.join("home/.local/share/agent-ways");
    std::os::unix::fs::symlink(&src, &app).unwrap();
    let other = fx.root.join("other");
    let o = other.to_str().unwrap();
    let config = fx.root.join("home/.config/agent-ways/config.yaml");
    let recorded = || std::fs::read_to_string(&config).unwrap_or_default();

    let out = fx.ways(&["manage", "target", "add", o]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains(&format!("ways manage target add: what-if for {o}")) && t.contains(&format!("`ways manage target add {o} --commit`")), "{t}");
    for section in ["── Roots", "── settings.json"] {
        assert!(t.contains(section), "{section}: {t}");
    }
    assert!(t.contains("  + skills"), "a root to link carries the add mark: {t}");
    let plan = text(&fx.ways(&["manage", "target", "plan", o]));
    assert!(plan.starts_with(&format!("ways manage target plan: {o}\n")) && plan.contains("── Roots"), "{plan}");
    assert!(std::fs::read_link(other.join("skills")).is_err() && !recorded().contains(o), "add changed nothing: {t}");

    let out = fx.ways(&["manage", "target", "add", o, "--commit"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(std::fs::read_link(other.join("skills")).is_ok() && recorded().contains(o), "{}", text(&out));
    let after_add = recorded();

    for verb in ["disable", "remove"] {
        let out = fx.ways(&["manage", "target", verb, o]);
        let t = text(&out);
        assert!(out.status.success(), "{verb}: {t}");
        assert!(t.contains(&format!("ways manage target {verb}: what-if")) && t.contains("would unlink"), "{verb}: {t}");
        assert_eq!(recorded(), after_add, "{verb} kept the record");
        assert!(std::fs::read_link(other.join("skills")).is_ok(), "{verb} kept the links");
    }
    let out = fx.ways(&["manage", "target", "disable", o, "--commit"]);
    assert!(out.status.success() && std::fs::read_link(other.join("skills")).is_err(), "{}", text(&out));
    let out = fx.ways(&["manage", "target", "enable", o]);
    assert!(out.status.success() && std::fs::read_link(other.join("skills")).is_err(), "enable reports: {}", text(&out));
    assert!(text(&out).contains("would link"), "{}", text(&out));
}

#[test]
fn uninstall_and_reinstall_take_commit_and_change_nothing_without_it() {
    let fx = Fx::new("uninstall");
    let app = fx.root.join("home/.local/share/agent-ways");
    std::os::unix::fs::symlink(fx.src(), &app).unwrap();
    let out = fx.ways(&["manage", "uninstall"]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("Nothing changed. Run `ways manage uninstall --commit` to apply."), "{t}");
    assert!(t.starts_with("ways manage uninstall: what-if\n") && t.contains("── Delete") && t.contains("  - "), "{t}");
    assert!(app.exists() && fx.src().join("skills/wrap/SKILL.md").is_file(), "the app is kept");
    // --commit and --what-if conflict; --yes is --commit's alias.
    let out = fx.ways(&["manage", "uninstall", "--commit", "--what-if"]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    let out = fx.ways(&["manage", "reinstall", "--yes", "--purge"]);
    assert_eq!(out.status.code(), Some(2), "--yes parses and --purge is refused: {}", text(&out));
    assert!(text(&out).contains("ways manage uninstall --purge --commit"), "{}", text(&out));
}

/// Run `ways` with stdout and stderr on a pty, and return what it drew.
#[cfg(target_os = "linux")]
fn on_pty(fx: &Fx, args: &[&str], env: &[(&str, &str)]) -> String {
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::process::Stdio;
    let (mut m, mut s) = (0, 0);
    let ws = libc::winsize { ws_row: 40, ws_col: 120, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: openpty fills two descriptors we then own.
    assert_eq!(unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null(), &ws) }, 0);
    // SAFETY: fresh descriptors from openpty.
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s)) };
    let home = fx.root.join("home");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
    cmd.args(args)
        .current_dir(fx.root.join("project"))
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_STATE_HOME", home.join(".local/state"))
        .env("XDG_CACHE_HOME", fx.root.join("cache"))
        .env("PATH", "/usr/bin:/bin")
        .env("TERM", "xterm-256color");
    for var in ["NO_COLOR", "CLICOLOR_FORCE", "FORCE_COLOR", "COLORTERM", "CLAUDE_CONFIG_DIR", "XDG_BIN_HOME"] {
        cmd.env_remove(var);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::from(slave.try_clone().unwrap())).stderr(Stdio::from(slave));
    let mut child = cmd.spawn().unwrap();
    // The command keeps its copies of the slave until dropped, and a read of
    // the master only ends once every copy is closed.
    drop(cmd);
    let mut file = std::fs::File::from(master);
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    // Reading the master ends with EIO once the child has closed the slave.
    while let Ok(n) = file.read(&mut buf) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
    }
    child.wait().unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn no_color_and_a_dumb_terminal_draw_no_escapes_on_a_terminal() {
    let fx = Fx::new("pty");
    let (s, d) = (fx.src(), fx.root.join("other"));
    let args = ["manage", "repair", "--source", s.to_str().unwrap(), "--dest", d.to_str().unwrap()];
    let coloured = on_pty(&fx, &args, &[]);
    assert!(coloured.contains('\x1b') && coloured.contains("what-if"), "a terminal gets colour: {coloured:?}");
    for env in [[("NO_COLOR", "1")], [("TERM", "dumb")]] {
        let plain = on_pty(&fx, &args, &env);
        assert!(plain.contains("ways manage repair: what-if"), "{env:?}: {plain:?}");
        assert!(!plain.contains('\x1b'), "{env:?} draws no escape, attributes included: {plain:?}");
    }
}

#[test]
fn a_repair_from_a_checkout_names_the_gen1_link_into_the_installed_app_it_removes() {
    let fx = Fx::new("source-links");
    // The installed app, and a dev checkout projected with --source.
    let app = fx.root.join("home/.local/share/agent-ways");
    std::fs::create_dir_all(app.join("bin")).unwrap();
    std::fs::create_dir_all(app.join(".git")).unwrap();
    std::fs::write(app.join("bin/ways"), "").unwrap();
    let src = fx.src();
    std::fs::create_dir_all(src.join(".git")).unwrap();
    write(&src.join("tools/suite-bins"), "ways\n");
    let dest = fx.root.join("other");
    std::fs::create_dir_all(dest.join("bin")).unwrap();
    std::os::unix::fs::symlink(app.join("bin/ways"), dest.join("bin/ways")).unwrap();
    let out = fx.ways(&["manage", "repair", "--source", src.to_str().unwrap(), "--dest", dest.to_str().unwrap()]);
    let t = text(&out);
    assert!(out.status.success(), "{t}");
    assert!(t.contains("would unlink bin/ways"), "a gen1 link into the installed app goes: {t}");
    assert!(!t.contains("Development setup"), "a link into the installed app is not a dev build: {t}");
    assert!(std::fs::read_link(dest.join("bin/ways")).is_ok(), "a what-if removes nothing");
}

/// The gen1 links a run reports: `(rel, kept)` for each line `would unlink
/// <rel> (…)`, `unlinked <rel> (…)` or `kept <rel> (…)` naming one of them.
fn gen1_rows(t: &str) -> Vec<(String, bool)> {
    const GEN1: [&str; 4] = ["hooks/ways", "hooks/check-config-updates.sh", "bin/ways", "bin/ways-mcp"];
    let mut out = Vec::new();
    for line in t.lines().map(str::trim) {
        let (rest, kept) = match line.strip_prefix("would unlink ").or_else(|| line.strip_prefix("unlinked ")) {
            Some(rest) => (rest, false),
            None => match line.strip_prefix("kept ") {
                Some(rest) => (rest, true),
                None => continue,
            },
        };
        let rel = rest.split_whitespace().next().unwrap_or("");
        if GEN1.contains(&rel) {
            out.push((rel.to_string(), kept));
        }
    }
    out.sort();
    out
}

#[test]
fn a_what_if_on_a_gen1_target_names_what_the_commit_does_with_its_links() {
    // ~/.claude in gen1 shape: gen1's shipped hooks, which run its
    // hooks/ways link, the links into the app, and a registration naming
    // its bin/ways-mcp link. The merge and the withdrawal both remove gen1's
    // hooks, so hooks/ways goes; the app has no ways-mcp and there is no
    // `claude`, so the registration stays and bin/ways-mcp with it.
    for verb in ["repair", "disable"] {
        let fx = Fx::new(&format!("gen1-what-if-{verb}"));
        let app = fx.root.join("home/.local/share/agent-ways");
        std::os::unix::fs::symlink(fx.src(), &app).unwrap();
        write(&fx.src().join("bin/ways"), "#!/bin/sh\n");
        let dest = fx.root.join("home/.claude");
        let gen1: serde_json::Value = harness_claude::activation::gen1_hooks();
        write(&dest.join("settings.json"), &serde_json::json!({ "hooks": gen1 }).to_string());
        std::fs::create_dir_all(dest.join("bin")).unwrap();
        for rel in ["hooks/ways", "hooks/check-config-updates.sh", "bin/ways", "bin/ways-mcp"] {
            std::fs::create_dir_all(dest.join(rel).parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(app.join(rel), dest.join(rel)).unwrap();
        }
        let registered = serde_json::json!({"mcpServers":{"agent-ways":{"type":"stdio","command": dest.join("bin/ways-mcp"),"args":[]}}});
        write(&fx.root.join("home/.claude.json"), &registered.to_string());

        let d = dest.to_str().unwrap();
        let run = |commit: bool| {
            let mut args: Vec<&str> = match verb {
                "repair" => vec!["manage", "repair", "--dest", d],
                _ => vec!["manage", "target", "disable", d],
            };
            if commit {
                args.push("--commit");
            }
            let out = fx.ways_without_claude(&args);
            assert!(out.status.success(), "{verb} {commit}: {}", text(&out));
            text(&out)
        };
        let what_if = run(false);
        let rows = gen1_rows(&what_if);
        let want: Vec<(String, bool)> = [
            ("bin/ways", false),
            ("bin/ways-mcp", true),
            ("hooks/check-config-updates.sh", false),
            ("hooks/ways", false),
        ]
        .iter()
        .map(|(r, k)| (r.to_string(), *k))
        .collect();
        assert_eq!(rows, want, "{verb}: {what_if}");
        if verb == "repair" {
            let plan = text(&fx.ways_without_claude(&["manage", "target", "plan", d]));
            let mut planned: Vec<(String, bool)> = Vec::new();
            for line in plan.lines() {
                let words: Vec<&str> = line.split_whitespace().collect();
                if let Some(i) = words.iter().position(|w| want.iter().any(|(r, _)| r == w)) {
                    if let Some(state @ ("unlink" | "kept")) = words.get(i + 1).copied() {
                        planned.push((words[i].to_string(), state == "kept"));
                    }
                }
            }
            planned.sort();
            assert_eq!(planned, want, "the plan names what the what-if does: {plan}");
        }
        let commit = run(true);
        let done: Vec<(String, bool)> =
            rows.iter().map(|(rel, _)| (rel.clone(), std::fs::symlink_metadata(dest.join(rel)).is_ok())).collect();
        assert_eq!(done, rows, "{verb}: the commit does what the what-if named: {commit}");
    }
}

#[test]
fn target_add_refuses_to_change_the_harness_of_a_listed_target() {
    let fx = Fx::new("reharness");
    let app = fx.root.join("home/.local/share/agent-ways");
    std::os::unix::fs::symlink(fx.src(), &app).unwrap();
    let other = fx.root.join("other");
    let o = other.to_str().unwrap();
    let config = fx.root.join("home/.config/agent-ways/config.yaml");
    let recorded = || std::fs::read_to_string(&config).unwrap_or_default();

    let out = fx.ways(&["manage", "target", "add", o, "--commit"]);
    assert!(out.status.success() && std::fs::read_link(other.join("skills")).is_ok(), "{}", text(&out));
    let active = recorded();

    // An active Claude Code target is not turned into a Codex one, with or
    // without --commit: its links and hooks would stay with no verb left
    // to withdraw them.
    for args in [&["manage", "target", "add", o, "--harness", "codex"][..], &["manage", "target", "add", o, "--harness", "codex", "--commit"]] {
        let out = fx.ways(args);
        let t = text(&out);
        assert!(!out.status.success(), "{args:?}: {t}");
        assert!(t.contains("is already a claude-code target") && t.contains("ways manage target remove"), "{args:?}: {t}");
        assert_eq!(recorded(), active, "{args:?}: the list is unchanged");
        assert!(std::fs::read_link(other.join("skills")).is_ok(), "{args:?}: the links stay");
    }
    let listed = text(&fx.ways(&["manage", "target", "list", "--json"]));
    assert!(listed.contains("\"harness\": \"claude-code\"") && listed.contains("\"state\": \"active\""), "{listed}");

    // The other way round: a listed Codex target does not become a Claude
    // Code one.
    let codex = fx.root.join("codex-home");
    std::fs::create_dir_all(&codex).unwrap();
    let c = codex.to_str().unwrap();
    let out = fx.ways(&["manage", "target", "add", c, "--harness", "codex", "--commit"]);
    assert!(out.status.success(), "{}", text(&out));
    let both = recorded();
    let out = fx.ways(&["manage", "target", "add", c, "--harness", "claude-code", "--commit"]);
    assert!(!out.status.success() && text(&out).contains("is already a codex target"), "{}", text(&out));
    assert_eq!(recorded(), both);
    assert!(std::fs::read_link(codex.join("skills")).is_err(), "nothing was linked into the Codex home");
}

/// `target add ~/.codex` with no `--harness` records a Codex target, as
/// Codex's registry row names that home, and reports it unsupported:
/// nothing in the home changes. `ways manage detect` reports the home and
/// the harness, even when this fixture has no host binary.
///
/// References:
/// - ADR-520 card A2: a target whose harness has no spec in this build is
///   reported unsupported and left untouched.
#[test]
fn target_add_of_the_codex_home_records_a_codex_target_reported_unsupported() {
    let fx = Fx::new("codexhome");
    let app = fx.root.join("home/.local/share/agent-ways");
    std::os::unix::fs::symlink(fx.src(), &app).unwrap();
    let codex = fx.root.join("home/.codex");
    std::fs::create_dir_all(&codex).unwrap();
    std::fs::write(codex.join("config.toml"), "# mine\n").unwrap();
    let c = codex.to_str().unwrap();

    let out = fx.ways(&["manage", "target", "add", c]);
    let t = text(&out);
    assert!(out.status.success() && t.contains("as a codex target") && t.contains("unsupported"), "{t}");
    let out = fx.ways(&["manage", "target", "add", c, "--commit"]);
    assert!(out.status.success(), "{}", text(&out));
    let listed = text(&fx.ways(&["manage", "target", "list", "--json"]));
    assert!(listed.contains("\"harness\": \"codex\"") && listed.contains("unsupported (no activation for harness codex"), "{listed}");
    let mut names: Vec<String> = std::fs::read_dir(&codex).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["config.toml"], "nothing in the Codex home changed");
    assert_eq!(std::fs::read_to_string(codex.join("config.toml")).unwrap(), "# mine\n");

    let detect = text(&fx.ways(&["manage", "detect"]));
    let line = detect.lines().find(|l| l.starts_with("Codex:")).unwrap_or_else(|| panic!("{detect}"));
    assert!(line.contains(&format!("home {c} (present)")) && line.contains("a target records it") && !line.contains("no activation"), "{line}");
}

/// `--dest` runs Claude Code's activation outside the list, but not into a
/// directory the list records under another harness: `repair` and the
/// fixed-name `reconcile` refuse it, say why, and change nothing there.
#[test]
fn a_dest_the_list_records_under_another_harness_is_refused() {
    let fx = Fx::new("destother");
    let app = fx.root.join("home/.local/share/agent-ways");
    std::os::unix::fs::symlink(fx.src(), &app).unwrap();
    let s = fx.src();
    let s = s.to_str().unwrap();
    let other = fx.root.join("other");
    let o = other.to_str().unwrap();
    let out = fx.ways(&["manage", "target", "add", o, "--harness", "codex", "--commit"]);
    assert!(out.status.success(), "{}", text(&out));

    for args in [
        &["manage", "repair", "--source", s, "--dest", o][..],
        &["manage", "repair", "--commit", "--source", s, "--dest", o],
        &["reconcile", "--source", s, "--dest", o],
    ] {
        let out = fx.ways(args);
        let t = text(&out);
        assert!(!out.status.success(), "{args:?}: {t}");
        assert!(t.contains("as a codex target") && t.contains("nothing was changed"), "{args:?}: {t}");
        assert!(std::fs::read_dir(&other).unwrap().next().is_none(), "{args:?}: nothing was written in {o}");
    }

    // A directory the list does not hold is still a --dest run.
    let free = fx.root.join("home/.claude");
    let out = fx.ways(&["manage", "repair", "--commit", "--source", s, "--dest", free.to_str().unwrap()]);
    assert!(out.status.success() && std::fs::read_link(free.join("skills")).is_ok(), "{}", text(&out));
}
