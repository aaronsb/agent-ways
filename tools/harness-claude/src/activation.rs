// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The settings and link declarations for Claude Code.
//!
//! References:
//! - ADR-520 item 8, the Claude Code adapter owns these values.

use serde_json::{Map, Value};

/// Subtrees projected wholesale; contents enumerated via `git ls-files`.
pub const PROJECTED_TREES: &[&str] = &["skills", "agents", "commands"];

/// What gen1 projected and gen2 no longer does: the shipped ways, the
/// update-check hook script, and the binary links. Activation removes a
/// link left at one of these only when it points into the app.
///
/// References:
/// - ADR-519 item 1: `~/.claude` holds only what Claude Code itself manages.
pub const RETIRED_ROOTS: &[&str] = &[
    "hooks/ways",
    "hooks/check-config-updates.sh",
    "bin/ways",
    "bin/ways-mcp",
    "bin/ways-agent",
    "bin/attend",
    "bin/attend-chat",
    "bin/way-embed",
];

/// The permission strings agent-ways owns in `permissions.allow`.
///
/// This is the framework's operational baseline (ADR-169): the *core binaries*
/// agent-ways ships and needs the agent to invoke directly, plus `Edit(~/.claude/**)`.
/// It is deliberately **minimal** — adjacent or optional tooling (mermaid, the ADR
/// CLI, knowledge-graph / thinking-strategies MCP servers, etc.) is user-scoped and
/// owned by the operator (or a dotfiles config tool), not claimed here. Keeping this
/// set minimal is what lets a peer writer prove disjointness by set-subtraction.
///
/// `Edit(~/.claude/**)` covers the Write and NotebookEdit tools too (a single
/// `Edit(path)` rule governs all three per the Claude Code tools reference) and also
/// grants Read, so no separate `Write(~/.claude/**)` entry is needed — it was inert.
pub const WAYS_PERMS: &[&str] = &[
    "Bash(ways:*)",
    "Bash(attend:*)",
    "Bash(attend-chat:*)",
    "Bash(way-embed:*)",
    "Edit(~/.claude/**)",
];

/// The framework-default secret-path `permissions.deny` baseline (ADR-152).
/// Set-unioned into `permissions.deny` unless `config.secret_path_deny` is false.
/// A hard block on the agent's file tools reaching credential material — narrow
/// and high-confidence (paths with essentially no legitimate agent read target).
/// `.env.example` / `.env.sample` are intentionally NOT denied. Bash-path access
/// is out of scope (see the ADR). No separate `Write(...)` entries: an
/// `Edit(path)` deny also governs the Write and NotebookEdit tools, so
/// `Edit(~/.ssh/**)` already blocks writes.
pub const WAYS_DENY: &[&str] = &[
    "Read(~/.ssh/**)",
    "Edit(~/.ssh/**)",
    "Read(~/.aws/**)",
    "Read(~/.gnupg/**)",
    "Read(~/.config/gcloud/**)",
    "Read(~/.kube/config)",
    "Read(~/.netrc)",
    "Read(./.env)",
    "Read(./.env.local)",
];

/// The Claude Code theme the ways-theme mod keeps current: one custom theme
/// file, `themes/ways.json`, whose colours follow `theme.active` (ADR-514).
pub const WAYS_THEME: &str = "custom:ways";

/// That file before the mod first writes it, and whenever no agent-ways theme
/// is active: Claude Code's own dark preset, unchanged.
pub const DEFAULT_THEME_FILE: &str = "{\n  \"name\": \"ways\",\n  \"base\": \"dark\"\n}\n";

/// gen1's shipped hooks block, as settings.json held it before activation
/// stopped projecting `~/.claude/hooks/ways` and `~/.claude/bin`. Withdrawal
/// removes these entries, raw or quoted as gen1's merge wrote them, so a
/// target disabled while still in gen1 shape keeps no hook that runs a link
/// the withdrawal removes.
pub fn gen1_hooks() -> Value {
    serde_json::from_str(include_str!("gen1-hooks.json")).unwrap_or(Value::Object(Map::new()))
}
