// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The core names of attend's options in `ways settings`: one name for every
//! agent, the former names still read, and new writes under the core name.
//!
//! Each test runs the built binary with HOME and every XDG directory in a
//! fixture of its own.
//!
//! References:
//! - ADR-521 item 1: core options are the same for every agent.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Fx {
    root: PathBuf,
}

impl Fx {
    fn new() -> Fx {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("ways-core-names-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["home/.claude", "xdg/config", "proj/.agents"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        Fx { root }
    }

    fn user(&self) -> PathBuf {
        self.root.join("xdg/config/agent-ways/config.yaml")
    }

    fn overlay(&self) -> PathBuf {
        self.root.join("proj/.agents/ways.yaml")
    }

    fn write(&self, p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        let bin = std::env::var_os("SETTINGS_CLI_BIN").map(PathBuf::from).unwrap_or_else(|| env!("CARGO_BIN_EXE_ways").into());
        let o = Command::new(bin)
            .args(args)
            .current_dir(self.root.join("proj"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("xdg/config"))
            .env("XDG_STATE_HOME", self.root.join("xdg/state"))
            .env("XDG_CACHE_HOME", self.root.join("xdg/cache"))
            .env("XDG_DATA_HOME", self.root.join("xdg/data"))
            .env("CLAUDE_PROJECT_DIR", self.root.join("proj"))
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (s(&o.stdout), s(&o.stderr), o.status.code().unwrap_or(-1))
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn parsed(text: &str) -> serde_yaml::Value {
    serde_yaml::from_str(text).unwrap()
}

/// Config files that use the former names give each agent the values they
/// gave it before the core names. `settings-former-names.json` holds the
/// answers `ways` gave at 6dfb3297, the commit before them: a full list
/// where nothing is set, and for each other case the values a file sets. The
/// former names are asked for as an attend or its mod from before asks, and
/// the core names as one from now.
#[test]
fn a_config_from_before_the_core_names_resolves_as_it_did() {
    use serde_json::Value;
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/settings-former-names.json")).unwrap();
    let nothing_set = cases[0]["claude"].as_object().unwrap().clone();
    assert_eq!(nothing_set.len(), 26);
    let f = Fx::new();
    for c in &cases {
        let name = c["case"].as_str().unwrap();
        let target = f.root.join("target.yaml");
        f.write(&f.user(), &c["user"].as_str().unwrap().replace("TARGET", &target.display().to_string()));
        f.write(&f.overlay(), c["project"].as_str().unwrap());
        f.write(&target, c["target"].as_str().unwrap());
        let mut want = nothing_set.clone();
        want.extend(c["claude"].as_object().unwrap().clone());
        let (old, new) = (f.run(&["settings", "list", "mods.attend", "--json", "--effective"]), f.run(&["settings", "list", "attend.session", "--json", "--effective"]));
        let keys = |o: &(String, String, i32)| serde_json::from_str::<Value>(&o.0).unwrap_or_else(|e| panic!("{name}: {e}: {}", o.1))["keys"].as_object().unwrap().clone();
        let (old, new) = (keys(&old), keys(&new));
        assert_eq!((old.len(), new.len()), (want.len(), want.len()), "{name}");
        for (k, w) in &want {
            for (at, k) in [(&old, k.clone()), (&new, k.replacen("mods.", "", 1))] {
                assert_eq!((&at[&k]["value"], &at[&k]["layer"]), (&w[0], &w[1]), "{name}: {k}");
            }
        }
        for (k, w) in c["codex"].as_object().unwrap() {
            let get = |args: &[&str]| serde_json::from_str::<Value>(&f.run(&[&["settings", "get", "--json"], args].concat()).0).unwrap()["value"].clone();
            let core = k.replacen("harnesses.codex.extensions.", "", 1);
            assert_eq!((&get(&[k]), &get(&[&core, "--harness", "codex"])), (w, w), "{name}: {k}");
        }
    }
}

/// `set` by any name writes the core name, clears every former name the file
/// holds, and says both. What was not set stays, comments included.
#[test]
fn set_writes_the_core_name_whatever_name_it_is_given() {
    let f = Fx::new();
    let before = "# mine\nmods:\n  attend:\n    listening: active # why\n    keepwarm: 'off' # keep\nharnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n        poll_seconds: 3\n";
    f.write(&f.user(), before);
    let (out, err, code) = f.run(&["settings", "set", "mods.attend.listening", "dormant"]);
    assert_eq!((out.as_str(), code), ("", 0), "{err}");
    assert_eq!(
        std::fs::read_to_string(f.user()).unwrap(),
        "# mine\nmods:\n  attend:\n    keepwarm: 'off' # keep\nharnesses:\n  codex:\n    extensions:\n      attend:\n        poll_seconds: 3\nattend:\n  listening: dormant\n"
    );
    assert!(err.contains("mods.attend.listening is now attend.listening, which every agent reads; `--target <home>` sets it for one\n"), "{err}");
    assert!(err.contains("removed harnesses.codex.extensions.attend.listening (active), which attend.listening replaces\n"), "{err}");
    assert!(err.contains("removed mods.attend.listening (active), which attend.listening replaces\n"), "{err}");
    // Codex's name for it does the same, and the core name says nothing of names.
    let (_, err, _) = f.run(&["settings", "set", "harnesses.codex.extensions.attend.listening", "active"]);
    assert!(err.contains("harnesses.codex.extensions.attend.listening is now attend.listening") && !err.contains("removed"), "{err}");
    let (_, err, _) = f.run(&["settings", "set", "attend.listening", "active"]);
    assert!(!err.contains("is now") && !err.contains("removed"), "{err}");
    for h in ["claude-code", "codex"] {
        assert_eq!(f.run(&["settings", "get", "attend.listening", "--harness", h]).0, "active\n");
    }
    // `apply` takes an object from before, and writes the core names too.
    f.write(&f.root.join("o.yaml"), "mods: {attend: {continuity: {relay: 'on'}}}\nharnesses: {codex: {extensions: {attend: {quiet_minutes: 4}}}}\n");
    let (out, err, code) = f.run(&["settings", "apply", "--file", f.root.join("o.yaml").to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    let doc = parsed(&std::fs::read_to_string(f.user()).unwrap());
    assert_eq!(doc["attend"], parsed("{listening: active, continuity: {relay: 'on'}, quiet_minutes: 4}"));
}

/// `unset` by any name leaves no spelling behind to come back, and never
/// touches another file.
#[test]
fn unset_leaves_no_former_name_to_come_back() {
    let f = Fx::new();
    for by in ["attend.listening", "mods.attend.listening", "harnesses.codex.extensions.attend.listening"] {
        f.write(&f.user(), "mods:\n  attend:\n    listening: active\n");
        let all = "attend:\n  listening: dormant\nmods:\n  attend:\n    listening: active\nharnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: active\n  codex:\n    extensions:\n      attend:\n        listening: active\n";
        f.write(&f.overlay(), all);
        let (_, err, code) = f.run(&["settings", "unset", by, "--project", "."]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(std::fs::read_to_string(f.overlay()).unwrap().trim(), "", "{by}");
        let get = |h: &str| f.run(&["settings", "get", "attend.listening", "--harness", h]).0;
        assert_eq!((get("claude-code").as_str(), get("codex").as_str()), ("active\n", "dormant\n"), "the user's file, as each agent reads it");
        assert_eq!(std::fs::read_to_string(f.user()).unwrap(), "mods:\n  attend:\n    listening: active\n");
    }
}

/// A file with two spellings that disagree is named by every reader, on
/// stderr, and by lint; setting the option leaves one.
#[test]
fn two_spellings_that_disagree_are_named_until_one_is_left() {
    let f = Fx::new();
    f.write(&f.user(), "attend:\n  keepwarm: 'off'\nmods:\n  attend:\n    keepwarm: 'on'\n");
    let (out, err, code) = f.run(&["settings", "get", "attend.keepwarm"]);
    assert_eq!((out.as_str(), code), ("off\n", 0));
    assert!(err.contains("config.yaml:5: [attend.session] mods.attend.keepwarm: is 'on', and attend.keepwarm in the same file is 'off', which is the one read; it loads as written, and `ways settings set attend.keepwarm <value>`"), "{err}");
    assert_eq!(f.run(&["settings", "lint"]).2, 3);
    // `fix` repairs what a load drops, and this loads: it stays.
    let before = std::fs::read_to_string(f.user()).unwrap();
    f.run(&["settings", "fix", "attend.session"]);
    assert_eq!(std::fs::read_to_string(f.user()).unwrap(), before);
    assert_eq!(f.run(&["settings", "set", "attend.keepwarm", "off"]).2, 0);
    let (out, err, code) = f.run(&["settings", "lint"]);
    assert_eq!((out.as_str(), code), ("", 0), "{err}");
}

/// Two homes, Claude Code's and Codex's, in the user's targets.
fn two_homes(f: &Fx) -> [PathBuf; 2] {
    let homes = [f.root.join("home/.claude"), f.root.join("home/.codex")];
    std::fs::create_dir_all(&homes[1]).unwrap();
    let list = format!("targets:\n  - path: {}\n    harness: claude-code\n  - path: {}\n    harness: codex\n", homes[0].display(), homes[1].display());
    f.write(&f.user(), &list);
    homes
}

/// A value for one agent goes in its home's settings file, under the core
/// name, and reaches that agent alone.
#[test]
fn a_value_for_one_home_reaches_that_agent_alone() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let get = |h: &str| f.run(&["settings", "get", "attend.listening", "--harness", h]).0;
    for (i, by) in ["attend.listening", "mods.attend.listening"].iter().enumerate() {
        let at = homes[1].to_str().unwrap();
        let (_, err, code) = f.run(&["settings", "set", by, "active", "--target", at]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(err.contains("is now attend.listening\n"), i == 1, "{err}");
        assert_eq!((get("claude-code").as_str(), get("codex").as_str()), ("dormant\n", "active\n"));
        assert_eq!(f.run(&["settings", "unset", by, "--target", at]).2, 0);
        assert_eq!(get("codex"), "dormant\n");
    }
    // Claude Code's former name in Codex's home was never Codex's.
    f.run(&["settings", "set", "attend.listening", "active", "--target", homes[0].to_str().unwrap()]);
    assert_eq!((get("claude-code").as_str(), get("codex").as_str()), ("active\n", "dormant\n"));
}

/// The agents view: for each agent the value in force, where it came
/// from, and whether that harness can honour it.
#[test]
fn agents_shows_each_agents_value_source_and_support() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let user = std::fs::read_to_string(f.user()).unwrap();
    f.write(&f.user(), &format!("{user}mods:\n  attend:\n    listening: active\n    keepwarm: 'off'\n"));
    let (_, err, code) = f.run(&["settings", "set", "attend.keepwarm", "on", "--target", homes[1].to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("attend.keepwarm is not available in Codex: nobody has checked Codex for a prompt cache"), "{err}");
    let (out, err, code) = f.run(&["settings", "agents", "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let row = |k: &str, i: usize| {
        let r = &v["options"][k][i];
        [&r["harness"], &r["value"], &r["layer"], &r["honours"]].map(|x| x.as_str().map_or(x.to_string(), str::to_string)).join(" ")
    };
    assert_eq!(row("attend.listening", 0), "claude-code active user yes");
    assert_eq!(row("attend.listening", 1), "codex dormant default partly");
    assert_eq!(row("attend.keepwarm", 0), "claude-code off user yes");
    assert_eq!(row("attend.keepwarm", 1), "codex on target unknown");
    assert_eq!(row("ways.enabled", 1), "codex true default yes", "the ways switch is apart from attend's");
    // The text form, by a former name too, and nothing for a key no agent shares.
    let (out, _, code) = f.run(&["settings", "agents", "mods.attend.listening"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("attend.listening\n  Claude Code (") && out.contains("    value    active\n    from     user ") && out.contains("    honours  partly: "), "{out}");
    let (_, err, code) = f.run(&["settings", "agents", "mods.images"]);
    assert_eq!(code, 2, "{err}");
    // `help` is the one place that lists each option's former names.
    let (out, _, _) = f.run(&["settings", "help", "attend.continuity.keepalive"]);
    for was in ["harnesses.codex.extensions.attend.continuity.keepalive", "mods.attend.continuity.keepalive", "mods.attend.keepalive.enabled"] {
        assert!(out.contains(was), "{out}");
    }
}
