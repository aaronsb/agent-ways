// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The conformance suite's engine scenarios, run against every adapter:
//! Claude Code's hooks, Codex's host, and a stub adapter that answers
//! unknown to everything. The same options and events show the same ways,
//! and an adapter shows less only where a fact it reports, or does not
//! know, explains it.
//!
//! Claude Code's side runs `ways hook <event>` for each hook its settings
//! register. Codex's and the stub's run through hook-host in this process,
//! as `agent-ways-codex` composes it, and reach the same `ways` binary.
//!
//! References:
//! - ADR-521 item 6: one set of engine scenarios against every adapter.

#![cfg(unix)]

use harness_api::{Facility, HarnessKind, HookEvent, HookEventKind, Limit, NativeId, Over, StartSource, Support, TextLimit, TextUnit};
use harness_conformance::engine::{self, Act, Scenario, When, CORE, CORE_BODY, SCENARIOS};
use hook_host::{Deadline, Operation, Part};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// One adapter under the scenarios.
struct Adapter {
    name: &'static str,
    kind: HarnessKind,
    support: fn(Facility) -> Support,
    /// The most text one prompt hook may add, as the adapter reports it.
    text: Limit<TextLimit>,
    /// Delivers an event and returns the text the agent is given.
    deliver: fn(&World, &Event) -> String,
}

fn adapters() -> [Adapter; 3] {
    let prompt = HookEventKind::PromptSubmit { prompt: "p".into() };
    let bytes = |max| TextLimit { max, unit: TextUnit::Bytes, over: Over::Dropped };
    [
        Adapter {
            name: "claude-code",
            kind: HarnessKind::ClaudeCode,
            support: HarnessKind::ClaudeCode.registered().facilities,
            text: Limit::Known(harness_claude::limits::HOOK_TEXT),
            deliver: claude,
        },
        Adapter {
            name: "codex",
            kind: HarnessKind::Codex,
            support: HarnessKind::Codex.registered().facilities,
            text: (harness_codex::host().budget_bytes)(&prompt).known().map(bytes).into(),
            deliver: codex,
        },
        Adapter { name: "stub", kind: engine::STUB_KIND, support: engine::STUB.facilities, text: Limit::Unknown, deliver: stub },
    ]
}

/// What happened, and the subagent it happened in.
struct Event {
    agent: Option<&'static str>,
    kind: HookEventKind,
}

/// One scenario's home and project for one adapter.
struct World {
    base: PathBuf,
    /// How full the context is, in percent, once an act has said.
    fill: Option<u64>,
}

const SESSION: &str = "5c0e7a11-0000-4000-8000-0000000000c0";

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl World {
    fn new(scenario: &Scenario, index: usize, adapter: &str) -> World {
        let base = std::env::temp_dir().join(format!("ways-conformance-{index}-{adapter}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let w = World { base, fill: None };
        std::fs::create_dir_all(w.project().join(".agents")).unwrap();
        std::fs::write(w.project().join(".agents/ways.yaml"), scenario.options).unwrap();
        std::fs::create_dir_all(w.base.join("run")).unwrap();
        let corpus = w.home().join(".local/share/agent-ways/hooks/ways");
        for (id, trigger, bytes) in scenario.ways {
            let dir = corpus.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            let name = id.rsplit('/').next().unwrap();
            let head = marker(id);
            let body = format!("{head}\n{}", "x".repeat(bytes.saturating_sub(head.len() + 1)));
            let text = format!("---\ndescription: {name} guidance\nvocabulary: {name} words\n{trigger}\nscope: agent\nrefire: 0.15\n---\n{body}\n");
            std::fs::write(dir.join(format!("{name}.md")), text).unwrap();
        }
        std::fs::create_dir_all(&corpus).unwrap();
        std::fs::write(corpus.join("core.md"), format!("---\nname: core\n---\n{CORE_BODY}\n")).unwrap();
        w
    }

    fn home(&self) -> PathBuf {
        self.base.join("home")
    }

    fn project(&self) -> PathBuf {
        self.base.join("project")
    }

    /// The environment a harness gives its hooks: this world's own folders.
    fn env(&self) -> Vec<(&'static str, PathBuf)> {
        let home = self.home();
        vec![
            ("HOME", home.clone()),
            ("USERPROFILE", home.clone()),
            ("CODEX_HOME", home.join(".codex")),
            ("XDG_RUNTIME_DIR", self.base.join("run")),
            ("XDG_CACHE_HOME", home.join(".cache")),
            ("XDG_STATE_HOME", home.join(".local/state")),
            ("XDG_CONFIG_HOME", home.join(".config")),
            ("XDG_DATA_HOME", home.join(".local/share")),
            ("PWD", self.project()),
            ("WAYS_BIN", PathBuf::from(env!("CARGO_BIN_EXE_ways"))),
        ]
    }

    /// The session's transcript in Claude Code's own format, at this world's
    /// fill of a 1M window.
    fn transcript(&self) -> PathBuf {
        let path = self.home().join(".claude/projects/p").join(format!("{SESSION}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let usage = json!({ "input_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": self.fill.unwrap_or(0) * 10_000 });
        let turn = json!({ "type": "assistant", "message": { "model": "claude-opus-4-8", "usage": usage } });
        std::fs::write(&path, format!("{turn}\n")).unwrap();
        path
    }

    /// The rows of the log `name` that `keep` takes, oldest first.
    fn rows(&self, name: &str, keep: impl Fn(&Value) -> bool) -> Vec<Value> {
        std::fs::read_to_string(self.home().join(format!(".local/state/agent-ways/{name}.jsonl")))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(keep)
            .collect()
    }

    /// The rows of the ways the log says fired, one a showing, a
    /// switched-off way's discarded fires among them.
    fn logged(&self) -> Vec<Value> {
        self.rows("events", |r| r["event"] == "way_fired" || r["event"] == "way_redisclosed")
    }

    /// The token position a harness that reports one has for `agent`: a
    /// subagent here has no transcript of its own.
    fn position(&self, agent: Option<&str>) -> u64 {
        if agent.is_some() { 0 } else { self.fill.unwrap_or(0) * 10_000 }
    }
}

fn marker(id: &str) -> String {
    format!("# Marker {id}.")
}

/// The hooks Claude Code runs for `kind`, each with its own payload.
fn claude(w: &World, Event { agent, kind }: &Event) -> String {
    let (native, fields, hooks): (&str, Value, &[&str]) = match kind {
        // The template registers the reset for every source but a resume.
        HookEventKind::SessionStart { source: StartSource::Resume } => ("SessionStart", json!({ "source": "resume" }), &["state"]),
        HookEventKind::SessionStart { source } => ("SessionStart", json!({ "source": source }), &["session-start", "state"]),
        HookEventKind::PromptSubmit { prompt } => ("UserPromptSubmit", json!({ "prompt": prompt }), &["state", "prompt"]),
        HookEventKind::PreTool { tool_name, tool_input } => {
            ("PreToolUse", json!({ "tool_name": tool_name, "tool_input": tool_input }), if tool_name == "Bash" { &["command"] } else { &["file"] })
        }
        HookEventKind::PostTool { tool_input, .. } => {
            ("PostToolUse", json!({ "tool_name": "mcp__agent-ways__ways_read", "tool_input": tool_input, "tool_response": {} }), &["pull"])
        }
        other => panic!("no scenario sends {other:?}"),
    };
    let mut payload = json!({ "session_id": SESSION, "cwd": w.project(), "hook_event_name": native, "transcript_path": w.transcript() });
    payload.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    if let Some(agent) = agent {
        payload["agent_id"] = json!(agent);
    }
    let run = |hook: &&str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ways"))
            .args(["hook", hook])
            .current_dir(w.project())
            .env("CLAUDE_PROJECT_DIR", w.project())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(payload.to_string().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "ways hook {hook}: {}", String::from_utf8_lossy(&out.stderr));
        let out = String::from_utf8(out.stdout).unwrap();
        out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()?["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string)).collect::<String>()
    };
    hooks.iter().map(run).collect()
}

/// Codex's payload for `kind`, through its host.
fn codex(w: &World, Event { agent, kind }: &Event) -> String {
    fn ways(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
        ways_hooks::inject(HarnessKind::Codex, &harness_codex::map_tools(event), deadline, budget)
    }
    static OPERATIONS: [Operation; 1] = [ways];
    let fields = match kind {
        HookEventKind::SessionStart { source } => json!({ "source": source }),
        HookEventKind::PromptSubmit { prompt } => json!({ "prompt": prompt }),
        HookEventKind::PreTool { tool_name, tool_input } if tool_name == "Write" => {
            let patch = format!("*** Begin Patch\n*** Add File: {}\n+x\n*** End Patch", tool_input["file_path"].as_str().unwrap());
            json!({ "tool_name": "apply_patch", "tool_input": { "command": patch } })
        }
        HookEventKind::PreTool { tool_name, tool_input } => json!({ "tool_name": tool_name, "tool_input": tool_input }),
        HookEventKind::PostTool { tool_input, .. } => json!({ "tool_name": "mcp__agent_ways__ways_read", "tool_input": tool_input, "tool_response": {} }),
        other => panic!("no scenario sends {other:?}"),
    };
    let mut payload = json!({ "session_id": SESSION, "cwd": w.project(), "hook_event_name": harness_codex::native_event_name(kind), "turn_id": "t" });
    payload.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    if let Some(agent) = agent {
        payload["agent_id"] = json!(agent);
    }
    let mut out = Vec::new();
    harness_codex::host().run(payload.to_string().as_bytes(), &mut out, &OPERATIONS).expect("the host answers");
    let out: Value = serde_json::from_slice(&out).unwrap_or_default();
    out["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_string()
}

/// The stub's payload for `kind`, through its host.
fn stub(w: &World, Event { agent, kind }: &Event) -> String {
    fn ways(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
        ways_hooks::inject(engine::STUB_KIND, std::slice::from_ref(event), deadline, budget)
    }
    static OPERATIONS: [Operation; 1] = [ways];
    let event = HookEvent {
        session_id: NativeId::new(SESSION).unwrap(),
        agent_id: agent.map(str::to_string),
        cwd: w.project().to_str().unwrap().into(),
        turn_id: None,
        kind: kind.clone(),
    };
    let mut out = Vec::new();
    engine::stub_host().run(&serde_json::to_vec(&event).unwrap()[..], &mut out, &OPERATIONS).expect("the host answers");
    let out: Value = serde_json::from_slice(&out).unwrap_or_default();
    out["additional_context"].as_str().unwrap_or_default().to_string()
}

/// The event an act sends, `None` for one that runs no hook.
fn event(w: &World, act: Act) -> Option<Event> {
    let pre = |name: &str, tool_input| HookEventKind::PreTool { tool_name: name.into(), tool_input };
    let agent = if let Act::Subagent(id, _) = act { Some(id) } else { None };
    let kind = match act {
        Act::Start(source) => HookEventKind::SessionStart { source },
        Act::Prompt(text) => HookEventKind::PromptSubmit { prompt: text.into() },
        Act::Shell(command) | Act::Subagent(_, command) => pre("Bash", json!({ "command": command })),
        Act::Write(path) => pre("Write", json!({ "file_path": w.project().join(path) })),
        Act::Read(way) => HookEventKind::PostTool { tool_name: ways_hooks::READ_TOOL.into(), tool_input: json!({ "id": way }), failed: false },
        Act::Fill(_) | Act::SilentCompaction => return None,
    };
    Some(Event { agent, kind })
}

/// What each act of `scenario` shows through `adapter`, and what its facts
/// say it should.
fn play(scenario: &Scenario, index: usize, adapter: &Adapter) -> Result<(), String> {
    let mut w = World::new(scenario, index, adapter.name);
    for (key, value) in w.env() {
        std::env::set_var(key, value);
    }
    let reports = (adapter.support)(Facility::TokenPosition) == Support::Supported;
    let mut before = 0;
    for (n, (act, expected)) in scenario.steps.iter().enumerate() {
        let event = event(&w, *act);
        let text = event.as_ref().map(|e| (adapter.deliver)(&w, e)).unwrap_or_default();
        if let Act::Fill(pct) = act {
            w.fill = Some(*pct);
        }
        let mut shown: BTreeSet<&str> = scenario.ways.iter().map(|(id, ..)| *id).filter(|id| text.contains(&marker(id))).collect();
        let log = w.logged();
        let (off, fired): (Vec<&Value>, Vec<&Value>) = log[before..].iter().partition(|r| r.get("discarded").is_some());
        // A row carries the position the adapter reports, and none where it
        // reports none.
        let position = reports.then(|| json!(w.position(event.as_ref().and_then(|e| e.agent)).to_string()));
        if let Some(row) = log[before..].iter().find(|r| r.get("token_position") != position.as_ref()) {
            return Err(format!("{} / {} / step {} {act:?}: a row's position is not {position:?}: {row}", adapter.name, scenario.name, n + 1));
        }
        before = log.len();
        let ids = |rows: &[&'_ Value]| -> BTreeSet<String> { rows.iter().filter_map(|r| r["way"].as_str().map(str::to_string)).collect() };
        let at = format!("{} / {} / step {} {act:?}", adapter.name, scenario.name, n + 1);
        if !ids(&fired).iter().map(String::as_str).eq(shown.iter().copied()) {
            return Err(format!("{at}: the agent was given {shown:?} and the log says {:?}", ids(&fired)));
        }
        let want_off: BTreeSet<&str> = expected.iter().filter(|(_, when)| matches!(when, When::Discarded)).map(|(id, _)| *id).collect();
        if !ids(&off).iter().map(String::as_str).eq(want_off.iter().copied()) {
            return Err(format!("{at}: discarded {:?}, not {want_off:?}", ids(&off)));
        }
        if text.contains(CORE_BODY) {
            shown.insert(CORE);
        }
        let want: BTreeSet<&str> = expected.iter().filter(|(_, when)| when.holds(adapter.support, adapter.text)).map(|(id, _)| *id).collect();
        if shown != want {
            return Err(format!("{at}: shown {shown:?}, and its facts give {want:?}"));
        }
    }
    let scans = w.rows("decisions", |r| r["kind"] == "scan");
    if let Some(row) = scans.iter().find(|r| r["token_position"].is_null() == reports) {
        return Err(format!("{} / {}: a scan's position is wrong: {row}", adapter.name, scenario.name));
    }
    Ok(())
}

/// Takes this process's environment for one test: a world sets it, and the
/// hosts that run in process read it.
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let held = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for var in ["CLAUDE_AGENT_ID", "CLAUDE_SESSION_ID", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CONFIG_DIR", "CLAUDE_PROJECT_DIR", "CLAUDE_CONTEXT_WINDOW", "CODEX_THREAD_ID", "WAYS_AGENT_SOCK"] {
        std::env::remove_var(var);
    }
    held
}

/// The core posture agent-ways ships.
fn shipped_posture() -> String {
    std::fs::read_to_string(format!("{}/../../hooks/ways/core.md", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// What a long index leaves, for a posture of `posture` text. In every
/// harness, and under an unknown limit too, the posture's own text comes
/// before any of the index; after a compaction the line that names the ways
/// shown is there as well; and no prompt repeats a posture that was cut.
fn play_a_long_index(index: usize, adapter: &Adapter, posture: &str) {
    let scenario = Scenario { name: "index", options: "", ways: &[("c/word", "pattern: \\bprobe\\b", 40)], steps: &[] };
    let w = World::new(&scenario, index, adapter.name);
    let corpus = w.home().join(".local/share/agent-ways/hooks/ways");
    // The shipped macro, over a corpus of 400 domains, in a project with a
    // handoff and a file gen2 ignores.
    for name in ["macro.sh", "way-ids.sh", "project-root.sh"] {
        std::fs::copy(format!("{}/../../hooks/ways/{name}", env!("CARGO_MANIFEST_DIR")), corpus.join(name)).unwrap();
    }
    for n in 1..=400 {
        let dir = corpus.join(format!("number-{n}-has-a-long-name/way"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("way.md"), "---\ndescription: x\nfiles: ^never$\nrefire: 0.15\n---\nbody\n").unwrap();
    }
    std::fs::write(w.project().join(".agents/handoff.wrap.md"), "x").unwrap();
    std::fs::create_dir_all(w.project().join(".claude")).unwrap();
    std::fs::write(w.project().join(".claude/ways.yaml"), "").unwrap();
    std::fs::write(corpus.join("core.md"), posture).unwrap();
    // Each harness offers the tool the line names.
    let server = w.home().join(".local/share/agent-ways/bin/ways-mcp");
    std::fs::write(w.home().join(".claude.json"), json!({ "mcpServers": { "agent-ways": { "command": server } } }).to_string()).unwrap();
    std::fs::create_dir_all(w.home().join(".claude")).unwrap();
    std::fs::write(w.home().join(".claude/settings.json"), "{}").unwrap();
    std::fs::create_dir_all(w.home().join(".codex")).unwrap();
    std::fs::write(w.home().join(".codex/config.toml"), "[plugins.\"agent-ways@agent-ways\"]\nenabled = true\n").unwrap();
    for (key, value) in w.env() {
        std::env::set_var(key, value);
    }
    let limit = match adapter.name {
        "claude-code" => harness_claude::limits::HOOK_TEXT.max,
        "codex" => harness_codex::START_BUDGET_BYTES,
        _ => hook_host::QUIET_BYTES,
    };
    let own: Vec<&str> = posture.split_once("\n---\n").unwrap().1.trim().lines().collect();
    let whole = own.join("\n");
    let send = |act| (adapter.deliver)(&w, &event(&w, act).unwrap());
    let start = |source, line: bool| {
        let text = send(Act::Start(source));
        let at = format!("{}, {source:?}: {text}", adapter.name);
        assert!(text.encode_utf16().count() <= limit, "{} of {limit}: {at}", text.len());
        assert!(text.contains(own[0]) && text.contains("[Cut to fit this hook's size limit.]"), "{at}");
        assert!(text.contains(&whole) || !text.contains("- **number-"), "an index beside a posture that is not whole: {at}");
        // The macro's notices come before its index, so a cut takes them last.
        assert_eq!(text.contains("Project handoff available"), text.contains(&whole), "{at}");
        assert!(text.contains("replaces the file in `.agents/`") || !text.contains("- **number-"), "an index line in place of a notice: {at}");
        assert!(text.contains("- **number-") || adapter.name == "stub", "{at}");
        assert_eq!(text.contains(&whole), whole.len() + 400 < limit, "the posture is whole where there is room: {at}");
        assert_eq!(text.lines().last().unwrap().starts_with("Ways shown to you earlier, latest first: c/word. "), line, "{at}");
    };
    start(StartSource::Startup, false);
    let prompt = send(Act::Prompt("run the probe"));
    assert!(prompt.contains(&marker("c/word")) && !prompt.contains(own[0]), "{}: {prompt}", adapter.name);
    start(StartSource::Compact, true);
    assert_eq!(send(Act::Prompt("carry on")), "", "{}: nothing is repeated", adapter.name);
}

#[test]
fn a_long_index_gives_way_to_the_posture_and_to_the_line_after_a_compaction() {
    let _held = alone();
    let short = format!("---\nname: core\n---\n{CORE_BODY}\n{}The posture's last line.\n", "A line of the posture, one of twelve.\n".repeat(12));
    for (index, posture) in [(98, short), (99, shipped_posture())] {
        for adapter in adapters() {
            play_a_long_index(index, &adapter, &posture);
        }
    }
}

/// The scenarios set this process's environment, so one test runs them all.
#[test]
fn every_adapter_gets_the_same_decisions_but_for_its_facts() {
    let _held = alone();
    let failures: Vec<String> = SCENARIOS
        .iter()
        .enumerate()
        .flat_map(|(i, s)| adapters().into_iter().filter_map(move |a| play(s, i, &a).err()))
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// No adapter reports 0 for what it does not know, and an adapter that
/// reports a token position has the reader the engine asks for.
#[test]
fn no_adapter_reports_0_for_a_limit_it_does_not_know() {
    let claude = harness_claude::ClaudeUsage::at(claude_sessions::ClaudeDir::at("/nonexistent"));
    let codex = harness_codex::host();
    for a in adapters() {
        let (time, usage): (_, Option<&dyn harness_api::Usage>) = match a.name {
            "claude-code" => (Limit::Known(harness_claude::limits::hook_time("prompt")), Some(&claude)),
            "codex" => (codex.deadline, None),
            _ => (engine::stub_host().deadline, None),
        };
        engine::check_limits(&engine::Reported { text: a.text, time, usage }, SESSION).unwrap_or_else(|e| panic!("{}: {e}", a.name));
        assert_eq!((a.support)(Facility::TokenPosition) == Support::Supported, usage.is_some(), "{}", a.name);
        assert!(a.kind.registered().support(Facility::TokenPosition) == Support::Supported || usage.is_none(), "{}", a.name);
    }
    for content in ["", "{\"type\":\"user\"}\n"] {
        engine::check_usage(&Limit::Known(harness_claude::usage::turn_usage(content, harness_api::Owner::Foreign))).unwrap();
    }
}
