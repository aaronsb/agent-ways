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
//! The engine itself, the matching, the firing gate and the disclosure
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

use harness_api::{HarnessKind, HookEvent, HookEventKind, StartSource};
use hook_host::{Deadline, Part};
/// The text between two lanes' contributions to one output, the separator
/// hook-host puts between two operations'.
pub use hook_host::SEPARATOR;
/// What the engine keeps to where a harness's limits are unknown.
pub use hook_host::{QUIET_BYTES, QUIET_TIME};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Once};
use std::time::{Duration, Instant};

/// The name the operation logs under.
const LOG_NAME: &str = "ways-hooks";

/// The tool names the engine's command lane matches: a shell command in
/// `tool_input.command`, with an optional `tool_input.description`.
pub const COMMAND_TOOLS: [&str; 1] = ["Bash"];

/// The tool names the engine's file lane matches: one path in
/// `tool_input.file_path`. A harness's tool mapping turns its own tools into
/// these, one event per path.
pub const FILE_TOOLS: [&str; 2] = ["Edit", "Write"];

/// The tool that reads one way, whose id is in `tool_input.id`. A harness's
/// tool mapping turns the name it gives the MCP tool into this one.
pub const READ_TOOL: &str = "ways_read";

/// One of the ways engine's lanes, with the values it reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "lane", rename_all = "kebab-case")]
pub enum Lane {
    /// The session-start upkeep: clear the session's window state, so the
    /// core posture is shown again, and count a compaction. The record of
    /// the ways each thread was shown stays. `source` is the harness's
    /// SessionStart source as text.
    Reset { source: String },
    /// The state triggers and the core posture.
    State { hook_event: String, prompt: Option<String> },
    /// The prompt lane, on the prompt lowercased.
    Prompt { query: String },
    /// Authored text delivered mid-turn. No turn start or operator state.
    Attend { query: String },
    /// The command lane, on a shell command and its lowercased description.
    Command { command: String, description: Option<String> },
    /// The file lane, on one path.
    File { path: String },
    /// The agent read a way with [`READ_TOOL`]. The engine records it for
    /// the call's agent thread and adds no text. `failed` marks a read that
    /// delivered nothing: it is logged and does not count.
    ///
    /// References:
    /// - ADR-715 item 3: a read opens a shown way to return.
    Read {
        way: String,
        #[serde(default)]
        failed: bool,
    },
}

impl Lane {
    /// The lane's name, as the Claude Code hook that runs it alone names it.
    pub fn name(&self) -> &'static str {
        match self {
            Lane::Reset { .. } => "reset",
            Lane::State { .. } => "state",
            Lane::Prompt { .. } => "prompt",
            Lane::Attend { .. } => "attend",
            Lane::Command { .. } => "command",
            Lane::File { .. } => "file",
            Lane::Read { .. } => "read",
        }
    }

    /// Whether the lane can add text, and so needs room in the output.
    pub fn injects(&self) -> bool {
        !matches!(self, Lane::Reset { .. } | Lane::Read { .. })
    }

    /// Whether the lane runs in a project that switched ways off: only the
    /// reset, which clears state.
    pub fn runs_switched_off(&self) -> bool {
        matches!(self, Lane::Reset { .. })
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
/// - A SessionStart resets the session's window state, except on a
///   resume, which keeps the context window it had, and then runs the state
///   triggers. Claude Code registers the reset on startup, compact and
///   clear; a fork starts a session of its own id, so it resets as a
///   startup does.
/// - A prompt runs the state triggers and then the prompt lane, so the core
///   posture, which the state lane shows first in a window, has the room it
///   needs before any way takes it.
/// - A tool about to run runs the command lane for a shell command and the
///   file lane for one file path. Tool names are the engine's
///   ([`COMMAND_TOOLS`], [`FILE_TOOLS`]); the harness's tool mapping turns
///   its own names into these before this rule runs.
/// - A [`READ_TOOL`] that has run runs the read lane.
/// - Every other event runs no lane: any other tool that has run, a Stop, a
///   Stop that re-enters a continued turn, and a compaction about to start.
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
            Lane::State { hook_event: "UserPromptSubmit".to_string(), prompt: Some(prompt.clone()).filter(|p| !p.is_empty()) },
            Lane::Prompt { query: prompt.to_lowercase() },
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
        HookEventKind::PostTool { tool_name, tool_input, failed } if tool_name == READ_TOOL => {
            let id = tool_input.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());
            id.map(|id| Lane::Read { way: id.to_string(), failed: *failed }).into_iter().collect()
        }
        HookEventKind::PostTool { .. } | HookEventKind::Stop { .. } | HookEventKind::PreCompact => Vec::new(),
    }
}

/// The version of the [`Call`] and [`Reply`] shapes. A host and an engine
/// of different versions refuse each other's messages, so a host updated
/// apart from its `ways` injects nothing rather than misread a reply.
///
/// Version 2 makes [`Call::harness`] required: a host of version 1 sends
/// no harness, and its rows would carry no field a reader takes.
///
/// A new lane does not move it where the lane travels alone. An engine from
/// before [`Lane::Read`] cannot parse a call that holds one: `ways hook
/// inject` fails, and the host logs that and adds nothing. A finished tool
/// call sends no other lane, so that one read goes uncounted, as every read
/// did before, and nothing else is lost. A new version would instead have
/// the pair refuse every call, and all guidance with it, until both were
/// updated.
pub const PROTOCOL: u32 = 2;

/// What `ways hook inject` reads: one hook event's lanes for one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// [`PROTOCOL`], as the host knows it; 0 when absent.
    #[serde(default)]
    pub protocol: u32,
    /// The harness the host serves. The engine's log rows name it, with the
    /// session's member id derived from it. A call must name it: one that
    /// does not is not a call of this protocol.
    ///
    /// References:
    /// - ADR-519 item 4: each log row carries `harness` and `member_id`.
    pub harness: HarnessKind,
    /// The harness's native id for the session.
    pub session_id: String,
    /// The subagent the event came from; absent for the session's main
    /// agent. The engine keeps each agent thread's record, stamps and
    /// request apart by it. An engine from before the field passes it over
    /// and files the call under the main agent, as it filed every call, so
    /// [`PROTOCOL`] does not move for it.
    ///
    /// References:
    /// - ADR-715 item 1: main and each subagent keep separate records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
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
    /// [`PROTOCOL`], as the engine knows it; 0 when absent.
    #[serde(default)]
    pub protocol: u32,
    pub additional_context: Option<String>,
    #[serde(default)]
    pub commit: Vec<Value>,
}

/// The time kept back from the host's deadline for decoding the reply,
/// rendering and writing the output.
const RESERVE: Duration = Duration::from_millis(500);

/// The time kept back from the engine's wait for the commit, which runs
/// after the output is written and inside the same deadline.
const COMMIT_RESERVE: Duration = Duration::from_millis(1500);

/// What the engine's own clock gives up to the host's: it starts after the
/// process has launched and read its call.
const LAUNCH_MARGIN: Duration = Duration::from_millis(300);

/// The most bytes of the engine's stderr relayed to the host's log.
const STDERR_CAP: usize = 8 * 1024;

/// The ways engine's operation for a host that serves every event from one
/// process. `events` is the hook event after the harness's tool mapping,
/// which may have split it into one event per file. Their lanes run in one
/// call to the engine, in order, within `budget` bytes. The part's commit
/// records the disclosure; the host runs it only after it wrote the output.
///
/// Everything happens inside `deadline`: the engine waits at most what is
/// left less [`RESERVE`] and [`COMMIT_RESERVE`], and the commit waits at
/// most what is left when it starts. A commit with no time left is skipped,
/// so the guidance fires again on a later event.
///
/// A session's first start also rebuilds the matching corpus when it is
/// stale, as Claude Code's startup hook does, in a process of its own that
/// the hook does not wait for ([`refresh_corpus`]).
///
/// The engine not found, of another [`PROTOCOL`], not finishing in time,
/// or answering with something unreadable adds nothing: the failure is
/// logged, and the guidance waits for a later event.
///
/// `harness` is the harness the host serves, which the call names.
pub fn inject(harness: HarnessKind, events: &[HookEvent], deadline: &Deadline, budget: usize) -> Part {
    let empty = || Part::new(harness_api::HookOutput::new(budget));
    let Some(first) = events.first() else { return empty() };
    if matches!(first.kind, HookEventKind::SessionStart { source: StartSource::Startup }) {
        refresh_corpus();
    }
    let lanes: Vec<Lane> = events.iter().flat_map(lanes).collect();
    let thread = Thread { harness, session: first.session_id.as_str(), agent: first.agent_id.as_deref() };
    inject_lanes(thread, &first.cwd, lanes, deadline, budget)
}

/// A Stop continuation does not raise PromptSubmit. The delivery driver
/// supplies only the selected message bodies and commits after output.
/// Keep the engine and its commit inside both hosts' hook deadlines.
pub fn attend_stop(harness: HarnessKind, session: &str, cwd: &str, query: String, budget: usize) -> Part {
    if query.trim().is_empty() || budget == 0 {
        return Part::new(harness_api::HookOutput::new(budget));
    }
    let deadline = Deadline::after(Duration::from_secs(7));
    let thread = Thread { harness, session, agent: None };
    inject_lanes(thread, cwd, vec![Lane::Attend { query: query.to_lowercase() }], &deadline, budget)
}

/// The agent thread a call is about.
struct Thread<'a> {
    harness: HarnessKind,
    session: &'a str,
    /// The subagent, `None` for the session's main agent.
    agent: Option<&'a str>,
}

fn inject_lanes(thread: Thread<'_>, cwd: &str, lanes: Vec<Lane>, deadline: &Deadline, budget: usize) -> Part {
    let empty = || Part::new(harness_api::HookOutput::new(budget));
    if lanes.is_empty() || budget == 0 {
        return empty();
    }
    let wait = deadline.within(deadline.remaining(), RESERVE + COMMIT_RESERVE);
    let call = Call {
        protocol: PROTOCOL,
        harness: thread.harness,
        session_id: thread.session.to_string(),
        agent_id: thread.agent.map(str::to_string),
        project: cwd.to_string(),
        lanes,
        budget_bytes: budget,
        deadline_ms: wait.saturating_sub(LAUNCH_MARGIN).as_millis() as u64,
    };
    let reply = run_engine("inject", &serde_json::to_vec(&call).expect("a call serializes"), wait)
        .and_then(|out| serde_json::from_slice::<Reply>(&out).map_err(|e| format!("the engine's reply is unreadable: {e}")))
        .and_then(|reply| match reply.protocol {
            PROTOCOL => Ok(reply),
            other => Err(format!("the engine at {} speaks protocol {other}, this host {PROTOCOL}; nothing is injected", ways_bin().display())),
        });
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
    let deadline = *deadline;
    Part::with_commit(output, move || {
        let left = deadline.remaining();
        if left.is_zero() {
            hook_host::log(LOG_NAME, "no time was left to record the disclosure; the guidance fires again later");
        } else if let Err(e) = run_engine("commit", &writes, left) {
            hook_host::log(LOG_NAME, format_args!("recording the disclosure failed: {e}"));
        }
    })
}

/// Starts `ways corpus --if-stale --quiet` and does not wait for it: a
/// rebuild can take longer than a hook may. The process runs in a group of
/// its own, so it outlives the hook.
pub fn refresh_corpus() {
    let mut command = Command::new(ways_bin());
    command.args(["corpus", "--if-stale", "--quiet"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    if let Err(e) = command.spawn() {
        hook_host::log(LOG_NAME, format_args!("the corpus refresh could not start: {e}"));
    }
}

/// The `ways` binary: `WAYS_BIN` when set, else the one next to the running
/// host (the install links every suite binary into one directory), else the
/// one on `PATH`. The first one a process resolves is logged.
pub fn ways_bin() -> PathBuf {
    static LOGGED: Once = Once::new();
    let bin = resolve_ways_bin();
    LOGGED.call_once(|| hook_host::log(LOG_NAME, format_args!("the ways engine is {}", bin.display())));
    bin
}

fn resolve_ways_bin() -> PathBuf {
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
/// killing it once `wait` has passed. Its stderr goes to the host's log,
/// a line at a time under the host's name.
fn run_engine(verb: &str, input: &[u8], wait: Duration) -> Result<Vec<u8>, String> {
    let end = Instant::now() + wait;
    let bin = ways_bin();
    let mut child = Command::new(&bin)
        .args(["hook", verb])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} could not start: {e}", bin.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let input = input.to_vec();
    // Some CLI hosts restore SIGPIPE for their own stdout. An engine
    // that exits early must not take the host or its pending delivery down.
    std::thread::spawn(move || agent_fmt::write_to_child(&mut stdin, &input));
    let stdout = read_all(child.stdout.take().expect("stdout is piped"));
    let stderr = read_all(child.stderr.take().expect("stderr is piped"));
    let status = wait_bounded(&mut child, end);
    // The pipes close when the child exits; a grandchild that kept them
    // open is not waited for past the deadline.
    let left = || end.saturating_duration_since(Instant::now());
    let errors = stderr.recv_timeout(left()).unwrap_or_default();
    for line in String::from_utf8_lossy(&errors[..errors.len().min(STDERR_CAP)]).lines().filter(|l| !l.trim().is_empty()) {
        hook_host::log(LOG_NAME, format_args!("ways hook {verb}: {line}"));
    }
    let status = status.ok_or_else(|| format!("`ways hook {verb}` did not finish within {} ms", wait.as_millis()))?;
    if !status.success() {
        return Err(format!("`ways hook {verb}` exited with {status}"));
    }
    stdout.recv_timeout(left()).map_err(|_| format!("`ways hook {verb}` left its output open past the deadline"))
}

/// Reads `pipe` to its end on a thread of its own; the receiver gets what
/// it read.
fn read_all(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = pipe.read_to_end(&mut out);
        let _ = send.send(out);
    });
    receive
}

/// The child's exit status, or `None` once `end` has passed, after killing it.
fn wait_bounded(child: &mut Child, end: Instant) -> Option<std::process::ExitStatus> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(5)),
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
        HookEvent { session_id: NativeId::new("s").unwrap(), agent_id: None, cwd: "/p".to_string(), turn_id: None, kind }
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
    fn a_prompt_runs_the_state_triggers_then_the_prompt_lane_lowercased() {
        let got = lanes(&event(HookEventKind::PromptSubmit { prompt: "Ship It".into() }));
        assert_eq!(got, [Lane::State { hook_event: "UserPromptSubmit".into(), prompt: Some("Ship It".into()) }, Lane::Prompt { query: "ship it".into() }]);
        let empty = lanes(&event(HookEventKind::PromptSubmit { prompt: String::new() }));
        assert_eq!(empty[0], Lane::State { hook_event: "UserPromptSubmit".into(), prompt: None });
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
    fn a_finished_read_runs_the_read_lane_alone() {
        for failed in [false, true] {
            let read = event(HookEventKind::PostTool { tool_name: READ_TOOL.into(), tool_input: json!({"id": "d/w"}), failed });
            let got = lanes(&read);
            assert_eq!(got, [Lane::Read { way: "d/w".into(), failed }]);
            assert!(!got[0].injects() && !got[0].runs_switched_off());
        }
    }

    #[test]
    fn events_after_the_turn_run_nothing() {
        for kind in [
            HookEventKind::PostTool { tool_name: "Bash".into(), tool_input: json!({"command": "ls"}), failed: false },
            HookEventKind::PostTool { tool_name: READ_TOOL.into(), tool_input: json!({}), failed: false },
            HookEventKind::PreTool { tool_name: READ_TOOL.into(), tool_input: json!({"id": "d/w"}) },
            HookEventKind::Stop { stop_hook_active: false },
            HookEventKind::Stop { stop_hook_active: true },
            HookEventKind::PreCompact,
        ] {
            assert!(lanes(&event(kind.clone())).is_empty(), "{kind:?}");
        }
    }

    /// Attend restores the normal CLI SIGPIPE behavior. Exercise it in
    /// a subprocess so a broken pipe cannot kill the whole test runner.
    #[cfg(unix)]
    #[test]
    fn an_engine_that_exits_without_reading_does_not_kill_the_host() {
        const CHILD: &str = "WAYS_TEST_CLOSED_ENGINE";
        if std::env::var_os(CHILD).is_some() {
            agent_fmt::exit_quietly_on_closed_pipe();
            // More input than the pipe can buffer, even if the writer
            // gets scheduled before the child exits.
            let result = run_engine("inject", &vec![0; 2 * 1024 * 1024], Duration::from_secs(5));
            assert!(result.unwrap_err().contains("exited with"));
            return;
        }
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::an_engine_that_exits_without_reading_does_not_kill_the_host"])
            .env(CHILD, "1")
            .env("WAYS_BIN", "/usr/bin/false")
            .status()
            .unwrap();
        assert!(status.success(), "hook host exited with {status}");
    }

    /// The one test that sets `WAYS_BIN`, so no other test races it.
    #[test]
    fn the_engine_is_refused_or_cut_off_and_nothing_is_added() {
        std::env::set_var("WAYS_BIN", "/nonexistent/ways");
        let deadline = Deadline::after(Duration::from_secs(5));
        let part = inject(HarnessKind::Codex, &[event(HookEventKind::Stop { stop_hook_active: false })], &deadline, 100);
        assert!(part.output.is_empty() && part.commit.is_none());
        // A lane to run and no engine: logged, nothing added.
        let prompt = [event(HookEventKind::PromptSubmit { prompt: "x".into() })];
        let part = inject(HarnessKind::Codex, &prompt, &deadline, 100);
        assert!(part.output.is_empty() && part.commit.is_none());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = std::env::temp_dir().join(format!("ways-hooks-stub-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let stub = |name: &str, body: &str| {
                let path = dir.join(name);
                std::fs::write(&path, format!("#!/bin/sh\ncat > /dev/null\n{body}\n")).unwrap();
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
                std::env::set_var("WAYS_BIN", &path);
            };
            // An engine of another protocol is refused.
            stub("other", r#"printf '%s' '{"protocol":1,"additional_context":"x","commit":[{"w":1}]}'"#);
            let part = inject(HarnessKind::Codex, &prompt, &deadline, 100);
            assert!(part.output.is_empty() && part.commit.is_none(), "{:?}", part.output);
            // An engine past the deadline is cut off well inside it.
            stub("slow", "sleep 5");
            let started = Instant::now();
            let part = inject(HarnessKind::Codex, &prompt, &Deadline::after(Duration::from_millis(2_500)), 100);
            assert!(part.output.is_empty() && part.commit.is_none());
            assert!(started.elapsed() < Duration::from_millis(1_500), "waited {:?}", started.elapsed());
            // This protocol is taken.
            stub("same", &format!(r#"printf '%s' '{{"protocol":{PROTOCOL},"additional_context":"x"}}'"#));
            assert_eq!(inject(HarnessKind::Codex, &prompt, &deadline, 100).output.additional_context.as_deref(), Some("x"));
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[test]
    fn a_call_and_a_reply_keep_their_wire_shape() {
        let call = Call { protocol: PROTOCOL, harness: HarnessKind::Codex, session_id: "s".into(), agent_id: None, project: "/p".into(), lanes: vec![Lane::File { path: "/p/a".into() }], budget_bytes: 10, deadline_ms: 5 };
        let wire = serde_json::to_value(&call).unwrap();
        assert_eq!(wire["lanes"][0], json!({"lane": "file", "path": "/p/a"}));
        assert_eq!(wire["harness"], "codex");
        assert!(wire.get("agent_id").is_none(), "the main agent's call is the one an older engine reads");
        assert_eq!(serde_json::from_value::<Call>(wire.clone()).unwrap(), call);
        // A call that names no harness is not a call of this protocol.
        let mut bare = wire;
        bare.as_object_mut().unwrap().remove("harness");
        assert!(serde_json::from_value::<Call>(bare).is_err(), "a call without a harness is refused");
        let reply: Reply = serde_json::from_str(r#"{"additional_context":null}"#).unwrap();
        assert_eq!(reply, Reply::default());
        assert_eq!(reply.protocol, 0, "a reply that names no protocol is of none, and refused");
    }
}
