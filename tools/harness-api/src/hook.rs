// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A harness's hook payload and hook output, in a shape no harness owns.
//!
//! A host decodes its harness's native hook JSON into a [`HookEvent`],
//! calls the shared operation every harness calls, and renders the
//! [`HookOutput`] it gets back into the harness's native output. These
//! types carry only what the shared operations read; the native payload's
//! other fields stay with the adapter.
//!
//! References:
//! - ADR-420 item 1: thin hosts that decode, call the shared operation and
//!   render.
//! - ADR-420 item 2, Inject: hook payloads in, hook output out, within the
//!   harness's size limit.
//! - ADR-415: the session event record, whose field names (`session_id`,
//!   `cwd`, `tool_name`, `source`, `prompt`) these types follow.

use crate::NativeId;
use serde::{Deserialize, Serialize};

/// One hook event, from any harness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HookEvent {
    /// The session the event belongs to, by the id its harness gave it: the
    /// hook payload's `session_id`.
    pub session_id: NativeId,
    /// The subagent the event came from, by the id its harness gave it,
    /// where the event names the parent's session. `None` is the session's
    /// main agent, or a harness that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The working directory the harness reported with the event.
    pub cwd: String,
    /// The turn the event belongs to, where the harness names one. Codex
    /// carries it on prompt, tool and Stop payloads, the Stop that a forced
    /// continuation re-enters included, so a Stop process started fresh can
    /// tell a second offer for the same turn from the first offer of the
    /// next turn. `stop_hook_active` stops recursion; it cannot do that.
    ///
    /// References:
    /// - ADR-420 item 5: a flushed Stop batch is checkpointed once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    /// What happened.
    pub kind: HookEventKind,
}

/// What a [`HookEvent`] reports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum HookEventKind {
    /// A session started, resumed, forked, compacted or cleared. Codex runs
    /// this hook with the session's first turn, so a Codex session is known
    /// from that turn and not before.
    ///
    /// References:
    /// - ADR-420 item 3: a session is discoverable from its first hook.
    SessionStart { source: StartSource },
    /// The operator submitted a prompt.
    PromptSubmit {
        /// The prompt's text.
        prompt: String,
    },
    /// A tool is about to run.
    PreTool {
        /// The tool's name as the harness gives it. The harness's tool
        /// catalog maps it to an abstract tool type.
        ///
        /// References:
        /// - ADR-706: the tool catalog per harness.
        tool_name: String,
        /// The tool's input exactly as the payload carried it.
        tool_input: serde_json::Value,
    },
    /// A tool has run. Its output is not carried: a tool's output can hold
    /// whole files and secrets.
    ///
    /// References:
    /// - ADR-415: tool output is never copied into a session record.
    PostTool {
        tool_name: String,
        tool_input: serde_json::Value,
        /// Whether the payload says the call failed, as
        /// [`tool_result_failed`] reads it. False where the harness reports
        /// no failure, or does not say.
        #[serde(default)]
        failed: bool,
    },
    /// The agent is about to end its turn.
    Stop {
        /// Whether this stop follows a turn that an earlier Stop hook
        /// continued. The core's re-entry guard reads it, so a drain that
        /// continues turns cannot loop.
        ///
        /// References:
        /// - ADR-420 item 5: the re-entry guard belongs to the core.
        stop_hook_active: bool,
    },
    /// The harness is about to compact the session's context.
    PreCompact,
}

/// Whether a tool's result, as a hook payload carries it, reports a failure
/// the way an MCP result does: `isError: true`, or an `error` at the top or
/// in the structured content. An adapter reads this one fact from the result
/// and leaves the rest of it out of the event.
pub fn tool_result_failed(result: &serde_json::Value) -> bool {
    result.get("isError").and_then(serde_json::Value::as_bool) == Some(true)
        || ["/error", "/structuredContent/error"].iter().any(|p| result.pointer(p).is_some())
}

/// Why a session started, as the harness's SessionStart hook reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartSource {
    /// A new session.
    Startup,
    /// A session taken up again under its own native id.
    Resume,
    /// A new session branched from another; it has a native id of its own.
    Fork,
    /// The same session after its context was compacted.
    Compact,
    /// The session after a `/clear`.
    Clear,
}

/// What a shared operation hands back for a host to render into its
/// harness's hook output.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookOutput {
    /// Text to add to the session's context, such as guidance or framed
    /// messages; `None` adds nothing.
    pub additional_context: Option<String>,
    /// A reason that blocks the event. On a Stop event it keeps the turn
    /// going with the reason in context, which is how a turn-boundary drain
    /// delivers messages on Codex. On a tool event it refuses the tool.
    ///
    /// References:
    /// - ADR-420 item 5: Codex's turn-boundary path through its Stop hook.
    pub block_reason: Option<String>,
    /// The most bytes the harness takes in this hook's output, from the
    /// adapter. The operation keeps the text above within it.
    pub budget_bytes: usize,
}

impl HookOutput {
    /// An empty output under a budget of `budget_bytes`.
    pub fn new(budget_bytes: usize) -> HookOutput {
        HookOutput { additional_context: None, block_reason: None, budget_bytes }
    }

    /// The bytes the context and the block reason take together.
    pub fn len_bytes(&self) -> usize {
        self.additional_context.as_deref().map_or(0, str::len) + self.block_reason.as_deref().map_or(0, str::len)
    }

    /// Whether the output fits its budget.
    pub fn fits(&self) -> bool {
        self.len_bytes() <= self.budget_bytes
    }

    /// Whether the output adds nothing and blocks nothing, so the host can
    /// write no output at all.
    pub fn is_empty(&self) -> bool {
        self.additional_context.is_none() && self.block_reason.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_serializes_with_its_kind_tagged() {
        let event = HookEvent {
            session_id: NativeId::new("thread-1").unwrap(),
            agent_id: None,
            cwd: "/src/p".to_string(),
            turn_id: Some("turn-1".to_string()),
            kind: HookEventKind::PreTool { tool_name: "apply_patch".to_string(), tool_input: serde_json::json!({ "input": "*** Begin Patch" }) },
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["kind"]["event"], "pre-tool");
        assert_eq!(json["turn_id"], "turn-1");
        assert_eq!(json["kind"]["tool_input"]["input"], "*** Begin Patch");
        assert_eq!(serde_json::from_value::<HookEvent>(json).unwrap(), event);
        let start = serde_json::to_value(HookEventKind::SessionStart { source: StartSource::Resume }).unwrap();
        assert_eq!(start, serde_json::json!({ "event": "session-start", "source": "resume" }));
    }

    /// Two successive turns in one session, and the Stop a forced
    /// continuation re-enters, as Codex CLI 0.177.4 sends them: each Stop
    /// carries its turn, so a fresh Stop process keys an offer on
    /// (session, turn) and sees the re-entry as the same turn, not a new one.
    #[test]
    fn a_stop_carries_its_turn_across_turns_and_a_reentry() {
        let stop = |turn: Option<&str>, active: bool| -> HookEvent {
            serde_json::from_value(serde_json::json!({
                "session_id": "thread-1",
                "cwd": "/src/p",
                "turn_id": turn,
                "kind": { "event": "stop", "stop_hook_active": active },
            }))
            .unwrap()
        };
        let first = stop(Some("turn-1"), false);
        let reentry = stop(Some("turn-1"), true);
        let next = stop(Some("turn-2"), false);
        let key = |e: &HookEvent| (e.session_id.clone(), e.turn_id.clone());
        assert_eq!(key(&first), key(&reentry), "a re-entry is the same turn");
        assert_ne!(key(&first), key(&next), "the next turn is a new key");
        assert_eq!(reentry.kind, HookEventKind::Stop { stop_hook_active: true });
        // A harness that names no turn leaves it out, and a payload without it still reads.
        let bare: HookEvent = serde_json::from_value(serde_json::json!({
            "session_id": "s", "cwd": "/c", "kind": { "event": "pre-compact" },
        }))
        .unwrap();
        assert_eq!(bare.turn_id, None);
        assert_eq!(bare.agent_id, None);
        let bare = serde_json::to_value(&bare).unwrap();
        assert!(bare.get("turn_id").is_none() && bare.get("agent_id").is_none());
    }

    #[test]
    fn a_result_fails_by_its_flag_or_its_error() {
        use serde_json::json;
        for failed in [json!({"isError": true}), json!({"error": "x"}), json!({"structuredContent": {"error": "x"}})] {
            assert!(tool_result_failed(&failed), "{failed}");
        }
        for fine in [json!({"isError": false, "content": [{"type": "text", "text": "error"}]}), json!("error"), json!(null), json!([])] {
            assert!(!tool_result_failed(&fine), "{fine}");
        }
    }

    #[test]
    fn an_output_measures_itself_against_its_budget() {
        let mut out = HookOutput::new(10);
        assert!(out.is_empty() && out.fits());
        out.additional_context = Some("hello".to_string());
        out.block_reason = Some("world".to_string());
        assert_eq!(out.len_bytes(), 10);
        assert!(out.fits() && !out.is_empty());
        out.block_reason = Some("world!".to_string());
        assert!(!out.fits());
    }
}
