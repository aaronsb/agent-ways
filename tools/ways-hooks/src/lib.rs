// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The ways engine's hook operation, in terms no harness owns.
//!
//! Every harness's ways hooks run the same operation: given a neutral hook
//! event and the bytes its harness takes, decide which ways the event
//! discloses, return their text, and record the disclosure once the text
//! has reached the harness. This crate holds the harness-neutral half of
//! that operation, which both hosts link:
//!
//! - [`lanes`] decides which of the engine's lanes an event runs: the
//!   session-start reset, the state triggers, the prompt, the command and the
//!   file lane. Claude Code's host decodes its payload into a
//!   [`HookEvent`] and runs the lane its hook script serves; a host that
//!   serves every event from one process, as Codex's does, runs them all.
//! - [`inject`] is the [`hook_host::Operation`] body for such a host: it runs
//!   the lanes in the ways engine and returns a [`Part`] whose commit records
//!   the disclosure.
//!
//! The engine itself, the matching, the refire curves and the disclosure
//! state, lives in the `ways` binary and does not change. [`inject`] reaches
//! it through `ways hook inject`, which reads a [`Call`] and writes a
//! [`Reply`], and records the disclosure through `ways hook commit` only
//! after the host has written the output. The engine reads Claude Code's
//! transcripts for its Usage figures, so linking it here would link Claude
//! Code's adapter into every host; the process boundary keeps this crate,
//! and the hosts that link it, free of both `harness-claude` and
//! `claude-sessions`.
//!
//! References:
//! - ADR-420 item 1: thin hosts decode, call the same shared operation every
//!   harness calls, and render.
//! - ADR-420 item 6: the matching engine does not change, and the budget
//!   comes from the adapter.

use harness_api::{HookEvent, HookEventKind, StartSource};
use hook_host::{Deadline, Part};
/// The text between two lanes' contributions to one output, the separator
/// hook-host puts between two operations'.
pub use hook_host::SEPARATOR;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The name the operation logs under.
const LOG_NAME: &str = "ways-hooks";

/// The tool names the engine's command lane matches: a shell command in
/// `tool_input.command`, with an optional `tool_input.description`.
pub const COMMAND_TOOLS: [&str; 1] = ["Bash"];

/// The tool names the engine's file lane matches: one path in
/// `tool_input.file_path`. A harness's tool mapping turns its own tools into
/// these, one event per path.
pub const FILE_TOOLS: [&str; 2] = ["Edit", "Write"];

/// One of the ways engine's lanes, with the values it reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "lane", rename_all = "kebab-case")]
pub enum Lane {
    /// The session-start upkeep: clear the session's disclosure state, so
    /// the new context window gets its guidance again. `source` is the
    /// harness's SessionStart source as text.
    Reset { source: String },
    /// The state triggers and the core posture.
    State { hook_event: String, prompt: Option<String> },
    /// The prompt lane, on the prompt lowercased.
    Prompt { query: String },
    /// The command lane, on a shell command and its lowercased description.
    Command { command: String, description: Option<String> },
    /// The file lane, on one path.
    File { path: String },
}

impl Lane {
    /// The lane's name, as the Claude Code hook that runs it alone names it.
    pub fn name(&self) -> &'static str {
        match self {
            Lane::Reset { .. } => "reset",
            Lane::State { .. } => "state",
            Lane::Prompt { .. } => "prompt",
            Lane::Command { .. } => "command",
            Lane::File { .. } => "file",
        }
    }

    /// Whether the lane adds text. The reset only clears state, so it runs
    /// in a project that switched ways off.
    pub fn injects(&self) -> bool {
        !matches!(self, Lane::Reset { .. })
    }
}

/// The `source` text the engine records for a SessionStart.
pub fn source_name(source: StartSource) -> &'static str {
    match source {
        StartSource::Startup => "startup",
        StartSource::Resume => "resume",
        StartSource::Fork => "fork",
        StartSource::Compact => "compact",
        StartSource::Clear => "clear",
    }
}

/// The lanes `event` runs, in order.
///
/// - A SessionStart resets the session's disclosure state, except on a
///   resume, which keeps the context window it had, and then runs the state
///   triggers. Claude Code registers the reset on startup, compact and
///   clear; a fork starts a session of its own id, so it resets as a
///   startup does.
/// - A prompt runs the prompt lane and then the state triggers.
/// - A tool about to run runs the command lane for a shell command and the
///   file lane for one file path. Tool names are the engine's
///   ([`COMMAND_TOOLS`], [`FILE_TOOLS`]); the harness's tool mapping turns
///   its own names into these before this rule runs.
/// - Every other event runs no lane: a tool that has run, a Stop, a Stop
///   that re-enters a continued turn, and a compaction about to start.
///
/// References:
/// - ADR-420 item 2, Inject: tool payloads are mapped through the harness's
///   catalog, and a multi-file tool is split before any file rule runs.
pub fn lanes(event: &HookEvent) -> Vec<Lane> {
    match &event.kind {
        HookEventKind::SessionStart { source } => {
            let mut out = Vec::new();
            if *source != StartSource::Resume {
                out.push(Lane::Reset { source: source_name(*source).to_string() });
            }
            out.push(Lane::State { hook_event: "SessionStart".to_string(), prompt: None });
            out
        }
        HookEventKind::PromptSubmit { prompt } => vec![
            Lane::Prompt { query: prompt.to_lowercase() },
            Lane::State { hook_event: "UserPromptSubmit".to_string(), prompt: Some(prompt.clone()).filter(|p| !p.is_empty()) },
        ],
        HookEventKind::PreTool { tool_name, tool_input } => {
            let text = |key: &str| tool_input.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
            if COMMAND_TOOLS.contains(&tool_name.as_str()) {
                let command = text("command").unwrap_or_default().to_string();
                vec![Lane::Command { command, description: text("description").map(str::to_lowercase) }]
            } else if FILE_TOOLS.contains(&tool_name.as_str()) {
                text("file_path").map(|path| Lane::File { path: path.to_string() }).into_iter().collect()
            } else {
                Vec::new()
            }
        }
        HookEventKind::PostTool { .. } | HookEventKind::Stop { .. } | HookEventKind::PreCompact => Vec::new(),
    }
}

/// What `ways hook inject` reads: one hook event's lanes for one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// The harness's native id for the session.
    pub session_id: String,
    /// The project the ways run in: the directory the harness reported.
    pub project: String,
    pub lanes: Vec<Lane>,
    /// The most bytes of text the reply may carry.
    pub budget_bytes: usize,
    /// How long the engine may take, in milliseconds.
    pub deadline_ms: u64,
}

/// What `ways hook inject` writes: the text to add, and the disclosure to
/// record once the text has reached the harness. `commit` is opaque here;
/// `ways hook commit` reads it back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub additional_context: Option<String>,
    #[serde(default)]
    pub commit: Vec<Value>,
}

/// The time kept back from the host's deadline for decoding the reply and
/// rendering the output.
const RESERVE: Duration = Duration::from_millis(500);

/// How long the commit may take once the output is written.
const COMMIT_WAIT: Duration = Duration::from_secs(3);

/// The ways engine's operation for a host that serves every event from one
/// process. `events` is the hook event after the harness's tool mapping,
/// which may have split it into one event per file. Their lanes run in one
/// call to the engine, in order, within `budget` bytes. The part's commit
/// records the disclosure; the host runs it only after it wrote the output.
///
/// The engine not found, not finishing before the deadline, or answering
/// with something unreadable adds nothing: the failure is logged, and the
/// guidance waits for a later event.
pub fn inject(events: &[HookEvent], deadline: &Deadline, budget: usize) -> Part {
    let empty = || Part::new(harness_api::HookOutput::new(budget));
    let Some(first) = events.first() else { return empty() };
    let lanes: Vec<Lane> = events.iter().flat_map(lanes).collect();
    if lanes.is_empty() || budget == 0 {
        return empty();
    }
    let wait = deadline.within(deadline.remaining(), RESERVE);
    let call = Call {
        session_id: first.session_id.as_str().to_string(),
        project: first.cwd.clone(),
        lanes,
        budget_bytes: budget,
        deadline_ms: wait.as_millis() as u64,
    };
    let reply = match run_engine("inject", &serde_json::to_vec(&call).expect("a call serializes"), wait) {
        Ok(out) => serde_json::from_slice::<Reply>(&out).map_err(|e| format!("the engine's reply is unreadable: {e}")),
        Err(e) => Err(e),
    };
    let reply = match reply {
        Ok(reply) => reply,
        Err(e) => {
            hook_host::log(LOG_NAME, e);
            return empty();
        }
    };
    let context = reply.additional_context.filter(|t| !t.is_empty());
    if context.as_ref().is_some_and(|t| t.len() > budget) {
        hook_host::log(LOG_NAME, format_args!("the engine returned more than {budget} bytes; nothing is added"));
        return empty();
    }
    let output = harness_api::HookOutput { additional_context: context, block_reason: None, budget_bytes: budget };
    if reply.commit.is_empty() {
        return Part::new(output);
    }
    let writes = serde_json::to_vec(&reply.commit).expect("the commit serializes");
    Part::with_commit(output, move || {
        if let Err(e) = run_engine("commit", &writes, COMMIT_WAIT) {
            hook_host::log(LOG_NAME, format_args!("recording the disclosure failed: {e}"));
        }
    })
}

/// The `ways` binary: `WAYS_BIN` when set, else the one next to the running
/// host (the install links every suite binary into one directory), else the
/// one on `PATH`.
pub fn ways_bin() -> PathBuf {
    if let Some(p) = std::env::var_os("WAYS_BIN").filter(|p| !p.is_empty()) {
        return p.into();
    }
    let name = if cfg!(windows) { "ways.exe" } else { "ways" };
    std::env::args_os()
        .next()
        .map(PathBuf::from)
        .and_then(|argv0| argv0.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.join(name)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| name.into())
}

/// Runs `ways hook <verb>` with `input` on stdin and returns its stdout,
/// killing it once `wait` has passed.
fn run_engine(verb: &str, input: &[u8], wait: Duration) -> Result<Vec<u8>, String> {
    let bin = ways_bin();
    let mut child = Command::new(&bin)
        .args(["hook", verb])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("{} could not start: {e}", bin.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = input.to_vec();
    // The engine may answer before it reads all of a large call.
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).map(|_| out)
    });
    let status = wait_bounded(&mut child, wait).ok_or_else(|| format!("`ways hook {verb}` did not finish within {} ms", wait.as_millis()))?;
    let _ = writer.join();
    let out = reader.join().map_err(|_| "reading the engine's output failed".to_string())?.map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("`ways hook {verb}` exited with {status}"));
    }
    Ok(out)
}

/// The child's exit status, or `None` once `wait` has passed, after killing it.
fn wait_bounded(child: &mut Child, wait: Duration) -> Option<std::process::ExitStatus> {
    let end = std::time::Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if std::time::Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::NativeId;
    use serde_json::json;

    fn event(kind: HookEventKind) -> HookEvent {
        HookEvent { session_id: NativeId::new("s").unwrap(), cwd: "/p".to_string(), turn_id: None, kind }
    }

    #[test]
    fn a_session_start_resets_except_on_a_resume() {
        for (source, name) in [(StartSource::Startup, "startup"), (StartSource::Fork, "fork"), (StartSource::Compact, "compact"), (StartSource::Clear, "clear")] {
            let got = lanes(&event(HookEventKind::SessionStart { source }));
            assert_eq!(got, [Lane::Reset { source: name.into() }, Lane::State { hook_event: "SessionStart".into(), prompt: None }], "{name}");
        }
        let resume = lanes(&event(HookEventKind::SessionStart { source: StartSource::Resume }));
        assert_eq!(resume, [Lane::State { hook_event: "SessionStart".into(), prompt: None }]);
    }

    #[test]
    fn a_prompt_runs_the_prompt_lane_lowercased_then_the_state_triggers() {
        let got = lanes(&event(HookEventKind::PromptSubmit { prompt: "Ship It".into() }));
        assert_eq!(got, [Lane::Prompt { query: "ship it".into() }, Lane::State { hook_event: "UserPromptSubmit".into(), prompt: Some("Ship It".into()) }]);
        let empty = lanes(&event(HookEventKind::PromptSubmit { prompt: String::new() }));
        assert_eq!(empty[1], Lane::State { hook_event: "UserPromptSubmit".into(), prompt: None });
    }

    #[test]
    fn a_tool_runs_the_lane_its_engine_name_names() {
        let pre = |name: &str, input: Value| lanes(&event(HookEventKind::PreTool { tool_name: name.into(), tool_input: input }));
        assert_eq!(pre("Bash", json!({"command": "git push", "description": "Push It"})), [Lane::Command { command: "git push".into(), description: Some("push it".into()) }]);
        assert_eq!(pre("Bash", json!({"description": ""})), [Lane::Command { command: String::new(), description: None }]);
        assert_eq!(pre("Write", json!({"file_path": "/p/a.md"})), [Lane::File { path: "/p/a.md".into() }]);
        assert!(pre("Edit", json!({})).is_empty(), "a file tool with no path runs nothing");
        assert!(pre("apply_patch", json!({"command": "*** Begin Patch"})).is_empty(), "a native name is mapped first");
    }

    #[test]
    fn events_after_the_turn_run_nothing() {
        for kind in [
            HookEventKind::PostTool { tool_name: "Bash".into(), tool_input: json!({"command": "ls"}) },
            HookEventKind::Stop { stop_hook_active: false },
            HookEventKind::Stop { stop_hook_active: true },
            HookEventKind::PreCompact,
        ] {
            assert!(lanes(&event(kind.clone())).is_empty(), "{kind:?}");
        }
    }

    #[test]
    fn an_event_with_no_lane_starts_no_engine() {
        std::env::set_var("WAYS_BIN", "/nonexistent/ways");
        let deadline = Deadline::after(Duration::from_secs(5));
        let part = inject(&[event(HookEventKind::Stop { stop_hook_active: false })], &deadline, 100);
        assert!(part.output.is_empty() && part.commit.is_none());
        // A lane to run and no engine: logged, nothing added.
        let part = inject(&[event(HookEventKind::PromptSubmit { prompt: "x".into() })], &deadline, 100);
        assert!(part.output.is_empty() && part.commit.is_none());
    }

    #[test]
    fn a_call_and_a_reply_keep_their_wire_shape() {
        let call = Call { session_id: "s".into(), project: "/p".into(), lanes: vec![Lane::File { path: "/p/a".into() }], budget_bytes: 10, deadline_ms: 5 };
        let wire = serde_json::to_value(&call).unwrap();
        assert_eq!(wire["lanes"][0], json!({"lane": "file", "path": "/p/a"}));
        assert_eq!(serde_json::from_value::<Call>(wire).unwrap(), call);
        let reply: Reply = serde_json::from_str(r#"{"additional_context":null}"#).unwrap();
        assert_eq!(reply, Reply::default());
    }
}
