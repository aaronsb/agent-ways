// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways hook <event>`: the one interface the hook scripts call (ADR-504 §11).
//!
//! A hook script is a transport adapter: it hands Claude Code's payload on
//! stdin to this command and returns what it prints. Every decision the hook
//! needs (which ways fire, what to inject, what state to keep) is made here,
//! so a Claude Code mod can call the same logic later without a shell hook.

mod input;
mod neutral;
mod post_tool;
mod pre_compact;
mod response;
mod subagent;

pub use input::HookEvent;
use input::{HookInput, Request};

use anyhow::Result;
use std::io::Read;

use crate::cmd::scan;
use crate::session;

/// In a project switched off, log what the pattern lanes would have fired
/// there as discarded fires (scan/discard.rs). A dispatch to a defined agent
/// injects nothing whatever the switches say, so it logs nothing either.
fn log_switched_off(request: &Request, project: Option<&str>, transcript: Option<&str>) {
    crate::cmd::show::set_firing_transcript(transcript);
    use scan::discard::{project_off, OffSurface};
    match request {
        Request::Prompt { session, query } => project_off(OffSurface::Prompt { query }, session, project),
        Request::Command { session, command, description } => {
            project_off(OffSurface::Command { command, description: description.as_deref() }, session, project)
        }
        Request::File { session, path } => project_off(OffSurface::File { path }, session, project),
        Request::Tool { session, tool, hook_event } => project_off(OffSurface::Tool { tool, hook_event }, session, project),
        Request::Task { session, query, team, subagent_type } => {
            let defined = subagent_type.as_deref().zip(project).is_some_and(|(t, p)| {
                subagent::is_defined_agent(t, std::path::Path::new(p), &harness_claude::projection_root())
            });
            if !defined {
                project_off(OffSurface::Task { query, team: team.as_deref() }, session, project);
            }
        }
        _ => {}
    }
}

/// The deadline a hook keeps, a little inside the bound settings.json gives
/// its command, so it finishes before Claude Code kills it (#1287).
pub(crate) fn deadline_for(event: HookEvent) -> std::time::Duration {
    use std::time::Duration;
    match event {
        // prompt, state, queued and subagent-start are bounded at 30 s.
        HookEvent::Prompt | HookEvent::State | HookEvent::Queued | HookEvent::SubagentStart => Duration::from_secs(28),
        // The PreToolUse and PostToolUse events, stop and session-start are
        // bounded at 10 s.
        HookEvent::Stop
        | HookEvent::Command
        | HookEvent::File
        | HookEvent::Task
        | HookEvent::PostTool
        | HookEvent::Pull
        | HookEvent::Tool
        | HookEvent::SessionStart
        | HookEvent::TasksActive
        | HookEvent::PreCompact => Duration::from_secs(9),
        // The call names its own deadline; the commit is not bounded here.
        HookEvent::Inject | HookEvent::Commit => Duration::from_secs(9),
    }
}

pub fn run(event: HookEvent) -> Result<()> {
    // The PreCompact hook reads its own payload and exits 0 whatever fails,
    // so it runs before anything here that can return an error.
    if event == HookEvent::PreCompact {
        pre_compact::run();
        return Ok(());
    }
    // Another harness's host serves its own payload; these read a neutral
    // call and keep their own deadline.
    match event {
        HookEvent::Inject => return neutral::inject(),
        HookEvent::Commit => return neutral::commit(),
        _ => {}
    }
    crate::hook_deadline::start(deadline_for(event));
    let mut raw = String::new();
    std::io::stdin().read_to_string(&mut raw)?;
    let input = HookInput::parse(&raw);
    let common = input.common(crate::util::env_project_dir());
    // Every row this hook logs is Claude Code's, keyed by its session id,
    // which is the member id.
    //
    // References:
    // - ADR-519 item 4: each log row carries `harness` and `member_id`.
    session::set_hook_harness(harness_api::HarnessKind::ClaudeCode, common.session.as_deref());

    // The binary's readers take the agent and the project from the
    // environment, as do the macros and postchecks it runs.
    if let Some(agent) = &common.agent_id {
        std::env::set_var("CLAUDE_AGENT_ID", agent);
    }
    if let Some(project) = &common.project {
        std::env::set_var("CLAUDE_PROJECT_DIR", project);
    }
    let project_dir = common.project.clone().unwrap_or_else(crate::util::project_dir);
    let project = Some(project_dir.as_str());
    let transcript = common.transcript.as_deref();

    // ADR-184 item 6: a project (or user config) with `enabled: false`
    // injects nothing. Session upkeep (clearing, the response record, the
    // tasks marker) still runs.
    let injects = !matches!(
        event,
        HookEvent::Stop | HookEvent::SessionStart | HookEvent::TasksActive
    );
    let config = crate::config::Config::load(&project_dir);
    let request = input.request(event);
    if injects && !config.enabled {
        log_switched_off(&request, project, transcript);
        return Ok(());
    }

    // A Task naming a defined agent injects nothing, whatever the switches say.
    if let Request::Task { subagent_type: Some(t), .. } = &request {
        if subagent::is_defined_agent(t, std::path::Path::new(&project_dir), &harness_claude::projection_root()) {
            return Ok(());
        }
    }
    if let Some(lane) = subagent_lane(&request, common.agent_id.is_some()) {
        if let Some(switch) = subagent_switch(config.subagents, request_session(&request)) {
            suppress(&request, lane, switch, common.agent_id.as_deref(), &project_dir);
            return Ok(());
        }
    }

    match request {
        Request::Skip => Ok(()),
        // The injecting lanes take Claude Code's payload as a neutral event,
        // and run the lane this hook serves among those the event runs.
        Request::Prompt { session, .. } | Request::Command { session, .. } | Request::File { session, .. } => {
            let lane = input.neutral(event, &session).into_iter().flat_map(|e| ways_hooks::lanes(&e)).find(|l| Some(l.name()) == input::lane_name(event));
            match lane {
                Some(lane) => neutral::run_lane(&lane, &session, &project_dir, transcript),
                None => Ok(()),
            }
        }
        Request::State { session, hook_event, query } => {
            // Keep the invocation directory for the startup macro without
            // changing the project used for settings and way matching.
            if hook_event == "SessionStart" {
                let cwd = input.cwd().filter(|s| !s.contains('\0'));
                std::env::set_var("WAYS_START_DIR", cwd.as_deref().unwrap_or(&project_dir));
            }
            neutral::run_lane(&ways_hooks::Lane::State { hook_event, prompt: query }, &session, &project_dir, transcript)
        }
        Request::Tool { session, tool, hook_event } => scan::tool(&tool, &hook_event, &session, project, transcript),
        Request::Task { session, query, team, .. } => scan::task(&query, &session, project, team.as_deref()),
        Request::PostTool { session, hook_event } => {
            // As in the scan lanes: fired ways read the model and the token
            // position from the invoking agent's transcript.
            crate::cmd::show::set_firing_transcript(transcript);
            emit(&hook_event, &post_tool::scan(&raw, &session, &project_dir));
            Ok(())
        }
        Request::Pull { session, id, failed } => {
            // The calling agent is the payload's `agent_id`, set in the
            // environment above, so the stamp lands on it and not on main.
            neutral::run_lane(&ways_hooks::Lane::Read { way: id, failed }, &session, &project_dir, transcript)
        }
        Request::Queued { session, transcript } => {
            // Operator messages are queued to the main agent, and a subagent's
            // hook names main's transcript and shares the session's scan mark,
            // so only the main agent's tool calls scan them.
            if common.agent_id.is_some() {
                return Ok(());
            }
            // A transcript not yet readable, or a failed scan, injects nothing:
            // this lane rides every tool call and must stay quiet.
            let _ = scan::messages(&session, project, Some(&transcript));
            Ok(())
        }
        Request::Stop { session, transcript } => {
            let path = std::path::Path::new(&transcript);
            if path.is_file() {
                response::record(&session, path)?;
            }
            Ok(())
        }
        Request::SubagentStart { session } => {
            emit("SubagentStart", &subagent::inject(&session, &project_dir)?);
            Ok(())
        }
        Request::SessionStart { session, source } => {
            neutral::reset(session.as_deref(), &source, common.project.as_deref());
            Ok(())
        }
        Request::TasksActive { session } => {
            if session::is_plain_session_id(&session) {
                let dir = session::session_dir(&session);
                std::fs::create_dir_all(&dir)?;
                std::fs::write(dir.join("tasks-active"), "")?;
            }
            Ok(())
        }
    }
}

/// How long a session's subagent switch outlives its last change. A session
/// that runs longer than this with ways off for its subagents switches again.
const SUBAGENT_SWITCH_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 3600);

/// The lane a request injects into a subagent or teammate through, or `None`
/// for the main agent's own lanes and for session upkeep. The Task dispatch
/// and SubagentStart serve the dispatched agent; any other injecting request
/// that carries an `agent_id` comes from inside one.
fn subagent_lane(request: &Request, from_subagent: bool) -> Option<&'static str> {
    match request {
        Request::Task { .. } => Some("task"),
        Request::SubagentStart { .. } => Some("subagent_start"),
        _ if !from_subagent => None,
        Request::Prompt { .. } => Some("prompt"),
        Request::State { .. } => Some("state"),
        Request::Command { .. } => Some("command"),
        Request::File { .. } => Some("file"),
        Request::Tool { .. } => Some("tool"),
        Request::PostTool { .. } => Some("post_tool"),
        Request::Queued { .. } => Some("queued"),
        Request::Pull { .. } | Request::Stop { .. } | Request::SessionStart { .. } | Request::TasksActive { .. } | Request::Skip => None,
    }
}

fn request_session(request: &Request) -> Option<&str> {
    match request {
        Request::Prompt { session, .. }
        | Request::State { session, .. }
        | Request::Command { session, .. }
        | Request::File { session, .. }
        | Request::Tool { session, .. }
        | Request::Task { session, .. }
        | Request::PostTool { session, .. }
        | Request::Pull { session, .. }
        | Request::Queued { session, .. }
        | Request::Stop { session, .. }
        | Request::SubagentStart { session }
        | Request::TasksActive { session } => Some(session),
        Request::SessionStart { session, .. } => session.as_deref(),
        Request::Skip => None,
    }
}

/// Which switch, if any, keeps ways out of subagents here: the session's own
/// (`ways session subagents off`), then the project's or the user's
/// `subagents: false` (`configured`).
fn subagent_switch(configured: bool, session: Option<&str>) -> Option<&'static str> {
    if session.is_some_and(session::subagents_off) {
        return Some("session");
    }
    (!configured).then_some("config")
}

/// Drop what would have reached the subagent and log the suppression: the
/// dispatch ran with injection switched off, whether or not a way would have
/// matched. A Task dispatch logs once per dispatch; hooks from inside a
/// subagent log once per agent.
fn suppress(request: &Request, lane: &str, switch: &str, agent: Option<&str>, project_dir: &str) {
    let Some(session_id) = request_session(request) else { return };
    match request {
        // A stash written before the switch went off is claimed and dropped,
        // so a later SubagentStart cannot inject it.
        Request::SubagentStart { session } => {
            subagent::discard(session);
        }
        Request::Task { .. } => log_suppressed(session_id, lane, switch, agent, project_dir),
        _ => suppress_inside(session_id, lane, switch, agent, project_dir),
    }
}

/// Log that a hook from inside a subagent injected nothing, once for each
/// agent, whichever of its hooks comes first and whatever the harness.
fn suppress_inside(session_id: &str, lane: &str, switch: &str, agent: Option<&str>, project_dir: &str) {
    if session::first_suppression_for(session_id, agent.unwrap_or("unknown")) {
        log_suppressed(session_id, lane, switch, agent, project_dir);
    }
}

fn log_suppressed(session_id: &str, lane: &str, switch: &str, agent: Option<&str>, project_dir: &str) {
    let mut fields = vec![
        ("event", "injection_suppressed"),
        ("reason", "subagents_off"),
        ("switch", switch),
        ("lane", lane),
        ("scope", "subagent"),
        ("project", project_dir),
        ("session", session_id),
    ];
    if let Some(agent) = agent {
        fields.push(("agent", agent));
    }
    session::log_event(&fields);
}

/// Print the hook envelope when there is visible context to inject.
fn emit(hook_event: &str, context: &str) {
    if !context.trim().is_empty() {
        scan::emit_hook_context(hook_event, context);
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    use std::time::Duration;

    /// Every hook keeps a deadline at least a second inside the bound
    /// settings.json gives its command, so it finishes, output and all, before
    /// Claude Code would kill it (#1287). The steps inside the deadline
    /// (postchecks, the judge, each macro) take only what is left of it.
    #[test]
    fn each_hook_deadline_fits_inside_its_settings_bound() {
        use clap::ValueEnum;
        let repo_settings = std::path::PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into()),
        )
        .join("../../settings.json");
        if !repo_settings.exists() { return } // not a source checkout
        let hooks = crate::cmd::settings_merge::shipped_templates(&repo_settings).unwrap();
        let mut seen = std::collections::HashSet::new();
        for entries in hooks.as_object().unwrap().values() {
            for cmd in entries.as_array().unwrap().iter().flat_map(|e| e["hooks"].as_array().unwrap()) {
                let words: Vec<&str> = cmd["command"].as_str().unwrap_or("").split_whitespace().collect();
                let ["{bin}/ways", "hook", name] = words[..] else { continue };
                let event = HookEvent::from_str(name, false).unwrap_or_else(|e| panic!("settings.json names `ways hook {name}`: {e}"));
                seen.insert(name.to_string());
                let bound = Duration::from_secs(cmd["timeout"].as_u64().unwrap_or(600));
                let deadline = deadline_for(event);
                assert!(deadline + Duration::from_secs(1) <= bound, "ways hook {name}: a {deadline:?} deadline in a {bound:?} bound");
            }
        }
        // Every event but the neutral pair another harness's host calls.
        let wired = HookEvent::value_variants().iter().filter(|e| !matches!(e, HookEvent::Inject | HookEvent::Commit)).count();
        assert_eq!(seen.len(), wired, "found every hook: {seen:?}");
    }
}
