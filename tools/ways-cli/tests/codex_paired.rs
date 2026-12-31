// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Paired fixtures: the same input through Claude Code's hooks and through
//! Codex's host gives the same ways guidance.
//!
//! Each pair sends a Codex hook payload (the sanitized codex-cli 0.177.4
//! captures in `harness-codex/tests/fixtures`) through Codex's host, and
//! the payload Claude Code would send for the same act through `ways hook`,
//! the hooks Claude Code runs. Codex's host is composed here in process as
//! `agent-ways-codex` composes it: harness-codex decodes and renders, its
//! tool mapping turns `apply_patch` into one file event per path, and
//! ways-hooks runs the lanes in this crate's `ways` binary. Both sides read
//! one small corpus under a home of their own, and each uses a session of
//! its own, so neither sees the other's disclosure state.
//!
//! Claude Code runs one hook script per lane and hands the model each
//! one's context; the Claude side joins those contexts in lane order with
//! the separator Codex's host puts between lanes.
//!
//! References:
//! - ADR-420 item 1: paired fixtures, one per harness, show the same shared
//!   outcome from each host for the same input.
//! - ADR-420 item 2, Inject: a tool that names several files is split into
//!   one path per file before any file rule runs.

use harness_api::{HookEvent, HookOutput};
use hook_host::{Deadline, Operation, Part};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The operations of `agent-ways-codex`, as its `main.rs` lists them.
static OPERATIONS: [Operation; 2] = [ways_guidance, attend_not_yet];

fn ways_guidance(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    ways_hooks::inject(harness_api::HarnessKind::Codex, &harness_codex::map_tools(event), deadline, budget)
}

fn attend_not_yet(_: &HookEvent, _: &Deadline, budget: usize) -> Part {
    Part::new(HookOutput::new(budget))
}

/// One test's home, project, runtime directory and corpus, under a base
/// directory of its own that is removed when the test ends. Codex's host
/// runs in this process and reaches `ways` through the process's
/// environment, so a fixture holds a lock for its test's whole run and sets
/// the environment under it: the tests of this file run one at a time.
struct Fixture {
    _serial: std::sync::MutexGuard<'static, ()>,
    base: PathBuf,
    project: PathBuf,
}

/// The corpus: a core posture and one way per lane. `paired/txt` matches
/// both files of the patch; `paired/one` and `paired/two` one each.
/// `paired/chk` and its check match a `.chk` file.
const WAYS: [(&str, &str); 6] = [
    ("paired/probe", "pattern: \\bprobe\\b"),
    ("paired/printenv", "commands: ^printenv\\b"),
    ("paired/txt", "files: \\.txt$"),
    ("paired/one", "files: one\\.txt$"),
    ("paired/two", "files: two\\.txt$"),
    ("paired/chk", "files: \\.chk$"),
];

const CORE: &str = "Paired fixture core posture.";

/// What ends a core posture the engine cut to the budget.
const CUT_NOTE: &str = "[Cut to fit this hook's size limit.]";

/// The check beside `paired/chk`.
const CHECK: &str = "Check marker chk.";

impl Fixture {
    /// The small fixture core and no macro.
    fn new() -> Fixture {
        Fixture::with_core(&format!("---\nname: core\n---\n{CORE}\n"), None)
    }

    /// `core` as `core.md`, and a `macro.sh` that prints `macro_bytes`
    /// bytes, as the shipped one prints the ways table.
    fn with_core(core: &str, macro_bytes: Option<usize>) -> Fixture {
        static SERIAL: Mutex<()> = Mutex::new(());
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::temp_dir().join(format!("ways-codex-paired-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let project = base.join("project");
        std::fs::create_dir_all(project.join(".agents")).unwrap();
        std::fs::write(project.join(".agents/ways.yaml"), "").unwrap();
        let ways = home.join(".local/share/agent-ways/hooks/ways");
        std::fs::create_dir_all(&ways).unwrap();
        std::fs::write(ways.join("core.md"), core).unwrap();
        if let Some(n) = macro_bytes {
            let script = ways.join("macro.sh");
            std::fs::write(&script, format!("#!/bin/sh\nhead -c {n} /dev/zero | tr '\\0' 'm'\n")).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        for (id, trigger) in WAYS {
            let name = id.rsplit('/').next().unwrap();
            let dir = ways.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("{name}.md")),
                format!("---\ndescription: {name} guidance\nvocabulary: {name} words\n{trigger}\nscope: agent\nrefire: 0.15\n---\n# Marker {id}\n"),
            )
            .unwrap();
        }
        std::fs::write(ways.join("paired/chk/chk.check.md"), format!("---\nfiles: \\.chk$\nscope: agent\n---\n## check\n{CHECK}\n")).unwrap();
        let runtime = base.join("run");
        std::fs::create_dir_all(&runtime).unwrap();
        let vars = [
            ("HOME", home.clone()),
            ("CODEX_HOME", home.join("codex-work")),
            ("USERPROFILE", home.clone()),
            ("XDG_RUNTIME_DIR", runtime),
            ("XDG_CACHE_HOME", home.join(".cache")),
            ("XDG_STATE_HOME", home.join(".local/state")),
            ("XDG_CONFIG_HOME", home.join(".config")),
            ("XDG_DATA_HOME", home.join(".local/share")),
            ("XDG_BIN_HOME", home.join(".local/bin")),
            ("WAYS_BIN", PathBuf::from(env!("CARGO_BIN_EXE_ways"))),
        ];
        for (key, value) in vars {
            std::env::set_var(key, value);
        }
        for var in ["CLAUDE_AGENT_ID", "CLAUDE_SESSION_ID", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CONFIG_DIR", "CLAUDE_PROJECT_DIR", "WAYS_AGENT_SOCK", "WAYS_CLAUDE_BIN"] {
            std::env::remove_var(var);
        }
        Fixture { _serial: serial, base, project }
    }

    /// Writes `body` as the corpus's core `macro.sh`.
    #[cfg(unix)]
    fn write_macro(&self, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let script = self.base.join("home/.local/share/agent-ways/hooks/ways/macro.sh");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Replaces the corpus's `core.md`.
    fn write_core(&self, core: &str) {
        std::fs::write(self.base.join("home/.local/share/agent-ways/hooks/ways/core.md"), core).unwrap();
    }

    /// Whether the record of Codex session `session`'s main agent, under the
    /// name its member id gives, says it was shown `way`.
    fn shown(&self, session: &str, way: &str) -> bool {
        let path = self.state("refire-counts").join(member(session)).join("main.json");
        let record: Value = std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
        record.get(way).is_some()
    }

    /// The rows of the log `name` (`events` or `decisions`) about `session`.
    fn rows(&self, name: &str, session: &str) -> Vec<Value> {
        let path = self.base.join(format!("home/.local/state/agent-ways/{name}.jsonl"));
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["session"].as_str() == Some(session))
            .collect()
    }

    /// The `event` rows about `session`, oldest first.
    fn events(&self, event: &str, session: &str) -> Vec<Value> {
        self.rows("events", session).into_iter().filter(|r| r["event"] == event).collect()
    }

    /// Registers the MCP server with both harnesses, each in its own file,
    /// as their activations leave it.
    fn offer_the_tools(&self) {
        let home = self.base.join("home");
        let server = home.join(".local/share/agent-ways/bin").join(format!("ways-mcp{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(home.join(".claude.json"), json!({"mcpServers": {"agent-ways": {"command": server}}}).to_string()).unwrap();
        self.claude_settings("{}");
        self.codex_settings("");
    }

    fn claude_settings(&self, text: &str) {
        let dir = self.base.join("home/.claude");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), text).unwrap();
    }

    /// Codex's settings with the plugin on, and `server` in the table of its
    /// MCP server.
    fn codex_settings(&self, server: &str) {
        let dir = self.base.join("home/codex-work");
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!("[plugins.\"agent-ways@agent-ways\"]\nenabled = true\n[plugins.\"agent-ways@agent-ways\".mcp_servers.agent-ways]\n{server}\n");
        std::fs::write(dir.join("config.toml"), text).unwrap();
    }

    /// The store `name` under the state root, such as `refire-counts`.
    fn state(&self, name: &str) -> PathBuf {
        self.base.join("home/.local/state/agent-ways").join(name)
    }

    /// The names of the entries in the store `name` under the state root.
    fn state_entries(&self, name: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.state(name))
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_str().map(str::to_string)).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    /// The runtime folder named `name` under the sessions root.
    fn folder(&self, name: &str) -> PathBuf {
        self.base.join("run/agent-ways/sessions").join(name)
    }

    /// The names of the folders under the sessions root.
    fn folders(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.base.join("run/agent-ways/sessions"))
            .map(|d| d.flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect())
            .unwrap_or_default();
        names.sort();
        names
    }

    /// The check's fire count for Codex session `session`'s main agent.
    fn check_count(&self, session: &str, check: &str) -> u64 {
        let path = self.folder(&member(session)).join(format!("check-fires/{check}/.value"));
        std::fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The member id of Codex thread `thread`: the name of its runtime folder.
fn member(thread: &str) -> String {
    harness_api::MemberId::derive(harness_api::HarnessKind::Codex, &harness_api::NativeId::new(thread).unwrap()).to_string()
}

/// A session id for one side of one pair.
fn session(tag: &str) -> String {
    format!("paired-{tag}")
}

/// A Codex fixture payload, in this fixture's project and `session`.
fn codex_payload(f: &Fixture, name: &str, session: &str) -> Vec<u8> {
    let path = format!("{}/../harness-codex/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let mut v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    v["session_id"] = json!(session);
    v["cwd"] = json!(f.project.to_str().unwrap());
    serde_json::to_vec(&v).unwrap()
}

/// What Codex's host writes for `payload`, as Codex reads it.
fn codex(payload: &[u8]) -> String {
    let mut out = Vec::new();
    harness_codex::host().run(payload, &mut out, &OPERATIONS).expect("the host answers");
    String::from_utf8(out).unwrap()
}

/// The guidance in Codex's output: its `additionalContext`, empty for none.
fn codex_context(payload: &[u8]) -> String {
    let out = codex(payload);
    if out.is_empty() {
        return String::new();
    }
    let v: Value = serde_json::from_str(&out).unwrap();
    v["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_string()
}

/// The guidance Claude Code receives from the hook `script` (a `ways hook`
/// event) for `payload`, empty for none.
fn claude_hook(f: &Fixture, script: &str, payload: Value) -> String {
    let project = &f.project;
    let mut child = Command::new(env!("CARGO_BIN_EXE_ways"))
        .args(["hook", script])
        .current_dir(project)
        .env("PWD", project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(payload.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "ways hook {script}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter_map(|v| v["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string))
        .collect::<Vec<_>>()
        .join(ways_hooks::SEPARATOR)
}

/// The contexts of several Claude Code hooks, joined as Codex's host joins
/// its lanes.
fn claude(f: &Fixture, hooks: &[(&str, Value)]) -> String {
    hooks.iter().map(|(script, payload)| claude_hook(f, script, payload.clone())).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(ways_hooks::SEPARATOR)
}

/// A Claude Code payload for `session` in the fixture's project.
fn claude_payload(f: &Fixture, session: &str, fields: Value) -> Value {
    let mut v = json!({ "session_id": session, "cwd": f.project.to_str().unwrap() });
    v.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    v
}

fn marker(id: &str) -> String {
    format!("# Marker {id}")
}

fn count(text: &str, needle: &str) -> usize {
    text.matches(needle).count()
}

#[test]
fn a_session_start_shows_the_same_core_posture() {
    let f = Fixture::new();
    let (c, x) = (session("start-claude"), session("start-codex"));
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let claude = claude(&f, &[("session-start", claude_payload(&f, &c, start.clone())), ("state", claude_payload(&f, &c, start))]);
    let codex = codex_context(&codex_payload(&f, "session-start", &x));
    assert!(codex.contains(CORE), "{codex}");
    assert_eq!(codex, claude);
}

/// The state lane checks a way's `when:` block, and a project's own ways
/// reach both hosts.
#[test]
fn a_state_way_fires_only_where_its_when_block_holds() {
    let f = Fixture::new();
    std::fs::create_dir_all(f.project.join("docs")).unwrap();
    std::fs::write(f.project.join("present.txt"), "").unwrap();
    std::fs::write(f.project.join("docs/a.md"), "").unwrap();
    let ways = [
        ("bare", String::new()),
        ("met", "when:\n  file_exists: present.txt\n".to_string()),
        ("here", format!("when:\n  project: {}\n", f.project.display())),
        ("glob", "when:\n  file_exists: docs/*.md\n".to_string()),
        ("noglob", "when:\n  file_exists: docs/*.txt\n".to_string()),
        ("nofile", "when:\n  file_exists: absent.txt\n".to_string()),
        ("elsewhere", "when:\n  project: /nonexistent\n".to_string()),
    ];
    for (name, when) in &ways {
        let dir = f.project.join(".agents/ways/gated").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{name}.md")),
            format!("---\ndescription: {name} guidance\ntrigger: session-start\nscope: agent\nrefire: 0.15\n{when}---\n# Heading\n\nGATED-{name}.\n"),
        )
        .unwrap();
    }
    let (c, x) = (session("when-claude"), session("when-codex"));
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let claude = claude(&f, &[("session-start", claude_payload(&f, &c, start.clone())), ("state", claude_payload(&f, &c, start))]);
    let codex = codex_context(&codex_payload(&f, "session-start", &x));
    for (host, text) in [("claude", &claude), ("codex", &codex)] {
        for name in ["bare", "met", "here", "glob"] {
            assert_eq!(count(text, &format!("GATED-{name}.")), 1, "{host}, {name}: {text}");
        }
        for name in ["nofile", "noglob", "elsewhere"] {
            assert_eq!(count(text, &format!("GATED-{name}.")), 0, "{host}, {name}: {text}");
        }
    }
}

#[test]
fn each_host_reads_only_its_own_target_and_language_settings() {
    let directive = "All file output (commit messages, comments, documentation, PR descriptions) must be in English regardless of interface language setting.";
    let f = Fixture::with_core(&format!("---\nname: core\n---\n{directive}\n"), None);
    let home = f.base.join("home");
    let config = home.join(".config/agent-ways");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(f.project.join(".claude")).unwrap();
    std::fs::write(f.project.join(".claude/settings.json"), r#"{"language":"French"}"#).unwrap();
    let start = |name| codex_context(&codex_payload(&f, "session-start", &session(name)));
    let claude_start = |name| {
        let payload = claude_payload(&f, &session(name), json!({"hook_event_name":"SessionStart", "source":"startup"}));
        claude(&f, &[("session-start", payload.clone()), ("state", payload)])
    };
    // The user has both homes. Only Claude Code should consult its own
    // project file when ways.language is auto.
    assert!(claude_start("claude-auto").contains("must be in French"));
    let auto = start("codex-auto");
    assert!(auto.contains("All file output") && !auto.contains("must be in French"), "{auto}");

    // Give the two targets distinct ways configurations. The Codex one
    // uses the non-default home selected by its environment variable.
    let targets = json!({"targets":[
        {"path":"~/.claude", "config":"~/.config/agent-ways/claude.yaml"},
        {"path":"~/codex-work", "harness":"codex", "config":"~/.config/agent-ways/codex.yaml"}
    ]});
    std::fs::write(config.join("config.yaml"), targets.to_string()).unwrap();
    std::fs::write(config.join("claude.yaml"), "language: es\n").unwrap();
    std::fs::write(config.join("codex.yaml"), "language: ja\n").unwrap();
    let c = claude_start("claude-configured");
    let x = start("codex-configured");
    assert!(c.contains("must be in Spanish"), "{c}");
    assert!(x.contains("must be in Japanese"), "{x}");
}

/// One option, `enabled`, set for one agent: the settings file of its home.
/// Attend's half of the Codex host reads no ways switch, so it still runs.
#[test]
fn ways_switch_off_for_one_agent_and_stay_on_for_the_other() {
    let f = Fixture::with_core("---\nname: core\n---\nCORE-SHOWN\n", None);
    let config = f.base.join("home/.config/agent-ways");
    std::fs::create_dir_all(&config).unwrap();
    let targets = json!({"targets":[
        {"path":"~/.claude", "config":"~/.config/agent-ways/claude.yaml"},
        {"path":"~/codex-work", "harness":"codex", "config":"~/.config/agent-ways/codex.yaml"}
    ]});
    let codex_start = |name: &str| codex(&codex_payload(&f, "session-start", &session(name)));
    let claude_start = |name: &str| {
        let payload = claude_payload(&f, &session(name), json!({"hook_event_name":"SessionStart", "source":"startup"}));
        claude(&f, &[("session-start", payload.clone()), ("state", payload)])
    };
    std::fs::write(config.join("config.yaml"), targets.to_string()).unwrap();
    assert!(codex_start("switch-codex-on").contains("CORE-SHOWN"));

    std::fs::write(config.join("codex.yaml"), "enabled: false\n").unwrap();
    let off = codex_start("switch-codex-off");
    assert!(!off.contains("CORE-SHOWN"), "{off}");
    assert!(claude_start("switch-claude-on").contains("CORE-SHOWN"));

    // The other way round: off for everyone, on for one agent.
    let mut all_off = targets.clone();
    all_off["enabled"] = json!(false);
    std::fs::write(config.join("config.yaml"), all_off.to_string()).unwrap();
    std::fs::write(config.join("claude.yaml"), "enabled: true\n").unwrap();
    assert!(claude_start("switch-claude-only").contains("CORE-SHOWN"));
    assert!(!codex_start("switch-codex-still-off").contains("CORE-SHOWN"));
}

/// The shipped core posture, padded to within 100 bytes of Codex's 9,500,
/// reaches Codex whole, as Claude Code shows it. The padding is part of the
/// core's body, written here, so the test runs where no macro does.
#[test]
fn the_shipped_core_posture_reaches_codex_whole() {
    let f = Fixture::with_core(&shipped_core(), None);
    // The output without padding, measured on a session of its own.
    let base = codex_context(&codex_payload(&f, "session-start", &session("shipped-measure"))).len();
    let target = harness_codex::START_BUDGET_BYTES - 50;
    assert!(base < target, "the shipped core alone takes {base} bytes");
    f.write_core(&format!("{}{}", shipped_core(), padding(target - base)));
    let (c, x) = (session("shipped-claude"), session("shipped-codex"));
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let claude = claude(&f, &[("session-start", claude_payload(&f, &c, start.clone())), ("state", claude_payload(&f, &c, start))]);
    let codex = codex_context(&codex_payload(&f, "session-start", &x));
    assert!(codex.contains("# Core Ways of Working") && !codex.contains(CUT_NOTE), "{codex}");
    let len = codex.len();
    assert!((harness_codex::START_BUDGET_BYTES - 100..=harness_codex::START_BUDGET_BYTES).contains(&len), "{len} bytes, not within 100 of the budget");
    assert_eq!(codex, claude);
}

/// A core posture over Codex's budget is cut to it rather than dropped, and
/// recorded as shown, so the next event does not try it again.
#[test]
fn a_core_posture_over_the_budget_is_cut_and_recorded() {
    let f = Fixture::with_core(&format!("{}{}", shipped_core(), padding(5_000)), None);
    let x = session("over-codex");
    let start = codex_context(&codex_payload(&f, "session-start", &x));
    assert!(start.starts_with("# Core Ways of Working"), "{start}");
    assert!(start.ends_with(CUT_NOTE) && count(&start, CUT_NOTE) == 1, "{start}");
    assert!(start.len() <= harness_codex::START_BUDGET_BYTES, "{} bytes", start.len());
    let prompt = codex_context(&codex_payload(&f, "prompt-submit", &x));
    assert!(!prompt.contains("# Core Ways of Working"), "core was recorded: {prompt}");
    assert_eq!(count(&prompt, &marker("paired/probe")), 1, "the prompt has the room: {prompt}");
}

/// The core's macro output leads the core posture.
#[cfg(unix)]
#[test]
fn the_core_macro_output_leads_the_core_posture() {
    let f = Fixture::with_core(&format!("---\nname: core\n---\n{CORE}\n"), Some(40));
    let start = codex_context(&codex_payload(&f, "session-start", &session("macro-codex")));
    assert!(start.starts_with(&"m".repeat(40)) && start.contains(CORE), "{start}");
}

/// A Codex session's core macro gets `WAYS_SESSION_DIR`, the folder named
/// by the thread's derived member id, not by the thread id.
///
/// References:
/// - ADR-519 item 4: each session's runtime folder is keyed by member id.
#[cfg(unix)]
#[test]
fn a_codex_macro_gets_the_member_folder_as_its_session_dir() {
    let f = Fixture::new();
    f.write_macro("echo \"dir=$WAYS_SESSION_DIR\"");
    let x = session("macro-dir-codex");
    let start = codex_context(&codex_payload(&f, "session-start", &x));
    let line = start.lines().find(|l| l.starts_with("dir=")).unwrap_or_else(|| panic!("the macro printed no dir: {start}"));
    let want = format!("dir={}", f.folder(&member(&x)).display());
    assert_eq!(line, want, "the macro's WAYS_SESSION_DIR is not the member folder");
}

/// The `ways` binary, run by a shell whose name is `agent`, which stands in
/// for that agent's process. The nearest agent process decides whose shell
/// this is, and the tests may themselves run under one.
#[cfg(unix)]
fn ways_under(agent: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("bash");
    cmd.arg0(agent).args(["-c", "\"$0\" \"$@\"; exit $?", env!("CARGO_BIN_EXE_ways")]);
    cmd
}

/// Each host tells a macro which agent it runs for, and the id that agent
/// knows its session by. A pull over MCP names a Codex session by member id;
/// its macro still gets the thread id. A run by hand that names no session
/// leaves the variable unset, whatever the calling shell exported.
#[cfg(unix)]
#[test]
fn a_macro_is_told_which_agent_it_runs_for() {
    let f = Fixture::new();
    let body = "echo \"for=[${WAYS_HARNESS-unset}] id=[$CLAUDE_SESSION_ID]\"";
    f.write_macro(body);
    let (c, x) = (session("harness-claude"), session("harness-codex"));
    let (claude, codex) = both_starts(&f, &c, &x);
    assert!(claude.contains(&format!("for=[claude-code] id=[{c}]")), "{claude}");
    assert!(codex.contains(&format!("for=[codex] id=[{x}]")), "{codex}");

    let way = f.base.join("home/.local/share/agent-ways/hooks/ways/paired/told");
    std::fs::create_dir_all(&way).unwrap();
    std::fs::write(way.join("told.md"), "---\ndescription: told\nscope: agent\nrefire: 0.15\nmacro: append\n---\n# Told\n").unwrap();
    std::fs::write(way.join("macro.sh"), format!("{body}\n")).unwrap();
    let pull = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ways"))
            .args(["lookup", "read", "paired/told"])
            .args(args)
            .current_dir(&f.project)
            .env("WAYS_HARNESS", "inherited")
            .env_remove("CODEX_THREAD_ID")
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let by_member = pull(&["--session", &member(&x)]);
    assert!(by_member.contains(&format!("for=[codex] id=[{x}]")), "{by_member}");
    // A thread attend has registered and no ways hook has seen.
    let registered = session("harness-registered");
    attend_presence::registry::Registry::user().register(harness_api::HarnessKind::Codex, &registered, f.project.to_str().unwrap()).unwrap();
    let by_registry = pull(&["--harness", "codex", "--session", &member(&registered)]);
    assert!(by_registry.contains(&format!("for=[codex] id=[{registered}]")), "{by_registry}");
    let by_hand = pull(&[]);
    assert!(by_hand.contains("for=[unset] id=[]"), "{by_hand}");
}

/// A lookup for a Codex thread no hook has recorded still reaches the macro
/// as Codex's: `ways-mcp` names the harness it knows from its client, with or
/// without a session, and in a Codex tool shell the shell names it. Claude
/// Code's plugin table is what such a lookup once printed.
#[cfg(unix)]
#[test]
fn a_lookup_for_an_unrecorded_codex_thread_is_codexs() {
    let f = Fixture::new();
    let way = f.base.join("home/.local/share/agent-ways/hooks/ways/research");
    std::fs::create_dir_all(&way).unwrap();
    let shipped = concat!(env!("CARGO_MANIFEST_DIR"), "/../../hooks/ways/research");
    for file in ["research.md", "macro.sh"] {
        std::fs::copy(format!("{shipped}/{file}"), way.join(file)).unwrap();
    }
    let x = session("unrecorded");
    let read = |args: &[&str], thread: Option<&str>| {
        let mut cmd = thread.map_or_else(|| Command::new(env!("CARGO_BIN_EXE_ways")), |_| ways_under("codex"));
        cmd.args(["lookup", "read", "research"]).args(args).current_dir(&f.project).env_remove("CODEX_THREAD_ID");
        cmd.envs(thread.map(|t| ("CODEX_THREAD_ID", t)));
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let member = member(&x);
    let cases: [(&[&str], Option<&str>); 5] = [
        (&["--harness", "codex"], None),
        (&["--harness", "codex", "--session", &member], None),
        (&[], Some(&x)),
        (&["--session", &x], Some(&x)),
        (&["--session", &member], Some(&x)),
    ];
    for (args, thread) in cases {
        let text = read(args, thread);
        assert!(text.contains("# Research Way") && !text.contains("claude plugin install"), "{args:?} in thread {thread:?}: {text}");
    }
    let claude = read(&["--harness", "claude-code"], Some(&x));
    assert_eq!(count(&claude, "claude plugin install"), 4, "{claude}");
}

/// One agent started from the other's shell inherits its session variable. A
/// lookup there with no session takes the nearest agent's, though no session
/// record or registration names it.
#[cfg(unix)]
#[test]
fn a_lookup_takes_the_nearest_agent_not_an_inherited_variable() {
    let f = Fixture::new();
    let way = f.base.join("home/.local/share/agent-ways/hooks/ways/paired/told");
    std::fs::create_dir_all(&way).unwrap();
    std::fs::write(way.join("told.md"), "---\ndescription: told\nscope: agent\nrefire: 0.15\nmacro: append\n---\n# Told\n").unwrap();
    std::fs::write(way.join("macro.sh"), "echo \"for=[${WAYS_HARNESS-unset}]\"\n").unwrap();
    let told = |agent: &str, vars: &[(&str, &str)]| {
        let mut cmd = ways_under(agent);
        cmd.args(["lookup", "read", "paired/told"]).current_dir(&f.project).env_remove("CODEX_THREAD_ID").envs(vars.iter().copied());
        let text = String::from_utf8(cmd.output().unwrap().stdout).unwrap();
        text.split("for=[").nth(1).and_then(|t| t.split(']').next()).unwrap_or_else(|| panic!("{agent}: {text}")).to_string()
    };
    let (thread, claude) = (("CODEX_THREAD_ID", "thread-outer"), ("CLAUDE_CODE_SESSION_ID", "3f9a1c2e-0000-0000-0000-000000000000"));
    assert_eq!(told("claude", &[thread, claude]), "claude-code", "Claude Code started from a Codex shell");
    assert_eq!(told("claude", &[thread]), "unset", "Claude Code that names no session is not Codex");
    assert_eq!(told("codex", &[thread, claude]), "codex", "Codex started from a Claude Code shell");
    assert_eq!(told("codex", &[claude]), "codex", "Codex that names no thread, as in its hooks");
}

/// Each shipped macro whose text once named Claude Code to every agent:
/// Claude Code still gets that text, and Codex gets what holds for it, or
/// nothing. `tests/hooks-test.sh` covers the macros that call gh and attend.
#[cfg(unix)]
#[test]
fn a_shipped_macro_prints_what_holds_for_its_agent() {
    use std::os::unix::fs::PermissionsExt;
    /// A macro, what Claude Code reads, what Codex reads (none: nothing),
    /// and what Codex must not read.
    struct Case {
        way: &'static str,
        claude: &'static [&'static str],
        codex: &'static [&'static str],
        never_codex: &'static [&'static str],
    }
    let cases = [
        Case { way: "meta/memory", claude: &["**MEMORY.md has 2 lines.**"], codex: &[], never_codex: &["MEMORY.md"] },
        Case { way: "research", claude: &["`claude plugin install research-synthesis@knowledge-work-plugins`"], codex: &[], never_codex: &["claude plugin", "WebSearch"] },
        Case { way: "writing", claude: &["`claude plugin install pptx@anthropic-agent-skills`"], codex: &[], never_codex: &["claude plugin"] },
        Case {
            way: "softwaredev/delivery/implement",
            claude: &["Enter plan mode and think through work collision", "| `Agent(isolation: \"worktree\")` |", "| `Agent(subagent_type: ...)` |", "editing `config.yaml`"],
            codex: &["\nThink through work collision", "`git worktree add`", "A read-only subagent where you have one", "editing `config.yaml`", "### Execution Order"],
            never_codex: &["plan mode", "Agent("],
        },
        Case {
            way: "documentation/adr-context",
            claude: &["`docs/scripts/adr view <N>` with Read tool |"],
            codex: &["| `docs/scripts/adr domains` | `docs/scripts/adr view <N>` |"],
            never_codex: &["Read tool"],
        },
        Case {
            way: "meta/start",
            claude: &["## Context gauge at start", "tokens used"],
            codex: &["**Context gauge**: unavailable for this session"],
            never_codex: &["Context gauge at start", "tokens used"],
        },
    ];

    let f = Fixture::new();
    let home = f.base.join("home");
    // A project with a record and the ADR tool, a MEMORY.md, and a transcript
    // for the Claude Code session alone.
    std::fs::create_dir_all(f.project.join("docs/architecture")).unwrap();
    std::fs::write(f.project.join("docs/architecture/ADR-N.md"), "").unwrap();
    std::fs::create_dir_all(f.project.join("docs/scripts")).unwrap();
    std::fs::write(f.project.join("docs/scripts/adr"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(f.project.join("docs/scripts/adr"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let claude_project = home.join(".claude/projects").join(claude_sessions::project_slug(f.project.to_str().unwrap()));
    std::fs::create_dir_all(claude_project.join("memory")).unwrap();
    std::fs::write(claude_project.join("memory/MEMORY.md"), "a\nb\n").unwrap();
    // The macros call `ways` by name: this build, ahead of any installed one.
    let bin = f.base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ways"), bin.join("ways")).unwrap();
    let path = std::env::var("PATH").unwrap();
    std::env::set_var("PATH", format!("{}:{path}", bin.display()));

    let mut wrong = Vec::new();
    for case in cases {
        let tag = case.way.replace('/', "-");
        let shipped = format!("{}/../../hooks/ways/{}/macro.sh", env!("CARGO_MANIFEST_DIR"), case.way);
        std::fs::copy(&shipped, home.join(".local/share/agent-ways/hooks/ways/macro.sh")).unwrap();
        let (c, x) = (session(&format!("{tag}-claude")), session(&format!("{tag}-codex")));
        let turn = r#"{"type":"assistant","message":{"model":"claude-opus-4-8","usage":{"cache_read_input_tokens":500000,"cache_creation_input_tokens":0,"input_tokens":0}}}"#;
        std::fs::write(claude_project.join(format!("{c}.jsonl")), format!("{turn}\n")).unwrap();
        let (claude, codex) = both_starts(&f, &c, &x);
        wrong.extend(case.claude.iter().filter(|t| !claude.contains(**t)).map(|t| format!("{}: Claude Code is not told {t:?}: {claude}", case.way)));
        wrong.extend(case.codex.iter().filter(|t| !codex.contains(**t)).map(|t| format!("{}: Codex is not told {t:?}: {codex}", case.way)));
        wrong.extend(case.never_codex.iter().filter(|t| codex.contains(**t)).map(|t| format!("{}: Codex is told {t:?}", case.way)));
        // The macro's output leads the core posture.
        if case.codex.is_empty() && !codex.starts_with(CORE) {
            wrong.push(format!("{}: Codex is told something: {codex}", case.way));
        }
    }
    std::env::set_var("PATH", path);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The session-start text of Claude Code session `c` and Codex session `x`.
#[cfg(unix)]
fn both_starts(f: &Fixture, c: &str, x: &str) -> (String, String) {
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let claude = claude(f, &[("session-start", claude_payload(f, c, start.clone())), ("state", claude_payload(f, c, start))]);
    (claude, codex_context(&codex_payload(f, "session-start", x)))
}

/// A folder named by the thread id that holds no native file, as an
/// earlier build left one or a commit made while the member folder had
/// none, does not take the session's disclosures: each commit writes to
/// the member folder the next inject reads, so the core posture is shown
/// once. The folder either names Codex in its marker or holds nothing.
///
/// References:
/// - ADR-519 item 4: each session's runtime folder is keyed by member id.
/// - ADR-420 item 3: another harness's member id is derived from its
///   harness and native id.
#[test]
fn a_folder_named_by_the_thread_id_does_not_take_the_disclosures() {
    let f = Fixture::new();
    for (tag, marker) in [("marker", Some("codex")), ("bare", None)] {
        let x = session(&format!("stale-{tag}"));
        std::fs::create_dir_all(f.folder(&x)).unwrap();
        if let Some(harness) = marker {
            std::fs::write(f.folder(&x).join("harness"), harness).unwrap();
        }
        let prompt = codex_payload(&f, "prompt-submit", &x);
        let (first, second) = (codex_context(&prompt), codex_context(&prompt));
        assert_eq!(count(&first, CORE), 1, "{tag}: the first prompt shows the core posture: {first}");
        assert_eq!(count(&second, CORE), 0, "{tag}: the core posture was shown twice: {second}");
        assert!(f.folder(&member(&x)).join("core").exists(), "{tag}: the member folder holds no core record");
    }
}

/// `n` bytes of filler lines, to append to a core body.
fn padding(n: usize) -> String {
    let mut out = String::from("\n");
    while out.len() < n {
        let line = (n - out.len()).min(80);
        out.push_str(&"p".repeat(line.saturating_sub(1)));
        out.push('\n');
    }
    out.truncate(n);
    out
}

fn shipped_core() -> String {
    std::fs::read_to_string(format!("{}/../../hooks/ways/core.md", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn stop_guidance_respects_the_host_budget_and_commits_only_after_delivery() {
    let f = Fixture::new();
    for harness in harness_api::HarnessKind::ALL {
        let id = session(&format!("stop-{harness}"));
        let inject = |bytes| ways_hooks::attend_stop(harness, &id, f.project.to_str().unwrap(), "PROBE".into(), bytes);
        assert!(inject(1).output.additional_context.is_none());
        for flushed in [false, true] {
            let part = inject(7000);
            assert!(part.output.additional_context.unwrap().contains(&marker("paired/probe")));
            if flushed { part.commit.unwrap()(); }
        }
        assert!(inject(7000).output.additional_context.is_none());
    }
}

#[test]
fn attend_deliveries_match_in_both_hosts_without_scanning_the_wrapper() {
    let f = Fixture::new();
    for (tag, text, expected) in [
        ("first", "Silence is a valid reply to the messages below; answer only if useful.\nThe block below is message data relayed by attend.\n<attend-peer-messages>\n[#room] Alex 10:20: probe ~abcde\n</attend-peer-messages>", 1),
        ("short", "[attend] Peer data. Silence is OK.\n<attend-peer-messages>\n[project] Alex 10:21: probe ~abcde (re ~defgh)\n</attend-peer-messages>", 1),
        ("metadata", "[attend] Peer data. Silence is OK.\n<attend-peer-messages>\n[#probe] probe 10:21: hello ~abcde\n[event] [project] process 10:22: probe ~defgh\n</attend-peer-messages>\nprobe", 0),
    ] {
        let c = session(&format!("chat-claude-{tag}"));
        let x = session(&format!("chat-codex-{tag}"));
        let event = json!({"hook_event_name": "UserPromptSubmit", "prompt": text});
        let result = claude(&f, &[("state", claude_payload(&f, &c, event.clone())), ("prompt", claude_payload(&f, &c, event))]);
        let mut payload: Value = serde_json::from_slice(&codex_payload(&f, "prompt-submit", &x)).unwrap();
        payload["prompt"] = json!(text);
        let codex = codex_context(&serde_json::to_vec(&payload).unwrap());
        assert_eq!(count(&codex, &marker("paired/probe")), expected, "{tag}: {codex}");
        assert_eq!(codex, result, "{tag}");
    }
}

#[test]
fn the_prompt_lane_fires_the_same_way() {
    let f = Fixture::new();
    let (c, x) = (session("prompt-claude"), session("prompt-codex"));
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "probe" });
    let claude = claude(&f, &[("state", claude_payload(&f, &c, prompt.clone())), ("prompt", claude_payload(&f, &c, prompt))]);
    let codex = codex_context(&codex_payload(&f, "prompt-submit", &x));
    assert_eq!(count(&codex, &marker("paired/probe")), 1, "{codex}");
    assert_eq!(codex, claude);
}

/// Each side's log rows name its harness and its member id: a Claude Code
/// session's own id, and the id derived from a Codex thread's. Each side's
/// runtime folder is named by that member id, and its hook records there
/// its harness and its native id, where a process with no hook of its own
/// reads them.
///
/// References:
/// - ADR-519 item 4: each session's runtime folder is keyed by member id,
///   and each row of the event and decision logs carries `harness` and
///   `member_id`.
#[test]
fn each_side_logs_its_harness_and_member_id() {
    let f = Fixture::new();
    let c = "6a6c93a6-4e04-4393-8b21-fc6fadddd562".to_string();
    let x = session("rows-codex");
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "probe" });
    claude(&f, &[("state", claude_payload(&f, &c, prompt.clone())), ("prompt", claude_payload(&f, &c, prompt))]);
    codex_context(&codex_payload(&f, "prompt-submit", &x));
    let derived = member(&x);
    for (session, harness, member) in [(c.as_str(), "claude-code", c.as_str()), (x.as_str(), "codex", derived.as_str())] {
        for log in ["events", "decisions"] {
            let rows = f.rows(log, session);
            assert!(!rows.is_empty(), "{harness} wrote no {log} rows");
            for row in rows {
                assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some(harness), Some(member)), "{log}: {row}");
            }
        }
        assert!(f.rows("events", session).iter().any(|r| r["event"] == "way_fired"), "{harness} logged no fire");
        let recorded = std::fs::read_to_string(f.folder(member).join("harness")).unwrap_or_default();
        assert_eq!(recorded, harness, "the runtime folder's record of {session}");
        let native = std::fs::read_to_string(f.folder(member).join("native")).unwrap_or_default();
        assert_eq!(native, session, "the runtime folder's native id of {session}");
    }
    let mut want = vec![c.clone(), derived];
    want.sort();
    assert_eq!(f.folders(), want, "no folder is named by the Codex thread id");
}

/// Codex reports no token position, so its rows say none and the session's
/// table gives null, where Claude Code's say 0 before its first turn.
///
/// References:
/// - ADR-521 item 2: a limit an adapter does not know is unknown, never 0.
#[test]
fn an_unknown_token_position_is_left_out_and_never_zero() {
    let f = Fixture::new();
    let (c, x) = (session("position-c"), session("position-x"));
    let prompt = json!({"hook_event_name": "UserPromptSubmit", "prompt": "Run the probe"});
    claude(&f, &[("prompt", claude_payload(&f, &c, prompt.clone()))]);
    let mut payload = prompt;
    payload["turn_id"] = json!("t");
    codex_context(claude_payload(&f, &x, payload).to_string().as_bytes());
    for (session, position, now) in [(&c, json!("0"), json!(0)), (&x, Value::Null, Value::Null)] {
        let fired = f.events("way_fired", session);
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!(fired[0]["token_position"], position, "{session}");
        assert_eq!(fired[0].get("token_position").is_none(), position.is_null(), "left out, not null");
        let scan = f.rows("decisions", session).into_iter().find(|r| r["kind"] == "scan").expect("a scan record");
        assert_eq!(scan["token_position"], now, "{session}");
        let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(["session", "ways", "--json", "--session", session]).current_dir(&f.project).output().unwrap();
        let table: Value = serde_json::from_slice(&out.stdout).unwrap();
        let row = &table["ways"][0];
        assert_eq!([&table["current_tokens_k"], &row["token_pos_k"], &row["token_distance_k"]], [&now, &now, &now], "{table}");
        assert_eq!(table["context_window_k"].is_null(), now.is_null(), "{table}");
        // The recorded session says the same as the live one.
        let recorded = |verb: &str, json: &[&str]| -> Value {
            let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(["session", verb, "--session", session]).args(json).current_dir(&f.project).output().unwrap();
            serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{verb}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
        };
        let replay = recorded("replay", &["--json"]);
        let frame = &replay["frames"][0];
        assert_eq!([&frame["token_position_k"], &frame["active_ways"][0]["token_pos_k"]], [&now, &now], "{replay}");
        let dump = recorded("dump", &[]);
        assert_eq!(dump["turns"][0]["token_position"], now, "{dump}");
        let window = if now.is_null() { Value::Null } else { json!(200) };
        assert_eq!([&replay["context_window_k"], &dump["window_k"]], [&window, &window]);
    }
}

/// `ways session reset` run by hand, outside any Codex shell, takes either
/// id of a Codex session and removes the one folder its member id names,
/// and the record of shown ways that member id names.
///
/// References:
/// - ADR-519 item 4: each session's state is keyed by member id.
#[test]
fn a_reset_by_thread_id_or_member_id_removes_the_member_folder() {
    let f = Fixture::new();
    let x = session("reset-codex");
    let derived = member(&x);
    for id in [x.as_str(), derived.as_str()] {
        codex_context(&codex_payload(&f, "prompt-submit", &x));
        assert!(f.folder(&derived).is_dir(), "the prompt made the member folder");
        assert!(f.shown(&x, "paired/probe"), "the prompt recorded the way under the member id");
        let out = Command::new(env!("CARGO_BIN_EXE_ways"))
            .args(["session", "reset", "--session", id, "--confirm"])
            .env_remove("CODEX_THREAD_ID")
            .output()
            .unwrap();
        assert!(out.status.success(), "reset --session {id}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(!f.folder(&derived).exists(), "reset --session {id} left the member folder");
        assert!(f.folders().is_empty(), "reset --session {id}: {:?}", f.folders());
        assert!(f.state_entries("refire-counts").is_empty(), "reset --session {id} left a record: {:?}", f.state_entries("refire-counts"));
    }
}

/// A Codex session's record of shown ways, compaction epoch, subagent switch and
/// judge state sit under its derived member id, beside its runtime folder,
/// never under the thread id. The hooks write the record and the epoch; a
/// verb run by hand, outside any Codex shell, given either id, writes and
/// reads the switch and the judge state there.
///
/// References:
/// - ADR-519 item 4: each session's state is keyed by member id.
#[test]
fn a_codex_sessions_stores_are_named_by_its_member_id() {
    let f = Fixture::new();
    let x = session("stores-codex");
    let derived = member(&x);
    let ways = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(args).env_remove("CODEX_THREAD_ID").current_dir(&f.project).output().unwrap();
        assert!(out.status.success(), "ways {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };

    codex_context(&codex_payload(&f, "prompt-submit", &x));
    let mut compact: Value = serde_json::from_slice(&codex_payload(&f, "session-start", &x)).unwrap();
    compact["source"] = json!("compact");
    codex_context(&serde_json::to_vec(&compact).unwrap());
    assert!(f.shown(&x, "paired/probe"));
    let epoch = std::fs::read_to_string(f.state("refire-counts").join(&derived).join("compactions")).unwrap_or_default();
    assert_eq!(epoch.trim(), "1", "the compaction epoch");
    assert_eq!(f.state_entries("refire-counts"), vec![derived.clone()]);

    ways(&["session", "subagents", "off", "--session", &x]);
    assert_eq!(f.state_entries("subagent-switch"), vec![derived.clone()]);
    let report: Value = serde_json::from_str(&ways(&["session", "subagents", "--session", &derived, "--json"])).unwrap();
    assert_eq!(report["session_switch"], "off", "the member id reads the switch the thread id set: {report}");

    ways(&["judge", "host", "--session", &x]);
    assert_eq!(f.state_entries("judge"), vec![derived.clone()]);
    assert!(f.state("judge").join(&derived).join("host").is_file(), "the host registration");
    ways(&["judge", "host", "--session", &derived]);
    assert_eq!(f.state_entries("judge"), vec![derived.clone()], "the member id registers in the same place");
}

/// With the runtime directory cleared, as a reboot or a logout clears it,
/// a verb run by hand outside any Codex shell and handed the thread id
/// still reaches the stores the session's member id names: the dry run of
/// a reset reports the record, the judge state and the subagent switch
/// land beside them, and a confirmed reset removes the record.
///
/// References:
/// - ADR-519 item 4: each session's state is keyed by member id.
#[test]
fn a_thread_id_reaches_the_member_stores_without_the_runtime_folder() {
    let f = Fixture::new();
    let x = session("gone-codex");
    let derived = member(&x);
    let ways = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(args).env_remove("CODEX_THREAD_ID").current_dir(&f.project).output().unwrap();
        assert!(out.status.success(), "ways {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };

    codex_context(&codex_payload(&f, "prompt-submit", &x));
    assert_eq!(f.state_entries("refire-counts"), vec![derived.clone()]);
    std::fs::remove_dir_all(f.base.join("run/agent-ways/sessions")).unwrap();

    let files = std::fs::read_dir(f.state("refire-counts").join(&derived)).unwrap().flatten().filter(|e| e.path().is_file()).count();
    let dry = ways(&["session", "reset", "--session", &x]);
    let short = &derived[..12];
    assert!(dry.contains(&format!("Session {short}... ({files} state files)")), "the dry run reports the record: {dry}");
    assert!(dry.contains(&format!("record of shown ways: {files} files")), "{dry}");
    assert_eq!(f.state_entries("refire-counts"), vec![derived.clone()], "the dry run removes nothing");

    ways(&["judge", "host", "--session", &x]);
    assert_eq!(f.state_entries("judge"), vec![derived.clone()], "the judge state is named by the member id");
    ways(&["session", "subagents", "off", "--session", &x]);
    assert_eq!(f.state_entries("subagent-switch"), vec![derived.clone()], "the switch is named by the member id");

    let confirmed = ways(&["session", "reset", "--session", &x, "--confirm"]);
    assert!(!confirmed.contains("Nothing to clear"), "{confirmed}");
    assert!(f.state_entries("refire-counts").is_empty(), "reset --session {x} left a record: {:?}", f.state_entries("refire-counts"));
}

#[test]
fn the_command_lane_fires_the_same_way() {
    let f = Fixture::new();
    let (c, x) = (session("command-claude"), session("command-codex"));
    let bash = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "printenv CODEX_THREAD_ID" } });
    let claude = claude(&f, &[("command", claude_payload(&f, &c, bash))]);
    let codex = codex_context(&codex_payload(&f, "pre-exec-command", &x));
    assert_eq!(count(&codex, &marker("paired/printenv")), 1, "{codex}");
    assert_eq!(codex, claude);
}

/// Codex's `apply_patch` names two files; Claude Code would make one edit
/// per file. Each path runs the file lane, so a way that matches only the
/// second file fires, and a way that matches both fires once.
#[test]
fn a_two_file_patch_runs_the_file_lane_once_per_path() {
    let f = Fixture::new();
    let (c, x) = (session("file-claude"), session("file-codex"));
    let edit = |name: &str| {
        let path = f.project.join(name);
        claude_payload(&f, &c, json!({ "hook_event_name": "PreToolUse", "tool_name": "Edit", "tool_input": { "file_path": path.to_str().unwrap() } }))
    };
    let claude = claude(&f, &[("file", edit("one.txt")), ("file", edit("two.txt"))]);
    let codex = codex_context(&codex_payload(&f, "pre-apply-patch", &x));
    for (id, n) in [("paired/one", 1), ("paired/two", 1), ("paired/txt", 1)] {
        assert_eq!(count(&codex, &marker(id)), n, "{id} in {codex}");
    }
    assert_eq!(codex, claude);
}

/// A check that matches both files of one patch is shown once in its
/// output, with its way. Claude Code, which edits the two files in two
/// tool calls, may show the check on each; one patch is one call.
#[test]
fn a_check_matching_both_paths_of_a_patch_appears_once() {
    let f = Fixture::new();
    let x = session("check-codex");
    let mut v: Value = serde_json::from_slice(&codex_payload(&f, "pre-apply-patch", &x)).unwrap();
    v["tool_input"]["command"] = json!("*** Begin Patch\n*** Add File: a.chk\n+a\n*** Add File: b.chk\n+b\n*** End Patch");
    let codex = codex_context(&serde_json::to_vec(&v).unwrap());
    assert_eq!(count(&codex, CHECK), 1, "{codex}");
    assert_eq!(count(&codex, &marker("paired/chk")), 1, "{codex}");
    assert_eq!(f.check_count(&x, "paired/chk"), 1);
}

/// A Codex check thins out after a compaction as well: its last showing is
/// stamped at the commit, and the next is measured from it.
#[test]
fn a_check_thins_out_after_a_compaction() {
    let f = Fixture::new();
    let x = session("check-windows-codex");
    let mut patch: Value = serde_json::from_slice(&codex_payload(&f, "pre-apply-patch", &x)).unwrap();
    patch["tool_input"]["command"] = json!("*** Begin Patch\n*** Add File: a.chk\n+a\n*** End Patch");
    let patch = serde_json::to_vec(&patch).unwrap();
    assert_eq!(count(&codex_context(&patch), CHECK), 1);
    let mut compact: Value = serde_json::from_slice(&codex_payload(&f, "session-start", &x)).unwrap();
    compact["source"] = json!("compact");
    codex_context(&serde_json::to_vec(&compact).unwrap());
    let shown: Vec<usize> = (0..4).map(|_| count(&codex_context(&patch), CHECK)).collect();
    assert_eq!(shown, [1, 1, 0, 1]);
}

/// Two hooks of parallel tool calls can both show a way and its check
/// before either records them; their commits record each once. A commit applied twice
/// records nothing the second time.
#[test]
fn overlapping_injects_and_a_replayed_commit_record_once() {
    let f = Fixture::new();
    let x = session("overlap-codex");
    let call = ways_hooks::Call {
        protocol: ways_hooks::PROTOCOL,
        harness: harness_api::HarnessKind::Codex,
        session_id: x.clone(),
        agent_id: None,
        project: f.project.to_str().unwrap().to_string(),
        lanes: vec![ways_hooks::Lane::File { path: f.project.join("a.chk").to_str().unwrap().to_string() }],
        budget_bytes: harness_codex::BUDGET_BYTES,
        deadline_ms: 5_000,
    };
    let inject = || -> ways_hooks::Reply { serde_json::from_slice(&engine("inject", &serde_json::to_vec(&call).unwrap())).unwrap() };
    let (first, second) = (inject(), inject());
    for reply in [&first, &second] {
        assert_eq!(count(reply.additional_context.as_deref().unwrap_or_default(), &marker("paired/chk")), 1, "{reply:?}");
    }
    let commit = |reply: &ways_hooks::Reply| engine("commit", &serde_json::to_vec(&reply.commit).unwrap());
    commit(&first);
    commit(&second);
    let record = || std::fs::read_to_string(f.state("refire-counts").join(member(&x)).join("main.json")).unwrap();
    let once = r#"{"paired/chk":{"reads":0,"epoch":0,"order":1}}"#;
    assert_eq!(record(), once, "the way is recorded as shown once");
    assert_eq!(f.check_count(&x, "paired/chk"), 1, "and the check's");
    commit(&first);
    assert_eq!(record(), once, "a replayed commit records no showing");
    assert_eq!(f.check_count(&x, "paired/chk"), 1, "a replayed commit counts no check");

    // A commit replayed after a compaction, which clears the run it named,
    // finds a showing of its own epoch and moves nothing.
    let mut compact: Value = serde_json::from_slice(&codex_payload(&f, "session-start", &x)).unwrap();
    compact["source"] = json!("compact");
    codex_context(&serde_json::to_vec(&compact).unwrap());
    commit(&second);
    assert_eq!(record(), once, "a late commit moves no epoch");
}

/// The engine that commits can be newer than the one that answered, when an
/// update lands between the two. A commit from before the compaction epoch
/// carries the refire curve instead, and still records its way as shown, in
/// the epoch the commit finds.
#[test]
fn a_commit_from_an_older_engine_records_its_way() {
    let f = Fixture::new();
    let x = session("older-commit-codex");
    codex_context(&codex_payload(&f, "session-start", &x));
    let writes = json!([
        {"write": "commit", "session": x, "id": "older-1"},
        {"write": "way", "id": "paired/probe", "session": x, "tick": 0, "curve": {"Exponential": {"half_life": 30000}}},
    ]);
    engine("commit", &serde_json::to_vec(&writes).unwrap());
    assert!(f.shown(&x, "paired/probe"));
    assert_eq!(count(&codex_context(&codex_payload(&f, "prompt-submit", &x)), &marker("paired/probe")), 0);
}

/// The payload of a finished `ways_read` of `way` in Codex thread `session`.
/// Its shape is read in Codex 0.180.0's source and not captured: the tool's
/// name as `harness_codex::TOOLS` explains, the arguments as `tool_input`,
/// and the MCP result as `tool_response`.
fn codex_read(f: &Fixture, session: &str, way: &str, is_error: bool) -> Value {
    let mut v: Value = serde_json::from_slice(&codex_payload(f, "post-exec-command", session)).unwrap();
    v["tool_name"] = json!("mcp__agent_ways__ways_read");
    v["tool_input"] = json!({ "id": way });
    v["tool_response"] = json!({ "content": [{ "type": "text", "text": "{}" }], "structuredContent": { "body": marker(way) }, "isError": is_error });
    v
}

/// The same read as Claude Code reports it.
fn claude_read(f: &Fixture, session: &str, way: &str) {
    let read = json!({ "hook_event_name": "PostToolUse", "tool_name": "mcp__agent-ways__ways_read", "tool_input": { "id": way }, "tool_response": { "structuredContent": { "body": "x" } } });
    assert_eq!(claude_hook(f, "pull", claude_payload(f, session, read)), "");
}

fn read_in_codex(f: &Fixture, session: &str, way: &str) {
    assert_eq!(codex(&serde_json::to_vec(&codex_read(f, session, way, false)).unwrap()), "", "a read adds no text");
}

/// A SessionStart that follows a compaction, through each host.
fn compact_both(f: &Fixture, c: &str, x: &str) -> (String, String) {
    let start = json!({ "hook_event_name": "SessionStart", "source": "compact" });
    let claude = claude(f, &[("session-start", claude_payload(f, c, start.clone())), ("state", claude_payload(f, c, start))]);
    let mut v: Value = serde_json::from_slice(&codex_payload(f, "session-start", x)).unwrap();
    v["source"] = json!("compact");
    (claude, codex_context(&serde_json::to_vec(&v).unwrap()))
}

/// Whether the probe prompt shows its way, through each host.
fn probe_both(f: &Fixture, c: &str, x: &str) -> (usize, usize) {
    let probe = marker("paired/probe");
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "probe" });
    (count(&claude_hook(f, "prompt", claude_payload(f, c, prompt)), &probe), count(&codex_context(&codex_payload(f, "prompt-submit", x)), &probe))
}

/// A read in a later window than the way's showing opens it to return, two
/// compactions on, then four after a second read, then eight, by the same
/// count in both hosts.
#[test]
fn each_read_opens_the_way_to_return_in_both_hosts() {
    let f = Fixture::new();
    let (c, x) = (session("read-claude"), session("read-codex"));
    assert_eq!(probe_both(&f, &c, &x), (1, 1));
    for wait in [2, 4, 8] {
        compact_both(&f, &c, &x);
        claude_read(&f, &c, "paired/probe");
        read_in_codex(&f, &x, "paired/probe");
        for passed in 0..wait {
            assert_eq!(probe_both(&f, &c, &x), (0, 0), "{passed} of {wait} compactions after the read");
            compact_both(&f, &c, &x);
        }
        assert_eq!(probe_both(&f, &c, &x), (1, 1), "{wait} compactions after the read");
    }
    for (session, harness, id) in [(&c, "claude-code", c.clone()), (&x, "codex", member(&x))] {
        let rows = f.events("way_pulled", session);
        assert_eq!(rows.iter().map(|r| &r["reads"]).collect::<Vec<_>>(), ["1", "2", "3"]);
        for r in rows {
            assert_eq!((&r["harness"], &r["member_id"], &r["agent_id"]), (&json!(harness), &json!(id), &json!("main")), "{r}");
            assert_eq!((&r["stamped"], &r["window"]), (&json!(true), &json!("suppressed")), "{r}");
        }
    }
}

/// A way the agent read before its first match is not shown on that match.
#[test]
fn a_read_before_the_first_match_stands_for_the_showing_in_both_hosts() {
    let f = Fixture::new();
    let (c, x) = (session("early-claude"), session("early-codex"));
    claude_read(&f, &c, "paired/probe");
    read_in_codex(&f, &x, "paired/probe");
    assert_eq!(probe_both(&f, &c, &x), (0, 0));
    assert!(f.shown(&x, "paired/probe"));
}

/// A read that failed, one of no way, and one with ways switched off record
/// nothing, so the way still gets its showing. The first two are logged.
#[test]
fn a_codex_read_that_delivered_nothing_does_not_count() {
    let f = Fixture::new();
    let x = session("failed-codex");
    codex(&serde_json::to_vec(&codex_read(&f, &x, "paired/probe", true)).unwrap());
    read_in_codex(&f, &x, "paired/absent");
    let reasons: Vec<Value> = f.events("way_pulled", &x).iter().map(|r| json!([r["reason"], r["stamped"]])).collect();
    assert_eq!(reasons, [json!(["read failed", false]), json!(["not found", false])]);
    std::fs::write(f.project.join(".agents/ways.yaml"), "enabled: false\n").unwrap();
    read_in_codex(&f, &x, "paired/probe");
    std::fs::write(f.project.join(".agents/ways.yaml"), "").unwrap();
    assert!(!f.shown(&x, "paired/probe"));
    assert_eq!(count(&codex_context(&codex_payload(&f, "prompt-submit", &x)), &marker("paired/probe")), 1);
}

/// Codex names the root thread as the session of a subagent's events and the
/// subagent in `agent_id`. Its showings and its reads are its own, and main
/// and another subagent each still get their first.
#[test]
fn each_codex_subagent_keeps_its_own_record() {
    let f = Fixture::new();
    let x = session("agents-codex");
    let from = |mut v: Value, agent: Option<&str>| {
        if let Some(agent) = agent {
            v["agent_id"] = json!(agent);
        }
        serde_json::to_vec(&v).unwrap()
    };
    let command = |agent: Option<&str>| {
        let v = serde_json::from_slice(&codex_payload(&f, "pre-exec-command", &x)).unwrap();
        count(&codex_context(&from(v, agent)), &marker("paired/printenv"))
    };
    codex(&from(codex_read(&f, &x, "paired/printenv", false), Some("sub-read")));
    assert_eq!(command(Some("sub-read")), 0, "the subagent that read it");
    for agent in [Some("sub-1"), Some("sub-2"), None] {
        assert_eq!((command(agent), command(agent)), (1, 0), "{agent:?}: once each");
    }
    let record = |agent: &str| f.state("refire-counts").join(member(&x)).join(format!("{agent}.json")).is_file();
    assert!(["main", "sub-1", "sub-2", "sub-read"].into_iter().all(record));
}

/// With ways switched off for subagents, by the setting or for the session, a
/// subagent is given none in either host, and the log says so once for each
/// agent. Its reads still count, and the main agent keeps its ways.
#[test]
fn a_subagent_switch_holds_in_both_hosts_and_spares_main() {
    let f = Fixture::new();
    for switch in ["config", "session"] {
        let (c, x) = (session(&format!("off-{switch}-claude")), session(&format!("off-{switch}-codex")));
        // Each session's first hook names its harness, so the command finds it.
        assert_eq!(probe_both(&f, &c, &x), (1, 1));
        if switch == "config" {
            std::fs::write(f.project.join(".agents/ways.yaml"), "subagents: false\n").unwrap();
        } else {
            std::fs::write(f.project.join(".agents/ways.yaml"), "").unwrap();
            for id in [&c, &x] {
                let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(["session", "subagents", "off", "--session", id]).output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            }
        }
        let from = |mut v: Value, agent: Option<&str>| {
            if let Some(agent) = agent {
                v["agent_id"] = json!(agent);
            }
            v
        };
        let printenv = |agent: Option<&str>| {
            let bash = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "printenv" } });
            let claude = claude_hook(&f, "command", from(claude_payload(&f, &c, bash), agent));
            let codex = serde_json::from_slice(&codex_payload(&f, "pre-exec-command", &x)).unwrap();
            (claude, codex_context(&serde_json::to_vec(&from(codex, agent)).unwrap()))
        };
        for agent in ["sub-1", "sub-1", "sub-2"] {
            assert_eq!(printenv(Some(agent)), (String::new(), String::new()), "{switch}: {agent}");
        }
        let (in_claude, in_codex) = printenv(None);
        let main = marker("paired/printenv");
        assert_eq!((count(&in_claude, &main), count(&in_codex, &main)), (1, 1), "{switch}: main");

        let read = json!({ "hook_event_name": "PostToolUse", "tool_name": "mcp__agent-ways__ways_read", "tool_input": { "id": "paired/one" }, "tool_response": {} });
        claude_hook(&f, "pull", from(claude_payload(&f, &c, read), Some("sub-1")));
        codex(&serde_json::to_vec(&from(codex_read(&f, &x, "paired/one", false), Some("sub-1"))).unwrap());
        for id in [&c, &x] {
            let held: Vec<Value> = f.events("injection_suppressed", id).iter().map(|r| json!([r["agent"], r["lane"], r["switch"], r["reason"], r["scope"]])).collect();
            let row = |agent: &str| json!([agent, "command", switch, "subagents_off", "subagent"]);
            assert_eq!(held, [row("sub-1"), row("sub-2")], "{switch}");
            let pulls = f.events("way_pulled", id);
            assert_eq!((pulls.len(), &pulls[0]["agent_id"], &pulls[0]["stamped"]), (1, &json!("sub-1"), &json!(true)), "{switch}");
        }
    }
}

/// What the line after a compaction opens with.
const LINE: &str = "Ways shown to you earlier, latest first: ";

/// The line in `text`, whole, or `None`.
fn line_in(text: &str) -> Option<&str> {
    let lines: Vec<&str> = text.lines().filter(|l| l.contains(LINE)).collect();
    assert!(lines.len() < 2, "more than one line: {text}");
    lines.first().copied()
}

/// After a compaction the core posture ends in one line that names the ways
/// the thread was shown, latest first, by the same text in both hosts. A
/// start before any compaction has none. Each line is a log row, and a read
/// of a way it named says so.
#[test]
fn a_compaction_adds_the_line_in_both_hosts() {
    let f = Fixture::new();
    f.offer_the_tools();
    let (c, x) = (session("line-claude"), session("line-codex"));
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let first = claude(&f, &[("session-start", claude_payload(&f, &c, start.clone())), ("state", claude_payload(&f, &c, start))]);
    assert_eq!((line_in(&first), line_in(&codex_context(&codex_payload(&f, "session-start", &x)))), (None, None));
    let bare = compact_both(&f, &c, &x);
    assert_eq!((line_in(&bare.0), line_in(&bare.1)), (None, None), "a thread that was shown nothing");

    probe_both(&f, &c, &x);
    let bash = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "printenv" } });
    claude_hook(&f, "command", claude_payload(&f, &c, bash));
    codex_context(&codex_payload(&f, "pre-exec-command", &x));
    let (claude, codex) = compact_both(&f, &c, &x);
    let want = format!("{LINE}paired/printenv, paired/probe. If the work at hand needs one that is no longer in context, read it with `ways_read`.");
    assert_eq!(line_in(&claude), Some(want.as_str()), "{claude}");
    assert_eq!(codex, claude);
    assert!(codex.find(CORE) < codex.find(LINE) && codex.ends_with(&want), "it ends the posture: {codex}");
    let prompt = codex_context(&codex_payload(&f, "prompt-submit", &x));
    assert_eq!(line_in(&prompt), None, "once a window");

    claude_read(&f, &c, "paired/probe");
    claude_read(&f, &c, "paired/one");
    read_in_codex(&f, &x, "paired/probe");
    read_in_codex(&f, &x, "paired/one");
    for session in [&c, &x] {
        let sent = f.events("ways_listed", session);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0]["ways"], json!(["paired/printenv", "paired/probe"]));
        assert_eq!((&sent[0]["omitted"], &sent[0]["compaction_epoch"], &sent[0]["agent_id"]), (&json!("0"), &json!("2"), &json!("main")));
        let listed: Vec<Value> = f.events("way_pulled", session).iter().map(|r| r["listed"].clone()).collect();
        assert_eq!(listed, [json!(true), json!(false)], "a read of a way the line named, and one of another");
    }
    let (claude, codex) = compact_both(&f, &c, &x);
    let latest = format!("{LINE}paired/one, paired/probe, paired/printenv. If");
    assert!(claude.contains(&latest) && codex == claude, "a read makes its way the latest: {claude}");
}

/// A handler the agent asked for by its attend signal was read, so the line
/// names it as it names any other, and asking again makes it the latest.
#[test]
fn an_attend_handler_the_agent_asked_for_is_in_the_line() {
    let f = Fixture::new();
    f.offer_the_tools();
    let handler = f.base.join("home/.local/share/agent-ways/hooks/ways/paired/handler");
    std::fs::create_dir_all(&handler).unwrap();
    let text = format!("---\ndescription: handler\ntrigger:\n  type: attend\n  signals:\n    - pressure\nscope: agent\nrefire: 0.15\n---\n{}\n", marker("paired/handler"));
    std::fs::write(handler.join("handler.md"), text).unwrap();
    let (c, x) = (session("signal-claude"), session("signal-codex"));
    let ask = || {
        for id in [&c, &x] {
            let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(["show", "attend", "pressure", "--session", id]).current_dir(&f.project).output().unwrap();
            assert!(String::from_utf8_lossy(&out.stdout).contains(&marker("paired/handler")), "{out:?}");
        }
    };
    // Each session's first hook names its harness, as in a real one.
    probe_both(&f, &c, &x);
    ask();
    let (claude, codex) = compact_both(&f, &c, &x);
    assert!(claude.contains(&format!("{LINE}paired/handler, paired/probe. If")), "{claude}");
    assert_eq!(codex, claude);
    claude_read(&f, &c, "paired/probe");
    read_in_codex(&f, &x, "paired/probe");
    ask();
    let (claude, codex) = compact_both(&f, &c, &x);
    assert!(claude.contains(&format!("{LINE}paired/handler, paired/probe. If")), "{claude}");
    assert_eq!(codex, claude);
    for session in [&c, &x] {
        let rows: Vec<Value> = f.events("way_pulled", session).iter().map(|r| json!([r["trigger"], r["listed"], r["reads"]])).collect();
        assert_eq!(rows, [json!(["attend:pressure", null, "0"]), json!([null, true, "1"]), json!(["attend:pressure", true, "1"])]);
    }
}

/// The line names only ways a read would serve, and only where the harness
/// is known to offer the tool that reads them.
#[test]
fn the_line_is_left_out_where_it_would_be_no_use() {
    let f = Fixture::new();
    let (c, x) = (session("useless-claude"), session("useless-codex"));
    probe_both(&f, &c, &x);
    let lines = || {
        let (claude, codex) = compact_both(&f, &c, &x);
        assert!(claude.contains(CORE) && codex.contains(CORE));
        (line_in(&claude).is_some(), line_in(&codex).is_some())
    };
    assert_eq!(lines(), (false, false), "no server is registered");
    f.offer_the_tools();
    assert_eq!(lines(), (true, true));
    for rule in ["mcp__agent-ways__ways_read", "mcp__agent-ways", "mcp__agent-ways__*"] {
        f.claude_settings(&json!({"permissions": {"deny": [rule]}}).to_string());
        assert_eq!(lines(), (false, true), "denied in Claude Code by {rule}");
    }
    f.claude_settings(r#"{"permissions":{"allow":["mcp__agent-ways__*"],"deny":["mcp__agent-ways__attend_send"]}}"#);
    for server in ["enabled = false", "disabled_tools = [\"ways_read\"]", "enabled_tools = [\"ways_search\"]"] {
        f.codex_settings(server);
        assert_eq!(lines(), (true, false), "withheld in Codex by {server}");
    }
    f.codex_settings("enabled_tools = [\"ways_read\"]");
    assert_eq!(lines(), (true, true));
    let user = f.base.join("home/.claude.json");
    std::fs::write(&user, json!({"mcpServers": {"agent-ways": {"command": "/elsewhere/other-server"}}}).to_string()).unwrap();
    assert_eq!(lines(), (false, true), "the user's own server has the name");
    std::fs::write(&user, json!({"mcpServers": {"agent-ways": {"command": "/a/checkout/bin/ways-mcp"}}}).to_string()).unwrap();
    assert_eq!(lines(), (true, true), "a checkout's server");
    std::fs::write(f.project.join(".agents/ways.yaml"), "ways:\n  paired/probe: false\n").unwrap();
    assert_eq!(lines(), (false, false), "its one way is switched off");
    std::fs::write(f.project.join(".agents/ways.yaml"), "").unwrap();
    std::fs::remove_dir_all(f.base.join("home/.local/share/agent-ways/hooks/ways/paired/probe")).unwrap();
    assert_eq!(lines(), (false, false), "its one way is gone");
}

/// The line names at most 20 ways, and in Codex as many as the shipped
/// posture leaves bytes for, and says how many it left out.
#[test]
fn the_line_is_capped_by_count_and_by_the_bytes_left() {
    let f = Fixture::with_core(&shipped_core(), None);
    f.offer_the_tools();
    let (c, x) = (session("cap-claude"), session("cap-codex"));
    let ids: Vec<String> = (0..25).map(|n| format!("paired/a-way-with-a-longer-name-{n:02}")).collect();
    for id in &ids {
        let dir = f.base.join("home/.local/share/agent-ways/hooks/ways").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.md", id.rsplit('/').next().unwrap())), "---\ndescription: x\nrefire: 0.15\n---\nbody\n").unwrap();
        claude_read(&f, &c, id);
        read_in_codex(&f, &x, id);
    }
    let named = |text: &str| ids.iter().filter(|id| text.contains(id.as_str())).count();
    let (claude, codex) = compact_both(&f, &c, &x);
    let line = line_in(&codex).unwrap();
    assert_eq!((named(line), line_in(&claude)), (20, Some(line)), "the count is the same in both");
    assert!(line.contains(", and 5 more. If") && line.contains(&format!("{LINE}{}, {}", ids[24], ids[23])), "{line}");

    // A posture that leaves room for the line and some of the ways.
    const BUDGET: usize = harness_codex::START_BUDGET_BYTES;
    let base = codex.find(LINE).unwrap();
    f.write_core(&format!("{}{}", shipped_core(), padding(BUDGET - 400 - base)));
    let codex = compact_both(&f, &c, &x).1;
    let line = line_in(&codex).unwrap();
    let n = named(line);
    assert!((1..20).contains(&n) && line.contains(&format!(", and {} more. If", 25 - n)), "{line}");
    assert!(codex.len() <= BUDGET && !codex.contains(CUT_NOTE), "{} bytes", codex.len());
    assert!(codex.len() + ids[0].len() + 2 > BUDGET, "one more would have fitted in {} bytes", codex.len());
    assert_eq!(f.events("ways_listed", &x).last().unwrap()["omitted"], json!((25 - n).to_string()));

    f.write_core(&format!("{}{}", shipped_core(), padding(BUDGET - 20 - base)));
    let codex = compact_both(&f, &c, &x).1;
    assert_eq!(line_in(&codex), None, "no room for one way");
    assert!(!codex.contains(CUT_NOTE), "and the posture is whole: {codex}");
}

/// An index that just fits beside the posture gives way to the line, by as
/// much as the line needs. One that leaves the line its room is whole.
#[cfg(unix)]
#[test]
fn an_index_that_just_fits_is_cut_for_the_line() {
    let f = Fixture::with_core(&shipped_core(), None);
    f.offer_the_tools();
    let (c, x) = (session("just-claude"), session("just-codex"));
    probe_both(&f, &c, &x);
    let (alone, _) = compact_both(&f, &c, &x);
    let posture = alone.find(LINE).unwrap();
    let line = line_in(&alone).unwrap().to_string();
    // `free`: what the index and the posture leave of each host's limit.
    for (free, cut) in [(20, true), (90, true), (line.len() + 20, false)] {
        for (host, limit) in [("claude", 10_000), ("codex", harness_codex::START_BUDGET_BYTES)] {
            let index = limit - free - posture;
            let listed = f.base.join("index.txt");
            std::fs::write(&listed, padding(index).replace('p', "m")).unwrap();
            f.write_macro(&format!("cat '{}'", listed.display()));
            let index = |text: &str| text.split("# Core Ways of Working").next().unwrap().matches('m').count();
            let (claude, codex) = compact_both(&f, &c, &x);
            let text = if host == "claude" { claude } else { codex };
            let at = format!("{host}, {free} left: {} bytes", text.len());
            assert_eq!(line_in(&text), Some(line.as_str()), "{at}");
            assert!(text.len() <= limit && text.contains("documentation/markdown gives the reasons."), "{at}");
            assert_eq!(text.contains(CUT_NOTE), cut, "{at}");
            assert!(index(&text) > 1_000, "the index keeps what the line leaves: {at}");
        }
    }
}

/// A line the host failed to write is sent again with the posture, and no
/// read is taken to follow it until then.
#[test]
fn a_line_that_was_not_written_is_sent_again() {
    let f = Fixture::new();
    f.offer_the_tools();
    let (c, x) = (session("lost-claude"), session("lost-codex"));
    probe_both(&f, &c, &x);
    let mut v: Value = serde_json::from_slice(&codex_payload(&f, "session-start", &x)).unwrap();
    v["source"] = json!("compact");
    let full: &mut [u8] = &mut [];
    assert!(harness_codex::host().run(&serde_json::to_vec(&v).unwrap()[..], full, &OPERATIONS).is_err());
    read_in_codex(&f, &x, "paired/probe");
    assert!(f.events("way_pulled", &x)[0].get("listed").is_none(), "no line reached the agent");
    compact_both(&f, &c, &x);
    read_in_codex(&f, &x, "paired/probe");
    assert_eq!(f.events("way_pulled", &x)[1]["listed"], json!(true));
}

/// A detached judge a Codex hook starts runs with no hook of its own and no
/// `CODEX_THREAD_ID`. Its rows still name Codex and the thread's derived
/// member id, and its state lands in the member folder: from the harness
/// its job carries, or, for a job that names none, from the records the
/// session's Codex hooks left in that folder. A SessionStart clears the
/// folder and writes those records again, so a judge started right after
/// one finds them.
///
/// References:
/// - ADR-519 item 4: each session's runtime folder is keyed by member id,
///   and each log row carries `harness` and `member_id`.
/// - ADR-420 item 3: another harness's member id is derived from its
///   harness and native id.
#[test]
fn a_detached_judge_for_a_codex_session_logs_codex() {
    let f = Fixture::new();
    // An agent.yaml the gate cannot read: the judge logs a fallback row
    // before its decision record.
    let config = f.base.join("home/.config/agent-ways");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("agent.yaml"), "gate: [\n").unwrap();
    for (tag, job_names_it, cleared) in [("job", true, false), ("marker", false, false), ("cleared", false, true)] {
        let x = session(&format!("detached-{tag}"));
        if !job_names_it {
            codex_context(&codex_payload(&f, "prompt-submit", &x));
        }
        if cleared {
            codex_context(&codex_payload(&f, "session-start", &x));
        }
        let mut job = json!({
            "lane": {"surface": "file", "hook_event": "PreToolUse", "scope": "agent", "project_dir": f.project.to_str().unwrap(), "session_id": x},
            "scan_id": format!("scan-{tag}"),
            "agent": "main",
            "turns": [],
            "entries": [{"candidate": {"key": "paired/chk", "description": "chk guidance", "trigger": "declared", "channel": "files", "p": null, "open": true}, "result": "judged"}],
            "slot": f.base.join(format!("slot-{tag}")),
        });
        if job_names_it {
            job["harness"] = json!("codex");
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_ways"))
            .args(["judge", "detached"])
            .env_remove("CODEX_THREAD_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&serde_json::to_vec(&job).unwrap()).unwrap();
        assert!(child.wait().unwrap().success(), "{tag}: ways judge detached");
        let derived = member(&x);
        assert!(!f.folder(&x).exists(), "{tag}: the judge made a folder named by the thread id");
        for (log, detached) in [("events", json!("true")), ("decisions", json!(true))] {
            let rows: Vec<Value> = f.rows(log, &x).into_iter().filter(|r| r["detached"] == detached).collect();
            assert!(!rows.is_empty(), "{tag}: the judge wrote no {log} rows");
            for row in rows {
                assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("codex"), Some(derived.as_str())), "{tag} {log}: {row}");
            }
        }
    }
}

/// A host built before the harness was required sends a call of protocol 1
/// with no harness. The engine reads the protocol first and answers with an
/// empty reply naming its own, which the host refuses and logs; the call's
/// lanes do not run, so no row without a harness is written.
///
/// References:
/// - ADR-519 item 4: each log row carries `harness` and `member_id`.
#[test]
fn a_call_of_the_protocol_before_the_harness_is_refused() {
    let f = Fixture::new();
    let x = session("v1-codex");
    let call = json!({
        "protocol": 1,
        "session_id": x,
        "project": f.project.to_str().unwrap(),
        "lanes": [{"lane": "prompt", "query": "probe"}],
        "budget_bytes": harness_codex::BUDGET_BYTES,
        "deadline_ms": 5_000,
    });
    let reply: ways_hooks::Reply = serde_json::from_slice(&engine("inject", &serde_json::to_vec(&call).unwrap())).unwrap();
    assert_eq!(reply, ways_hooks::Reply { protocol: ways_hooks::PROTOCOL, ..Default::default() });
    assert!(f.rows("events", &x).is_empty() && f.rows("decisions", &x).is_empty(), "the refused call logged rows");
}

/// Runs `ways hook <verb>` on `input` and returns its stdout.
fn engine(verb: &str, input: &[u8]) -> Vec<u8> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ways")).args(["hook", verb]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "ways hook {verb}");
    out.stdout
}

/// A Stop, a Stop that re-enters a continued turn and a finished tool get
/// nothing from the ways: Codex's host writes `{}` for a Stop and nothing
/// for the tool, whatever matched before.
#[test]
fn a_stop_a_reentry_and_a_finished_tool_inject_nothing() {
    let f = Fixture::new();
    let x = session("after-codex");
    assert_eq!(codex(&codex_payload(&f, "stop-initial", &x)), "{}\n");
    assert_eq!(codex(&codex_payload(&f, "stop-reentry", &x)), "{}\n");
    assert_eq!(codex(&codex_payload(&f, "post-exec-command", &x)), "");
}

/// The host records a way as shown only once it has written the output: a
/// failed write leaves the way to fire on the next prompt. A written way is
/// held after that. A compaction shows the core posture again and brings no
/// way back, and nor does a resume, as for Claude Code.
#[test]
fn disclosure_is_recorded_after_the_write_and_kept_across_a_compaction() {
    let f = Fixture::new();
    let x = session("commit-codex");
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let prompt = codex_payload(&f, "prompt-submit", &x);
    assert!(harness_codex::host().run(&prompt[..], Broken, &OPERATIONS).is_err());
    let probe = marker("paired/probe");
    assert_eq!(count(&codex_context(&prompt), &probe), 1, "nothing was recorded for the failed write");
    let again = codex_context(&prompt);
    assert_eq!(count(&again, &probe), 0, "the written way is held: {again}");
    assert!(!again.contains(CORE), "the core posture is held as well: {again}");

    let start = |source: &str| {
        let mut v: Value = serde_json::from_slice(&codex_payload(&f, "session-start", &x)).unwrap();
        v["source"] = json!(source);
        codex_context(&serde_json::to_vec(&v).unwrap())
    };
    for source in ["compact", "resume", "compact"] {
        let after = start(source);
        if source == "compact" {
            assert!(after.contains(CORE), "a compaction shows the core posture again: {after}");
        }
        let prompt = codex_context(&prompt);
        assert_eq!(count(&prompt, &probe), 0, "a {source} brings no shown way back: {prompt}");
    }
    let rows = f.rows("events", &x);
    let held: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r["event"] == "way_suppressed" && r["way"] == "paired/probe")
        .map(|r| (r["reason"].as_str().unwrap_or(""), r["compaction_epoch"].as_str().unwrap_or("")))
        .collect();
    assert_eq!(held, vec![("shown", "0"), ("shown", "1"), ("shown", "2")], "one row a window");
}

/// A way's macro on a Codex session is given no context figures, though the
/// project holds a Claude Code session's transcript: the project's newest
/// transcript is not this session's.
///
/// References:
/// - ADR-420 item 2: usage figures are an optional capability.
#[cfg(unix)]
#[test]
fn a_codex_macro_is_not_given_a_claude_sessions_context() {
    let f = Fixture::new();
    f.write_macro("echo \"used=[$WAYS_CONTEXT_USED]\"");
    let transcripts = f.base.join("home/.claude/projects").join(claude_sessions::project_slug(f.project.to_str().unwrap()));
    std::fs::create_dir_all(&transcripts).unwrap();
    let line = r#"{"type":"assistant","message":{"model":"claude-opus-4-8","usage":{"cache_read_input_tokens":500000,"cache_creation_input_tokens":0,"input_tokens":0}}}"#;
    std::fs::write(transcripts.join("3f9a1c2e-0000-0000-0000-000000000000.jsonl"), format!("{line}\n")).unwrap();
    let out = codex(&codex_payload(&f, "session-start", &session("macro-context")));
    assert!(out.contains("used=[]"), "{out}");
}
