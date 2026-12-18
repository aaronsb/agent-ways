// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Resolve at call time. A plugin's server can start before SessionStart
//! registers its session. Keep the worktree and channel details of the
//! Claude Code adapter when it owns the server.

use harness_api::{HarnessKind, Resolution};
pub use harness_claude::session::Identity;
use serde_json::{json, Value};

fn resolve() -> Resolution {
    harness_api::resolve_first(
        &[&harness_claude::ClaudeCode::user(), &attend_presence::registry::Registered::user()],
        std::process::id(),
    )
}

pub fn identity() -> Option<Identity> {
    match resolve() {
        Resolution::Bound(s) if s.harness != HarnessKind::ClaudeCode => Some(Identity {
            id: s.member_id.to_string(), project: Some(s.origin),
        }),
        Resolution::NoHarness => None,
        r if r.harness() == Some(HarnessKind::ClaudeCode) => harness_claude::session::identity(),
        _ => None,
    }
}

pub fn describe() -> Value {
    match resolve() {
        Resolution::Bound(s) if s.harness != HarnessKind::ClaudeCode => json!({
            "session_id": s.member_id, "native_id": s.native_id,
            "harness": s.harness, "origin_path": s.origin,
            "claude_pid": null, "channel_flag": null,
        }),
        r if r.harness().is_some_and(|h| h != HarnessKind::ClaudeCode) =>
            json!({"session_id": null, "harness": r.harness(), "origin_path": null}),
        _ => harness_claude::session::describe(),
    }
}
