// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The Codex adapter's hook side: Codex's hook payloads in, Codex's hook
//! output out.
//!
//! Codex runs a hook command with a JSON payload on stdin and reads its
//! output from stdout. This crate turns that payload into a harness-api
//! [`HookEvent`] ([`decode`]) and a harness-api [`HookOutput`] into the
//! JSON Codex reads ([`render`]). It also sets the limits Codex's hooks
//! live under and maps a host error to Codex's exit codes, so the Codex
//! host binary only wires these to the shared operations ([`host`],
//! [`exit_code`]). Its tool mapping ([`tools`]) turns Codex's tool names
//! into the inputs the ways engine matches.
//!
//! It holds no attend or ways logic, and it reads no Claude Code file.
//!
//! It knows the text a hook may add ([`budget_bytes`]) and the time one may
//! take ([`DEADLINE`]). The size of the context window, how full it is and
//! the token position are unknown to it, so it implements no
//! [`harness_api::Usage`]. No hook agent-ways registers carries them. The
//! rollout file a payload names as `transcript_path` does record them, but
//! Codex's hooks documentation says its format "isn't a stable interface for
//! hooks and may change over time", and a changed format would read as a
//! wrong count rather than as none. A PostModelRequest hook is documented to
//! carry each request's token counts, without the window they count against.
//!
//! References:
//! - ADR-420 item 1: an adapter crate per harness, and thin hosts that
//!   decode, call the shared operation and render.
//! - ADR-420 item 2, Inject: Codex's hook payloads in, its hook output out,
//!   within its size limit, and a multi-file tool split one path per file.
//! - ADR-521 item 2: an adapter that cannot tell reports unknown.
//! - Codex hooks documentation, "Common input fields",
//!   <https://learn.chatgpt.com/docs/hooks>.

pub mod activation;
pub mod approvals;
pub mod tools;
pub mod statusline;
#[cfg(target_os = "linux")]
pub mod wake;
pub use tools::map_tools;

use harness_api::{HookEvent, HookEventKind, HookOutput, IdError, Limit, NativeId, StartSource};
use hook_host::{Host, HostError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;

/// The name the Codex host logs under, and the name of its binary.
pub const HOST_NAME: &str = "agent-ways-codex";

/// The largest hook payload the Codex host reads. An `apply_patch`
/// payload carries whole file contents, so the cap is generous.
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// How long the Codex host waits for the shared operations on one event.
/// Codex's own default hook timeout is 600 seconds. The activation plan
/// that registers this host, not built yet (#1475), must register a
/// 10-second timeout, and this deadline sits a second inside it, as the
/// `ways` hooks keep for Claude Code. It bounds only the wait for the
/// operations: reading stdin and writing stdout block outside it.
///
/// References:
/// - ADR-420 item 7: the Codex activation plan registers the host's hooks.
pub const DEADLINE: Duration = Duration::from_secs(9);

/// The most bytes of text the Codex host puts in one hook output, on every
/// event but SessionStart ([`START_BUDGET_BYTES`]).
///
/// This is a conservative policy, not a proven limit. Codex's hooks
/// documentation says Codex "limits each model-visible hook-output message
/// to roughly 2,500 tokens" by default, and saves a longer one to disk with
/// a preview in its place. The Codex session measured codex-cli 0.177.4:
/// about 7,500 ASCII bytes arrived intact as additionalContext on
/// SessionStart, UserPromptSubmit and PostToolUse and as a Stop reason,
/// while of a 16 KiB message only about 4,920 bytes at each end survived.
pub const BUDGET_BYTES: usize = 7_500;

/// The most bytes of text the Codex host puts in one SessionStart output,
/// which carries the core posture and, after a compaction, the line that
/// names the ways the thread was shown. The other events keep the smaller
/// [`BUDGET_BYTES`]: there, more room would only let more guidance through
/// at once.
///
/// Codex cuts a hook's text where `ceil(bytes / 4)` passes 2,500, so 10,000
/// bytes arrive whole. That is read in Codex 0.180.0's source
/// (`hooks/src/output_spill.rs`, `maybe_spill_text_with_limit`, and
/// `utils/string/src/truncate.rs`, `approx_token_count`), and agrees with
/// the cut measured on 0.177.4. No live session was measured at 9,500. Codex
/// counts each hook's `additionalContext` on its own, without the JSON
/// around it, and the host adds nothing to the text it budgets, so 500 bytes
/// stay free.
pub const START_BUDGET_BYTES: usize = 9_500;

/// Why a Codex hook payload could not be decoded.
#[derive(Debug)]
pub enum DecodeError {
    /// The payload is not JSON of the expected shape.
    Json(serde_json::Error),
    /// The event needs a field the payload lacks.
    MissingField { event: String, field: &'static str },
    /// A `hook_event_name` this adapter does not handle.
    UnknownEvent(String),
    /// A SessionStart `source` this adapter does not know.
    UnknownSource(String),
    /// The `session_id` is not a valid native id.
    SessionId(IdError),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Json(e) => write!(f, "not a Codex hook payload: {e}"),
            DecodeError::MissingField { event, field } => write!(f, "the {event} payload has no {field}"),
            DecodeError::UnknownEvent(name) => write!(f, "unhandled hook event {name:?}"),
            DecodeError::UnknownSource(source) => write!(f, "unknown SessionStart source {source:?}"),
            DecodeError::SessionId(e) => write!(f, "session_id: {e}"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Why an output cannot be rendered for an event: Codex has no place for
/// that field on that event, or this adapter does not render it yet.
#[derive(Debug, PartialEq, Eq)]
pub struct RenderError {
    pub event: &'static str,
    pub field: &'static str,
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a Codex {} hook output carries no {}", self.event, self.field)
    }
}

impl std::error::Error for RenderError {}

/// The fields of a Codex hook payload that the neutral event takes. serde
/// skips every other field. `tool_response` is read for whether the call
/// failed and goes no further, so a tool's output never reaches the event.
#[derive(Deserialize)]
struct Payload {
    session_id: String,
    #[serde(default)]
    agent_id: Option<String>,
    cwd: String,
    hook_event_name: String,
    #[serde(default)]
    turn_id: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Option<Value>,
    #[serde(default)]
    tool_response: Value,
    #[serde(default)]
    stop_hook_active: Option<bool>,
}

/// Decodes a Codex hook payload, as Codex writes it to the hook's stdin,
/// into a harness-api event.
///
/// Codex's `session_id` is the thread id and becomes the event's native
/// id. A spawned subagent's tool and prompt events name the root thread
/// there, and the subagent's own thread in `agent_id`, which becomes the
/// event's agent (read in Codex 0.180.0's source, `core/src/hook_runtime.rs`,
/// `subagent_hook_context`; no capture holds one). `turn_id` is kept where Codex sends it, which is every event but
/// SessionStart. A Stop must say whether it re-enters: a Stop whose
/// `stop_hook_active` is missing or null is refused, since reading it as a
/// first Stop would let a drain deliver again on every re-entry.
///
/// Codex runs no SessionStart hook for a subagent's own compaction or resume
/// (0.180.0's source, `run_pending_session_start_hooks` in
/// `core/src/hook_runtime.rs`). It does run PostCompact for one, with the
/// subagent's `agent_id` (`run_post_compact_hooks`), and agent-ways registers
/// no hook for that. A subagent that compacts is therefore not known to have,
/// and its thread is sent neither the core posture nor the line that names the
/// ways it was shown.
///
/// References:
/// - ADR-420 item 5: the adapter reports `stop_hook_active` and the core's
///   re-entry guard reads it.
pub fn decode(raw: &[u8]) -> Result<HookEvent, DecodeError> {
    let p: Payload = serde_json::from_slice(raw).map_err(DecodeError::Json)?;
    let missing = |field| DecodeError::MissingField { event: p.hook_event_name.clone(), field };
    let kind = match p.hook_event_name.as_str() {
        "SessionStart" => {
            let source = p.source.as_deref().ok_or_else(|| missing("source"))?;
            HookEventKind::SessionStart { source: start_source(source)? }
        }
        "UserPromptSubmit" => HookEventKind::PromptSubmit { prompt: p.prompt.clone().ok_or_else(|| missing("prompt"))? },
        "PreToolUse" | "PostToolUse" => {
            let tool_name = p.tool_name.clone().ok_or_else(|| missing("tool_name"))?;
            let tool_input = p.tool_input.clone().ok_or_else(|| missing("tool_input"))?;
            if p.hook_event_name == "PreToolUse" {
                HookEventKind::PreTool { tool_name, tool_input }
            } else {
                // Codex 0.180.0 runs this hook only for a call that
                // succeeded (`core/src/tools/registry.rs`, `if success`),
                // and hands an MCP tool's result on as it was. The result is
                // read all the same, for a version that runs it for others.
                HookEventKind::PostTool { tool_name, tool_input, failed: harness_api::tool_result_failed(&p.tool_response) }
            }
        }
        "Stop" => HookEventKind::Stop { stop_hook_active: p.stop_hook_active.ok_or_else(|| missing("stop_hook_active"))? },
        "PreCompact" => HookEventKind::PreCompact,
        other => return Err(DecodeError::UnknownEvent(other.to_string())),
    };
    Ok(HookEvent { session_id: NativeId::new(p.session_id).map_err(DecodeError::SessionId)?, agent_id: p.agent_id.filter(|a| !a.is_empty()), cwd: p.cwd, turn_id: p.turn_id, kind })
}

fn start_source(source: &str) -> Result<StartSource, DecodeError> {
    Ok(match source {
        "startup" => StartSource::Startup,
        "resume" => StartSource::Resume,
        "fork" => StartSource::Fork,
        "compact" => StartSource::Compact,
        "clear" => StartSource::Clear,
        other => return Err(DecodeError::UnknownSource(other.to_string())),
    })
}

/// The `hook_event_name` Codex gives an event of this kind.
pub fn native_event_name(kind: &HookEventKind) -> &'static str {
    match kind {
        HookEventKind::SessionStart { .. } => "SessionStart",
        HookEventKind::PromptSubmit { .. } => "UserPromptSubmit",
        HookEventKind::PreTool { .. } => "PreToolUse",
        HookEventKind::PostTool { .. } => "PostToolUse",
        HookEventKind::Stop { .. } => "Stop",
        HookEventKind::PreCompact => "PreCompact",
    }
}

/// The most bytes Codex takes in this event's output. PreCompact takes no
/// text, and a Stop that re-enters a turn a Stop hook continued delivers
/// nothing, so both budgets are zero: the host then drops any text an
/// operation returns for them, with its commit.
pub fn budget_bytes(kind: &HookEventKind) -> usize {
    match kind {
        HookEventKind::PreCompact | HookEventKind::Stop { stop_hook_active: true } => 0,
        HookEventKind::SessionStart { .. } => START_BUDGET_BYTES,
        _ => BUDGET_BYTES,
    }
}

/// Renders an output into the JSON Codex reads from the hook's stdout, or
/// `None` where the hook should write nothing.
///
/// The shapes were observed by the Codex session on codex-cli 0.177.4:
///
/// - SessionStart, UserPromptSubmit, PreToolUse and PostToolUse take
///   `{"hookSpecificOutput": {"hookEventName": <native name>,
///   "additionalContext": <text>}}`, the shape Claude Code takes.
/// - Stop takes `{"decision": "block", "reason": <text>}` at the top level.
///   Codex gives the reason to the next model request, which continues the
///   turn. A Stop that delivers nothing writes `{}`: Codex treats a Stop
///   hook's empty or plain-text stdout as invalid. A Stop that re-enters
///   (`stop_hook_active`) always writes `{}`; a reason handed to it is
///   dropped and logged, so a continuation cannot be continued again.
///
/// An empty string is no text: it renders as if absent.
///
/// An output this adapter does not render is an error and writes nothing:
/// a block reason on any event but Stop (Codex's tool denial,
/// `permissionDecisionReason`, has no path here yet), context on a Stop,
/// and any text on PreCompact, which Codex gives no context field.
///
/// References:
/// - ADR-420 item 5: Codex's turn-boundary path is the Stop hook's
///   `decision: block` with the framed messages as the reason.
pub fn render(kind: &HookEventKind, out: &HookOutput) -> Result<Option<Value>, RenderError> {
    let event = native_event_name(kind);
    let unsupported = |field| RenderError { event, field };
    let context = out.additional_context.as_deref().filter(|t| !t.is_empty());
    let reason = out.block_reason.as_deref().filter(|t| !t.is_empty());
    match kind {
        HookEventKind::Stop { stop_hook_active } => {
            if context.is_some() {
                return Err(unsupported("additional_context"));
            }
            Ok(Some(match reason {
                Some(_) if *stop_hook_active => {
                    hook_host::log(HOST_NAME, "a block reason on a re-entered Stop was dropped");
                    json!({})
                }
                Some(reason) => json!({ "decision": "block", "reason": reason }),
                None => json!({}),
            }))
        }
        HookEventKind::PreCompact => match (context, reason) {
            (None, None) => Ok(None),
            (_, Some(_)) => Err(unsupported("block_reason")),
            (Some(_), None) => Err(unsupported("additional_context")),
        },
        _ => {
            if reason.is_some() {
                return Err(unsupported("block_reason"));
            }
            Ok(context.map(|context| {
                json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": context } })
            }))
        }
    }
}

/// The name Codex gives its patch tool in a hook payload.
pub const APPLY_PATCH: &str = "apply_patch";

/// The paths an `apply_patch` tool input touches, one per file, in the
/// order the patch names them and each once. Codex carries the patch text
/// in `tool_input.command`; an input without it touches no path.
///
/// A file rule matches one path, so a patch that names several files is
/// split before any file rule runs.
///
/// References:
/// - ADR-420 item 2, Inject: a tool that names several files is split
///   into one path per file.
pub fn apply_patch_paths(tool_input: &Value) -> Vec<String> {
    tool_input.get("command").and_then(Value::as_str).map(patch_paths).unwrap_or_default()
}

/// The paths a patch in Codex's `apply_patch` format touches: each file it
/// adds, updates or deletes, and the new path of each file it moves.
pub fn patch_paths(patch: &str) -> Vec<String> {
    const MARKERS: [&str; 4] = ["*** Add File: ", "*** Update File: ", "*** Delete File: ", "*** Move to: "];
    let mut paths: Vec<String> = Vec::new();
    for line in patch.lines() {
        let Some(path) = MARKERS.iter().find_map(|m| line.strip_prefix(m)) else { continue };
        let path = path.trim();
        if !path.is_empty() && !paths.iter().any(|p| p == path) {
            paths.push(path.to_string());
        }
    }
    paths
}

/// The Codex host: Codex's limits, with this adapter's decode, budget and
/// render. The host binary adds the shared operations.
pub fn host() -> Host<DecodeError, RenderError> {
    let budget_bytes = |kind: &HookEventKind| Limit::Known(budget_bytes(kind));
    Host { name: HOST_NAME, max_input_bytes: MAX_INPUT_BYTES, deadline: Limit::Known(DEADLINE), decode, budget_bytes, render }
}

/// The exit code for a host run.
///
/// Codex reads exit 0 as success, and exit 2 as a block with the reason on
/// stderr. The host never blocks by exit code: it blocks only through the
/// rendered output. Every host error exits 1, with the error on stderr and
/// nothing on stdout, so Codex reports a hook failure and carries on. A
/// panic exits 1 as well, through the panic hook the host binary installs
/// with [`hook_host::exit_on_panic`]. Codex's hooks documentation defines
/// no general meaning for exit codes other than 0 and 2. The Codex session
/// observed exit 1 as non-blocking on codex-cli 0.177.4: a PreToolUse hook
/// that exited 1 let the command run.
pub fn exit_code(result: &Result<(), HostError>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_paths_cover_every_marker_once() {
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n*** Move to: src/b.rs\n@@\n-old\n+new\n*** Delete File: gone.txt\n*** Add File: src/a.rs\n+x\n*** End Patch";
        assert_eq!(patch_paths(patch), ["src/a.rs", "src/b.rs", "gone.txt"]);
        assert!(patch_paths("no patch here").is_empty());
        assert!(apply_patch_paths(&json!({ "input": "*** Add File: x" })).is_empty());
    }

    #[test]
    fn unhandled_events_and_sources_are_refused() {
        let raw = |name: &str, extra: &str| format!(r#"{{"session_id":"t","cwd":"/c","hook_event_name":"{name}"{extra}}}"#);
        assert!(matches!(decode(raw("SessionEnd", "").as_bytes()), Err(DecodeError::UnknownEvent(n)) if n == "SessionEnd"));
        assert!(matches!(decode(raw("SessionStart", r#","source":"wake""#).as_bytes()), Err(DecodeError::UnknownSource(_))));
        assert!(matches!(decode(raw("SessionStart", "").as_bytes()), Err(DecodeError::MissingField { field: "source", .. })));
        assert!(matches!(decode(raw("PreToolUse", r#","tool_name":"Bash""#).as_bytes()), Err(DecodeError::MissingField { field: "tool_input", .. })));
        assert!(matches!(decode(b"not json"), Err(DecodeError::Json(_))));
        let blank = r#"{"session_id":" ","cwd":"/c","hook_event_name":"PreCompact"}"#;
        assert!(matches!(decode(blank.as_bytes()), Err(DecodeError::SessionId(IdError::EmptyNativeId))));
        assert!(matches!(decode(raw("Stop", "").as_bytes()), Err(DecodeError::MissingField { field: "stop_hook_active", .. })));
        assert!(matches!(decode(raw("Stop", r#","stop_hook_active":null"#).as_bytes()), Err(DecodeError::MissingField { field: "stop_hook_active", .. })));
    }

    #[test]
    fn fields_codex_has_no_place_for_are_refused() {
        let blocked = HookOutput { additional_context: None, block_reason: Some("no".into()), budget_bytes: 100 };
        let context = HookOutput { additional_context: Some("ctx".into()), block_reason: None, budget_bytes: 100 };
        let prompt = HookEventKind::PromptSubmit { prompt: "p".into() };
        assert_eq!(render(&prompt, &blocked), Err(RenderError { event: "UserPromptSubmit", field: "block_reason" }));
        let stop = HookEventKind::Stop { stop_hook_active: false };
        assert_eq!(render(&stop, &context), Err(RenderError { event: "Stop", field: "additional_context" }));
        assert_eq!(render(&HookEventKind::PreCompact, &context), Err(RenderError { event: "PreCompact", field: "additional_context" }));
        assert_eq!(render(&HookEventKind::PreCompact, &HookOutput::new(0)), Ok(None));
        assert_eq!(budget_bytes(&HookEventKind::PreCompact), 0);
    }

    #[test]
    fn an_empty_string_renders_as_no_text() {
        let empty = HookOutput { additional_context: Some(String::new()), block_reason: Some(String::new()), budget_bytes: 100 };
        assert_eq!(render(&HookEventKind::Stop { stop_hook_active: false }, &empty), Ok(Some(json!({}))));
        assert_eq!(render(&HookEventKind::PromptSubmit { prompt: "p".into() }, &empty), Ok(None));
        assert_eq!(render(&HookEventKind::PreCompact, &empty), Ok(None));
    }

    #[test]
    fn a_reentered_stop_never_blocks() {
        let reentry = HookEventKind::Stop { stop_hook_active: true };
        let blocked = HookOutput { additional_context: None, block_reason: Some("again".into()), budget_bytes: 100 };
        assert_eq!(render(&reentry, &blocked), Ok(Some(json!({}))));
        assert_eq!(budget_bytes(&reentry), 0);
        assert_eq!(budget_bytes(&HookEventKind::Stop { stop_hook_active: false }), BUDGET_BYTES);
    }

    /// Codex 0.180.0's own rule for a hook text it keeps whole.
    #[test]
    fn a_session_start_alone_has_the_larger_budget_and_codex_keeps_it_whole() {
        let kept = |bytes: usize| bytes.div_ceil(4) <= 2_500;
        assert!(kept(START_BUDGET_BYTES) && kept(10_000) && !kept(10_001));
        for source in [StartSource::Startup, StartSource::Resume, StartSource::Fork, StartSource::Compact, StartSource::Clear] {
            assert_eq!(budget_bytes(&HookEventKind::SessionStart { source }), START_BUDGET_BYTES);
        }
        assert_eq!(budget_bytes(&HookEventKind::PromptSubmit { prompt: "p".into() }), BUDGET_BYTES);
        let tool = |failed| HookEventKind::PostTool { tool_name: "Bash".into(), tool_input: json!({}), failed };
        assert_eq!(budget_bytes(&tool(false)), BUDGET_BYTES);
    }

    #[test]
    fn only_success_exits_zero() {
        assert_eq!(exit_code(&Ok(())), 0);
        assert_eq!(exit_code(&Err(HostError::Decode("x".into()))), 1);
        assert_eq!(exit_code(&Err(HostError::Deadline { after: DEADLINE })), 1);
    }
}
