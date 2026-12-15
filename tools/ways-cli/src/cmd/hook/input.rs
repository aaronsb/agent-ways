// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The hook payload Claude Code writes on stdin, read once into the request
//! each event needs. Pure: no filesystem, no environment beyond what the
//! caller passes, so each event's parse is pinned by a test.

use serde_json::Value;

/// The events `ways hook` serves. Each is one adapter script under
/// `hooks/ways/`, named by what it does rather than by Claude Code's event,
/// since some Claude Code events run more than one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum HookEvent {
    /// UserPromptSubmit: match the prompt (check-prompt.sh).
    Prompt,
    /// SessionStart and UserPromptSubmit: state triggers (check-state.sh).
    State,
    /// PreToolUse Bash: match the command (check-bash-pre.sh).
    Command,
    /// PreToolUse Edit|Write: match the file (check-file-pre.sh).
    File,
    /// PreToolUse Task: match the delegation, stash for SubagentStart (check-task-pre.sh).
    Task,
    /// PostToolUse and PostToolUseFailure: run the postchecks (check-post.sh).
    PostTool,
    /// PostToolUse on `ways_read`: stamp the pull for the calling agent (check-pull.sh).
    Pull,
    /// PostToolUse: match queued operator messages (check-queued.sh).
    Queued,
    /// Stop: record the last response for the next prompt (check-response.sh).
    Stop,
    /// SubagentStart: inject the stashed ways (inject-subagent.sh).
    SubagentStart,
    /// SessionStart: clear this session's state (clear-markers.sh).
    SessionStart,
    /// PreToolUse TaskCreate: write the tasks-active marker (mark-tasks-active.sh). Nothing reads it today.
    TasksActive,
    /// PreToolUse and PostToolUse on the tools the template wires: match the
    /// tool name against `tool_name:` (check-tool.sh, ADR-704).
    Tool,
    /// PreCompact: steer a compaction with the wrap's handoff. Wired as a
    /// command, with no adapter script; it reads its own payload and never
    /// reaches [`HookInput::request`].
    PreCompact,
    /// Another harness's thin host runs the lanes of one neutral hook event
    /// (ways-hooks' `Call`) and takes back their text and the disclosure to
    /// record; no adapter script.
    Inject,
    /// That host records the disclosure once it has written the output.
    Commit,
}

/// The ways-hooks lane `event`'s script runs, for the events whose payload
/// is read as a neutral event ([`HookInput::neutral`]).
pub fn lane_name(event: HookEvent) -> Option<&'static str> {
    match event {
        HookEvent::Prompt => Some("prompt"),
        HookEvent::Command => Some("command"),
        HookEvent::File => Some("file"),
        _ => None,
    }
}

/// What every event reads from the payload.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Common {
    pub session: Option<String>,
    /// Set inside a subagent: its own id (the session id is the parent's).
    pub agent_id: Option<String>,
    /// `CLAUDE_PROJECT_DIR` when set, else the payload's `cwd`.
    pub project: Option<String>,
    pub transcript: Option<String>,
}

/// One event's work, with the values it needs. `Skip` when the payload lacks
/// what the event needs; the hook then does nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Prompt { session: String, query: String },
    State { session: String, hook_event: String, query: Option<String> },
    Command { session: String, command: String, description: Option<String> },
    File { session: String, path: String },
    Task { session: String, query: String, team: Option<String>, subagent_type: Option<String> },
    PostTool { session: String, hook_event: String },
    Pull { session: String, id: String, failed: bool },
    Queued { session: String, transcript: String },
    Stop { session: String, transcript: String },
    SubagentStart { session: String },
    /// `source` is the payload's: `startup`, `resume`, `clear` or
    /// `compact`, empty when it names none. `compact` is the start of a
    /// new context window in the same session.
    ///
    /// References:
    /// - ADR-711 §5: a compaction bumps the session's compaction epoch.
    SessionStart { session: Option<String>, source: String },
    TasksActive { session: String },
    Tool { session: String, tool: String, hook_event: String },
    Skip,
}

/// The parsed payload. Malformed JSON reads as an empty payload.
pub struct HookInput {
    v: Value,
}

impl HookInput {
    pub fn parse(raw: &str) -> Self {
        Self { v: serde_json::from_str(raw).unwrap_or(Value::Null) }
    }

    /// A non-empty string at a JSON pointer.
    fn text(&self, pointer: &str) -> Option<String> {
        self.v.pointer(pointer).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
    }

    /// Whether the tool's own response reports a failure: `isError: true`, or
    /// an `error` key at the top or in its structured content.
    fn tool_failed(&self) -> bool {
        self.flag("/tool_response/isError")
            || ["/tool_response/error", "/tool_response/structuredContent/error"].iter().any(|p| self.v.pointer(p).is_some())
    }

    fn flag(&self, pointer: &str) -> bool {
        self.v.pointer(pointer).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn common(&self, env_project: Option<String>) -> Common {
        Common {
            session: self.text("/session_id"),
            // Names marker files and state directories, so stored by its key.
            agent_id: self.text("/agent_id").map(|a| crate::session::agent_key(&a)),
            project: env_project.filter(|p| !p.is_empty()).or_else(|| self.text("/cwd")),
            transcript: self.text("/transcript_path"),
        }
    }

    /// The request `event` makes of this payload.
    pub fn request(&self, event: HookEvent) -> Request {
        // Every event builds paths under the sessions root from the id, so
        // only a plain id is used; anything else is treated as absent.
        let Some(session) = self.text("/session_id").filter(|s| crate::session::is_plain_session_id(s)) else {
            // Clearing with no session id logs the start and clears nothing.
            return match event {
                HookEvent::SessionStart => Request::SessionStart { session: None, source: self.text("/source").unwrap_or_default() },
                _ => Request::Skip,
            };
        };
        let lower = |p: &str| self.text(p).map(|s| s.to_lowercase());
        match event {
            HookEvent::Prompt => Request::Prompt { session, query: lower("/prompt").unwrap_or_default() },
            HookEvent::State => Request::State {
                session,
                hook_event: self.text("/hook_event_name").unwrap_or_else(|| "SessionStart".into()),
                // Only a harness-envelope test reads it, so it is passed whole.
                query: self.text("/prompt"),
            },
            HookEvent::Command => Request::Command {
                session,
                command: self.text("/tool_input/command").unwrap_or_default(),
                description: lower("/tool_input/description"),
            },
            HookEvent::File => match self.text("/tool_input/file_path") {
                Some(path) => Request::File { session, path },
                None => Request::Skip,
            },
            HookEvent::Task => match lower("/tool_input/prompt") {
                Some(query) => Request::Task {
                    session,
                    query,
                    team: self.text("/tool_input/team_name"),
                    subagent_type: self.text("/tool_input/subagent_type"),
                },
                None => Request::Skip,
            },
            HookEvent::PostTool => Request::PostTool {
                session,
                hook_event: self.text("/hook_event_name").unwrap_or_else(|| "PostToolUse".into()),
            },
            HookEvent::Pull => match self.text("/tool_input/id") {
                Some(id) => Request::Pull { session, id, failed: self.tool_failed() },
                None => Request::Skip,
            },
            HookEvent::Queued => match self.text("/transcript_path") {
                Some(transcript) => Request::Queued { session, transcript },
                None => Request::Skip,
            },
            HookEvent::Stop => match self.text("/transcript_path") {
                // A Stop the hook itself continued must not loop.
                Some(transcript) if !self.flag("/stop_hook_active") => Request::Stop { session, transcript },
                _ => Request::Skip,
            },
            HookEvent::SubagentStart => Request::SubagentStart { session },
            HookEvent::SessionStart => Request::SessionStart { session: Some(session), source: self.text("/source").unwrap_or_default() },
            HookEvent::TasksActive => Request::TasksActive { session },
            // The event passes through as named: each way's `tool_event:` list
            // decides whether it fires there (ADR-704).
            HookEvent::Tool => match self.text("/tool_name") {
                Some(tool) => Request::Tool {
                    session,
                    tool,
                    hook_event: self.text("/hook_event_name").unwrap_or_else(|| "PreToolUse".into()),
                },
                None => Request::Skip,
            },
            HookEvent::PreCompact | HookEvent::Inject | HookEvent::Commit => Request::Skip,
        }
    }

    /// The payload as the neutral event the ways lanes read, for the hooks
    /// that inject on a prompt or a tool: the prompt, or the tool with its
    /// input as Claude Code sent it. The command hook is registered on
    /// `Bash` and the file hook on `Edit|Write`, so the tool's name is the
    /// one the engine's lane reads; a file payload naming no file tool is
    /// read as an `Edit`. `None` for every other event.
    pub fn neutral(&self, event: HookEvent, session: &str) -> Option<harness_api::HookEvent> {
        use harness_api::HookEventKind;
        let tool_input = || self.v.get("tool_input").cloned().unwrap_or_else(|| Value::Object(Default::default()));
        let kind = match event {
            HookEvent::Prompt => HookEventKind::PromptSubmit { prompt: self.text("/prompt").unwrap_or_default() },
            HookEvent::Command => HookEventKind::PreTool { tool_name: "Bash".into(), tool_input: tool_input() },
            HookEvent::File => {
                let named = self.text("/tool_name").filter(|t| ways_hooks::FILE_TOOLS.contains(&t.as_str()));
                HookEventKind::PreTool { tool_name: named.unwrap_or_else(|| "Edit".into()), tool_input: tool_input() }
            }
            _ => return None,
        };
        Some(harness_api::HookEvent {
            session_id: harness_api::NativeId::new(session).ok()?,
            cwd: self.text("/cwd").unwrap_or_default(),
            turn_id: None,
            kind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HookEvent as E;

    fn req(event: HookEvent, raw: &str) -> Request {
        HookInput::parse(raw).request(event)
    }

    #[test]
    fn common_fields_and_the_project_default() {
        let raw = r#"{"session_id":"s1","agent_id":"a1","cwd":"/srv/cwd","transcript_path":"/t.jsonl"}"#;
        let input = HookInput::parse(raw);
        assert_eq!(
            input.common(None),
            Common {
                session: Some("s1".into()),
                agent_id: Some("a1".into()),
                project: Some("/srv/cwd".into()),
                transcript: Some("/t.jsonl".into()),
            }
        );
        // CLAUDE_PROJECT_DIR wins over cwd; an empty one does not.
        assert_eq!(input.common(Some("/srv/env".into())).project.as_deref(), Some("/srv/env"));
        assert_eq!(input.common(Some(String::new())).project.as_deref(), Some("/srv/cwd"));
        assert_eq!(HookInput::parse("not json").common(None), Common::default());
        // The agent id names marker files: one that is not plain, is over-long,
        // or is the literal `main` is kept as a hashed key, never as main.
        let key = |id: &str| {
            HookInput::parse(&format!(r#"{{"session_id":"s1","agent_id":"{id}"}}"#)).common(None).agent_id.unwrap()
        };
        let long = "a".repeat(65);
        for odd in ["/../", "main", long.as_str()] {
            let k = key(odd);
            assert!(k.starts_with('h') && k.len() == 17 && k != "main", "{odd} -> {k}");
            assert_eq!(crate::session::agent_key(&k), k, "the key is stable");
        }
        assert_ne!(key("main"), key("/../"));
        assert_eq!(key(&"a".repeat(64)), "a".repeat(64));
    }

    #[test]
    fn prompt_is_lowercased_whole() {
        let raw = r#"{"session_id":"s","prompt":"-Spawn A Thing\nÉtat"}"#;
        assert_eq!(req(E::Prompt, raw), Request::Prompt { session: "s".into(), query: "-spawn a thing\nétat".into() });
    }

    #[test]
    fn state_carries_the_event_and_the_prompt() {
        let raw = r#"{"session_id":"s","hook_event_name":"UserPromptSubmit","prompt":"  <Task-Notification> x"}"#;
        assert_eq!(
            req(E::State, raw),
            Request::State {
                session: "s".into(),
                hook_event: "UserPromptSubmit".into(),
                query: Some("  <Task-Notification> x".into()),
            }
        );
        assert_eq!(
            req(E::State, r#"{"session_id":"s"}"#),
            Request::State { session: "s".into(), hook_event: "SessionStart".into(), query: None }
        );
    }

    #[test]
    fn command_keeps_the_command_and_lowercases_the_description() {
        let raw = r#"{"session_id":"s","tool_input":{"command":"--Git Commit","description":"Commit It"}}"#;
        assert_eq!(
            req(E::Command, raw),
            Request::Command { session: "s".into(), command: "--Git Commit".into(), description: Some("commit it".into()) }
        );
    }

    #[test]
    fn file_needs_a_path() {
        let raw = r#"{"session_id":"s","tool_input":{"file_path":"/srv/p/README.md"}}"#;
        assert_eq!(req(E::File, raw), Request::File { session: "s".into(), path: "/srv/p/README.md".into() });
        assert_eq!(req(E::File, r#"{"session_id":"s","tool_input":{}}"#), Request::Skip);
    }

    #[test]
    fn task_needs_a_prompt() {
        let raw = r#"{"session_id":"s","tool_input":{"prompt":"Review This","team_name":"red","subagent_type":"code-reviewer"}}"#;
        assert_eq!(
            req(E::Task, raw),
            Request::Task {
                session: "s".into(),
                query: "review this".into(),
                team: Some("red".into()),
                subagent_type: Some("code-reviewer".into()),
            }
        );
        assert_eq!(req(E::Task, r#"{"session_id":"s","tool_input":{}}"#), Request::Skip);
    }

    #[test]
    fn post_tool_names_its_event() {
        let raw = r#"{"session_id":"s","hook_event_name":"PostToolUseFailure","tool_name":"Bash"}"#;
        assert_eq!(req(E::PostTool, raw), Request::PostTool { session: "s".into(), hook_event: "PostToolUseFailure".into() });
        assert_eq!(
            req(E::PostTool, r#"{"session_id":"s"}"#),
            Request::PostTool { session: "s".into(), hook_event: "PostToolUse".into() }
        );
    }

    #[test]
    fn pull_needs_the_way_id_the_tool_was_given() {
        let raw = r#"{"session_id":"s","tool_input":{"id":"d/w"}}"#;
        assert_eq!(req(E::Pull, raw), Request::Pull { session: "s".into(), id: "d/w".into(), failed: false });
        assert_eq!(req(E::Pull, r#"{"session_id":"s","tool_input":{}}"#), Request::Skip);
        for failed in [r#"{"isError":true}"#, r#"{"error":"x"}"#, r#"{"structuredContent":{"error":"x"}}"#] {
            let raw = format!(r#"{{"session_id":"s","tool_input":{{"id":"d/w"}},"tool_response":{failed}}}"#);
            assert_eq!(req(E::Pull, &raw), Request::Pull { session: "s".into(), id: "d/w".into(), failed: true }, "{failed}");
        }
    }

    #[test]
    fn queued_needs_a_transcript() {
        let raw = r#"{"session_id":"s","transcript_path":"/t.jsonl"}"#;
        assert_eq!(req(E::Queued, raw), Request::Queued { session: "s".into(), transcript: "/t.jsonl".into() });
        assert_eq!(req(E::Queued, r#"{"session_id":"s"}"#), Request::Skip);
    }

    #[test]
    fn stop_needs_a_transcript_and_never_loops() {
        let raw = r#"{"session_id":"s","transcript_path":"/t.jsonl","stop_hook_active":false}"#;
        assert_eq!(req(E::Stop, raw), Request::Stop { session: "s".into(), transcript: "/t.jsonl".into() });
        let active = r#"{"session_id":"s","transcript_path":"/t.jsonl","stop_hook_active":true}"#;
        assert_eq!(req(E::Stop, active), Request::Skip);
    }

    #[test]
    fn session_events() {
        assert_eq!(req(E::SubagentStart, r#"{"session_id":"s"}"#), Request::SubagentStart { session: "s".into() });
        assert_eq!(req(E::TasksActive, r#"{"session_id":"s"}"#), Request::TasksActive { session: "s".into() });
        assert_eq!(req(E::SessionStart, r#"{"session_id":"s"}"#), Request::SessionStart { session: Some("s".into()), source: String::new() });
        for source in ["compact", "startup", "resume", "clear"] {
            let raw = format!(r#"{{"session_id":"s","source":"{source}"}}"#);
            assert_eq!(req(E::SessionStart, &raw), Request::SessionStart { session: Some("s".into()), source: source.into() }, "{source}");
        }
        assert_eq!(req(E::SessionStart, r#"{"cwd":"/p"}"#), Request::SessionStart { session: None, source: String::new() });
    }

    #[test]
    fn tool_needs_a_name() {
        let raw = r#"{"session_id":"s","hook_event_name":"PostToolUse","tool_name":"ExitPlanMode"}"#;
        assert_eq!(
            req(E::Tool, raw),
            Request::Tool { session: "s".into(), tool: "ExitPlanMode".into(), hook_event: "PostToolUse".into() }
        );
        assert_eq!(req(E::Tool, r#"{"session_id":"s","hook_event_name":"PreToolUse"}"#), Request::Skip);
    }

    #[test]
    fn tool_event_defaults_to_pre_tool_use() {
        assert_eq!(
            req(E::Tool, r#"{"session_id":"s","tool_name":"Workflow"}"#),
            Request::Tool { session: "s".into(), tool: "Workflow".into(), hook_event: "PreToolUse".into() }
        );
    }

    #[test]
    fn a_failed_call_passes_its_event_through() {
        // The way's `tool_event:` list decides; the default leaves it out.
        let raw = r#"{"session_id":"s","hook_event_name":"PostToolUseFailure","tool_name":"Workflow"}"#;
        assert_eq!(
            req(E::Tool, raw),
            Request::Tool { session: "s".into(), tool: "Workflow".into(), hook_event: "PostToolUseFailure".into() }
        );
    }

    /// The neutral event a Claude Code payload decodes to runs the lane its
    /// script serves with the values the request carries, so the hook's
    /// output is the one it gave before the neutral path.
    #[test]
    fn the_neutral_event_runs_the_lane_the_request_names() {
        use ways_hooks::Lane;
        let cases = [
            (E::Prompt, r#"{"session_id":"s","prompt":"-Spawn A Thing\nÉtat"}"#),
            (E::Prompt, r#"{"session_id":"s"}"#),
            (E::Command, r#"{"session_id":"s","tool_input":{"command":"--Git Commit","description":"Commit It"}}"#),
            (E::Command, r#"{"session_id":"s","tool_input":{"description":""}}"#),
            (E::File, r#"{"session_id":"s","tool_name":"Write","tool_input":{"file_path":"/srv/p/README.md"}}"#),
            (E::File, r#"{"session_id":"s","tool_input":{"file_path":"/srv/p/a.rs"}}"#),
        ];
        for (event, raw) in cases {
            let input = HookInput::parse(raw);
            let lane = input.neutral(event, "s").into_iter().flat_map(|n| ways_hooks::lanes(&n)).find(|l| Some(l.name()) == lane_name(event));
            let want = match input.request(event) {
                Request::Prompt { query, .. } => Lane::Prompt { query },
                Request::Command { command, description, .. } => Lane::Command { command, description },
                Request::File { path, .. } => Lane::File { path },
                other => panic!("{other:?}"),
            };
            assert_eq!(lane, Some(want), "{raw}");
        }
        assert!(HookInput::parse(r#"{"session_id":"s"}"#).neutral(E::Stop, "s").is_none());
    }

    #[test]
    fn no_session_no_work() {
        for e in [E::Prompt, E::State, E::Command, E::File, E::Task, E::PostTool, E::Pull, E::Queued, E::Stop, E::SubagentStart, E::TasksActive, E::Tool] {
            assert_eq!(req(e, r#"{"prompt":"x","transcript_path":"/t"}"#), Request::Skip, "{e:?}");
            // An id that would leave the sessions root is no id.
            let escaping = r#"{"session_id":"../victim","prompt":"x","transcript_path":"/t"}"#;
            assert_eq!(req(e, escaping), Request::Skip, "{e:?}");
        }
        assert_eq!(req(E::SessionStart, r#"{"session_id":"../x"}"#), Request::SessionStart { session: None, source: String::new() });
    }
}
