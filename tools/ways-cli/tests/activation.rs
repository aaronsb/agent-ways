// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's activation before the move to the common driver.
//! The only substitution in the goldens is the absolute fixture home.
//! Record with WAYS_BLESS_ACTIVATION=1, review the diff, then run without it.
//!
//! References:
//! - ADR-520 card B, the compatibility fixtures.
#![cfg(unix)]

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const APP: &str = ".local/share/agent-ways";
const SETTINGS: &str = ".claude/settings.json";
const BASE: &str = ".local/state/agent-ways/settings-applied.json";
const MARKET: &str = ".local/state/agent-ways/attend-mod-marketplace";
const USER_MCP: &str = r#"{"mcpServers":{"personal":{"command":"my-server"}}}"#;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Home {
    fn new(case: &str) -> Self {
        // Long enough for the repair section's rule to use its minimum
        // width regardless of TMPDIR and the number of digits in the PID.
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ways-claude-activation-fixture-{case}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let home = Self(root);
        for d in ["project/.git", ".config", ".local/state", "stub", ".claude"] {
            fs::create_dir_all(home.0.join(d)).unwrap();
        }
        home.write("bin/claude", include_str!("fixtures/activation/claude.sh"));
        fs::set_permissions(home.0.join("bin/claude"), fs::Permissions::from_mode(0o755)).unwrap();
        home.write(".claude.json", USER_MCP);
        home.write(SETTINGS, r#"{"theme":"light","permissions":{"allow":["Bash(personal:*)"]}}"#);
        for rel in ["skills/wrap/SKILL.md", "agents/worker.md", "commands/demo.md", "bin/ways-mcp"] {
            home.write(&format!("{APP}/{rel}"), "");
        }
        home.write(
            &format!("{APP}/plugins/.claude-plugin/marketplace.json"),
            r#"{"name":"agent-ways","plugins":[{"name":"attend","source":"./attend"}]}"#,
        );
        home.write(
            &format!("{APP}/plugins/attend/.claude-plugin/plugin.json"),
            r#"{"name":"attend","version":"0.17.0"}"#,
        );
        home
    }

    fn write(&self, name: &str, contents: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn ways(&self, args: &[&str]) -> String {
        let project = self.0.join("project");
        let out = Command::new(env!("CARGO_BIN_EXE_ways"))
            .env_clear()
            .env("HOME", &self.0)
            .env("PWD", &project)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", self.0.display()))
            .env("NO_COLOR", "1")
            .env("STUB_STATE", self.0.join("stub"))
            .env("STUB_SHIPPED", "0.17.0")
            .current_dir(project)
            .args(args)
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(out.status.success(), "{args:?}\n{stdout}{stderr}");
        if args.contains(&"--json") {
            assert!(stderr.is_empty(), "{stderr}");
            serde_json::from_str::<Value>(&stdout).unwrap();
            return stdout;
        }
        format!("{stdout}--- stderr ---\n{stderr}")
    }

    fn golden(&self, name: &str, text: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/activation").join(name);
        let actual = text.replace(self.0.to_str().unwrap(), "$HOME");
        if std::env::var("WAYS_BLESS_ACTIVATION").as_deref() == Ok("1") {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, actual).unwrap();
        } else {
            assert_eq!(actual, fs::read_to_string(&path).unwrap(), "{}", path.display());
        }
    }

    fn ship(&self, command: &str) {
        let entry = json!({"hooks":[{"type":"command","command":command}]});
        self.write(
            &format!("{APP}/settings.json"),
            &json!({"hooks":{"UserPromptSubmit":[entry]}}).to_string(),
        );
    }

    // Have the real merge record ownership before the user adds hooks or
    // an update changes the shipped command.
    fn install(&self, old: bool) {
        self.ship(if old { "{bin}/ways hook old" } else { "{bin}/ways hook prompt" });
        self.ways(&["manage", "repair", "--commit"]);
        self.ship("{bin}/ways hook prompt");
        self.add_personal_hooks();
    }

    fn add_personal_hooks(&self) {
        let mut settings: Value = serde_json::from_str(&self.read(SETTINGS)).unwrap();
        let entries = settings["hooks"]["UserPromptSubmit"].as_array_mut().unwrap();
        entries.insert(0, json!({"hooks":[{"type":"command","command":"personal-before"}]}));
        entries.push(json!({"hooks":[{"type":"command","command":"personal-after"}]}));
        self.write(SETTINGS, &serde_json::to_string_pretty(&settings).unwrap());
    }

    fn links(&self) -> String {
        let root = self.0.join(".claude");
        let mut links = Vec::new();
        for entry in walkdir::WalkDir::new(&root) {
            let entry = entry.unwrap();
            if entry.file_type().is_symlink() {
                let rel = entry.path().strip_prefix(&root).unwrap();
                links.push(format!("{} -> {}\n", rel.display(), fs::read_link(entry.path()).unwrap().display()));
            }
        }
        links.sort();
        links.concat()
    }
}

#[test]
fn plan_repair_and_apply() {
    for case in ["sandwich", "upgrade"] {
        let home = Home::new(case);
        home.install(case == "upgrade");
        let golden = |name: &str, text: &str| home.golden(&format!("{case}/{name}"), text);
        let before = home.read(SETTINGS);
        golden("plan.txt", &home.ways(&["manage", "target", "plan", "~/.claude"]));
        golden("plan.json", &home.ways(&["manage", "target", "plan", "~/.claude", "--json"]));
        golden("repair.txt", &home.ways(&["manage", "repair"]));
        assert_eq!(home.read(SETTINGS), before);
        home.ways(&["manage", "repair", "--commit"]);
        golden("settings.json", &home.read(SETTINGS));
        golden("base.json", &home.read(BASE));
        home.golden("marketplace.txt", &home.read(MARKET));
        home.golden("links.txt", &home.links());
        home.golden("calls.txt", &home.read("stub/log"));
        home.golden("mcp.json", &home.read(".claude.json"));
        home.write("stub/log", "");
        home.ways(&["manage", "mod", "repair", "--commit"]);
        home.golden("mod-repair.txt", &home.read("stub/log"));
    }
    assert_ne!(
        std::env::var("WAYS_BLESS_ACTIVATION").as_deref(),
        Ok("1"),
        "Review the recorded fixtures and run again without WAYS_BLESS_ACTIVATION"
    );
}

#[test]
fn disable_and_remove_with_and_without_a_settings_base() {
    for case in ["recorded", "unrecorded"] {
        for verb in ["disable", "remove"] {
            let home = Home::new(&format!("{case}-{verb}"));
            home.install(false);
            if case == "unrecorded" {
                fs::remove_file(home.0.join(BASE)).unwrap();
            }
            let before = (home.read(SETTINGS), fs::read(home.0.join(BASE)).ok(), home.links());
            let report = home.ways(&["manage", "target", verb, "~/.claude"]);
            assert_eq!(before, (home.read(SETTINGS), fs::read(home.0.join(BASE)).ok(), home.links()));
            let commit = home.ways(&["manage", "target", verb, "~/.claude", "--commit"]);
            home.golden(&format!("{case}/{verb}.txt"), &format!("{report}--- commit ---\n{commit}"));
            home.golden(&format!("{case}/settings.json"), &home.read(SETTINGS));
            home.golden(&format!("{case}/base.json"), &home.read(BASE));
            assert_eq!(home.links(), "");
            assert_eq!(home.read(".claude.json").trim(), USER_MCP);
            assert!(!home.0.join(MARKET).exists());
        }
    }
}

#[test]
fn init_seeds_project_memory() {
    let home = Home::new("memory");
    home.ways(&["init"]);
    let slug = claude_sessions::project_slug(home.0.join("project").to_str().unwrap());
    let dir = format!(".claude/projects/{slug}/memory");
    assert_eq!(fs::read_dir(home.0.join(&dir)).unwrap().count(), 1);
    home.golden("MEMORY.md", &home.read(&format!("{dir}/MEMORY.md")));
}

// Isolate the process-wide environment and config cache from parallel tests.
#[test]
fn config_directory_and_language_precedence() {
    if let Ok(expected) = std::env::var("WAYS_TEST_EXPECT_CONFIG") {
        use harness_claude::settings::ClaudeSettings;
        use ways_core::agents::AgentConfig;
        assert_eq!(harness_claude::current_config_dir(), Path::new(&expected));
        assert_eq!(ClaudeSettings.language(), std::env::var("WAYS_TEST_EXPECT_LANGUAGE").ok());
        return;
    }
    let home = Home::new("readers");
    let project = home.0.join("project");
    let check = |config: Option<&str>, dir: &str, language: Option<&str>| {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "config_directory_and_language_precedence"])
            .env_clear()
            .env("HOME", &home.0)
            .env("CLAUDE_PROJECT_DIR", &project)
            .env("WAYS_TEST_EXPECT_CONFIG", home.0.join(dir));
        if let Some(value) = config {
            cmd.env("CLAUDE_CONFIG_DIR", value);
        }
        if let Some(value) = language {
            cmd.env("WAYS_TEST_EXPECT_LANGUAGE", value);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    check(None, ".claude", None);
    home.write(SETTINGS, r#"{"language":"ja"}"#);
    check(Some("   "), ".claude", Some("ja"));
    let other = home.0.join("other");
    home.write("other/settings.json", r#"{"language":"de"}"#);
    for bad in ["{", r#"{"language":""}"#, r#"{"language":42}"#] {
        home.write("project/.claude/settings.json", bad);
        check(other.to_str(), "other", Some("ja"));
    }
    home.write("project/.claude/settings.json", r#"{"language":"fr"}"#);
    check(other.to_str(), "other", Some("fr"));
}

// Exercise the adapter through the driver beside the installed CLI. Never
// record from the driver here. The CLI fixtures are the compatibility bar.
#[test]
fn shared_driver_matches_claude_files() {
    use activation_core::{apply, plan, BaseStore, Context, HostProcesses, Mode, SystemRunner};
    use harness_api::{ActivationSpec, HarnessKind, PROTOCOL_VERSION};

    for case in ["sandwich", "upgrade"] {
        let home = Home::new(&format!("driver-{case}"));
        let app = home.0.join(APP);
        let target = home.0.join(".claude");
        let base = BaseStore::new(home.0.join("driver-base"));
        let ctx = Context {
            base: &base, others: &[], processes: &HostProcesses, runner: &SystemRunner::default(),
            force: false, asked: false, support: None,
        };
        let spec = |theme, deny| {
            let shipped: Value = serde_json::from_str(&home.read(&format!("{APP}/settings.json"))).unwrap();
            ActivationSpec {
                protocol: PROTOCOL_VERSION,
                harness: HarnessKind::ClaudeCode,
                home: target.display().to_string(),
                app: app.display().to_string(),
                bin: app.join("bin").display().to_string(),
                items: harness_claude::activation::file_items(&app, &target, &shipped["hooks"], deny, theme).unwrap(),
                running: Default::default(),
                review: None,
            }
        };
        let run = |spec: &ActivationSpec, mode| {
            let result = apply(spec, mode, &ctx).unwrap();
            assert!(result.failed.is_empty(), "{:?}", result.failed);
        };
        home.ship(if case == "upgrade" { "{bin}/ways hook old" } else { "{bin}/ways hook prompt" });
        run(&spec(false, true), Mode::Converge);
        home.ship("{bin}/ways hook prompt");
        home.add_personal_hooks();
        let current = spec(false, true);
        run(&current, Mode::Converge);
        let check = |name: &str, actual: String| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/activation").join(name);
            assert_eq!(actual.replace(home.0.to_str().unwrap(), "$HOME"), fs::read_to_string(path).unwrap(), "{name}");
        };
        check(&format!("{case}/settings.json"), home.read(SETTINGS));
        check("links.txt", home.links());
        assert!(!plan(&current, Mode::Converge, &ctx).unwrap().changes());

        // Claiming the theme and opting out of the deny list must still
        // leave the user's earlier theme and permissions on withdrawal.
        let themed = spec(true, false);
        run(&themed, Mode::Converge);
        let settings: Value = serde_json::from_str(&home.read(SETTINGS)).unwrap();
        assert_eq!(settings["theme"], "custom:ways");
        assert!(settings["permissions"].get("deny").is_none());
        run(&themed, Mode::Withdraw);
        check("recorded/settings.json", home.read(SETTINGS));
        assert!(home.links().is_empty());
    }
}
