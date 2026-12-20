// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Resolve at call time. A plugin's server can start before SessionStart
//! registers its session. Keep the worktree and channel details of the
//! Claude Code adapter when it owns the server.

use harness_api::{HarnessKind, Resolution};
pub use harness_claude::session::Identity;
use serde_json::{json, Value};

/// Only the client's metadata convention is stable over the connection.
pub type Client = (HarnessKind, harness_api::McpBinding);

pub fn client(params: &Value) -> Option<Client> {
    let name = params["clientInfo"]["name"].as_str()?;
    harness_api::DESCRIPTORS.iter().find_map(|d| d.mcp.filter(|m| m.client == name).map(|m| (d.harness, m)))
}

pub fn resolve(client: Option<Client>, meta: &Value) -> Resolution {
    if let Some((kind, binding)) = client {
        return attend_presence::registry::Registered::user().resolve_mcp(kind, meta[binding.meta_key].as_str());
    }
    harness_api::resolve_first(
        &[&harness_claude::ClaudeCode::user(), &attend_presence::registry::Registered::user()],
        std::process::id(),
    )
}

pub fn identity(session: &Resolution) -> Option<Identity> {
    match session {
        Resolution::Bound(s) if s.harness != HarnessKind::ClaudeCode => Some(Identity {
            id: s.member_id.to_string(), project: Some(s.origin.clone()),
        }),
        Resolution::NoHarness => None,
        r if r.harness() == Some(HarnessKind::ClaudeCode) => harness_claude::session::identity(),
        _ => None,
    }
}

pub fn describe(session: &Resolution) -> Value {
    match session {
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
