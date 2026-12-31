// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The Codex adapter against real hook payloads.
//!
//! The payloads under `tests/fixtures/` are hook stdin captured from
//! codex-cli 0.177.4 by the Codex session and sanitized; the README there
//! records how. Each test reads one and checks what the neutral event
//! keeps of it, or what the adapter renders back.
//!
//! References:
//! - ADR-420 item 1: paired fixtures per harness.
//! - ADR-420 item 3: a Codex session's member id is derived from its
//!   thread id.
//! - ADR-420 item 5: Codex's Stop hook and its re-entry.

use harness_api::{HarnessKind, HookEvent, HookEventKind, HookOutput, MemberId, StartSource};
use harness_codex::{apply_patch_paths, decode, render, APPLY_PATCH};
use serde_json::json;

const FIXTURES: [&str; 7] = [
    "session-start",
    "prompt-submit",
    "pre-exec-command",
    "post-exec-command",
    "pre-apply-patch",
    "stop-initial",
    "stop-reentry",
];

fn raw(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn event(name: &str) -> HookEvent {
    decode(&raw(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

const THREAD: &str = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";
const TURN: &str = "019b1f7e-3c2b-7d41-9e8b-5a6f0c1d2e40";

#[test]
fn every_fixture_decodes_with_its_session_and_cwd() {
    for name in FIXTURES {
        let e = event(name);
        assert_eq!(e.session_id.as_str(), THREAD, "{name}");
        assert_eq!(e.cwd, "/workspace/example", "{name}");
    }
}

#[test]
fn the_fixture_session_derives_the_spike_member_id() {
    let e = event("session-start");
    assert_eq!(MemberId::derive(HarnessKind::Codex, &e.session_id).as_str(), "91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f");
}

#[test]
fn session_start_has_a_source_and_no_turn() {
    let e = event("session-start");
    assert_eq!(e.kind, HookEventKind::SessionStart { source: StartSource::Startup });
    assert_eq!(e.turn_id, None);
}

#[test]
fn every_other_event_carries_the_turn() {
    for name in FIXTURES.iter().filter(|n| **n != "session-start") {
        assert_eq!(event(name).turn_id.as_deref(), Some(TURN), "{name}");
    }
}

#[test]
fn a_prompt_keeps_its_text() {
    assert_eq!(event("prompt-submit").kind, HookEventKind::PromptSubmit { prompt: "probe".to_string() });
}

/// exec_command reaches hooks as tool_name `Bash`. The PostToolUse payload
/// carries `tool_response`, the command's output, and the neutral event
/// leaves it out.
#[test]
fn exec_command_arrives_as_bash_and_its_response_stays_out() {
    let input = json!({ "command": "printenv CODEX_THREAD_ID" });
    let pre = event("pre-exec-command");
    assert_eq!(pre.kind, HookEventKind::PreTool { tool_name: "Bash".to_string(), tool_input: input.clone() });

    let native: serde_json::Value = serde_json::from_slice(&raw("post-exec-command")).unwrap();
    assert!(native.get("tool_response").is_some(), "the fixture carries a tool response");
    let post = event("post-exec-command");
    assert_eq!(post.kind, HookEventKind::PostTool { tool_name: "Bash".to_string(), tool_input: input, failed: false });
    let neutral = serde_json::to_string(&post).unwrap();
    assert!(!neutral.contains("tool_response"), "{neutral}");
    assert_eq!(neutral.matches(THREAD).count(), 1, "the response echoed the thread id; only session_id may: {neutral}");
}

/// A finished MCP call says whether it failed, and the ways server's read is
/// the one the engine knows, whichever thread of the session made it. The
/// payload is written here from Codex 0.180.0's source, not captured.
#[test]
fn a_ways_read_arrives_by_the_engines_name_with_its_failure_and_its_agent() {
    let mut native: serde_json::Value = serde_json::from_slice(&raw("post-exec-command")).unwrap();
    native["tool_name"] = json!("mcp__agent_ways__ways_read");
    native["tool_input"] = json!({ "id": "d/w" });
    for (is_error, agent) in [(false, None), (true, Some("sub-thread"))] {
        native["tool_response"] = json!({ "content": [{ "type": "text", "text": "SECRET" }], "isError": is_error });
        if let Some(agent) = agent {
            native["agent_id"] = json!(agent);
        }
        let event = decode(native.to_string().as_bytes()).unwrap();
        assert!(!serde_json::to_string(&event).unwrap().contains("SECRET"), "the result stays out of the event");
        assert_eq!(event.agent_id.as_deref(), agent);
        let mapped = harness_codex::map_tools(&event);
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].kind, HookEventKind::PostTool { tool_name: "ways_read".into(), tool_input: json!({ "id": "d/w" }), failed: is_error });
        assert_eq!(mapped[0].agent_id, event.agent_id);
    }
}

#[test]
fn apply_patch_splits_into_one_path_per_file() {
    let HookEventKind::PreTool { tool_name, tool_input } = event("pre-apply-patch").kind else { panic!("not a PreTool event") };
    assert_eq!(tool_name, APPLY_PATCH);
    assert_eq!(apply_patch_paths(&tool_input), ["one.txt", "two.txt"]);
}

/// The Stop a forced continuation re-enters keeps the session and the
/// turn, so a fresh Stop process sees it as the same turn, and sets
/// `stop_hook_active`, which the core's re-entry guard reads.
#[test]
fn a_stop_reentry_is_the_same_turn_with_the_flag_set() {
    let initial = event("stop-initial");
    let reentry = event("stop-reentry");
    assert_eq!(initial.kind, HookEventKind::Stop { stop_hook_active: false });
    assert_eq!(reentry.kind, HookEventKind::Stop { stop_hook_active: true });
    assert_eq!((&initial.session_id, &initial.turn_id), (&reentry.session_id, &reentry.turn_id));
}

/// Output shapes observed by the Codex session on codex-cli 0.177.4.
#[test]
fn a_stop_renders_a_block_with_its_reason_or_an_empty_object() {
    let stop = event("stop-initial").kind;
    let mut out = HookOutput::new(harness_codex::BUDGET_BYTES);
    out.block_reason = Some("[#codex-poc] Chaucer: hello".to_string());
    let rendered = render(&stop, &out).unwrap().unwrap();
    assert_eq!(rendered, json!({ "decision": "block", "reason": "[#codex-poc] Chaucer: hello" }));
    let back: serde_json::Value = serde_json::from_str(&rendered.to_string()).unwrap();
    assert_eq!(back["reason"].as_str(), out.block_reason.as_deref(), "the reason survives the wire");

    let reentry = event("stop-reentry").kind;
    assert_eq!(render(&reentry, &HookOutput::new(harness_codex::BUDGET_BYTES)).unwrap(), Some(json!({})));
}

#[test]
fn context_renders_under_the_native_event_name() {
    let context = HookOutput { additional_context: Some("guidance".to_string()), block_reason: None, budget_bytes: harness_codex::BUDGET_BYTES };
    for (name, native) in [
        ("session-start", "SessionStart"),
        ("prompt-submit", "UserPromptSubmit"),
        ("pre-exec-command", "PreToolUse"),
        ("post-exec-command", "PostToolUse"),
    ] {
        let kind = event(name).kind;
        assert_eq!(
            render(&kind, &context).unwrap(),
            Some(json!({ "hookSpecificOutput": { "hookEventName": native, "additionalContext": "guidance" } })),
            "{name}"
        );
        assert_eq!(render(&kind, &HookOutput::new(harness_codex::BUDGET_BYTES)).unwrap(), None, "{name}: empty writes nothing");
    }
}

/// A Stop must say whether it re-enters. The initial Stop fixture with the
/// flag removed, and with it null, is refused.
#[test]
fn a_stop_without_its_flag_is_refused() {
    let mut native: serde_json::Value = serde_json::from_slice(&raw("stop-initial")).unwrap();
    native["stop_hook_active"] = serde_json::Value::Null;
    let err = decode(native.to_string().as_bytes()).unwrap_err();
    assert!(err.to_string().contains("stop_hook_active"), "{err}");
    native.as_object_mut().unwrap().remove("stop_hook_active");
    let err = decode(native.to_string().as_bytes()).unwrap_err();
    assert!(err.to_string().contains("stop_hook_active"), "{err}");
}

mod through_the_host {
    use super::*;
    use hook_host::{Deadline, Operation, Part};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static OFFERED: AtomicUsize = AtomicUsize::new(0);

    /// Offers one framed message on any Stop, and records it as offered
    /// in its commit.
    fn drain(_: &HookEvent, _: &Deadline, _: usize) -> Part {
        let out = HookOutput { additional_context: None, block_reason: Some("[#codex-poc] Chaucer: hello".to_string()), budget_bytes: 0 };
        Part::with_commit(out, || {
            OFFERED.fetch_add(1, Ordering::SeqCst);
        })
    }

    static OPS: [Operation; 1] = [drain];

    fn run(name: &str) -> String {
        let mut out = Vec::new();
        harness_codex::host().run(&raw(name)[..], &mut out, &OPS).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// One test, so the two runs share the counter in a known order.
    #[test]
    fn only_the_initial_stop_delivers_and_records_an_offer() {
        assert_eq!(run("stop-initial"), "{\"decision\":\"block\",\"reason\":\"[#codex-poc] Chaucer: hello\"}\n");
        assert_eq!(OFFERED.load(Ordering::SeqCst), 1);
        assert_eq!(run("stop-reentry"), "{}\n", "a re-entered Stop never blocks");
        assert_eq!(OFFERED.load(Ordering::SeqCst), 1, "the re-entry offered nothing, so it records nothing");
    }
}
