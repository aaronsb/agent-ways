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
        let (mut old, mut new) = (keys(&old), keys(&new));
        // attend's own switch came after the core names.
        assert!(old.remove("mods.attend.enabled").is_some() && new.remove("attend.enabled").is_some());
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

/// `set` by the core name writes it for every agent and clears every former
/// name the file holds, saying which went. What was not set stays, comments
/// included.
#[test]
fn set_by_the_core_name_writes_for_every_agent() {
    let f = Fx::new();
    let before = "# mine\nmods:\n  attend:\n    listening: active # why\n    keepwarm: 'off' # keep\nharnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n        poll_seconds: 3\n";
    f.write(&f.user(), before);
    let (out, err, code) = f.run(&["settings", "set", "attend.listening", "dormant"]);
    assert_eq!((out.as_str(), code), ("", 0), "{err}");
    assert_eq!(
        std::fs::read_to_string(f.user()).unwrap(),
        "# mine\nmods:\n  attend:\n    keepwarm: 'off' # keep\nharnesses:\n  codex:\n    extensions:\n      attend:\n        poll_seconds: 3\nattend:\n  listening: dormant\n"
    );
    assert!(err.contains("removed harnesses.codex.extensions.attend.listening (active), which attend.listening replaces\n"), "{err}");
    assert!(err.contains("removed mods.attend.listening (active), which attend.listening replaces\n"), "{err}");
    let (_, err, _) = f.run(&["settings", "set", "attend.listening", "active"]);
    assert!(!err.contains("removed"), "{err}");
    for h in ["claude-code", "codex"] {
        assert_eq!(listening(&f, h), "active");
    }
}

fn listening(f: &Fx, harness: &str) -> String {
    f.run(&["settings", "get", "attend.listening", "--harness", harness]).0.trim().to_string()
}

const CLAUDE: &str = "mods.attend.listening";
const CLAUDE_TOO: &str = "harnesses.claude-code.extensions.attend.listening";
const CODEX: &str = "harnesses.codex.extensions.attend.listening";

/// A name one agent had means that agent: `set` by it writes the core name
/// in the settings of that agent's home, where no other agent reads it, and
/// says how to set it for all.
///
/// References:
/// - ADR-521 item 1: a value for one agent goes in the settings file of its
///   home.
#[test]
fn set_by_one_agents_name_reaches_that_agent_alone() {
    for (by, own, other) in [(CLAUDE, "claude-code", "codex"), (CLAUDE_TOO, "claude-code", "codex"), (CODEX, "codex", "claude-code")] {
        let f = Fx::new();
        two_homes(&f);
        let user = std::fs::read_to_string(f.user()).unwrap();
        let (out, err, code) = f.run(&["settings", "set", by, "active"]);
        assert_eq!((out.as_str(), code), ("", 0), "{err}");
        assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("active", "dormant"), "{by}");
        assert_eq!(std::fs::read_to_string(f.user()).unwrap(), user, "the file every agent reads is left alone");
        assert!(err.starts_with("target: ") && err.contains(&format!("{by} is now attend.listening")), "{err}");
        assert!(err.contains("`ways settings set attend.listening active` sets it for every agent"), "{err}");
    }
    // The two options every agent read under Claude Code's names are for all.
    let f = Fx::new();
    two_homes(&f);
    assert_eq!(f.run(&["settings", "set", "mods.attend.wake_on_cold", "true"]).2, 0);
    for h in ["claude-code", "codex"] {
        assert_eq!(f.run(&["settings", "get", "attend.wake_on_cold", "--harness", h]).0, "true\n");
    }
}

/// Where a name's agent has no home to write, or the write is for a project,
/// whose file has no value for one agent, or for another agent's home,
/// nothing is written, and the message says what to run.
#[test]
fn set_by_one_agents_name_writes_nothing_where_it_would_reach_another() {
    let f = Fx::new();
    f.write(&f.user(), "targets:\n  - path: ~/.claude\n");
    let all = |f: &Fx| [f.user(), f.overlay()].map(|p| std::fs::read_to_string(p).unwrap_or_default());
    let before = all(&f);
    let (_, err, code) = f.run(&["settings", "set", CODEX, "active"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("nothing written") && err.contains("--harness codex") && err.contains("`ways settings set attend.listening active`"), "{err}");
    for by in [CLAUDE, CODEX] {
        let (_, err, code) = f.run(&["settings", "set", by, "active", "--project", "."]);
        assert_eq!(code, 2, "{err}");
        assert!(err.contains("nothing written") && err.contains("`ways settings set attend.listening active --project "), "{err}");
    }
    assert_eq!(all(&f), before);
    let homes = two_homes(&f);
    let before = all(&f);
    let (_, err, code) = f.run(&["settings", "set", CLAUDE, "active", "--target", homes[1].to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert_eq!((all(&f), listening(&f, "codex").as_str()), (before, "dormant"));
    // An object is held to the same, key by key.
    f.write(&f.root.join("o.yaml"), "mods: {attend: {listening: active}}\nattend: {quiet_minutes: 4}\n");
    let o = f.root.join("o.yaml");
    let (out, _, code) = f.run(&["settings", "apply", "--file", o.to_str().unwrap(), "--project", "."]);
    assert_eq!(code, 3, "{out}");
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("dormant", "dormant"));
    f.write(&f.overlay(), "");
    let (out, err, code) = f.run(&["settings", "apply", "--file", o.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("active", "dormant"));
}

/// A core write of one option starts no agent through another: an old name
/// beside it that says active for one agent still says it for that one.
#[test]
fn a_core_write_leaves_the_other_options_with_the_agents_they_had() {
    for (held, own, other) in [
        ("mods:\n  attend:\n    listening: active\n", "claude-code", "codex"),
        ("harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n", "codex", "claude-code"),
    ] {
        let f = Fx::new();
        for (file, args) in [(f.user(), &["--"][..0]), (f.overlay(), &["--project", "."][..])] {
            f.write(&f.user(), "");
            f.write(&file, held);
            for (k, v) in [("attend.poll_seconds", "9"), ("attend.keepwarm", "off"), ("attend.continuity.relay", "off")] {
                assert_eq!(f.run(&[&["settings", "set", k, v][..], args].concat()).2, 0);
            }
            f.run(&[&["settings", "unset", "attend.keepwarm"][..], args].concat());
            f.run(&[&["settings", "fix", "attend.session"][..], args].concat());
            assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("active", "dormant"), "{held}");
        }
    }
}

/// `unset` by the core name leaves no spelling behind to come back, and
/// touches no other file.
#[test]
fn unset_by_the_core_name_leaves_no_former_name_to_come_back() {
    let f = Fx::new();
    f.write(&f.user(), "attend:\n  quiet_minutes: 7\n");
    f.write(&f.overlay(), ALL_NAMES);
    let (_, err, code) = f.run(&["settings", "unset", "attend.listening", "--project", "."]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read_to_string(f.overlay()).unwrap().trim(), "");
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("dormant", "dormant"));
    assert_eq!(std::fs::read_to_string(f.user()).unwrap(), "attend:\n  quiet_minutes: 7\n");
}

const ALL_NAMES: &str = "attend:\n  listening: dormant\nmods:\n  attend:\n    listening: active\nharnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: active\n  codex:\n    extensions:\n      attend:\n        listening: active\n";

/// `unset` by one agent's name takes out that agent's value, under its own
/// names and in its home's settings, and changes nothing for another agent.
/// A value for every agent stays, and is named.
#[test]
fn unset_by_one_agents_name_never_changes_another() {
    let each = "mods:\n  attend:\n    listening: active\nharnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: active\n  codex:\n    extensions:\n      attend:\n        listening: active\n";
    for (by, own, other) in [(CLAUDE, "claude-code", "codex"), (CLAUDE_TOO, "claude-code", "codex"), (CODEX, "codex", "claude-code")] {
        let f = Fx::new();
        two_homes(&f);
        let list = std::fs::read_to_string(f.user()).unwrap();
        // The agent's own names in the user's file.
        f.write(&f.user(), &format!("{list}{each}"));
        let (_, err, code) = f.run(&["settings", "unset", by]);
        assert_eq!(code, 0, "{err}");
        assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("dormant", "active"), "{by}: {err}");
        // Its home's settings.
        f.run(&["settings", "set", by, "active"]);
        assert_eq!(listening(&f, own), "active");
        assert_eq!(f.run(&["settings", "unset", by]).2, 0);
        assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("dormant", "active"), "{by}");
        // Its own names in a project's file.
        f.write(&f.user(), &list);
        f.write(&f.overlay(), each);
        assert_eq!(f.run(&["settings", "unset", by, "--project", "."]).2, 0);
        assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("dormant", "active"), "{by}");
        // A core value is every agent's: it stays, and the command that
        // removes it is named.
        f.write(&f.overlay(), ALL_NAMES);
        let (_, err, code) = f.run(&["settings", "unset", by, "--project", "."]);
        assert_eq!(code, 4, "{err}");
        assert!(err.contains("attend.listening is still dormant") && err.contains("`ways settings unset attend.listening --project "), "{err}");
        assert_eq!((listening(&f, own).as_str(), listening(&f, other).as_str()), ("dormant", "dormant"));
        // No file is made to take a value out of.
        let bare = Fx::new();
        assert_eq!(bare.run(&["settings", "unset", by]).2, 0);
        assert!(!bare.user().exists());
    }
}

/// A retired `attend_mod` block, which nothing reads, starts nothing when it
/// is fixed: it goes, and each value it held is named with the command that
/// sets it.
#[test]
fn fix_drops_a_retired_block_and_never_revives_it() {
    let block = "# mine\nattend_mod:\n  # why\n  listening: active\n  wake_on_cold: true\n  keepalive:\n    enabled: true\n    windows: ['Sat 10:00-14:00']\n  typo: 1\n";
    for args in [&[][..], &["--project", "."][..]] {
        let f = Fx::new();
        let file = if args.is_empty() { f.user() } else { f.overlay() };
        f.write(&file, &format!("{block}mods:\n  attend:\n    keepwarm: 'off'\n"));
        let (_, err, code) = f.run(&[&["settings", "fix", "attend.session"][..], args].concat());
        assert_eq!(code, 0, "{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# mine\nmods:\n  attend:\n    keepwarm: 'off'\n");
        for h in ["claude-code", "codex"] {
            assert_eq!(listening(&f, h), "dormant");
            assert_eq!(f.run(&["settings", "get", "attend.wake_on_cold", "--harness", h]).0, "false\n");
        }
        let at = if args.is_empty() { String::new() } else { format!(" --project {}", std::fs::canonicalize(f.root.join("proj")).unwrap().display()) };
        for (name, set) in [("listening: active", "attend.listening active"), ("wake_on_cold: true", "attend.wake_on_cold true"), ("keepalive.enabled: true", "attend.continuity.keepalive true")] {
            assert!(err.contains(&format!("dropped attend_mod.{name}, which nothing read; `ways settings set {set}{at}` sets it for every agent\n")), "{name}: {err}");
        }
        assert!(err.contains("dropped attend_mod.typo: 1, which nothing read\n"), "{err}");
        assert_eq!(f.run(&["settings", "lint"]).2, 0);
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

/// The settings file of the home `dir`, as `set --target` names it.
fn home_file(f: &Fx, dir: &std::path::Path) -> PathBuf {
    let (_, err, _) = f.run(&["settings", "set", "attend.quiet_minutes", "9", "--target", dir.to_str().unwrap()]);
    err.lines().find_map(|l| l.split_once(": ").map(|(_, p)| PathBuf::from(p)).filter(|p| p.is_file())).unwrap_or_else(|| panic!("{err}"))
}

/// A value for one agent goes in its home's settings file, under the core
/// name, and reaches that agent alone.
#[test]
fn a_value_for_one_home_reaches_that_agent_alone() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let get = |h: &str| f.run(&["settings", "get", "attend.listening", "--harness", h]).0;
    for (i, by) in ["attend.listening", CODEX].iter().enumerate() {
        let at = homes[1].to_str().unwrap();
        let (_, err, code) = f.run(&["settings", "set", by, "active", "--target", at]);
        assert_eq!(code, 0, "{err}");
        assert_eq!(err.contains("is now attend.listening"), i == 1, "{err}");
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
    assert!(err.contains("attend.keepwarm is not honoured in Codex: only the attend mod in Claude Code"), "{err}");
    let (out, err, code) = f.run(&["settings", "agents", "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let row = |k: &str, i: usize| {
        let r = &v["options"][k][i];
        [&r["harness"], &r["value"], &r["layer"], &r["honours"]].map(|x| x.as_str().map_or(x.to_string(), str::to_string)).join(" ")
    };
    assert_eq!(row("attend.listening", 0), "claude-code active user yes");
    // Codex's idle wake runs on Linux alone.
    let (short, long) = if cfg!(target_os = "linux") { ("partly", "partly") } else { ("no", "not") };
    assert_eq!(row("attend.listening", 1), format!("codex dormant default {short}"));
    assert_eq!(row("attend.keepwarm", 0), "claude-code off user yes");
    assert_eq!(row("attend.keepwarm", 1), "codex on target no");
    assert_eq!(row("ways.enabled", 1), "codex true default yes", "the ways switch is apart from attend's");
    // The text form, by a former name too, and nothing for a key no agent shares.
    let (out, _, code) = f.run(&["settings", "agents", "mods.attend.listening"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("attend.listening\n  Claude Code (") && out.contains("    value    active\n    from     user ") && out.contains("    support  honoured\n") && out.contains(&format!("    support  {long} honoured: ")), "{out}");
    for k in ["attend.keepwarm", "attend.install", "attend.headless_poll", "attend.wake_on_cold", "attend.continuity.relay", "attend.continuity.windows"] {
        assert_eq!(v["options"][k][1]["honours"], "no", "{k}: what no Codex code reads is known, not unknown");
        assert!(f.run(&["settings", "agents", k]).0.contains("    support  not honoured: "));
    }
    let (_, err, code) = f.run(&["settings", "agents", "mods.images"]);
    assert_eq!(code, 2, "{err}");
    // `help` is the one place that lists each option's former names.
    let (out, _, _) = f.run(&["settings", "help", "attend.continuity.keepalive"]);
    for was in ["harnesses.claude-code.extensions.attend.continuity.keepalive", "mods.attend.continuity.keepalive", "mods.attend.keepalive.enabled"] {
        assert!(out.contains(was), "{out}");
    }
}

/// An object that gives each agent its own value by the name it had gives
/// each that value, in either order.
#[test]
fn apply_keeps_each_agents_value_apart() {
    let claude = "mods: {attend: {listening: dormant}}\n";
    let codex = "harnesses: {codex: {extensions: {attend: {listening: active}}}}\n";
    for object in [format!("{claude}{codex}"), format!("{codex}{claude}")] {
        let f = Fx::new();
        two_homes(&f);
        f.write(&f.root.join("o.yaml"), &object);
        let o = f.root.join("o.yaml");
        let (out, err, code) = f.run(&["settings", "apply", "--file", o.to_str().unwrap()]);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("dormant", "active"), "{object}");
        // A project's file has no value for one agent: refused, with both ways out.
        let (out, _, code) = f.run(&["settings", "apply", "--file", o.to_str().unwrap(), "--project", "."]);
        assert_eq!(code, 3, "{out}");
        assert!(out.contains("ways settings set attend.listening <value> --project ") && out.contains("--target <home>"), "{out}");
        assert!(!f.overlay().exists());
    }
}

/// An object that gives an option two values for the same agents in one file
/// is refused for that option, and the rest of it is written.
#[test]
fn apply_refuses_two_values_for_one_option_in_one_file() {
    for (object, option) in [
        ("mods: {attend: {listening: active}}\nharnesses: {claude-code: {extensions: {attend: {listening: dormant}}}}\n", "attend.listening"),
        ("mods: {attend: {wake_on_cold: true}}\nattend: {wake_on_cold: false}\n", "attend.wake_on_cold"),
    ] {
        let f = Fx::new();
        two_homes(&f);
        f.write(&f.root.join("o.yaml"), &format!("{object}matching: {{}}\nsubagents: false\n").replace("matching: {}\n", ""));
        let (out, err, code) = f.run(&["settings", "apply", "--file", f.root.join("o.yaml").to_str().unwrap()]);
        assert_eq!(code, 3, "{out}{err}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let rejected = v["rejected"].as_array().unwrap();
        assert_eq!(rejected.len(), 1, "{out}");
        assert_eq!(rejected[0]["key"], option);
        assert!(rejected[0]["message"].as_str().unwrap().contains("two values"), "{out}");
        assert_eq!(v["accepted"], serde_json::json!(["ways.subagents"]), "{out}");
        for h in ["claude-code", "codex"] {
            let layer = f.run(&["settings", "get", option, "--json", "--harness", h]).0;
            assert!(layer.contains("\"layer\": \"default\""), "{option}: {layer}");
        }
    }
    // The same value twice is one value.
    let f = Fx::new();
    two_homes(&f);
    f.write(&f.root.join("o.yaml"), "mods: {attend: {listening: active}}\nharnesses: {claude-code: {extensions: {attend: {listening: active}}}}\n");
    assert_eq!(f.run(&["settings", "apply", "--file", f.root.join("o.yaml").to_str().unwrap()]).2, 0);
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("active", "dormant"));
}

/// Codex had four options under its own name. Any other key beside them
/// makes its entry fall back, as it did, so no file that left Codex dormant
/// starts it now.
#[test]
fn codexs_former_name_keeps_the_four_options_it_had() {
    let f = Fx::new();
    let held = |more: &str| format!("harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n{more}");
    f.write(&f.user(), &held("        poll_seconds: 3\n        slow_poll_seconds: 4\n        quiet_minutes: 5\n"));
    assert_eq!(listening(&f, "codex"), "active");
    let options: serde_json::Value = serde_json::from_str(&f.run(&["settings", "list", "attend.session", "--json", "--effective"]).0).unwrap();
    let options = options["keys"].as_object().unwrap();
    let four = ["listening", "poll_seconds", "slow_poll_seconds", "quiet_minutes"];
    let others: Vec<(&str, String)> = options.iter().map(|(k, v)| (k.strip_prefix("attend.").unwrap(), v["default"].to_string())).filter(|(o, _)| !four.contains(o) && *o != "install").collect();
    assert_eq!(others.len(), 22);
    for (o, default) in others {
        // A value the option takes, so the name alone is what is refused.
        f.write(&f.user(), &held(&match o.split_once('.') {
            Some((outer, inner)) => format!("        {outer}:\n          {inner}: {default}\n"),
            None => format!("        {o}: {default}\n"),
        }));
        assert_eq!(listening(&f, "codex"), "dormant", "{o}");
        let name = format!("harnesses.codex.extensions.attend.{o}");
        assert_eq!(f.run(&["settings", "get", &name]).2, 2, "{name} is no key");
    }
}

/// A former name counts in the settings of its own agent's home, and in
/// another agent's home it is read by nobody. lint names it there, with the
/// commands that set it where it counts.
#[test]
fn a_former_name_in_another_agents_home_is_read_by_nobody() {
    let f = Fx::new();
    let homes = two_homes(&f);
    // What the file of a home is called is the binary's to say.
    let file = |home: &Path| {
        let (_, err, _) = f.run(&["settings", "set", "attend.quiet_minutes", "9", "--target", home.to_str().unwrap()]);
        PathBuf::from(err.lines().find_map(|l| l.strip_prefix("target: ")).unwrap())
    };
    let files = homes.each_ref().map(|h| file(h));
    let codex = "harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n";
    let claude = "mods:\n  attend:\n    listening: active\n    wake_on_cold: true\n";
    f.write(&files[0], codex);
    f.write(&files[1], claude);
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("dormant", "dormant"));
    for h in ["claude-code", "codex"] {
        assert_eq!(f.run(&["settings", "get", "attend.wake_on_cold", "--harness", h]).0, "false\n");
    }
    let (out, _, code) = f.run(&["settings", "lint"]);
    assert_eq!(code, 3, "{out}");
    assert_eq!(out.lines().filter(|l| l.contains("nothing reads it here")).count(), 3, "{out}");
    assert!(out.contains(&format!("{}:3: mods.attend.listening: ", files[1].display())), "{out}");
    assert!(out.contains("`ways settings set mods.attend.listening active`") && out.contains(&format!("`ways settings set attend.listening active --target {}`", homes[1].display())), "{out}");
    // Each in its own home counts, active included.
    f.write(&files[0], claude);
    f.write(&files[1], codex);
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("active", "active"));
    let (out, err, code) = f.run(&["settings", "lint"]);
    assert_eq!(code, 0, "{out}{err}");
}

/// The project's file is above the agent home's, which is above the user's.
#[test]
fn the_projects_file_is_above_the_agent_homes() {
    for (i, h) in ["claude-code", "codex"].iter().enumerate() {
        let f = Fx::new();
        let home = &two_homes(&f)[i];
        let layer = || {
            let v: serde_json::Value = serde_json::from_str(&f.run(&["settings", "get", "attend.listening", "--json", "--harness", h]).0).unwrap();
            format!("{} {}", v["value"].as_str().unwrap(), v["layer"].as_str().unwrap())
        };
        assert_eq!(f.run(&["settings", "set", "attend.listening", "active"]).2, 0);
        assert_eq!(layer(), "active user", "{h}");
        assert_eq!(f.run(&["settings", "set", "attend.listening", "dormant", "--target", home.to_str().unwrap()]).2, 0);
        assert_eq!(layer(), "dormant target", "{h}");
        f.write(&f.overlay(), "attend:\n  listening: active\n");
        assert_eq!(layer(), "active project", "{h}");
    }
}

/// An option a file sets by its core name is never read from a former name
/// beside it, also where the core section falls back, and what stderr says
/// of the two is so.
#[test]
fn a_former_name_never_stands_in_for_a_core_value_that_failed() {
    let f = Fx::new();
    let get = |k: &str| {
        let (out, err, _) = f.run(&["settings", "get", k]);
        (out.trim().to_string(), err)
    };
    f.write(&f.user(), "mods:\n  attend:\n    keepalive:\n      enabled: true\n    continuity:\n      relay: 'on'\n      max_relays: 9\nattend:\n  continuity:\n    relay: 'off'\n    keepalive: false\n  listenning: active\n");
    let (relay, err) = get("attend.continuity.relay");
    assert_eq!(relay, "off", "{err}");
    assert!(err.contains("mods.attend.continuity.relay: is 'on', and attend.continuity.relay in the same file is 'off'; neither is read"), "{err}");
    assert!(!err.contains("which is the one read"), "{err}");
    assert_eq!(get("attend.continuity.keepalive").0, "false", "nor from the name before the rename");
    assert_eq!(get("attend.continuity.max_relays").0, "9", "an option the core section does not set is still read");
    // A switch whose core value is the quiet one keeps it when its section fails.
    f.write(&f.user(), "mods:\n  attend:\n    keepwarm: 'on'\nattend:\n  keepwarm: 'off'\n  typo: 1\n");
    let (v, err) = get("attend.keepwarm");
    assert!(v == "off" && err.contains("is 'off', which is the one read"), "{v}: {err}");
}

const CODEX_ENTRY: &str = "harnesses:\n  codex:\n    extensions:\n      attend:\n";

/// No repair starts an agent that was dormant. An entry that would, once
/// its bad key is gone, stays as it is, and the commands are named; what else
/// the repair covers is still repaired.
#[test]
fn fix_starts_no_agent() {
    let codex = format!("{CODEX_ENTRY}        listening: active\n        bogus: 1\n");
    let claude = "mods:\n  attend:\n    listening: active\n    keepwarm: maybe\n";
    let shared = "attend:\n  listening: active\n  bogus: 1\n";
    // Its own bad key sits in a section the repair moves.
    let moved = "mods:\n  attend:\n    listening: active\n    keepalive:\n      enabled: maybe\n";
    for (held, agents) in [(codex.as_str(), "Codex"), (claude, "Claude Code"), (shared, "Claude Code and Codex"), (moved, "Claude Code")] {
        for by in ["attend.session", "attend", "mods", "mods.attend", "harnesses", "harnesses.codex", "harnesses.codex.extensions.attend", "mods.attend.continuity", ""] {
            for args in [&[][..], &["--project", "."][..]] {
                let f = Fx::new();
                let file = if args.is_empty() { f.user() } else { f.overlay() };
                f.write(&file, held);
                let (_, err, _) = f.run(&[&["settings", "fix", by][..], args].concat());
                for h in ["claude-code", "codex"] {
                    assert_eq!(listening(&f, h), "dormant", "fix {by:?} {args:?} started {h} from\n{held}\n{err}");
                }
                let text = std::fs::read_to_string(&file).unwrap();
                assert!(text.contains("listening: active"), "the entry is left as it is: {text}");
                if by == "attend.session" {
                    assert!(err.contains(&format!("left as it is, since the repair would let {agents} start turns")), "{err}");
                    assert!(err.contains("`ways settings unset ") && err.contains("listening: active in "), "{err}");
                }
            }
        }
    }
    // The entry beside it is repaired, and so is one that says dormant, or
    // one whose agent was active before.
    let f = Fx::new();
    f.write(&f.user(), &format!("mods:\n  attend:\n    keepwarm: maybe\n{codex}"));
    let (_, err, code) = f.run(&["settings", "fix", "attend.session"]);
    assert_eq!(code, 3, "{err}");
    let text = std::fs::read_to_string(f.user()).unwrap();
    assert!(text.contains("keepwarm: off") && text.contains("bogus: 1"), "{text}");
    f.write(&f.user(), &codex.replace("active", "dormant"));
    assert_eq!(f.run(&["settings", "fix", "attend.session"]).2, 0);
    f.write(&f.user(), "attend:\n  listening: active\n");
    f.write(&f.overlay(), &codex);
    assert_eq!(f.run(&["settings", "fix", "attend.session", "--project", "."]).2, 0, "Codex was active already");
}

/// A former name covers the entry of the agent that had it, and no other.
#[test]
fn fix_by_a_former_name_repairs_that_agents_entry_alone() {
    let held = format!("attend:\n  quiet_minutes: 0\nmods:\n  attend:\n    keepwarm: maybe\n{CODEX_ENTRY}        poll_seconds: 0\n");
    for (by, fixed) in [("mods.attend", "keepwarm: off"), ("harnesses.codex.extensions.attend", "poll_seconds: 5")] {
        let f = Fx::new();
        f.write(&f.user(), &held);
        f.run(&["settings", "fix", by]);
        let text = std::fs::read_to_string(f.user()).unwrap();
        let left = ["quiet_minutes: 0", "keepwarm: maybe", "poll_seconds: 0"].iter().filter(|k| text.contains(**k)).count();
        assert!(text.contains(fixed) && left == 2, "{by}: {text}");
    }
}

/// Where a home's settings are also another agent's, or everyone's, a value
/// for one agent has no file of its own: a former name writes and clears
/// nothing there.
#[test]
fn a_former_name_writes_nothing_to_a_file_another_agent_reads() {
    let targets = |claude: &str, codex: &str| format!("targets:\n  - path: {}\n    harness: claude-code\n{claude}  - path: {}\n    harness: codex\n{codex}", "~/.claude", "~/.codex");
    type Config = fn(&Fx) -> String;
    let cases: [(&str, Config); 4] = [
        ("one file for both", |f| format!("    config: {}\n", f.root.join("shared.yaml").display())),
        ("one file by two paths", |f| {
            std::os::unix::fs::symlink(f.root.join("shared.yaml"), f.root.join("link.yaml")).unwrap();
            format!("    config: {}\n", f.root.join("shared.yaml").display())
        }),
        ("the user file", |f| format!("    config: {}\n", f.user().display())),
        ("one directory for both", |_| String::new()),
    ];
    for (case, config) in cases {
        for (by, own) in [(CLAUDE, "claude-code"), (CODEX, "codex")] {
            let f = Fx::new();
            std::fs::create_dir_all(f.root.join("home/.codex")).unwrap();
            f.write(&f.root.join("shared.yaml"), "attend:\n  listening: dormant\n");
            let c = config(&f);
            let mut list = targets(&c, &c);
            if case == "one file by two paths" {
                list = targets(&c, &c.replace("shared.yaml", "link.yaml"));
            }
            if case == "one directory for both" {
                std::fs::remove_dir(f.root.join("home/.codex")).unwrap();
                std::os::unix::fs::symlink(f.root.join("home/.claude"), f.root.join("home/.codex")).unwrap();
            }
            f.write(&f.user(), &list);
            let all = |f: &Fx| [f.user(), f.root.join("shared.yaml")].map(|p| std::fs::read_to_string(p).unwrap());
            let before = all(&f);
            f.write(&f.root.join("o.yaml"), &match own {
                "codex" => format!("{CODEX_ENTRY}        listening: active\n"),
                _ => "mods: {attend: {listening: active}}\n".to_string(),
            });
            let o = f.root.join("o.yaml");
            for args in [vec!["settings", "set", by, "active"], vec!["settings", "unset", by], vec!["settings", "apply", "--file", o.to_str().unwrap()]] {
                let (out, err, code) = f.run(&args);
                assert_eq!(code, if args[1] == "apply" { 3 } else { 2 }, "{case}: {args:?}: {out}{err}");
                assert!(format!("{out}{err}").contains("also read by"), "{case}: {args:?}: {out}{err}");
                assert_eq!(all(&f), before, "{case}: {args:?}");
                for h in ["claude-code", "codex"] {
                    assert_eq!(listening(&f, h), "dormant", "{case}: {args:?}");
                }
            }
        }
    }
}

/// Where an object's value of an option for one agent is refused, the option
/// is refused whole: a shared value beside it would reach that agent.
#[test]
fn apply_refuses_an_option_whole() {
    let f = Fx::new();
    // Codex has no home among the targets.
    f.write(&f.user(), "targets:\n  - path: ~/.claude\n    harness: claude-code\n");
    let before = std::fs::read_to_string(f.user()).unwrap();
    let o = f.root.join("o.yaml");
    f.write(&o, &format!("attend: {{listening: active, quiet_minutes: 4}}\n{CODEX_ENTRY}        listening: dormant\n"));
    let (out, err, code) = f.run(&["settings", "apply", "--file", o.to_str().unwrap()]);
    assert_eq!(code, 3, "{out}{err}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["accepted"], serde_json::json!(["attend.quiet_minutes"]), "{out}");
    assert!(v["rejected"].as_array().unwrap().iter().all(|r| r["key"] == "attend.listening"), "{out}");
    assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("dormant", "dormant"));
    assert_eq!(std::fs::read_to_string(f.user()).unwrap(), format!("{before}attend:\n  quiet_minutes: 4\n"));
}

/// A key no home or project keeps is refused for one, and changes nothing.
#[test]
fn a_key_of_the_machine_is_refused_for_one_home() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let before = std::fs::read_to_string(f.user()).unwrap();
    let config = f.root.join("xdg/config/agent-ways");
    for (key, value) in [("gate.engine", "claude-code"), ("gate.engine", "anthropic"), ("mods.ways-judge.install", "true"), ("attend.chat.mouse", "false"), ("ways.event_retention_days", "9"), ("install.manage_mode", "commit")] {
        for at in [["--target", homes[1].to_str().unwrap()], ["--project", "."]] {
            let (_, err, code) = f.run(&[&["settings", "set", key, value][..], &at].concat());
            assert!(code == 2 || code == 3 && key == "mods.ways-judge.install", "set {key} {at:?}: {code} {err}");
            let (_, err, code) = f.run(&[&["settings", "unset", key][..], &at].concat());
            assert!(code == 2 || code == 3 && key == "mods.ways-judge.install", "unset {key} {at:?}: {code} {err}");
            assert_eq!(std::fs::read_to_string(f.user()).unwrap(), before, "{key} {at:?}");
            assert_eq!(std::fs::read_dir(&config).unwrap().count(), 1, "{key} {at:?} wrote another file");
        }
    }
}

/// An unset that would start an agent, by uncovering an active below it, is
/// refused, and names that value and what turns it off. Any other value it
/// uncovers is said to be the one now.
#[test]
fn unset_starts_no_agent() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let list = std::fs::read_to_string(f.user()).unwrap();
    let codex = homes[1].to_str().unwrap();
    // The user's active, turned off for one home and in one project.
    f.write(&f.user(), &format!("{list}attend:\n  listening: active\n  quiet_minutes: 7\n"));
    assert_eq!(f.run(&["settings", "set", "attend.listening", "dormant", "--target", codex]).2, 0);
    f.run(&["settings", "set", "attend.quiet_minutes", "9", "--target", codex]);
    for args in [vec!["settings", "unset", CODEX], vec!["settings", "unset", "attend.listening", "--target", codex]] {
        let (_, err, code) = f.run(&args);
        assert_eq!(code, 3, "{args:?}: {err}");
        assert!(err.contains("would let Codex start turns") && err.contains("nothing written"), "{args:?}: {err}");
        assert!(err.contains(&format!("attend.listening: active in {}", f.user().display())) && err.contains("`ways settings unset attend.listening`"), "{args:?}: {err}");
        assert_eq!(listening(&f, "codex"), "dormant");
    }
    f.write(&f.overlay(), "attend:\n  listening: dormant\n");
    let (_, err, code) = f.run(&["settings", "unset", "attend.listening", "--project", "."]);
    assert_eq!(code, 3, "{err}");
    assert!(err.contains("would let Claude Code start turns") && !err.contains("Codex"), "Codex's home still says dormant: {err}");
    assert_eq!(listening(&f, "claude-code"), "dormant");
    // The value beneath is one agent's own.
    f.write(&f.user(), &format!("{list}mods:\n  attend:\n    listening: active\n"));
    let (_, err, code) = f.run(&["settings", "unset", "attend.listening", "--project", "."]);
    assert_eq!(code, 3, "{err}");
    assert!(err.contains("mods.attend.listening: active in ") && err.contains("`ways settings unset mods.attend.listening`"), "{err}");
    // The command it names turns it off, and then the unset goes through.
    // Exit 4 is the project's dormant, which decides the option until then.
    assert_eq!(f.run(&["settings", "unset", "mods.attend.listening"]).2, 4);
    assert_eq!(f.run(&["settings", "unset", "attend.listening", "--project", "."]).2, 0);
    assert_eq!(listening(&f, "claude-code"), "dormant");
    // An option that starts nothing: the value now, not "still".
    f.write(&f.user(), &format!("{list}attend:\n  quiet_minutes: 7\n"));
    let (_, err, _) = f.run(&["settings", "unset", "harnesses.codex.extensions.attend.quiet_minutes"]);
    assert!(err.contains("attend.quiet_minutes is now 7 for Codex") && !err.contains("still"), "{err}");
}

/// A write of another option starts no agent either: a bad value that kept
/// its section from being read may not be mended while the section says
/// active. Naming listening itself is the user's choice.
#[test]
fn a_write_of_another_option_starts_no_agent() {
    let held = "attend:\n  listening: active\n  quiet_minutes: 0\n";
    for at in [&[][..], &["--project", "."][..]] {
        let f = Fx::new();
        let file = if at.is_empty() { f.user() } else { f.overlay() };
        f.write(&file, held);
        let o = f.root.join("o.yaml");
        f.write(&o, "attend: {quiet_minutes: 5}\n");
        for (args, want) in [(vec!["set", "attend.quiet_minutes", "5"], 3), (vec!["unset", "attend.quiet_minutes"], 3), (vec!["apply", "--file", o.to_str().unwrap()], 3)] {
            let (out, err, code) = f.run(&[&["settings"][..], &args, at].concat());
            assert_eq!(code, want, "{args:?}: {out}{err}");
            let said = format!("{out}{err}");
            assert!(said.contains("would let Claude Code and Codex start turns") && said.contains("`ways settings unset attend.listening"), "{args:?}: {said}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), held, "{args:?}");
        }
        f.write(&o, "attend: {listening: active, quiet_minutes: 5}\n");
        assert_eq!(f.run(&[&["settings", "apply", "--file", o.to_str().unwrap()][..], at].concat()).2, 0);
        assert_eq!((listening(&f, "claude-code").as_str(), listening(&f, "codex").as_str()), ("active", "active"));
    }
}

/// attend's own switch: one name for every agent, on by default, apart from
/// the ways switch, and set for one agent alone in its home's settings.
#[test]
fn attend_has_its_own_switch_for_every_agent_and_for_one() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let codex = homes[1].to_str().unwrap();
    let get = |k: &str, h: &str| f.run(&["settings", "get", k, "--harness", h]).0.trim().to_string();
    let both = |k: &str| (get(k, "claude-code"), get(k, "codex"));
    let is = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(both("attend.enabled"), is("true", "true"));
    assert_eq!(f.run(&["settings", "set", "attend.enabled", "false", "--target", codex]).2, 0);
    assert_eq!((both("attend.enabled"), both("ways.enabled")), (is("true", "false"), is("true", "true")));
    assert_eq!(f.run(&["settings", "set", "ways.enabled", "false", "--target", codex]).2, 0);
    assert_eq!(f.run(&["settings", "set", "attend.enabled", "true", "--target", codex]).2, 0);
    assert_eq!((both("attend.enabled"), both("ways.enabled")), (is("true", "true"), is("true", "false")));
    let (out, err, code) = f.run(&["settings", "agents", "attend.enabled"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(out.matches("support  honoured\n").count(), 2, "{out}");
    // A value that is no switch reads as off, and leaves the ways switch.
    f.write(&f.overlay(), "attend: {enabled: perhaps}\n");
    assert_eq!((both("attend.enabled"), get("ways.enabled", "claude-code").as_str()), (is("false", "false"), "true"));
}

/// Switching attend on says what it starts, so it may. An unset that would
/// uncover it, and a repair, may not.
#[test]
fn attends_switch_comes_back_on_only_by_name() {
    let f = Fx::new();
    let homes = two_homes(&f);
    let list = std::fs::read_to_string(f.user()).unwrap();
    let codex = homes[1].to_str().unwrap();
    f.write(&f.user(), &format!("{list}attend:\n  listening: active\n"));
    assert_eq!(f.run(&["settings", "set", "attend.enabled", "false", "--target", codex]).2, 0);
    let (_, err, code) = f.run(&["settings", "unset", "attend.enabled", "--target", codex]);
    assert_eq!(code, 3, "{err}");
    assert!(err.contains("would let Codex start turns") && !err.contains("Claude Code"), "{err}");
    let (_, err, code) = f.run(&["settings", "set", "attend.enabled", "true", "--target", codex]);
    assert_eq!(code, 0, "{err}");
    f.write(&f.user(), &format!("{list}attend:\n  listening: active\n  enabled: perhaps\n"));
    let (_, err, _) = f.run(&["settings", "fix", "attend.session"]);
    assert_eq!(f.run(&["settings", "get", "attend.enabled", "--harness", "claude-code"]).0, "false\n", "{err}");
}

/// Relay starts turns too, so no write, unset or repair of another option
/// turns it on either.
#[test]
fn a_write_of_another_option_turns_no_relay_on() {
    let held = "attend:\n  quiet_minutes: 0\n  continuity:\n    relay: 'on'\n";
    let relay = |f: &Fx| f.run(&["settings", "get", "attend.continuity.relay", "--harness", "claude-code"]).0.trim().to_string();
    for args in [&["set", "attend.quiet_minutes", "5"][..], &["unset", "attend.quiet_minutes"], &["fix", "attend.session"], &["set", "attend.listening", "active"]] {
        let f = Fx::new();
        // Naming listening does not name relay.
        let held = if args[1] == "attend.listening" { held.replace("quiet_minutes: 0", "listening: on") } else { held.to_string() };
        f.write(&f.user(), &held);
        assert_eq!(relay(&f), "off");
        let (_, err, code) = f.run(&[&["settings"][..], args].concat());
        assert_eq!((code, relay(&f).as_str()), (3, "off"), "{args:?}: {err}");
        assert!(err.contains("would let Claude Code start turns. attend.continuity.relay: on in "), "{args:?}: {err}");
        assert!(err.contains("`ways settings unset attend.continuity.relay` turns it off; then run this again"), "{args:?}: {err}");
        assert_eq!(std::fs::read_to_string(f.user()).unwrap(), held, "{args:?}");
    }
    // An unset that uncovers it, and a write that names it.
    let f = Fx::new();
    f.write(&f.user(), "attend:\n  continuity:\n    relay: 'on'\n");
    f.write(&f.overlay(), "attend:\n  continuity:\n    relay: 'off'\n");
    assert_eq!(f.run(&["settings", "unset", "attend.continuity.relay", "--project", "."]).2, 3);
    assert_eq!(f.run(&["settings", "set", "attend.continuity.relay", "on", "--project", "."]).2, 0);
    assert_eq!(relay(&f), "on");
}

/// `apply` checks every file before it writes one: a file that takes none of
/// its keys refuses them, with or without `--dry-run`, each option whole,
/// and the keys of the other files are written.
#[test]
fn apply_checks_every_file_before_it_writes() {
    for dry in [&[][..], &["--dry-run"][..]] {
        let f = Fx::new();
        let homes = two_homes(&f);
        // The Codex home's own file holds an active that a mended
        // poll_seconds would let count.
        let own = home_file(&f, &homes[1]);
        let held = "attend:\n  listening: active\n  poll_seconds: 0\n";
        f.write(&own, held);
        let before = std::fs::read_to_string(f.user()).unwrap();
        let o = f.root.join("o.yaml");
        f.write(&o, &format!("attend: {{quiet_minutes: 4, poll_seconds: 9}}\nevent_retention_days: 9\n{CODEX_ENTRY}        poll_seconds: 7\n"));
        let (out, err, code) = f.run(&[&["settings", "apply", "--file", o.to_str().unwrap()][..], dry].concat());
        assert_eq!(code, 3, "{out}{err}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let mut accepted: Vec<&str> = v["accepted"].as_array().unwrap().iter().filter_map(|k| k.as_str()).collect();
        accepted.sort();
        assert_eq!(accepted, ["attend.quiet_minutes", "ways.event_retention_days"], "{out}");
        assert!(v["error"].is_null() && v["rejected"].as_array().unwrap().iter().all(|r| r["key"] == "attend.poll_seconds"), "{out}");
        assert!(out.contains("would let Codex start turns"), "{out}");
        assert_eq!(v["written"].as_object().unwrap().len(), 1, "{out}");
        assert_eq!(std::fs::read_to_string(&own).unwrap(), held);
        let user = std::fs::read_to_string(f.user()).unwrap();
        assert!(!user.contains("poll_seconds") && user.contains("quiet_minutes: 4") == dry.is_empty(), "{user}");
        assert_eq!(user == before, !dry.is_empty(), "{user}");
    }
}

/// The attend mod's install and uninstall write through the same check. An
/// off goes through, since the mod that would listen goes with it.
#[test]
fn installing_the_mod_starts_no_agent() {
    let held = "attend:\n  install: nope\n  listening: active\n";
    let f = Fx::new();
    let homes = two_homes(&f);
    let home = homes[0].to_str().unwrap();
    std::fs::create_dir_all(&homes[0]).unwrap();
    let own = home_file(&f, &homes[0]);
    f.write(&own, held);
    let (out, err, code) = f.run(&["manage", "mod", "install", "attend", "--commit"]);
    assert_eq!(listening(&f, "claude-code"), "dormant", "{out}{err}");
    assert_ne!(code, 0, "{out}{err}");
    assert!(err.contains("would let Claude Code start turns") && err.contains("then run this again"), "{out}{err}");
    assert_eq!(std::fs::read_to_string(&own).unwrap(), held);
    let (out, err, _) = f.run(&["manage", "mod", "uninstall", "attend", "--target", home, "--commit"]);
    assert_eq!(std::fs::read_to_string(&own).unwrap(), "attend:\n  install: false\n  listening: active\n", "{out}{err}");
    // Installed again, the active that stayed is named.
    let (out, err, _) = f.run(&["manage", "mod", "install", "attend", "--commit"]);
    assert!(err.contains("attend can start turns in ") && err.contains("attend.listening: active in "), "{out}{err}");
    // In the user file the off would start Codex, which has no mod.
    f.write(&own, "");
    let list = std::fs::read_to_string(f.user()).unwrap();
    let list = &list[..list.find("attend:").unwrap_or(list.len())];
    f.write(&f.user(), &format!("{list}{held}"));
    let (out, err, _) = f.run(&["manage", "mod", "uninstall", "attend", "--commit"]);
    assert!(err.contains("would let Codex start turns"), "{out}{err}");
    assert_eq!(listening(&f, "codex"), "dormant");
}

/// Adding or enabling a home whose settings already let attend start turns
/// says so.
#[test]
fn adding_a_home_says_what_starts_turns_there() {
    let f = Fx::new();
    two_homes(&f);
    let other = f.root.join("home/.claude-too");
    std::fs::create_dir_all(&other).unwrap();
    let list = std::fs::read_to_string(f.user()).unwrap();
    f.write(&f.user(), &format!("{list}  - path: {}\n    harness: claude-code\n", other.display()));
    f.write(&home_file(&f, &other), "attend:\n  listening: active\n");
    f.write(&f.user(), &list);
    let (out, err, _) = f.run(&["manage", "target", "add", other.to_str().unwrap(), "--harness", "claude-code", "--commit"]);
    let said = |err: &str| err.lines().filter(|l| l.contains("attend can start turns in ") && l.contains("attend.listening: active in ")).count();
    assert_eq!(said(&err), 1, "{out}{err}");
    // So does enabling it, and disabling it does not.
    for (verb, times) in [("disable", 0), ("enable", 1)] {
        let (out, err, _) = f.run(&["manage", "target", verb, other.to_str().unwrap(), "--commit"]);
        assert_eq!(said(&err), times, "{verb}: {out}{err}");
    }
}
