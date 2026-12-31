// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The ways engine's lanes as one harness-neutral operation.
//!
//! [`run_lane`] runs one of the engine's lanes (ways-hooks' [`Lane`]) for a
//! session in a project. It is the operation every harness's ways hooks
//! reach:
//!
//! - Claude Code's hooks run one lane per script: `ways hook prompt` decodes
//!   its payload into a neutral event, takes the lane the script serves
//!   from [`ways_hooks::lanes`], and prints what the lane emits.
//! - A thin host of another harness, such as Codex's `agent-ways-codex`,
//!   sends every lane of one event in a [`Call`] to `ways hook inject`
//!   ([`inject`]). The lanes run here under the byte budget the host's
//!   adapter set, their text comes back in a [`Reply`] for the host to
//!   render, and the disclosure they would record comes back with it, for
//!   `ways hook commit` ([`commit`]) to record once the host has written
//!   the output.
//!
//! References:
//! - ADR-420 item 1: thin hosts decode, call the same shared operation, and
//!   render; commits run after the output is written.
//! - ADR-420 item 6: the matching engine does not change, and the budget
//!   comes from the adapter.

use anyhow::Result;
use std::io::Read;
use ways_hooks::{Call, Lane, Reply};

use super::response;
use crate::cmd::scan;
use crate::cmd::show;
use crate::session::{self, deferred};

/// Runs `lane` for `session` in `project`, as Claude Code's hook for that
/// lane always has: what the lane shows goes to [`scan::emit_hook_context`].
pub(super) fn run_lane(lane: &Lane, session: &str, project: &str, transcript: Option<&str>) -> Result<()> {
    let project = Some(project);
    match lane {
        Lane::Reset { source } => {
            reset(Some(session), source, project);
            Ok(())
        }
        Lane::State { hook_event, prompt } => {
            // A prompt's state lane is the one that carries its text as
            // typed. It is kept first, so every judge from here on has it.
            if let Some(prompt) = prompt {
                keep_request(session, prompt);
            }
            scan::state(session, project, transcript, hook_event, prompt.as_deref())
        }
        Lane::Prompt { query } => {
            // A prompt with no text, such as an image alone, still replaces
            // the request before it.
            if query.is_empty() {
                keep_request(session, query);
            }
            let response = response::read(session);
            scan::prompt(query, session, project, response.as_deref(), transcript)
        }
        Lane::Attend { query } => scan::attend_stop(query, session, project),
        Lane::Command { command, description } => scan::command(command, description.as_deref(), session, project, transcript),
        Lane::File { path } => scan::file(path, session, project, transcript),
        Lane::Read { way, failed } => {
            show::set_firing_transcript(transcript);
            record_read(way, session, *failed);
            Ok(())
        }
    }
}

/// Records that the agent this process serves read `way`. The tool has
/// already delivered the text, so this is written at once and not held for a
/// commit. A read that failed disclosed nothing, so it must not hold back
/// injection, and a refused id records nothing; either is logged with its
/// reason.
fn record_read(way: &str, session: &str, failed: bool) {
    use show::pull;
    if failed {
        pull::log_refused(way, session, "read failed");
    } else if let Err(e) = pull::stamp(way, session) {
        pull::log_refused(way, session, pull::reason_of(&e));
    }
}

/// Keeps the prompt as the calling agent's request, where the engine reads
/// no transcript that holds it ([`session::request`]). It is kept only for a
/// judge: with the gate off, or for a prompt with no text, the last request
/// is dropped and none takes its place. An envelope the harness or attend
/// put in a prompt asks for nothing, so the request before it stands, as it
/// does where the request is read from a transcript.
fn keep_request(session: &str, prompt: &str) {
    if session::request::in_transcript(session) || scan::is_system_envelope(prompt) {
        return;
    }
    if prompt.trim().is_empty() || !scan::judge_configured() {
        session::request::forget(session);
    } else {
        session::request::keep(session, prompt);
    }
}

/// The session-start upkeep: clears this session's window state, keeps its
/// record of shown ways, and logs the start. `project` names the start's project in the log.
pub(super) fn reset(session: Option<&str>, source: &str, project: Option<&str>) {
    if let Some(sid) = session {
        crate::cmd::reset::clear_session(sid);
        // The clear took the hook's harness and native-id records with
        // the folder; a detached judge that names no harness finds the
        // member folder through them, so they are written again at once.
        session::record_hook_markers();
        // The record of the ways each thread was shown stays, so neither
        // a compaction nor a resume brings one back. A compaction moves
        // the epoch, which counts the wait of a way the agent has read
        // since; a resume leaves it where it was.
        //
        // References:
        // - ADR-715 item 1: the record and the epoch survive a compaction
        //   and a resume.
        if source == "compact" {
            session::shown::bump_compaction_epoch(sid);
        } else {
            // A compaction keeps the task and so the request; any other
            // start that resets has no request yet. This drops one kept
            // under the same id only. Codex gives the thread a `/clear`
            // opens a new id (0.180.0's source, `core/src/session/session.rs`),
            // so there the old thread's text waits for `ways session reset
            // --confirm` or the pruning below.
            session::request::clear(sid);
        }
    }
    session::prune_subagent_switches(super::SUBAGENT_SWITCH_MAX_AGE);
    session::shown::prune(super::SUBAGENT_SWITCH_MAX_AGE, session);
    session::judge_jobs::prune(super::SUBAGENT_SWITCH_MAX_AGE);
    // The row names its source and the epoch it opens, so a reading
    // of the log can tell a resume from a compaction.
    let epoch = session.map(session::shown::compaction_epoch).unwrap_or(0).to_string();
    session::log_event(&[
        ("event", "session_start"),
        ("project", project.unwrap_or("unknown")),
        ("session", session.unwrap_or("unknown")),
        ("source", if source.is_empty() { "unknown" } else { source }),
        ("compaction_epoch", &epoch),
    ]);
}

/// `ways hook inject`: reads a [`Call`] on stdin and prints its [`Reply`].
pub(super) fn inject() -> Result<()> {
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    let reply = match call_of(&raw)? {
        Some(call) => run_call(&call),
        None => empty_reply(),
    };
    println!("{}", serde_json::to_string(&reply)?);
    Ok(())
}

fn empty_reply() -> Reply {
    Reply { protocol: ways_hooks::PROTOCOL, ..Reply::default() }
}

/// The call in `raw`, or `None` for a call of another protocol. The
/// protocol is read before the shape: a host of another protocol sends a
/// call this engine may not read, and it gets an empty reply naming this
/// protocol, which it refuses and logs.
fn call_of(raw: &str) -> Result<Option<Call>> {
    let value: serde_json::Value = serde_json::from_str(raw)?;
    let protocol = value.get("protocol").and_then(serde_json::Value::as_u64).unwrap_or(0);
    if protocol != u64::from(ways_hooks::PROTOCOL) {
        eprintln!("ways: a call of protocol {protocol} reached an engine of protocol {}; nothing is injected", ways_hooks::PROTOCOL);
        return Ok(None);
    }
    Ok(Some(serde_json::from_value(value)?))
}

/// Runs the call's lanes in order, each under the bytes the earlier ones
/// left, and joins their text. A lane that fails, or returns more than it
/// was given, adds nothing and records nothing. Nothing is recorded as
/// shown here: the writes come back in the reply's commit.
fn run_call(call: &Call) -> Reply {
    // Every state path is built from the id, so only a plain one is used.
    if !session::is_plain_session_id(&call.session_id) {
        return empty_reply();
    }
    // The rows the lanes log name the harness the call names, and the
    // session's member id in it.
    session::set_hook_harness(call.harness, Some(&call.session_id));
    crate::hook_deadline::start(std::time::Duration::from_millis(call.deadline_ms));
    // The engine's readers take the project from `CLAUDE_PROJECT_DIR`, as
    // they do under Claude Code; the call carries the harness's own value.
    std::env::set_var("CLAUDE_PROJECT_DIR", &call.project);
    // A neutral call already carries the hook event's cwd as its project.
    std::env::set_var("WAYS_START_DIR", &call.project);
    serve_agent(call.agent_id.as_deref());
    // A project with `enabled: false` injects nothing; the reset still runs.
    //
    // References:
    // - ADR-184 item 6: the project switch.
    let config = crate::config::Config::load(&call.project);
    let enabled = config.enabled;
    // A subagent's call, in a session or a project that gives subagents no
    // ways, runs only the lanes that add no text: its reads still count.
    let agent = call.agent_id.as_deref().filter(|a| !a.is_empty()).map(session::agent_key);
    let withheld = agent.as_deref().and_then(|_| super::subagent_switch(config.subagents, Some(&call.session_id)));

    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let run = format!("{}-{nanos}", std::process::id());
    deferred::begin(&call.session_id, &run);
    let mut text = String::new();
    for lane in &call.lanes {
        if !enabled && !lane.runs_switched_off() {
            log_switched_off(lane, &call.session_id, &call.project);
            continue;
        }
        if let Some(switch) = withheld.filter(|_| lane.injects()) {
            super::suppress_inside(&call.session_id, lane.name(), switch, agent.as_deref(), &call.project);
            // No judge will read the prompt, so it is not kept, and it
            // replaces one kept before the switch.
            if matches!(lane, Lane::Prompt { .. }) {
                session::request::forget(&call.session_id);
            }
            continue;
        }
        let joint = if text.is_empty() { 0 } else { ways_hooks::SEPARATOR.len() };
        let room = call.budget_bytes.saturating_sub(text.len() + joint);
        if lane.injects() && room == 0 {
            continue;
        }
        let mark = deferred::mark();
        let ran = show::with_byte_cap(room, || scan::capture_hook_context(|| run_lane(lane, &call.session_id, &call.project, None)));
        let out = match ran {
            Ok(out) if out.len() <= room => out,
            Ok(out) => {
                eprintln!("ways: the {} lane returned {} bytes, over the {room} it had; it adds nothing", lane.name(), out.len());
                deferred::truncate(mark);
                continue;
            }
            Err(e) => {
                eprintln!("ways: the {} lane failed: {e}", lane.name());
                deferred::truncate(mark);
                continue;
            }
        };
        if out.is_empty() {
            continue;
        }
        if joint > 0 {
            text.push_str(ways_hooks::SEPARATOR);
        }
        text.push_str(&out);
    }
    let commit = deferred::take().iter().filter_map(|w| serde_json::to_value(w).ok()).collect();
    Reply { additional_context: Some(text).filter(|t| !t.is_empty()), commit, ..empty_reply() }
}

/// In a project switched off, logs what the lane's patterns would have fired
/// there as discarded fires, as Claude Code's hooks do ([`super::log_switched_off`]).
fn log_switched_off(lane: &Lane, session: &str, project: &str) {
    use scan::discard::{project_off, OffSurface};
    let surface = match lane {
        Lane::Prompt { query } => OffSurface::Prompt { query },
        Lane::Command { command, description } => OffSurface::Command { command, description: description.as_deref() },
        Lane::File { path } => OffSurface::File { path },
        Lane::Reset { .. } | Lane::State { .. } | Lane::Attend { .. } | Lane::Read { .. } => return,
    };
    project_off(surface, session, Some(project));
}

/// `ways hook commit`: reads the writes of a [`Reply`]'s commit on stdin and
/// records them ([`show::apply_disclosure`]), once however often it runs.
pub(super) fn commit() -> Result<()> {
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    let writes: Vec<deferred::Disclosure> = serde_json::from_str(&raw)?;
    serve_agent(writes.iter().find_map(|w| match w {
        deferred::Disclosure::Commit { agent, .. } => agent.as_deref(),
        _ => None,
    }));
    show::apply_disclosure(&writes);
    Ok(())
}

/// Names the agent this process serves, where [`session::current_agent`],
/// the macros and the postchecks read it: the subagent the host reported,
/// else the session's main agent, whatever the host's own environment says.
///
/// References:
/// - ADR-715 item 1: main and each subagent keep separate records.
fn serve_agent(agent: Option<&str>) {
    const AGENT: &str = "CLAUDE_AGENT_ID";
    match agent.filter(|a| !a.is_empty()) {
        Some(agent) => std::env::set_var(AGENT, session::agent_key(agent)),
        None => std::env::remove_var(AGENT),
    }
}
