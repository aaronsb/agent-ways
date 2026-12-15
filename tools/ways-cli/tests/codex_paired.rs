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
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// The operations of `agent-ways-codex`, as its `main.rs` lists them.
static OPERATIONS: [Operation; 2] = [ways_guidance, attend_not_yet];

fn ways_guidance(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    ways_hooks::inject(&harness_codex::map_tools(event), deadline, budget)
}

fn attend_not_yet(_: &HookEvent, _: &Deadline, budget: usize) -> Part {
    Part::new(HookOutput::new(budget))
}

struct Fixture {
    home: PathBuf,
    project: PathBuf,
}

/// The corpus: a core posture and one way per lane. `paired/txt` matches
/// both files of the patch; `paired/one` and `paired/two` one each.
const WAYS: [(&str, &str); 5] = [
    ("paired/probe", "pattern: \\bprobe\\b"),
    ("paired/printenv", "commands: ^printenv\\b"),
    ("paired/txt", "files: \\.txt$"),
    ("paired/one", "files: one\\.txt$"),
    ("paired/two", "files: two\\.txt$"),
];

const CORE: &str = "Paired fixture core posture.";

/// One home, project and corpus for the whole file. Codex's host runs in
/// this process and reaches `ways` through the process's environment, so
/// the environment is set once, here, for every test.
fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let base = std::env::temp_dir().join(format!("ways-codex-paired-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let project = base.join("project");
        std::fs::create_dir_all(project.join(".claude")).unwrap();
        std::fs::write(project.join(".claude/ways.yaml"), "").unwrap();
        let ways = home.join(".claude/hooks/ways");
        std::fs::create_dir_all(&ways).unwrap();
        std::fs::write(ways.join("core.md"), format!("---\nname: core\n---\n{CORE}\n")).unwrap();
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
        let vars = [
            ("HOME", home.clone()),
            ("USERPROFILE", home.clone()),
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
        Fixture { home, project }
    })
}

/// A session id of its own for each side of each pair, its state cleared.
fn session(tag: &str) -> String {
    let id = format!("paired-{tag}-{}", std::process::id());
    let runtime = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    for root in [runtime.join("claude-sessions"), std::env::temp_dir().join(format!(".claude-sessions-{}", uid()))] {
        let _ = std::fs::remove_dir_all(root.join(&id));
    }
    id
}

fn uid() -> String {
    Command::new("id").arg("-u").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// A Codex fixture payload, in this fixture's project and `session`.
fn codex_payload(name: &str, session: &str) -> Vec<u8> {
    let path = format!("{}/../harness-codex/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    let mut v: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    v["session_id"] = json!(session);
    v["cwd"] = json!(fixture().project.to_str().unwrap());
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
fn claude_hook(script: &str, payload: Value) -> String {
    let project = &fixture().project;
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
fn claude(hooks: &[(&str, Value)]) -> String {
    hooks.iter().map(|(script, payload)| claude_hook(script, payload.clone())).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(ways_hooks::SEPARATOR)
}

/// A Claude Code payload for `session` in the fixture's project.
fn claude_payload(session: &str, fields: Value) -> Value {
    let mut v = json!({ "session_id": session, "cwd": fixture().project.to_str().unwrap() });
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
    let (c, x) = (session("start-claude"), session("start-codex"));
    let start = json!({ "hook_event_name": "SessionStart", "source": "startup" });
    let claude = claude(&[("session-start", claude_payload(&c, start.clone())), ("state", claude_payload(&c, start))]);
    let codex = codex_context(&codex_payload("session-start", &x));
    assert!(codex.contains(CORE), "{codex}");
    assert_eq!(codex, claude);
}

#[test]
fn the_prompt_lane_fires_the_same_way() {
    let (c, x) = (session("prompt-claude"), session("prompt-codex"));
    let prompt = json!({ "hook_event_name": "UserPromptSubmit", "prompt": "probe" });
    let claude = claude(&[("prompt", claude_payload(&c, prompt.clone())), ("state", claude_payload(&c, prompt))]);
    let codex = codex_context(&codex_payload("prompt-submit", &x));
    assert_eq!(count(&codex, &marker("paired/probe")), 1, "{codex}");
    assert_eq!(codex, claude);
}

#[test]
fn the_command_lane_fires_the_same_way() {
    let (c, x) = (session("command-claude"), session("command-codex"));
    let bash = json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "printenv CODEX_THREAD_ID" } });
    let claude = claude(&[("command", claude_payload(&c, bash))]);
    let codex = codex_context(&codex_payload("pre-exec-command", &x));
    assert_eq!(count(&codex, &marker("paired/printenv")), 1, "{codex}");
    assert_eq!(codex, claude);
}

/// Codex's `apply_patch` names two files; Claude Code would make one edit
/// per file. Each path runs the file lane, so a way that matches only the
/// second file fires, and a way that matches both fires once.
#[test]
fn a_two_file_patch_runs_the_file_lane_once_per_path() {
    let (c, x) = (session("file-claude"), session("file-codex"));
    let project = &fixture().project;
    let edit = |name: &str| {
        let path = project.join(name);
        claude_payload(&c, json!({ "hook_event_name": "PreToolUse", "tool_name": "Edit", "tool_input": { "file_path": path.to_str().unwrap() } }))
    };
    let claude = claude(&[("file", edit("one.txt")), ("file", edit("two.txt"))]);
    let codex = codex_context(&codex_payload("pre-apply-patch", &x));
    for (id, n) in [("paired/one", 1), ("paired/two", 1), ("paired/txt", 1)] {
        assert_eq!(count(&codex, &marker(id)), n, "{id} in {codex}");
    }
    assert_eq!(codex, claude);
}

/// A Stop, a Stop that re-enters a continued turn and a finished tool get
/// nothing from the ways: Codex's host writes `{}` for a Stop and nothing
/// for the tool, whatever matched before.
#[test]
fn a_stop_a_reentry_and_a_finished_tool_inject_nothing() {
    let x = session("after-codex");
    assert_eq!(codex(&codex_payload("stop-initial", &x)), "{}\n");
    assert_eq!(codex(&codex_payload("stop-reentry", &x)), "{}\n");
    assert_eq!(codex(&codex_payload("post-exec-command", &x)), "");
}

/// The host records a way as shown only once it has written the output: a
/// failed write leaves the way to fire on the next prompt. A written way is
/// held after that, and a compaction resets it, as for Claude Code.
#[test]
fn disclosure_is_recorded_after_the_write_and_reset_by_a_compaction() {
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
    let prompt = codex_payload("prompt-submit", &x);
    assert!(harness_codex::host().run(&prompt[..], Broken, &OPERATIONS).is_err());
    let probe = marker("paired/probe");
    assert_eq!(count(&codex_context(&prompt), &probe), 1, "nothing was recorded for the failed write");
    let again = codex_context(&prompt);
    assert_eq!(count(&again, &probe), 0, "the written way is held: {again}");
    assert!(!again.contains(CORE), "the core posture is held as well: {again}");

    let mut compact: Value = serde_json::from_slice(&codex_payload("session-start", &x)).unwrap();
    compact["source"] = json!("compact");
    let after = codex_context(&serde_json::to_vec(&compact).unwrap());
    assert!(after.contains(CORE), "a compaction shows the core posture again: {after}");
    assert_eq!(count(&codex_context(&prompt), &probe), 1, "and lets the way fire again");
}

/// Keeps the fixture's base directory from outliving the run.
#[test]
fn zz_the_fixture_lives_under_the_temp_dir() {
    let f = fixture();
    assert!(f.home.starts_with(std::env::temp_dir()) && Path::new(&f.project).is_dir());
}
