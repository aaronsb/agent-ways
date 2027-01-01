// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The settings screens (ADR-504 §8) through the real binary.
//!
//! Each test runs `ways` with HOME and every XDG directory in a fixture of
//! its own, and drives the screens headless: `--keys` feeds the real key
//! handler, `--snap WxH` prints the frame in the test kit's format. Paths
//! under the fixture home show as `~`, so frames do not depend on where the
//! fixture is.
//!
//! Golden frames live in `fixtures/settings-tui/`. `AGENT_TUI_BLESS=1`
//! records them for review, and that run fails by design; a run without it
//! checks them. `SETTINGS_TUI_BIN` runs the suite against another build,
//! such as the parent commit's, to see which tests fail before the change.

// Unix only: the fixture runs the binary with a minimal Unix environment
// and a shell-script stand-in, and the golden frames are Unix paths.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use agent_tui::testkit::Goldens;

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Fx {
    root: PathBuf,
}

/// A small corpus: three ways, one of them under another.
const WAYS: &[&str] = &["itops/incident", "softwaredev/code", "softwaredev/code/testing"];

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ways-settings-tui-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/.config", "home/proj/.git", "home/.claude/projects", "home/.local/state", "home/.cache"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let fx = Fx { root };
        for id in WAYS {
            let name = id.rsplit('/').next().unwrap();
            fx.file(&format!(".local/share/agent-ways/hooks/ways/{id}/{name}.md"), &format!("---\ndescription: the {name} way\nvocabulary: {name}\n---\n# {name}\n"));
        }
        fx
    }

    fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.home().join(rel)
    }

    fn file(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A project at `rel` with `ways`, which Claude Code knows: its
    /// transcripts directory records the path it was named from.
    fn known(&self, rel: &str, ways: &[&str]) {
        let path = self.path(rel).display().to_string();
        let slug: String = path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        self.file(&format!(".claude/projects/{slug}/sessions-index.json"), &format!("{{\"originalPath\": \"{path}\"}}"));
        for id in ways {
            let name = id.rsplit('/').next().unwrap();
            self.file(&format!("{rel}/.agents/ways/{id}/{name}.md"), &format!("---\ndescription: the {name} way of {rel}\nvocabulary: {name}\n---\n"));
        }
    }

    /// A running Claude Code session: its record, held by process `pid`,
    /// and the resolution its first judge request held, if it named an engine.
    fn live_session(&self, pid: u32, id: &str, resolution: Option<&str>) {
        self.file(&format!(".claude/sessions/{pid}.json"), &format!("{{\"pid\":{pid},\"sessionId\":\"{id}\",\"cwd\":\"/home/dev/proj\"}}"));
        if let Some(r) = resolution {
            self.file(&format!(".local/state/agent-ways/judge/{id}/resolution.json"), r);
        }
    }

    fn read(&self, rel: &str) -> Option<String> {
        std::fs::read_to_string(self.path(rel)).ok()
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let bin = std::env::var_os("SETTINGS_TUI_BIN").map(PathBuf::from).unwrap_or_else(|| env!("CARGO_BIN_EXE_ways").into());
        let mut c = Command::new(bin);
        let home = self.home();
        c.args(args).current_dir(home.join("proj")).env_clear();
        // The install inventory also looks on PATH. Do not pick up
        // harness programs installed on the developer or CI machine.
        let path = if args.starts_with(&["settings", "install"]) { home.join("bin") } else { PathBuf::from("/usr/bin:/bin") };
        c.env("PATH", path)
            .env("HOME", &home)
            .env("XDG_CONFIG_HOME", home.join(".config"))
            .env("XDG_DATA_HOME", home.join(".local/share"))
            .env("XDG_STATE_HOME", home.join(".local/state"))
            .env("XDG_CACHE_HOME", home.join(".cache"))
            .env("CLAUDE_PROJECT_DIR", home.join("proj"))
            .env("NO_COLOR", "1");
        c
    }

    /// Run `ways` and return stdout, stderr and the exit code.
    fn run(&self, args: &[&str]) -> (String, String, i32) {
        self.run_with(args, &[])
    }

    /// [`Fx::run`] with extra environment.
    fn run_with(&self, args: &[&str], env: &[(&str, &Path)]) -> (String, String, i32) {
        let mut c = self.cmd(args);
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        (String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned(), o.status.code().unwrap_or(-1))
    }

    /// The screens on `tab`, the keys fed, then a frame at `size`.
    fn snap(&self, tab: &str, keys: &str, size: &str, depth: &str) -> String {
        let mut args = vec!["settings", tab, "--depth", depth, "--snap", size];
        if !keys.is_empty() {
            args.extend(["--keys", keys]);
        }
        let (out, err, code) = self.run(&args);
        assert_eq!(code, 0, "ways settings {tab} --keys {keys}: {err}");
        assert!(out.starts_with("agent-tui frame "), "not a frame: {out}{err}");
        // A reading action starts a real command and its frame depends on
        // when that ends: no shot may pick one.
        assert!(!out.contains("running…"), "ways settings {tab} --keys {keys} started a reading action:\n{out}");
        out
    }

    /// [`Fx::snap`] with extra environment.
    fn snap_with(&self, tab: &str, keys: &str, size: &str, depth: &str, env: &[(&str, &Path)]) -> String {
        let args = ["settings", tab, "--depth", depth, "--snap", size, "--keys", keys];
        let (out, err, code) = self.run_with(&args, env);
        assert_eq!(code, 0, "ways settings {tab} --keys {keys}: {err}");
        assert!(out.starts_with("agent-tui frame "), "not a frame: {out}{err}");
        out
    }

    /// The screens on `tab`, the keys fed, then what is left pending.
    fn drive(&self, tab: &str, keys: &str) -> String {
        let (out, err, code) = self.run(&["settings", tab, "--keys", keys]);
        assert_eq!(code, 0, "ways settings {tab} --keys {keys}: {err}");
        out
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Make a stand-in script runnable.
fn executable(p: &Path) {
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

fn glyphs(frame: &str) -> String {
    frame.split("\nstyles\n").next().unwrap_or(frame).to_string()
}

/// The words of a frame's rightmost pane or dialog, with its wraps undone.
fn words(frame: &str) -> String {
    let rows = frame.lines().map(|l| l.trim_matches('|').trim_end_matches('│'));
    rows.map(|l| l.rsplit("││").next().unwrap_or(l).trim_matches('│').trim()).collect::<Vec<_>>().join(" ")
}

const FORCE_LOSS: &str = "settings or approvals saved in Codex during the install can be lost. Its configuration file is first copied to a .bak beside it.";

fn goldens() -> Goldens {
    // Read at run time: a test binary reused from another checkout keeps the
    // path it was built at.
    Goldens::new(std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())).join("tests/fixtures/settings-tui"))
}

// ── the apply path writes what `set` writes ────────────────────

const CODEX: &str = r#"# personal config
model = "example"
[plugins."agent-ways@agent-ways"]
enabled = true
[plugins."agent-ways@agent-ways".mcp_servers.agent-ways.tools.attend_send]
approval_mode = "prompt" # ask before sending
[hooks.state]
user_hook = "keep"
[mcp_servers.personal]
command = "my-server"
"#;

#[test]
fn approvals_review_one_tool_and_approve_only_the_missing_choices() {
    let fx = Fx::new();
    let file = ".codex/config.toml";
    fx.file(file, CODEX);
    let frame = fx.snap("approvals", "", "100x30", "none");
    for (tool, _) in harness_api::MCP_TOOLS {
        assert!(frame.contains(tool), "{frame}");
    }
    assert!(fx.snap("approvals", "p y w", "100x30", "none").contains("--approve-missing"));
    assert_eq!(fx.read(file).as_deref(), Some(CODEX), "review grants nothing");
    assert_eq!(fx.drive("approvals", "down enter down enter w a"), "nothing pending\n");
    let (list, _, rc) = fx.run(&["settings", "approvals", "--list"]);
    assert_eq!(rc, 0);
    assert!(list.contains("attend_reply=approve"));
    assert!(list.contains("approvals_reviewer=inherit"));
    assert_eq!(list.lines().filter(|l| l.ends_with("=inherit") && !l.starts_with("approvals_reviewer=")).count(), 6);
    assert_eq!(fx.drive("approvals", "p y w a"), "nothing pending\n");
    let after = fx.read(file).unwrap();
    let (before, rest) = CODEX.split_once("[hooks.state]").unwrap();
    assert!(after.starts_with(before) && after.ends_with(&format!("[hooks.state]{rest}")), "{after}");
    assert_eq!(after.matches("approval_mode = \"approve\"").count(), 7);
    assert_eq!(fx.run(&["settings", "approvals", "--approve-missing"]).2, 0);
    assert_eq!(fx.read(file).unwrap(), after);
    assert!(!fx.path("proj/.agents/ways.yaml").exists());
}

#[test]
fn approvals_reviewer_is_separate_from_the_tool_grants() {
    let fx = Fx::new();
    let file = ".codex/config.toml";
    let before = format!("approval_policy = \"on-request\"\napprovals_reviewer = \"auto_review\" # keep\n{CODEX}");
    fx.file(file, &before);
    let set = |mode: &str| fx.run(&["manage", "approvals", "--harness", "codex", "--set-reviewer", mode]);
    let list = || fx.run(&["settings", "approvals", "--list"]).0;
    assert!(list().contains("approvals_reviewer=auto_review"));
    assert_ne!(set("approve").2, 0);
    assert_ne!(fx.run(&["manage", "approvals", "--set", "approvals_reviewer", "user"]).2, 0);
    assert_ne!(fx.run(&["manage", "approvals", "--set-reviewer", "user", "--approve-missing"]).2, 0);
    assert_eq!(fx.read(file).unwrap(), before);
    for mode in ["user", "user", "auto_review"] {
        let (_, err, rc) = set(mode);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(fx.read(file).unwrap(), before.replace("auto_review", mode));
        assert!(list().contains(&format!("approvals_reviewer={mode}")));
    }
    assert_eq!(set("inherit").2, 0);
    assert!(list().contains("approvals_reviewer=inherit"));
    assert!(!fx.read(file).unwrap().contains("approvals_reviewer"));
    assert_eq!(fx.run(&["manage", "approvals", "--approve-missing"]).2, 0);
    assert!(!fx.read(file).unwrap().contains("approvals_reviewer"));
    assert_eq!(set("user").2, 0);
    assert!(list().contains("approvals_reviewer=user"));
    assert!(list().contains("attend_reply=approve"));
    assert!(!fx.path("proj/.agents/ways.yaml").exists());
}

#[test]
fn approvals_reviewer_screen_changes_only_the_reviewer() {
    let fx = Fx::new();
    fx.file(".codex/config.toml", CODEX);
    let frame = fx.snap("approvals", "", "100x30", "none");
    assert!(frame.contains("approvals_reviewer"), "{frame}");
    let keys = format!("{}enter down enter w a", "down ".repeat(harness_api::MCP_TOOLS.len() + 1));
    assert_eq!(fx.drive("approvals", &keys), "nothing pending\n");
    let (list, _, rc) = fx.run(&["manage", "approvals", "--list"]);
    assert_eq!(rc, 0);
    assert!(list.contains("approvals_reviewer=user"), "{list}");
    assert!(list.contains("attend_send=prompt"));
    assert!(list.contains("attend_reply=inherit"));
}

#[test]
fn approvals_reviewer_reads_the_legacy_name_of_auto_review() {
    let fx = Fx::new();
    let file = ".codex/config.toml";
    let legacy = format!("approvals_reviewer = \"guardian_subagent\"\n{CODEX}");
    let set = |mode: &str| {
        fx.file(file, &legacy);
        let (_, err, rc) = fx.run(&["manage", "approvals", "--set-reviewer", mode]);
        assert_eq!(rc, 0, "{err}");
        fx.read(file).unwrap()
    };
    assert_eq!(set("auto_review"), legacy, "the same choice is not rewritten");
    let (list, err, rc) = fx.run(&["manage", "approvals", "--list"]);
    assert_eq!(rc, 0, "{err}");
    assert!(list.contains("approvals_reviewer=auto_review\n"), "{list}");
    let end = "down ".repeat(harness_api::MCP_TOOLS.len() + 1);
    let frame = fx.snap("approvals", &end, "100x30", "none");
    assert!(frame.contains("auto_review") && !frame.contains("finding"), "{frame}");
    assert_eq!(fx.drive("approvals", &format!("{end}enter up enter w a")), "nothing pending\n");
    assert_eq!(fx.read(file).unwrap(), legacy.replace("guardian_subagent", "user"));
    assert_eq!(set("user"), legacy.replace("guardian_subagent", "user"));
    assert_eq!(set("inherit"), CODEX);
}

#[test]
fn approvals_with_an_unknown_reviewer_still_show_and_change_the_tools() {
    for value in ["\"future\"", "false"] {
        let fx = Fx::new();
        let file = ".codex/config.toml";
        let bad = format!("approvals_reviewer = {value}\n{CODEX}");
        fx.file(file, &bad);
        let (list, err, rc) = fx.run(&["manage", "approvals", "--list"]);
        assert_eq!(rc, 0, "{err}");
        assert!(list.contains("approvals_reviewer=unrecognized\n"), "{list}");
        for (tool, _) in harness_api::MCP_TOOLS {
            assert!(list.contains(&format!("{tool}=")), "{list}");
        }
        assert!(err.contains("approvals_reviewer") && err.contains("config.toml"), "{err}");

        let frame = fx.snap("approvals", "", "100x30", "none");
        for (tool, _) in harness_api::MCP_TOOLS {
            assert!(frame.contains(tool), "{frame}");
        }
        assert!(frame.contains("approvals_reviewer · unrecognized"), "{frame}");
        assert!(frame.contains("finding"), "{frame}");
        let actions = fx.snap("approvals", "a", "100x30", "none");
        for action in ["inspect hooks", "approve inherited tools", "review permissions"] {
            assert!(actions.contains(action), "{actions}");
        }

        for mode in ["user", "auto_review", "inherit"] {
            assert_ne!(fx.run(&["manage", "approvals", "--set-reviewer", mode]).2, 0);
        }
        let end = "down ".repeat(harness_api::MCP_TOOLS.len() + 1);
        assert_eq!(fx.drive("approvals", &format!("{end}enter down enter w a")), "nothing pending\n");
        assert_eq!(fx.read(file).unwrap(), bad);
        assert_eq!(fx.drive("approvals", "down enter down enter w a"), "nothing pending\n");
        let after = fx.read(file).unwrap();
        assert!(after.starts_with(&bad[..bad.find('\n').unwrap()]) && after.contains("approval_mode = \"approve\""), "{after}");
    }
}

#[test]
fn approvals_inherit_keeps_the_comments_above_the_choice_it_removes() {
    let fx = Fx::new();
    let file = ".codex/config.toml";
    let choice = "approval_mode = \"prompt\" # ask before sending\n";
    let rest = CODEX.split_once("model = \"example\"\n").unwrap().1.replace(choice, &format!("# never without me\n{choice}"));
    fx.file(file, &format!("# personal config\n\n# who reviews\napprovals_reviewer = \"user\"\n{rest}"));
    let run = |args: &[&str]| fx.run(&[&["manage", "approvals"], args].concat());
    assert_eq!(run(&["--set-reviewer", "inherit"]).2, 0);
    let header = "# personal config\n\n# who reviews\n";
    assert_eq!(fx.read(file).unwrap(), format!("{header}{rest}"));
    assert_eq!(run(&["--set", "attend_send", "inherit"]).2, 0);
    assert_eq!(fx.read(file).unwrap(), format!("{header}{}", rest.replace(choice, "")));
}

#[test]
fn approvals_reviewer_requires_one_supported_enabled_home() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "targets:\n  - path: ~/.codex\n    harness: codex\n  - path: ~/second\n    harness: codex\n  - path: ~/off\n    harness: codex\n    enabled: false\n  - path: ~/.claude\n");
    for file in [".codex/config.toml", "second/config.toml", "off/config.toml"] {
        fx.file(file, CODEX);
    }
    let server = fx.path(".local/share/agent-ways/bin/ways-mcp");
    fx.file(".claude.json", &serde_json::json!({"mcpServers":{"agent-ways":{"command":server}}}).to_string());
    fx.file(".claude/settings.json", "{}");
    let set = |target: &str| fx.run(&["manage", "approvals", "--target", target, "--set-reviewer", "user"]);
    assert_ne!(fx.run(&["manage", "approvals", "--harness", "codex", "--set-reviewer", "user"]).2, 0);
    assert_ne!(set("~/.claude").2, 0);
    assert_ne!(set("~/off").2, 0);
    assert_eq!(set("~/second").2, 0);
    assert!(fx.read("second/config.toml").unwrap().contains("approvals_reviewer = \"user\""));
    assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
    assert_eq!(fx.read("off/config.toml").unwrap(), CODEX);
    assert_eq!(fx.read(".claude/settings.json").unwrap(), "{}");
    for invalid in ["false", "\"future\""] {
        let bad = format!("approvals_reviewer = {invalid}\n{CODEX}");
        fx.file("second/config.toml", &bad);
        assert_ne!(set("~/second").2, 0);
        assert_eq!(fx.read("second/config.toml").unwrap(), bad);
    }
}

#[test]
fn approvals_use_the_native_home_and_never_accept_arbitrary_config_paths() {
    let fx = Fx::new();
    let file = "alternate/config.toml";
    fx.file(file, CODEX);
    let home = fx.path("alternate");
    let run = |args: &[&str]| fx.run_with(args, &[("CODEX_HOME", &home)]);
    let set = |tool, mode| run(&["settings", "approvals", "--set", tool, mode]).2;
    assert!(run(&["settings", "approvals", "--setup"]).0.contains("--approve-missing"));
    assert_ne!(set("../../hooks", "approve"), 0);
    assert_ne!(set("attend_send", "yes"), 0);
    assert_eq!(fx.read(file).as_deref(), Some(CODEX));
    for mode in ["approve", "prompt", "auto", "writes", "inherit"] {
        assert_eq!(set("attend_send", mode), 0);
        let text = run(&["settings", "approvals", "--list"]).0;
        assert!(text.contains(&format!("attend_send={mode}")), "{text}");
        if mode != "inherit" {
            assert!(fx.read(file).unwrap().contains("# ask before sending"));
        }
    }
    assert!(!fx.read(file).unwrap().contains("approval_mode"));
    assert!(!fx.path(".codex/config.toml").exists());
    for broken in ["bad = [", "[plugins.\"agent-ways@agent-ways\"]\nenabled = true\nmcp_servers = 3", "model = 'keep'"] {
        fx.file(file, broken);
        assert_ne!(set("ways_status", "approve"), 0);
        assert_eq!(fx.read(file).as_deref(), Some(broken));
    }
}

/// A user file with comments and a hand-set value, which both writers must
/// keep as they are.
const USER: &str = "# my settings, by hand\nsemantic_fire_probability: 0.5  # tuned\n\nlanguage: auto\n";

#[test]
fn status_line_review_saves_paths_before_applying_only_the_selected_home() {
    let fx = Fx::new();
    let user = ".config/agent-ways/config.yaml";
    fx.file(user, "targets:\n  - {path: ~/.claude, harness: claude-code}\n  - {path: ~/.codex, harness: codex}\n");
    let claude = ".claude/settings.json";
    let old = r#"{"statusLine":{"type":"command","command":"old","refreshInterval":15}}"#;
    fx.file(claude, old);
    let codex = ".codex/config.toml";
    let original = "[tui]\nstatus_line_provider = \"default\"\n";
    fx.file(codex, original);
    let screen = || glyphs(&fx.snap("install", "end up", "152x40", "16"));
    let before = screen();
    for label in ["Shared path", "Claude Code path", "Codex path", "check setup", "v preview status line"] {
        assert!(before.contains(label), "missing {label} in {before}");
    }
    // No shipped example in this home. Choose a real path and set Codex
    // to native so the test doesn't depend on a sibling adapter binary.
    fx.drive("install", "end up up up up enter ctrl-u text:/bin/echo enter end up up enter ctrl-u text:native enter end up S y w a");
    let stored: serde_yaml::Value = serde_yaml::from_str(&fx.read(user).unwrap()).unwrap();
    assert_eq!(stored["statusline"], "/bin/echo");
    assert_eq!(stored["harnesses"]["codex"]["statusline"]["path"], "native");
    let saved: serde_json::Value = serde_json::from_str(&fx.read(claude).unwrap()).unwrap();
    assert_eq!(saved["statusLine"]["command"], "/bin/echo");
    assert_eq!(saved["statusLine"]["refreshInterval"], 15);
    assert_eq!(fx.read(codex).unwrap(), original);
    let synced = screen();
    assert!(synced.lines().any(|l| l.contains("~/.claude") && l.contains("in sync")), "{synced}");
    fx.file(claude, old);
    let changed = screen();
    assert!(changed.lines().any(|l| l.contains("~/.claude") && l.contains("needs apply")), "{changed}");
    assert_eq!(fx.read(claude).unwrap(), old);
}

/// Codex keeps the adapter's path in its own configuration, so the path has
/// to outlive the `ways` that wrote it: the installed app's, wherever this
/// binary was built.
#[test]
fn a_codex_status_line_names_the_installed_adapter() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "targets:\n  - {path: ~/.codex, harness: codex}\nstatusline: /bin/echo\n");
    fx.file(".codex/config.toml", CODEX);
    let args = ["settings", "statusline", "--harness", "codex", "--commit"];
    let adapter = ".local/share/agent-ways/bin/agent-ways-codex";
    let (_, err, rc) = fx.run(&args);
    assert_ne!(rc, 0);
    assert!(err.contains(&fx.path(adapter).display().to_string()), "it names the adapter it misses: {err}");
    assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
    fx.file(adapter, "");
    let (_, err, rc) = fx.run(&args);
    assert_eq!(rc, 0, "{err}");
    let saved = fx.read(".codex/config.toml").unwrap();
    assert!(saved.contains(&format!("command = \"{}\"", fx.path(adapter).display())), "{saved}");
}

#[test]
fn status_line_review_respects_each_home_override_in_one_batch() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "\
targets:
  - {path: ~/.claude, harness: claude-code}
  - {path: ~/.claude lab, harness: claude-code, config: ~/lab.yaml}
statusline: /bin/echo
");
    fx.file("lab.yaml", "statusline: native\n");
    let old = r#"{"statusLine":{"type":"command","command":"old"},"theme":"dark"}"#;
    fx.file(".claude/settings.json", old);
    fx.file(".claude lab/settings.json", old);
    let screen = glyphs(&fx.snap("install", "end", "152x40", "16"));
    assert!(screen.contains("Saved renderer · native"), "{screen}");
    assert!(screen.lines().any(|l| l.contains("Shared path") && l.contains("/bin/echo")), "{screen}");
    fx.drive("install", "end S y up S y w a");
    let main: serde_json::Value = serde_json::from_str(&fx.read(".claude/settings.json").unwrap()).unwrap();
    let lab: serde_json::Value = serde_json::from_str(&fx.read(".claude lab/settings.json").unwrap()).unwrap();
    assert_eq!(main["statusLine"]["command"], "/bin/echo");
    assert_eq!(lab, serde_json::json!({"theme": "dark"}));
}

#[test]
fn a_change_applied_in_the_screens_writes_the_bytes_set_writes() {
    let (cli, tui) = (Fx::new(), Fx::new());
    for fx in [&cli, &tui] {
        fx.file(".config/agent-ways/config.yaml", USER);
    }
    // In the order review applies them: the tree's, which is the schema's.
    for (key, value) in [
        ("matching.parent_boost_floor", "0.25"),
        ("matching.near_miss_margin", "0.1"),
        ("gate.mode", "shadow"),
        ("ways.project.itops/incident", "false"),
    ] {
        let (_, err, code) = cli.run(&["settings", "set", key, value]);
        assert_eq!(code, 0, "set {key}: {err}");
    }
    // The same four changes in the screens: two on matching, applied as one
    // write, one on gate, one on ways, each tab reviewed and applied.
    let left = tui.drive(
        "matching",
        "/ text:near_miss enter down down enter e ctrl-u text:0.1 enter \
         / text:parent_boost enter down down enter e ctrl-u text:0.25 enter w a \
         3 down down enter down enter w a \
         / text:incident enter end enter enter w a",
    );
    assert_eq!(left, "nothing pending\n", "every change applied");
    for rel in [".config/agent-ways/config.yaml", ".config/agent-ways/agent.yaml", "proj/.agents/ways.yaml"] {
        let (a, b) = (cli.read(rel), tui.read(rel));
        assert!(a.is_some(), "{rel} was written by set");
        assert_eq!(b, a, "{rel}: the screens wrote other bytes than `ways settings set`");
    }
    assert!(tui.read(".config/agent-ways/config.yaml").unwrap().starts_with("# my settings, by hand\nsemantic_fire_probability: 0.5  # tuned\n"));
}

/// The multi picker, driven by keys through Enter and applied: the file
/// holds the list `ways settings set` writes.
#[test]
fn a_multi_pick_applied_in_the_screens_writes_the_list_set_writes() {
    let (cli, tui) = (Fx::new(), Fx::new());
    let (_, err, code) = cli.run(&["settings", "set", "ways.disabled_domains", "itops,softwaredev"]);
    assert_eq!(code, 0, "{err}");
    let left = tui.drive("ways", "down down down down down enter space down space enter w a");
    assert_eq!(left, "nothing pending\n");
    let written = tui.read(".config/agent-ways/config.yaml");
    assert_eq!(written, cli.read(".config/agent-ways/config.yaml"));
    assert!(written.unwrap().contains("itops"));
}

/// A project's own domain is offered by its layer and picked in the screens:
/// the file written holds it, as `set` writes it.
#[test]
fn the_project_s_own_domain_is_picked_into_disabled_domains() {
    let fx = Fx::new();
    fx.file("proj/.agents/ways/mine/mine.md", "---\ndescription: the mine way\nvocabulary: mine\n---\n");
    fx.file("proj/.agents/ways.yaml", "enabled: true\n");
    // itops, mine, softwaredev: the cursor on mine after one down.
    let left = fx.drive("ways", "down down down down down enter down space enter w a");
    assert_eq!(left, "nothing pending\n");
    let cli = Fx::new();
    cli.file("proj/.agents/ways/mine/mine.md", "---\ndescription: the mine way\nvocabulary: mine\n---\n");
    cli.file("proj/.agents/ways.yaml", "enabled: true\n");
    let (_, err, code) = cli.run(&["settings", "set", "ways.disabled_domains", "mine"]);
    assert_eq!(code, 0, "{err}");
    let written = fx.read(".config/agent-ways/config.yaml");
    assert_eq!(written, cli.read(".config/agent-ways/config.yaml"));
    assert!(written.unwrap().contains("mine"));
}

/// An attend user file with comments, which both writers must keep.
const ATTEND: &str = "# my attend settings\nengagement:\n  decay_per_minute: 0.1  # tuned\n";

#[test]
fn an_attend_change_applied_in_the_screens_writes_the_bytes_set_writes() {
    let (cli, tui) = (Fx::new(), Fx::new());
    for fx in [&cli, &tui] {
        fx.file(".config/attend/config.yaml", ATTEND);
    }
    for (key, value) in [
        ("attend.governor.base_cooldown", "30"),
        ("attend.engagement.decay_per_minute", "0.07"),
        ("attend.sensors.processes.enabled", "false"),
    ] {
        let (_, err, code) = cli.run(&["settings", "set", key, value]);
        assert_eq!(code, 0, "set {key}: {err}");
    }
    // The same three on attend's two tabs, each reviewed and applied:
    // processes is the sixth sensor, in name order.
    let left = tui.drive(
        "attend",
        "/ text:base_cool enter down down enter e ctrl-u text:30 enter \
         / text:decay_per enter down down enter e ctrl-u text:0.07 enter w a \
         6 down down down down down right down enter w a",
    );
    assert_eq!(left, "nothing pending\n", "every change applied");
    let rel = ".config/attend/config.yaml";
    assert_eq!(tui.read(rel), cli.read(rel), "the screens wrote other bytes than `ways settings set`");
    assert!(tui.read(rel).unwrap().starts_with("# my attend settings\nengagement:\n  decay_per_minute: 0.07  # tuned\n"));
    // The sensor's switch went to its own file, which both created alike.
    let sensor = ".config/attend/sensors/processes.yaml";
    assert_eq!(tui.read(sensor), cli.read(sensor), "the screens wrote other bytes than `ways settings set`");
    assert!(tui.read(sensor).unwrap().ends_with("\nenabled: false\n"));
    // attend runs on what the screens wrote.
    let (out, _, _) = tui.run(&["settings", "get", "attend.sensors.processes.enabled"]);
    assert_eq!(out, "false\n");
}

#[test]
fn an_unset_watch_list_shows_the_built_in_one_is_in_effect() {
    let fx = Fx::new();
    // processes, the sixth sensor, opened: its watch list is unset, so the
    // sensor's own applies.
    let open = "down down down down down right";
    let f = glyphs(&fx.snap("sensors", open, "100x30", "16"));
    let row = f.lines().find(|l| l.contains(" watch ")).unwrap_or_default();
    assert!(row.contains("(built-in)") && !row.contains("[]"), "{f}");
    // An explicit empty list in the user's file replaces it, and shows as one.
    fx.file(".config/attend/sensors/processes.yaml", "watch: []\n");
    let f = glyphs(&fx.snap("sensors", open, "100x30", "16"));
    assert!(f.lines().any(|l| l.contains(" watch ") && l.contains("[]")), "{f}");
}

#[test]
fn a_finding_in_an_attend_file_marks_its_row_on_attend_s_tab() {
    let fx = Fx::new();
    fx.file(".config/attend/config.yaml", "engagement:\n  burst_window: 900\n");
    fx.file(".config/attend/sensors/odd.yaml", "kind: crate\ncrate: nope\n");
    let f = glyphs(&fx.snap("attend", "down", "120x30", "16"));
    assert!(f.contains("▾ findings") && f.contains("[attend.engagement] engagement.burst_window: unknown"), "{f}");
    assert!(f.contains("ways settings fix attend.engagement"), "the finding row queues fix:\n{f}");
    assert!(!f.contains("odd"), "a sensor file's finding is on the sensors tab:\n{f}");
    let f = glyphs(&fx.snap("sensors", "down", "160x30", "16"));
    assert!(f.contains("▾ findings") && f.contains("[attend.sensors] odd.crate !") && f.contains("odd.crate: names no compiled sensor"), "{f}");
    // fix, queued from the finding row, repairs the user file.
    let left = fx.drive("attend", "down a enter y w a");
    assert_eq!(left, "nothing pending\n");
    assert_eq!(fx.read(".config/attend/config.yaml").as_deref(), Some(""));
}

#[test]
fn the_theme_choice_is_a_settings_key_written_as_set_writes_it() {
    let (cli, tui) = (Fx::new(), Fx::new());
    let (_, err, code) = cli.run(&["settings", "set", "theme.active", "nord"]);
    assert_eq!(code, 0, "{err}");
    // terminal, agent-ways, nord: the cursor's third row, made active.
    tui.drive("theme", "down down enter");
    assert_eq!(tui.read(".config/agent-ways/config.yaml"), cli.read(".config/agent-ways/config.yaml"));
    assert!(!tui.path(".config/agent-ways/themes/active").exists(), "no provisional choice file");
    let (out, _, _) = tui.run(&["settings", "get", "theme.active"]);
    assert_eq!(out, "nord\n");
    // The screens open on the choice the key holds.
    let f = glyphs(&tui.snap("theme", "", "100x12", "16"));
    assert!(f.lines().any(|l| l.contains("● nord")), "{f}");
}

#[test]
fn the_old_active_theme_file_is_not_read() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/themes/active", "dracula\n");
    let f = glyphs(&fx.snap("theme", "", "100x12", "16"));
    assert!(f.lines().any(|l| l.contains("● terminal")) && !f.lines().any(|l| l.contains("● dracula")), "{f}");
}

// ── copy, rename and delete: the screens and the CLI (#851) ─────

const THEMES: &str = ".config/agent-ways/themes";

#[test]
fn the_cli_copies_a_bundled_theme_as_the_screens_do() {
    let (cli, tui) = (Fx::new(), Fx::new());
    let (out, err, code) = cli.run(&["settings", "theme", "copy", "nord", "arctic"]);
    assert_eq!((code, out.as_str()), (0, "copied nord to arctic\n~/.config/agent-ways/themes/arctic.theme\n"), "{err}");
    // terminal, agent-ways, nord: the copy action on the third row, named.
    let f = glyphs(&tui.snap("theme", "down down a down enter text:arctic enter", "100x30", "16"));
    assert!(f.contains("┌ edit arctic ") && f.contains("copied nord to arctic; editing it"), "the copy opens in the editor:\n{f}");
    let file = format!("{THEMES}/arctic.theme");
    assert!(cli.read(&file).unwrap().contains("THEME_NAME=\"arctic\""));
    assert_eq!(cli.read(&file), tui.read(&file), "both ways in write the same file");
}

#[test]
fn the_cli_renames_the_active_theme_and_the_choice_follows() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "dracula", "night"]).2, 0);
    assert_eq!(fx.run(&["settings", "set", "theme.active", "night"]).2, 0);
    let (out, err, code) = fx.run(&["settings", "theme", "rename", "night", "vampire", "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["action"].as_str(), v["from"].as_str(), v["to"].as_str()), (Some("rename"), Some("night"), Some("vampire")));
    assert_eq!((v["active"].as_str(), v["active_moved"].as_bool()), (Some("vampire"), Some(true)));
    assert!(v["file"].as_str().unwrap().ends_with("/.config/agent-ways/themes/vampire.theme"), "{v}");
    assert!(fx.read(&format!("{THEMES}/night.theme")).is_none());
    assert!(fx.read(&format!("{THEMES}/vampire.theme")).unwrap().contains("THEME_NAME=\"vampire\""));
    assert_eq!(fx.run(&["settings", "get", "theme.active"]).0, "vampire\n");
    // A rename of a theme that is not active leaves the choice alone.
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "spare"]).2, 0);
    let (out, _, _) = fx.run(&["settings", "theme", "rename", "spare", "extra", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["active"].as_str(), v["active_moved"].as_bool()), (Some("vampire"), Some(false)));
}

#[test]
fn deleting_the_active_theme_falls_back_to_terminal_and_says_so() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    assert_eq!(fx.run(&["settings", "set", "theme.active", "mine"]).2, 0);
    let (out, err, code) = fx.run(&["settings", "theme", "delete", "mine"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "deleted mine; it was the active theme, so terminal is active now\n~/.config/agent-ways/themes/mine.theme\n");
    assert_eq!(fx.run(&["settings", "get", "theme.active"]).0, "terminal\n");
    // The screens: y/n first, then the same fallback. The cursor opens on
    // mine, the active theme; its menu is new, copy, rename, delete.
    let tui = Fx::new();
    assert_eq!(tui.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    assert_eq!(tui.run(&["settings", "set", "theme.active", "mine"]).2, 0);
    let ask = glyphs(&tui.snap("theme", "a down down down enter", "100x30", "16"));
    assert!(ask.contains("delete theme mine?"), "{ask}");
    let f = glyphs(&tui.snap("theme", "a down down down enter y", "200x30", "16"));
    assert!(f.contains("it was the active theme, so terminal is active now"), "{f}");
    assert!(tui.read(&format!("{THEMES}/mine.theme")).is_none());
    assert_eq!(tui.run(&["settings", "get", "theme.active"]).0, "terminal\n");
}

#[test]
fn the_cli_refuses_bundled_taken_bad_and_missing_names() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    let cases: &[(&[&str], i32, &str)] = &[
        (&["delete", "nord"], 3, "nord is a bundled theme, which is never deleted; copy it to change it"),
        (&["rename", "terminal", "plain"], 3, "terminal is a bundled theme, which is never renamed; copy it to change it"),
        (&["copy", "nord", "dracula"], 3, "`dracula` is taken by a bundled theme"),
        (&["rename", "mine", "nord"], 3, "`nord` is taken by a bundled theme"),
        (&["copy", "dracula", "mine"], 3, "`mine` is taken by a user theme"),
        (&["copy", "nord", "../evil"], 3, "`../evil`: a theme name has no path separator"),
        (&["copy", "nord", ""], 3, "a theme name cannot be empty"),
        (&["copy", "nord", "Loud"], 3, "`Loud`: a theme name is lowercase letters, digits and -"),
        (&["delete", "gone"], 2, "no theme named `gone`; `ways settings theme list` names the themes"),
        (&["copy", "nord", "--", "-x"], 3, "`-x`: a theme name does not start with -"),
        (&["copy", "nord", "con"], 3, "`con`: a theme name is not one Windows reserves (con, prn, aux, nul, com1-9, lpt1-9)"),
        (&["copy", "nord", "lpt1"], 3, "`lpt1`: a theme name is not one Windows reserves (con, prn, aux, nul, com1-9, lpt1-9)"),
    ];
    for (args, want, msg) in cases {
        let mut a = vec!["settings", "theme"];
        a.extend_from_slice(args);
        let (out, err, code) = fx.run(&a);
        assert_eq!((code, err.as_str(), out.as_str()), (*want, format!("ways settings: {msg}\n").as_str(), ""), "{args:?}");
    }
    let mut files: Vec<_> = std::fs::read_dir(fx.path(THEMES)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["mine.theme"], "nothing else was written or removed");
}

#[test]
fn export_prints_the_roles_or_a_claude_code_theme_of_the_active_theme() {
    let fx = Fx::new();
    let (out, err, code) = fx.run(&["settings", "theme", "export", "--claude-code"]);
    assert_eq!((code, err.as_str(), out.as_str()), (3, "ways settings: terminal is the terminal's own colours; it has nothing to export\n", ""));
    assert_eq!(fx.run(&["settings", "set", "theme.active", "miami-nights"]).2, 0);
    let (out, err, code) = fx.run(&["settings", "theme", "export", "--claude-code"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((v["name"].as_str(), v["base"].as_str()), (Some("Miami Nights"), Some("dark")));
    let o = v["overrides"].as_object().unwrap();
    assert!(o.values().all(|c| c.as_str().is_some_and(|c| c.len() == 7 && c.starts_with('#'))), "{o:?}");
    assert_eq!(o["text"], "#f4eaff");
    let nord = fx.run(&["settings", "theme", "export", "nord", "--roles"]).0;
    let roles: serde_json::Value = serde_json::from_str(&nord).unwrap();
    assert_eq!((roles["name"].as_str(), roles["roles"]["bg"].as_str()), (Some("nord"), Some("#2e3440")));
    assert!(roles["roles"]["badge.fg"].is_string() && roles["gradient"].is_null(), "{roles}");
    // A user theme's pin wins over the mapping.
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "pinned"]).2, 0);
    let file = format!("{THEMES}/pinned.theme");
    fx.file(&file, &format!("{}\n[target.claude-code]\nclaude=\"#123456\"\n", fx.read(&file).unwrap()));
    let (out, err, code) = fx.run(&["settings", "theme", "export", "pinned", "--claude-code"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(serde_json::from_str::<serde_json::Value>(&out).unwrap()["overrides"]["claude"], "#123456");
    let (_, err, code) = fx.run(&["settings", "theme", "export", "gone", "--roles"]);
    assert_eq!((code, err.as_str()), (2, "ways settings: no theme `gone`; `ways settings theme list` names the themes\n"));
}

#[test]
fn export_mod_prints_what_the_theme_mod_reads_on_one_line() {
    let fx = Fx::new();
    let one = |args: &[&str]| {
        let (out, err, code) = fx.run(args);
        assert_eq!(code, 0, "{err}");
        assert_eq!(out.lines().count(), 1, "{out}");
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    let v = one(&["settings", "theme", "export", "--mod"]);
    assert_eq!((v["theme"].as_str(), v["kind"].as_str()), (Some("terminal"), Some("dark")));
    assert!(v["roles"].is_null() && v["gradient"].is_null() && v["words"].is_null(), "nothing sets words: {v}");
    assert_eq!(v["render"]["prompt_box"], "frame", "terminal has no gradient");
    let keys: Vec<&str> = v["render"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["rail", "tables", "shimmer", "charts", "markdown", "icons", "frames", "prompt_box", "copy", "copy_style", "paths"]);
    assert_eq!(v["render"]["paths"], "wrap");
    assert_eq!(v["render"]["copy_style"], "verbose");
    assert_eq!(fx.run(&["settings", "set", "theme.active", "miami-nights"]).2, 0);
    let v = one(&["settings", "theme", "export", "--mod"]);
    assert_eq!(v["theme"], "miami-nights");
    assert_eq!(v["render"]["prompt_box"], "gradient");
    assert_eq!(v["words"]["done"][0], "Cruised");
    assert_eq!(v["roles"].as_object().unwrap().len(), 14);
    // The settings reach the export: a word list, a render switch.
    assert_eq!(fx.run(&["settings", "set", "mods.ways-theme.spinner_words", "Sailing, Docking"]).2, 0);
    assert_eq!(fx.run(&["settings", "set", "mods.ways-theme.rail", "false"]).2, 0);
    assert_eq!(fx.run(&["settings", "set", "mods.ways-theme.copy", "false"]).2, 0);
    let v = one(&["settings", "theme", "export", "nord", "--mod"]);
    assert_eq!(v["words"], serde_json::json!({ "spinner": ["Sailing", "Docking"], "done": [] }));
    assert_eq!((v["render"]["rail"].as_bool(), v["render"]["prompt_box"].as_str(), v["render"]["copy"].as_bool()), (Some(false), Some("frame"), Some(false)));
    assert_eq!(fx.run(&["settings", "set", "theme.active", "terminal"]).2, 0);
    let v = one(&["settings", "theme", "export", "--mod"]);
    assert_eq!(v["words"], serde_json::json!({ "spinner": ["Sailing", "Docking"], "done": [] }), "terminal takes the settings' words");
    let (_, err, code) = fx.run(&["settings", "theme", "export", "gone", "--mod"]);
    assert_eq!((code, err.as_str()), (2, "ways settings: no theme `gone`; `ways settings theme list` names the themes\n"));
}

#[test]
fn a_file_that_is_no_loaded_theme_is_never_overwritten() {
    let fx = Fx::new();
    fx.file(&format!("{THEMES}/precious.theme"), "not a theme\n");
    let (out, err, code) = fx.run(&["settings", "theme", "copy", "nord", "precious"]);
    assert_eq!((code, err.as_str(), out.as_str()), (3, "ways settings: `precious` is taken by a file that holds no theme of that name\n", ""));
    assert_eq!(fx.read(&format!("{THEMES}/precious.theme")).as_deref(), Some("not a theme\n"));
    // The screens refuse it the same way and keep the prompt open.
    let f = glyphs(&fx.snap("theme", "down down a down enter text:precious enter", "200x30", "16"));
    assert!(f.contains("rejected: `precious` is taken by a file that holds no theme of that name"), "{f}");
    assert_eq!(fx.read(&format!("{THEMES}/precious.theme")).as_deref(), Some("not a theme\n"));
}

#[test]
fn rename_and_delete_follow_the_file_a_theme_was_read_from() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "bar"]).2, 0);
    let text = fx.read(&format!("{THEMES}/bar.theme")).unwrap();
    std::fs::remove_file(fx.path(&format!("{THEMES}/bar.theme"))).unwrap();
    fx.file(&format!("{THEMES}/foo.theme"), &text);
    assert_eq!(fx.run(&["settings", "set", "theme.active", "bar"]).2, 0);
    let (_, err, code) = fx.run(&["settings", "theme", "rename", "bar", "baz"]);
    assert_eq!(code, 0, "{err}");
    let mut files: Vec<_> = std::fs::read_dir(fx.path(THEMES)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["baz.theme"], "foo.theme, where bar lived, is gone");
    assert_eq!(fx.run(&["settings", "get", "theme.active"]).0, "baz\n");
    // Delete, the same way round.
    fx.file(&format!("{THEMES}/foo.theme"), &text);
    let (out, err, code) = fx.run(&["settings", "theme", "delete", "bar"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "deleted bar\n~/.config/agent-ways/themes/foo.theme\n");
    assert!(fx.read(&format!("{THEMES}/foo.theme")).is_none());
}

/// The descriptor's fields, in order (ADR-516 §1).
const DESCRIPTOR: [&str; 10] = ["family", "name", "kind", "origin", "path", "overrides", "source", "version", "state", "detail"];

/// The keys of a JSON object, in order.
fn keys(v: &serde_json::Value) -> Vec<&str> {
    v.as_object().unwrap().keys().map(String::as_str).collect()
}

#[test]
fn the_cli_lists_the_themes_with_their_origin_and_state() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    assert_eq!(fx.run(&["settings", "set", "theme.active", "mine"]).2, 0);
    let text = fx.read(&format!("{THEMES}/mine.theme")).unwrap();
    fx.file(&format!("{THEMES}/nord.theme"), &text.replacen("THEME_NAME=\"mine\"", "THEME_NAME=\"nord\"", 1));
    fx.file(&format!("{THEMES}/broken.theme"), "not a theme\n");
    let (out, _, code) = fx.run(&["settings", "theme", "list"]);
    assert_eq!(code, 0);
    let words = |name: &str| out.lines().find(|l| l.starts_with(&format!("{name} "))).map(|l| l.split_whitespace().take(5).collect::<Vec<_>>());
    assert_eq!(words("terminal"), Some(vec!["terminal", "builtin", "inactive"]));
    assert_eq!(words("mine"), Some(vec!["mine", "user", "active"]));
    assert_eq!(words("nord"), Some(vec!["nord", "builtin", "·", "user", "replaces"]));
    assert_eq!(words("broken").map(|w| w[..3].to_vec()), Some(vec!["broken", "user", "invalid"]));
    let (out, _, _) = fx.run(&["settings", "theme", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let find = |n: &str| v.as_array().unwrap().iter().find(|t| t["name"] == n).unwrap_or_else(|| panic!("no {n}: {v}")).clone();
    let mine = find("mine");
    assert_eq!(keys(&mine), [&DESCRIPTOR[..], &["label"]].concat(), "the descriptor, then the label");
    assert_eq!((mine["origin"].as_str(), mine["state"].as_str()), (Some("user"), Some("active")));
    assert!(mine["path"].as_str().unwrap().ends_with("/themes/mine.theme"));
    let nord = find("nord");
    assert_eq!((nord["origin"].as_str(), nord["path"].is_null(), nord["label"].as_str()), (Some("builtin"), true, Some("mine")), "the label is the user file's");
    assert_eq!((nord["overrides"][0]["origin"].as_str(), nord["overrides"][0]["how"].as_str()), (Some("user"), Some("replaces")));
    assert!(nord["overrides"][0]["path"].as_str().unwrap().ends_with("/themes/nord.theme"));
    let broken = find("broken");
    assert_eq!((broken["state"].as_str(), broken["label"].is_null()), (Some("invalid"), true));
    assert!(broken["detail"].as_str().is_some_and(|d| !d.is_empty()), "{broken}");
    // `source` is the descriptor's, null for a theme; `file` and `active`
    // are gone.
    assert!(mine["source"].is_null() && mine.get("file").is_none() && mine.get("active").is_none(), "{mine}");
}

#[test]
fn a_rejected_user_theme_file_named_for_a_bundled_theme_folds_into_it() {
    let fx = Fx::new();
    fx.file(&format!("{THEMES}/nord.theme"), "not a theme\n");
    fx.file(&format!("{THEMES}/broken.theme"), "not a theme\n");
    let (out, _, _) = fx.run(&["settings", "theme", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let named = |n: &str| v.as_array().unwrap().iter().filter(|t| t["name"] == n).cloned().collect::<Vec<_>>();
    let nord = named("nord");
    assert_eq!(nord.len(), 1, "{v}");
    assert_eq!((nord[0]["origin"].as_str(), nord[0]["state"].as_str()), (Some("builtin"), Some("inactive")));
    let detail = nord[0]["detail"].as_str().unwrap();
    assert!(detail.starts_with("user file nord.theme does not load: ") && detail.ends_with("; the bundled theme is in effect"), "{detail}");
    let broken = named("broken");
    assert_eq!((broken.len(), broken[0]["origin"].as_str(), broken[0]["state"].as_str()), (1, Some("user"), Some("invalid")));
}

#[test]
fn settings_items_text_shows_the_overrides_and_the_highest_file() {
    let fx = Fx::new();
    fx.file(".config/attend/sensors/git.yaml", "interval: 90\n");
    let (out, err, code) = fx.run(&["settings", "items", "sensor"]);
    assert_eq!(code, 0, "{err}");
    let line = out.lines().find(|l| l.split_whitespace().nth(1) == Some("git")).unwrap();
    assert!(line.contains("builtin · user extends"), "{line}");
    assert!(line.ends_with("~/.config/attend/sensors/git.yaml"), "{line}");
}

#[test]
fn settings_items_lists_every_family_with_the_descriptor_first() {
    let fx = Fx::new();
    assert_eq!(fx.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    let (out, err, code) = fx.run(&["settings", "items", "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let all = v.as_array().unwrap();
    for f in ["theme", "mod", "sensor", "way", "profile"] {
        assert!(all.iter().any(|i| i["family"] == f), "no {f} in {v}");
    }
    for i in all {
        assert_eq!(&keys(i)[..DESCRIPTOR.len()], DESCRIPTOR, "{i}");
    }
    let mine = all.iter().find(|i| i["family"] == "theme" && i["name"] == "mine").unwrap();
    assert_eq!(mine["origin"].as_str(), Some("user"));
    let git = all.iter().find(|i| i["family"] == "sensor" && i["name"] == "git").unwrap();
    assert_eq!((git["kind"].as_str(), git["origin"].as_str()), (Some("crate"), Some("builtin")));
    assert_eq!(&keys(git)[DESCRIPTOR.len()..], ["description", "interval", "min_interval", "threshold", "lane"]);
    let attend = all.iter().find(|i| i["family"] == "mod" && i["name"] == "attend").unwrap();
    assert_eq!((attend["kind"].as_str(), attend["source"].as_str()), (Some("plugin"), Some("attend@agent-ways")));
    assert_eq!(&keys(attend)[DESCRIPTOR.len()..], ["wanted", "targets"]);
    let haiku = all.iter().find(|i| i["family"] == "profile" && i["name"] == "anthropic").unwrap();
    assert_eq!((haiku["kind"].as_str(), haiku["origin"].as_str()), (Some("anthropic"), Some("builtin")));
    // One family, and the text form: family, name, origin, kind, state, path.
    let (out, _, _) = fx.run(&["settings", "items", "theme", "--json"]);
    let themes: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(themes.as_array().unwrap().iter().all(|i| i["family"] == "theme"));
    let (out, _, _) = fx.run(&["settings", "items", "theme"]);
    let line = out.lines().find(|l| l.split_whitespace().nth(1) == Some("mine")).unwrap();
    let w: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(&w[..5], ["theme", "mine", "user", "-", "inactive"]);
    assert_eq!(w[5], "~/.config/agent-ways/themes/mine.theme");
    let (_, err, code) = fx.run(&["settings", "items", "nope"]);
    assert_eq!((code, err.as_str()), (2, "ways settings: no family `nope`; the families are theme, mod, sensor, way, profile\n"));
}

// ── a broken file fails closed and takes no write ──────────────

const BROKEN: &str = "near_miss_margin: 0.2\nmatching: [unclosed\n";

#[test]
fn a_file_that_does_not_parse_shows_its_finding_and_takes_no_write() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", BROKEN);
    let f = glyphs(&fx.snap("matching", "down", "100x30", "16"));
    for want in ["▾ findings", "does not parse", "the whole", "~/.config/agent-ways/config.yaml:3"] {
        assert!(f.contains(want), "{want} missing:\n{f}");
    }
    // Editing a value that file holds is refused, and says why.
    let f = glyphs(&fx.snap("matching", "/ text:near_miss enter end enter e", "200x30", "16"));
    assert!(f.contains("locked: ~/.config/agent-ways/config.yaml does not parse"), "{f}");
    let f = glyphs(&fx.snap("matching", "/ text:near_miss enter end enter enter", "200x30", "16"));
    assert!(f.contains("locked:"), "Enter on a locked number refuses too:\n{f}");
    // A bool in the same file: Enter would toggle it; it is locked instead.
    let f = glyphs(&fx.snap("install", "/ text:secret_path enter end enter enter", "200x30", "16"));
    assert!(f.contains("locked:"), "{f}");
    // Review and apply have nothing to write; the theme choice, which lives
    // in the same file, is refused with the writer's reason.
    let left = fx.drive("matching", "/ text:near_miss enter down enter e text:9 enter w a");
    assert_eq!(left, "nothing pending\n");
    let f = glyphs(&fx.snap("theme", "down down enter", "200x30", "16"));
    assert!(f.contains("rejected: ~/.config/agent-ways/config.yaml does not parse, so it fails closed and takes no write"), "{f}");
    assert_eq!(fx.read(".config/agent-ways/config.yaml").as_deref(), Some(BROKEN), "the broken file is untouched");
}

#[test]
fn a_finding_in_one_section_marks_its_row_and_offers_fix() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "near_miss_margin: 7\n");
    let f = glyphs(&fx.snap("matching", "down", "100x30", "16"));
    assert!(f.contains("▾ findings") && f.contains("[matching] near_miss_margin: 7 is outside"), "{f}");
    assert!(f.lines().any(|l| l.contains("near_miss_margin") && l.contains(" !")), "the row is marked:\n{f}");
    // The finding row's action queues `ways settings fix matching`, which
    // review applies; the file then lints clean.
    let left = fx.drive("matching", "down a enter y w a");
    assert_eq!(left, "nothing pending\n");
    let (_, err, code) = fx.run(&["settings", "lint"]);
    assert_eq!(code, 0, "{err}");
}

// ── the CLI around the screens ─────────────────────────────────

#[test]
fn bare_settings_in_a_pipe_prints_list_and_a_tab_needs_a_terminal() {
    let fx = Fx::new();
    let (bare, _, code) = fx.run(&["settings"]);
    let (list, _, _) = fx.run(&["settings", "list"]);
    assert_eq!((code, &bare), (0, &list));
    let (_, err, code) = fx.run(&["settings", "gate"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("need a terminal"), "{err}");
    let (_, err, code) = fx.run(&["settings", "nope", "--snap", "80x25"]);
    assert_eq!(code, 2);
    assert!(err.contains("invalid value 'nope'") && err.contains("[possible values: ways, matching, gate, install, attend, sensors, mod, theme]"), "{err}");
}

#[test]
fn the_help_overlay_shows_the_text_settings_help_prints() {
    let fx = Fx::new();
    for tab in ["ways", "matching", "gate", "install", "attend", "sensors", "mod", "theme"] {
        let (help, _, code) = fx.run(&["settings", "help", tab]);
        assert_eq!(code, 0);
        let f = glyphs(&fx.snap(tab, "?", "160x120", "16"));
        assert!(f.contains(&format!("help: {tab}")), "{f}");
        for line in help.lines().filter(|l| !l.trim().is_empty()) {
            assert!(f.contains(line.trim_end()), "{tab}: `{line}` is not in the overlay:\n{f}");
        }
    }
}

/// The review names, before anything is written, the agents an option of
/// attend reaches and the values under former names the write takes out: one
/// of them can be another agent's, and listening can start billed turns.
#[test]
fn the_review_names_the_agents_a_write_reaches_and_what_it_removes() {
    let fx = Fx::new();
    let targets = "targets:\n  - path: ~/.claude\n    harness: claude-code\n  - path: ~/.codex\n    harness: codex\n";
    let held = "harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: dormant\n";
    fx.file(".config/agent-ways/config.yaml", targets);
    fx.file("proj/.agents/ways.yaml", held);
    let words = |s: String| s.split(['│', '\n']).map(str::trim).collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
    // The cursor opens on the group, and then on the option itself.
    for keys in ["down down enter up enter w", "down down enter up enter w down down"] {
        let f = words(glyphs(&fx.snap("attend", keys, "160x40", "16")));
        assert!(f.contains("dormant → active"), "{keys}: {f}");
        assert!(f.contains("reaches Claude Code and Codex"), "{keys}: {f}");
        assert!(f.contains("removes harnesses.codex.extensions.attend.listening: dormant (Codex)"), "{keys}: {f}");
    }
    assert_eq!(fx.read("proj/.agents/ways.yaml").as_deref(), Some(held), "a review writes nothing");
    // An option only one agent acts on says so.
    let f = words(glyphs(&fx.snap("attend", "down down down down enter down enter w", "160x40", "16")));
    assert!(f.contains("reaches Claude Code ") && !f.contains("and Codex") && !f.contains("removes"), "{f}");
}

// ── rows keep their place; commands report what they printed ──

/// The tree pane of a frame: the left half of each row, values included.
fn tree_pane(frame: &str) -> Vec<String> {
    glyphs(frame).lines().skip(2).map(|l| l.chars().take(56).collect()).collect()
}

#[test]
fn setting_a_way_toggle_keeps_every_row_in_place() {
    let fx = Fx::new();
    // Open project, itops and softwaredev; the cursor on softwaredev. Under
    // project, the shipped ways follow this project's section.
    let keys = "end right down down down down right down down right";
    let before = fx.snap("ways", keys, "100x30", "16");
    let (_, err, code) = fx.run(&["settings", "set", "ways.project.softwaredev/code/testing", "false"]);
    assert_eq!(code, 0, "{err}");
    let after = fx.snap("ways", keys, "100x30", "16");
    assert_eq!(tree_pane(&after), tree_pane(&before), "a toggle a file names takes the same place as one it does not");
    assert!(tree_pane(&after).iter().any(|l| l.contains('▌') && l.contains("softwaredev")), "{}", glyphs(&after));
}

#[test]
fn after_an_apply_the_cursor_is_on_the_same_key() {
    let fx = Fx::new();
    // Toggle softwaredev/code/testing, apply; the reload puts the toggle in
    // the project file, and the cursor stays on it.
    let f = glyphs(&fx.snap("ways", "end right down down down down right down down right down right down enter w a", "100x30", "16"));
    let cursor = tree_pane(&f).into_iter().find(|l| l.contains('▌')).unwrap_or_default();
    assert!(cursor.contains("testing") && cursor.contains("false"), "the cursor moved off its key:
{f}");
    let pane = tree_pane(&f).join("
");
    assert!(pane.find("itops").unwrap() < pane.find("softwaredev").unwrap(), "{pane}");
    assert_eq!(fx.read("proj/.agents/ways.yaml").as_deref().map(|t| t.contains("softwaredev/code/testing: false")), Some(true));
}

#[test]
fn a_failed_command_reports_its_stdout_when_stderr_is_empty() {
    let fx = Fx::new();
    // A stand-in for the binary that prints its refusal on stdout and fails,
    // as `ways agent key add` does when a check is not confirmed.
    let runner = fx.path("runner.sh");
    std::fs::write(&runner, "#!/bin/sh
echo 'check: the key was not confirmed'
exit 1
").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::PermissionsExt::set_mode(&mut std::fs::metadata(&runner).unwrap().permissions(), 0o755);
    #[cfg(unix)]
    std::fs::set_permissions(&runner, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    // install: choose the detected home, confirm, review,
    // apply. (Plan only reads: it runs at once and is never queued.)
    let (out, err, code) = fx.run_with(
        &["settings", "install", "--depth", "16", "--snap", "240x30", "--keys", "down i y w a"],
        &[("WAYS_SETTINGS_RUNNER", &runner)],
    );
    assert_eq!(code, 0, "{err}");
    let f = glyphs(&out);
    assert!(f.contains("exit 1: check: the key was not confirmed"), "{f}");
    assert!(f.contains("The command may have done part of its work and the tree is read again"), "{f}");
}

#[test]
fn a_key_script_scrolls_a_response_as_the_terminal_would() {
    // A check that prints more than the modal holds. A headless run draws
    // before each key, as the terminal does, so End stops at the last page
    // and one Up after it moves the view.
    let fx = Fx::new();
    fx.file(".config/agent-ways/keys/anthropic", "sk-ant-fixture");
    let lines: String = (1..=40).map(|i| format!("echo 'line {i}'\n")).collect();
    fx.file("runner.sh", &format!("#!/bin/sh\n{lines}"));
    executable(&fx.path("runner.sh"));
    let runner = fx.path("runner.sh");
    let env = [("WAYS_SETTINGS_RUNNER", runner.as_path())];
    let check = "/ text:keys.anthropic enter end enter a down down enter";
    let end = glyphs(&fx.snap_with("gate", &format!("{check} end"), "100x30", "16", &env));
    let up = glyphs(&fx.snap_with("gate", &format!("{check} end up"), "100x30", "16", &env));
    assert!(end.contains("exit 0") && end.contains("line 40"), "End reaches the last line:\n{end}");
    assert!(!up.contains("exit 0") && up.contains("line 40"), "one Up after End moves off it at once:\n{up}");
    assert_ne!(end, up);
}

#[test]
fn keys_may_come_before_the_other_flags() {
    let fx = Fx::new();
    let (out, err, code) = fx.run(&["settings", "matching", "--keys", "down", "--snap", "80x12", "--depth", "16"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("agent-tui frame 80x12"), "{out}");
}

#[test]
fn a_key_script_cannot_type_a_secret() {
    let fx = Fx::new();
    let (_, err, code) = fx.run(&["settings", "gate", "--keys", "/ text:keys.anthropic enter end enter enter text:sk-123", "--snap", "80x12"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("--keys cannot type into a masked entry"), "{err}");
}

// ── golden frames ──────────────────────────────────────────────

/// Each settings tab in browse, edit and review, at 100x30 in the 16-colour
/// default, attend's two tabs among them; the theme tab's edit is its slot editor and its review is the
/// exit guard listing its unsaved edits. Then the minimum size, a chosen
/// theme in truecolor, and a broken file.
#[test]
fn golden_frames() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "# by hand\nnear_miss_margin: 0.1\n");
    let mut g = goldens();
    let shots: &[(&str, &str, &str, &str)] = &[
        ("ways-browse", "ways", "down down down down down down down down right", "100x30"),
        ("ways-edit", "ways", "down down down e", "100x30"),
        ("ways-review", "ways", "down enter / text:incident enter end enter enter w", "100x30"),
        ("matching-browse", "matching", "", "100x30"),
        ("matching-edit", "matching", "down down e ctrl-u text:0.2", "100x30"),
        ("matching-review", "matching", "down e ctrl-u text:0.4 enter down down down down e ctrl-u text:0.2 enter w", "100x30"),
        ("gate-browse", "gate", "down down down down right down right", "100x30"),
        ("gate-edit", "gate", "down e text:anthropic", "100x30"),
        ("install-browse", "install", "", "100x30"),
        ("install-edit", "install", "down down down e", "100x30"),
        ("install-review", "install", "down down down enter a down enter y w", "100x30"),
        ("theme-browse", "theme", "down down", "100x30"),
        ("theme-edit", "theme", "down down e text:mine enter down down down down down down down down enter", "100x30"),
        ("theme-review", "theme", "down down e text:mine enter q", "100x30"),
        ("matching-80x25", "matching", "down down", "80x25"),
        ("attend-browse", "attend", "left down down down down right", "100x30"),
        ("attend-edit", "attend", "left down down down down right down down e ctrl-u text:900", "100x30"),
        ("attend-review", "attend", "left down down right down e ctrl-u text:30 enter w", "100x30"),
        // The sensors in name order: git the fourth, processes the sixth.
        ("sensors-browse", "sensors", "down down down down down right", "100x30"),
        ("sensors-edit", "sensors", "down down down right down down e ctrl-u text:45", "100x30"),
        ("sensors-review", "sensors", "down down down down down right down enter w", "100x30"),
    ];
    for (name, tab, keys, size) in shots {
        g.check_text(name, &fx.snap(tab, keys, size, "16"));
    }
    // A stored anthropic key, so its menu has rotate and remove: remove is
    // queued and confirmed. Its check only reads and runs at once; the shots
    // that pick it below run a stand-in, never the real check.
    let keyed = Fx::new();
    keyed.file(".config/agent-ways/config.yaml", "# by hand\nnear_miss_margin: 0.1\n");
    keyed.file(".config/agent-ways/keys/anthropic", "sk-ant-golden-frame-fixture");
    g.check_text("gate-review", &keyed.snap("gate", "down down enter down enter / text:keys.anthropic enter end enter a down enter y w", "100x30", "16"));
    // The picker over a fixed choice, the mode, and over the engine, whose
    // choices are the shipped profiles and one of the user's own.
    g.check_text("gate-pick-mode", &fx.snap("gate", "down down enter down", "100x30", "16"));
    let mine = Fx::new();
    mine.file(".config/agent-ways/agent.yaml", "engine: mine\nprofiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n");
    g.check_text("gate-pick-engine", &mine.snap("gate", "down enter", "100x30", "16"));
    // The judge section (ADR-708 §7, §8): claude-code named with neither the
    // ways-judge mod nor a key, so it reads degraded with the fix; two live
    // sessions, one judging inside Claude Code and one left with no engine,
    // whose reason names the remedy: it holds no resolution file and is
    // resolved as the gate resolves it. A record's process is this test's own,
    // or its parent's, so both are alive.
    let judged = Fx::new();
    judged.file(".config/agent-ways/agent.yaml", "engine: claude-code\n");
    judged.live_session(std::process::id(), "3f6c2a91-4b7e-4d10-9c55-2e8b7a1d0f42", Some(r#"{"engine":"claude-code","reason":"explicit","provider":"claude-code"}"#));
    judged.live_session(std::os::unix::process::parent_id(), "cccccccc-0000-4000-8000-000000000003", None);
    for (size, name) in [("100x30", "gate-judge"), ("80x25", "gate-judge-80x25")] {
        g.check_text(name, &judged.snap("gate", "end", size, "16"));
    }
    g.check_text("gate-judge-readiness", &judged.snap("gate", "end up up up up", "100x30", "16"));
    // The profile's model, a picker once `ways agent models` has cached the
    // provider's list (#795): the tuned model first, an older list as good.
    let cached = Fx::new();
    let models = ["claude-sonnet-5-5", "claude-opus-4-5", "claude-haiku-5-5", "claude-haiku-5-5-20260101"];
    let list: Vec<String> = models.iter().map(|m| format!("{{\"id\":\"{m}\",\"name\":\"{m}\",\"input_per_mtok\":null,\"output_per_mtok\":null}}")).collect();
    cached.file(".cache/agent-ways/agent/models-anthropic.json", &format!("{{\"provider\":\"anthropic\",\"fetched_at\":1700000000,\"models\":[{}]}}\n", list.join(",")));
    let pick = "down down down down right down right down down enter down";
    g.check_text("gate-pick-model", &cached.snap("gate", pick, "100x30", "16"));
    g.check_text("gate-pick-model-80x25", &cached.snap("gate", pick, "80x25", "16"));
    // The multi picker, over the domains the ways roots hold: one is
    // switched off with Space and the cursor rests on the next.
    let domains = "down down down down down enter space down";
    g.check_text("ways-pick-domains", &fx.snap("ways", domains, "100x30", "16"));
    g.check_text("ways-pick-domains-80x25", &fx.snap("ways", domains, "80x25", "16"));
    // The named-item flow on a user theme, the active one (#851): its menu,
    // a copy's name prompt with a refused name, and the delete y/n.
    let user = Fx::new();
    assert_eq!(user.run(&["settings", "theme", "copy", "nord", "mine"]).2, 0);
    assert_eq!(user.run(&["settings", "set", "theme.active", "mine"]).2, 0);
    g.check_text("theme-menu-user", &user.snap("theme", "a", "100x30", "16"));
    g.check_text("theme-copy-taken", &user.snap("theme", "a down enter text:nord enter", "100x30", "16"));
    for size in ["100x30", "80x25"] {
        g.check_text(&format!("theme-delete-{size}"), &user.snap("theme", "a down down down enter", size, "16"));
    }
    // A chosen theme at truecolor: its roles, and the editor's swatches.
    g.check_text("theme-nord-truecolor", &fx.snap("theme", "down down enter 1", "100x30", "truecolor"));
    // A project way with a macro: its switch above, what it is below.
    let way = Fx::new();
    way.file("proj/.agents/ways/api/dual/dual.md", "---\ndescription: Two modes for every endpoint, read and write.\nvocabulary: endpoint read write mode\npattern: \\bapi\\b\nmacro: prepend\nrefire: normal\n---\nbody\n");
    way.file("proj/.agents/ways/api/dual/macro.sh", "#!/bin/sh\n# lists the endpoints\nls src/routes\n");
    g.check_text("ways-project-way", &way.snap("ways", "end right down down right down", "100x30", "16"));
    // Other projects Claude Code knows: hidden behind a row by default, a
    // group each in the all projects view (picked from the menu).
    let projects = Fx::new();
    projects.known("proj", &["api/dual"]);
    projects.known("Projects/gateway", &["api/auth", "api/rate-limit", "deploy/canary"]);
    projects.known("Projects/notes", &["writing/tone"]);
    projects.file("Projects/gateway/.agents/ways.yaml", "ways:\n  api/rate-limit: false\n");
    g.check_text("ways-other-projects-hidden", &projects.snap("ways", "end right end", "100x30", "16"));
    let all = "end right a down enter down down down down down down down right down right down down";
    g.check_text("ways-all-projects", &projects.snap("ways", all, "100x30", "16"));
    let broken = Fx::new();
    broken.file(".config/agent-ways/config.yaml", BROKEN);
    g.check_text("matching-broken", &broken.snap("matching", "", "100x30", "16"));
    // The response modal (#778): a reading action's outcome with what its
    // command printed. The key check, through a stand-in for the binary
    // that answers as a check does, passing and then failing.
    let check = "/ text:keys.anthropic enter end enter a down down enter";
    keyed.file("runner.sh", "#!/bin/sh\necho 'provider: anthropic'\necho 'key:      sk-ant-…ture'\necho 'model:    claude-haiku-5-5'\necho 'result:   accepted'\n");
    executable(&keyed.path("runner.sh"));
    g.check_text("gate-check-pass", &keyed.snap_with("gate", check, "100x30", "16", &[("WAYS_SETTINGS_RUNNER", &keyed.path("runner.sh"))]));
    keyed.file("runner.sh", "#!/bin/sh\necho 'provider: anthropic'\necho 'check: the key was refused (401)' >&2\nexit 1\n");
    g.check_text("gate-check-fail", &keyed.snap_with("gate", check, "100x30", "16", &[("WAYS_SETTINGS_RUNNER", &keyed.path("runner.sh"))]));
    // Lint on the findings of a broken file, the real command: a fail with
    // its findings. On the install tab over sound files: a pass.
    g.check_text("matching-lint-fail", &broken.snap("matching", "a enter", "100x30", "16"));
    g.check_text("install-lint-pass", &fx.snap("install", "down down down a down down enter", "100x30", "16"));
    // A report: the targets row's plan, the real command, for a Claude
    // config directory under the fixture home. One that is not there is an
    // error: the exit code and what the command printed on stderr.
    let planned = Fx::new();
    planned.file(".local/share/agent-ways/skills/wrap/SKILL.md", "---\nx\n");
    planned.file("work-claude/settings.json", "{}\n");
    g.check_text("install-plan-report", &planned.snap("install", "down down p", "100x30", "16"));
    let absent = Fx::new();
    absent.file("runner.sh", "#!/bin/sh\necho 'target home disappeared' >&2\nexit 1\n");
    executable(&absent.path("runner.sh"));
    let script = absent.path("runner.sh");
    g.check_text("install-plan-error", &absent.snap_with("install", "down p", "100x30", "16", &[("WAYS_SETTINGS_RUNNER", &script)]));
    // A queued command that fails in an apply: the error over review, with
    // what it printed, through a stand-in for the binary.
    let failing = Fx::new();
    failing.file("runner.sh", "#!/bin/sh\necho 'adding ~/x as a target'\necho 'target add: ~/x is not a Claude config directory' >&2\nexit 2\n");
    executable(&failing.path("runner.sh"));
    let env = [("WAYS_SETTINGS_RUNNER", failing.path("runner.sh"))];
    let env: Vec<(&str, &Path)> = env.iter().map(|(k, v)| (*k, v.as_path())).collect();
    g.check_text("install-apply-error", &failing.snap_with("install", "down i y w a", "100x30", "16", &env));
    g.finish();
}

#[test]
fn approvals_belong_to_one_enabled_home_across_projects() {
    let fx = Fx::new();
    fx.file(
        ".config/agent-ways/config.yaml",
        r#"targets:
  - path: ~/.claude
  - path: ~/work claude
    harness: claude-code
  - path: ~/off
    enabled: false
  - path: ~/.codex
    harness: codex
  - path: ~/second
    harness: codex
"#,
    );
    let server = fx.path(".local/share/agent-ways/bin/ways-mcp");
    let registration = serde_json::json!({"mcpServers":{"agent-ways":{"command":server,"args":[]}}}).to_string();
    let settings = r#"{"user":"keep","permissions":{"allow":["Bash(ls)"],"deny":["mcp__agent-ways__attend_send"],"ask":["mcp__agent-ways__attend_reply"]}}"#;
    for dir in [".claude", "work claude", "off", "other"] {
        fx.file(&format!("{dir}/settings.json"), settings);
        let prefix = if dir == ".claude" { String::new() } else { format!("{dir}/") };
        fx.file(&format!("{prefix}.claude.json"), &registration);
    }
    for dir in [".codex", "second"] {
        fx.file(&format!("{dir}/config.toml"), CODEX);
    }
    let (list, err, rc) = fx.run(&["manage", "approvals", "--list"]);
    assert_eq!(rc, 0, "{err}");
    assert_eq!(list.matches("user scope").count(), 4, "{list}");
    assert!(!list.contains("/off") && !list.contains("/other"));
    let set = |target: &str, mode: &str| fx.run(&["manage", "approvals", "--target", target, "--set", "ways_read", mode]);
    for dir in ["~/off", "~/other"] {
        assert_ne!(set(dir, "approve").2, 0);
    }
    for harness in ["codex", "claude-code"] {
        assert_ne!(fx.run(&["settings", "approvals", "--harness", harness, "--approve-missing"]).2, 0);
    }
    assert_ne!(
        fx.run(&["manage", "approvals", "--harness", "codex", "--target", "~/work claude", "--approve-missing"]).2,
        0
    );
    assert_eq!(set("~/work claude", "approve").2, 0);
    let from_other =
        fx.cmd(&["settings", "approvals", "--target", "~/work claude", "--list"]).current_dir(fx.home()).output().unwrap();
    assert!(String::from_utf8_lossy(&from_other.stdout).contains("ways_read=approve"));
    assert_eq!(fx.run(&["manage", "approvals", "--target", "~/work claude", "--approve-missing"]).2, 0);
    let text = fx.read("work claude/settings.json").unwrap();
    assert_eq!(text.matches("mcp__agent-ways__ways_read").count(), 1);
    let doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(doc["user"], "keep");
    assert_eq!(doc["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(doc["permissions"]["deny"][0], "mcp__agent-ways__attend_send");
    assert_eq!(doc["permissions"]["ask"][0], "mcp__agent-ways__attend_reply");
    assert_eq!(doc["permissions"]["allow"].as_array().unwrap().len(), 7);
    assert_ne!(fx.run(&["manage", "approvals", "--target", "~/work claude", "--set", "attend_send", "approve"]).2, 0);
    assert_eq!(set("~/work claude", "inherit").2, 0);
    assert!(!fx.read("work claude/settings.json").unwrap().contains("ways_read"));
    assert_eq!(set("~/second", "approve").2, 0);
    assert!(fx.read("second/config.toml").unwrap().contains("ways_read"));
    assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
    let frame = fx.snap("approvals", "", "140x55", "none");
    for dir in ["~/.claude", "~/work claude", "~/.codex", "~/second"] {
        assert!(frame.contains(dir), "{frame}");
    }
    assert!(!frame.contains("~/off"));
    for dir in [".claude", "off", "other"] {
        assert_eq!(fx.read(&format!("{dir}/settings.json")).unwrap(), settings);
    }
    assert!(!fx.path("proj/.agents/ways.yaml").exists());
}

#[test]
fn approval_review_never_accepts_piped_consent_or_an_unregistered_server() {
    let fx = Fx::new();
    fx.file(".codex/config.toml", CODEX);
    for op in ["--review", "--review-hooks"] {
        assert_ne!(fx.run(&["manage", "approvals", "--harness", "codex", op]).2, 0);
    }
    assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
    fx.file(".claude/settings.json", "{}");
    fx.file(".claude.json", r#"{"mcpServers":{"agent-ways":{"command":"/foreign/ways-mcp"}}}"#);
    assert_ne!(fx.run(&["manage", "approvals", "--target", "~/.claude", "--approve-missing"]).2, 0);
    assert_eq!(fx.read(".claude/settings.json").unwrap(), "{}");
    fx.file(".config/agent-ways/config.yaml", "targets: []\n");
    assert_ne!(fx.run(&["manage", "approvals", "--harness", "codex", "--approve-missing"]).2, 0);
    assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
}

#[test]
fn a_broken_or_aliased_home_never_redirects_an_approval() {
    let fx = Fx::new();
    fx.file(".codex/config.toml", CODEX);
    fx.file("broken/config.toml", "malformed = [");
    for other in ["~/broken", "~/.codex/.", "relative"] {
        fx.file(
            ".config/agent-ways/config.yaml",
            &format!("targets:\n  - path: ~/.codex\n    harness: codex\n  - path: {other}\n    harness: codex\n"),
        );
        let (_, _, rc) = fx.run(&["manage", "approvals", "--harness", "codex", "--approve-missing"]);
        assert_ne!(rc, 0, "{other}");
        assert_eq!(fx.read(".codex/config.toml").unwrap(), CODEX);
    }
}

#[test]
fn enrollment_refreshes_permissions_and_listening_without_reopening() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "targets: []\n");
    fx.file(".codex/config.toml", "model = 'example'\n");
    fx.file("plugin.toml", CODEX);
    // Only simulate the native install, with no Codex credentials or process.
    fx.file(
        "runner.sh",
        r#"#!/bin/sh
set -eu
test "$*" = 'manage target add ~/.codex --harness codex --commit'
printf 'targets:\n  - path: ~/.codex\n    harness: codex\n' > "$HOME/.config/agent-ways/config.yaml"
/bin/cp "$HOME/plugin.toml" "$HOME/.codex/config.toml"
"#,
    );
    executable(&fx.path("runner.sh"));
    let runner = fx.path("runner.sh");
    let frame = |keys| glyphs(&fx.snap_with("install", keys, "126x36", "16", &[("WAYS_SETTINGS_RUNNER", &runner)]));
    let first = frame("");
    assert!(first.contains("Codex · ~/.codex") && first.contains("available") && !first.contains("8 approvals"), "{first}");
    let last = frame("down down i y w a 8");
    assert!(last.contains("8 approvals") && last.contains("Codex · ~/.codex") && last.contains("attend_reply"), "{last}");
    let ready = frame("down");
    assert!(ready.contains("installed") && ready.contains("R review permissions") && ready.contains("Attend · dormant"), "{ready}");
}

#[test]
fn manually_entered_profiles_keep_their_harness_through_confirmation() {
    let fx = Fx::new();
    fx.file("profiles/second/config.toml", "model='example'");
    let keys = "M text:~/profiles/second enter right right enter";
    let pending = fx.drive("install", keys);
    assert!(pending.contains("--harness codex --commit") && pending.contains("profiles/second"), "{pending}");
    assert!(fx.read(".config/agent-ways/config.yaml").is_none());
    let unknown = glyphs(&fx.snap("install", "M text:~/proj enter", "120x32", "16"));
    assert!(unknown.contains("unrecognized home"), "{unknown}");
}

#[test]
fn force_is_an_explicit_alternative_for_one_home() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "targets: []\n");
    fx.file(".codex/config.toml", "model = 'example'\n");
    let frame = |keys| glyphs(&fx.snap("install", keys, "126x36", "16"));
    let row = frame("down down");
    assert!(row.contains("F force install") && row.contains("overwrite changes"), "{row}");
    assert!(!frame("down").contains("F force"), "Claude --force moves files");
    assert!(words(&row).contains(FORCE_LOSS), "{row}");
    assert!(!fx.drive("install", "down down F n").contains("--force"));
    let pending = fx.drive("install", "down down i y F y");
    assert!(pending.contains("1 command") && pending.contains("target add --force ~/.codex --harness codex --commit"), "{pending}");
    let normal = fx.drive("install", "down down F y i y");
    assert!(normal.contains("1 command") && !normal.contains("--force"), "{normal}");
    let review = frame("down down F y w down");
    assert!(review.contains("--force") && review.contains("Restart all"), "{review}");
    let from_picker = fx.drive("install", "t down space right right enter down down F y");
    assert_eq!(from_picker, pending);
    assert_eq!(fx.read(".config/agent-ways/config.yaml").unwrap(), "targets: []\n");

    for (enabled, label) in [(false, "F force enable"), (true, "F force repair")] {
        fx.file(".config/agent-ways/config.yaml", &format!("targets:\n  - path: ~/.codex\n    harness: codex\n    enabled: {enabled}\n"));
        assert!(frame("down").contains(label), "{}", frame("down"));
        assert_eq!(fx.drive("install", "down F y"), pending);
    }
    // r names the one home, so it can install a plugin a repair of every
    // home leaves out.
    let repair = fx.drive("install", "down r y");
    assert!(repair.contains("ways manage target add ~/.codex --harness codex --commit"), "{repair}");
}

#[test]
fn force_in_the_picker_is_per_home_and_resets_on_reselection() {
    let fx = Fx::new();
    fx.file(".config/agent-ways/config.yaml", "targets: []\n");
    fx.file(".codex/config.toml", "model = 'example'\n");
    fx.file("codex-work/config.toml", "model = 'example'\n");
    let confirm = "t space down space down space right right";
    let run = |keys: &str| fx.drive("install", &format!("{confirm} {keys}"));
    assert!(!run("enter").contains("--force"));
    let pending = run("down space enter");
    assert_eq!(pending.matches("--force").count(), 1, "{pending}");
    assert!(pending.lines().any(|l| l.contains("--force") && l.contains("codex-work --harness codex")), "{pending}");
    let screen = glyphs(&fx.snap("install", confirm, "80x24", "16"));
    assert!(words(&screen).contains(FORCE_LOSS), "{screen}");
    let claude = glyphs(&fx.snap("install", "t space right right", "80x24", "16"));
    assert!(claude.contains("3 confirm") && !claude.contains("Force") && !claude.contains(".bak"), "{claude}");
    assert!(!run("space left left right right enter").contains("--force"));
    // More homes than the confirm step has rows for: the box under the
    // cursor and its labelled command stay on screen.
    for i in 1..=8 {
        fx.file(&format!("codex-{i}/config.toml"), "model = 'example'\n");
    }
    let many = format!("t {} right right {} space", "down space ".repeat(10), "down ".repeat(9));
    let screen = glyphs(&fx.snap("install", &many, "80x24", "16"));
    assert!(screen.contains("[x] Force Codex"), "{screen}");
    assert!(screen.contains(". force install  $ "), "{screen}");
    fx.file("profiles/second/config.toml", "model = 'example'\n");
    let manual = fx.drive("install", "M text:~/profiles/second enter right right space enter");
    assert!(manual.contains("--force") && manual.contains("profiles/second --harness codex"), "{manual}");
}
