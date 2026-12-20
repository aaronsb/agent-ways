// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The settings and link declarations for Claude Code.
//!
//! References:
//! - ADR-520 item 8, the Claude Code adapter owns these values.

use harness_api::activation::{Document, EventEntries, Format, HookEntries, Item, ItemKind, Owned, Source};
use serde_json::{Map, Value};
use std::path::Path;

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
/// This is the framework's operational baseline: the *core binaries*
/// agent-ways ships and needs the agent to invoke directly, plus `Edit(~/.claude/**)`.
/// It is deliberately **minimal** — adjacent or optional tooling (mermaid, the ADR
/// CLI, knowledge-graph / thinking-strategies MCP servers, etc.) is user-scoped and
/// owned by the operator (or a dotfiles config tool), not claimed here. Keeping this
/// set minimal is what lets a peer writer prove disjointness by set-subtraction.
///
/// `Edit(~/.claude/**)` covers the Write and NotebookEdit tools too (a single
/// `Edit(path)` rule governs all three per the Claude Code tools reference) and also
/// grants Read, so no separate `Write(~/.claude/**)` entry is needed — it was inert.
///
/// References:
/// - ADR-169: only the operational permissions belong to the framework.
pub const WAYS_PERMS: &[&str] = &[
    "Bash(ways:*)",
    "Bash(attend:*)",
    "Bash(attend-chat:*)",
    "Bash(way-embed:*)",
    "Edit(~/.claude/**)",
];

/// The framework-default secret-path `permissions.deny` baseline.
/// Set-unioned into `permissions.deny` unless `config.secret_path_deny` is false.
/// A hard block on the agent's file tools reaching credential material — narrow
/// and high-confidence (paths with essentially no legitimate agent read target).
/// `.env.example` / `.env.sample` are intentionally NOT denied. Bash-path access
/// is out of scope (see the ADR). No separate `Write(...)` entries: an
/// `Edit(path)` deny also governs the Write and NotebookEdit tools, so
/// `Edit(~/.ssh/**)` already blocks writes.
///
/// References:
/// - ADR-152: deny reads of known secret paths by default.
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
/// file, `themes/ways.json`, whose colours follow `theme.active`.
///
/// References:
/// - ADR-514: ways-theme writes the active custom theme.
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

/// The 1.x updater pulls settings.json before refreshing its binaries.
/// If that fails it still quotes the executable and writes these commands
/// verbatim (#1521). Keep that file runnable under 1.x. Only translate
/// leading executable paths in the shipped source, never live user hooks.
pub fn hook_templates(mut hooks: Value) -> Value {
    const APP: &str = "${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/";
    for entries in hooks.as_object_mut().into_iter().flat_map(|map| map.values_mut()) {
        for entry in entries.as_array_mut().into_iter().flatten() {
            for handler in entry.get_mut("hooks").and_then(Value::as_array_mut).into_iter().flatten() {
                let Some(Value::String(command)) = handler.get_mut("command") else { continue };
                let Some(path) = command.strip_prefix(APP) else { continue };
                if let Some(bin) = path.strip_prefix("bin/") {
                    *command = format!("{{bin}}/{bin}");
                } else if path.starts_with("hooks/") {
                    *command = format!("{{app}}/{path}");
                }
            }
        }
    }
    hooks
}

/// Link only directories present in this build of the app.
pub fn projected_trees(app: &Path) -> impl Iterator<Item = &'static str> + '_ {
    PROJECTED_TREES.iter().copied().filter(move |tree| app.join(tree).is_dir())
}

fn events(table: &Value) -> anyhow::Result<Vec<EventEntries>> {
    let table = table.as_object().ok_or_else(|| anyhow::anyhow!("expected a hooks object"))?;
    table.iter().map(|(event, entries)| {
        let entries = entries.as_array().ok_or_else(|| anyhow::anyhow!("expected an array for hooks.{event}"))?;
        Ok(EventEntries { event: event.clone(), entries: entries.clone() })
    }).collect()
}

/// The link and settings items for one target. The caller supplies the
/// shipped hooks as templates and decides whether the theme mod owns the
/// theme. Registration commands are separate items in the same plan.
pub fn file_items(app: &Path, home: &Path, hooks: &Value, deny_secrets: bool, claim_theme: bool) -> anyhow::Result<Vec<Item>> {
    let mut items: Vec<Item> = projected_trees(app).map(|tree| {
        ItemKind::Link { path: home.join(tree).display().to_string(), folder: tree.into() }.into()
    }).collect();
    let document = Document { path: home.join("settings.json").display().to_string(), format: Format::Json };
    items.push(ItemKind::HookEntries(HookEntries {
        document: document.clone(),
        pointer: "/hooks".into(),
        events: events(&hook_templates(hooks.clone()))?,
        earlier: events(&gen1_hooks())?,
        source: Some(Source { path: "settings.json".into(), pointer: "/hooks".into() }),
        handlers: "/hooks".into(),
        command: "command".into(),
        owned: vec![
            Owned::Exact("{bin}/ways".into()),
            Owned::Prefix("{app}/hooks/".into()),
            Owned::Contains(".claude/hooks/".into()),
            Owned::Contains(".claude/bin/".into()),
        ],
    }).into());
    for (pointer, entries) in [
        ("/permissions/allow", WAYS_PERMS),
        ("/permissions/deny", if deny_secrets { WAYS_DENY } else { &[] }),
    ] {
        items.push(ItemKind::StringSet {
            document: document.clone(),
            pointer: pointer.into(),
            values: entries.iter().map(|s| s.to_string()).collect(),
        }.into());
    }
    if claim_theme {
        items.push(ItemKind::Scalar {
            document,
            pointer: "/theme".into(),
            value: Value::String(WAYS_THEME.into()),
            only_ours: true,
        }.into());
    }
    Ok(items)
}
