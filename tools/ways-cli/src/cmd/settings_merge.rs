// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The `settings.json` three-way merge (ADR-142's shared-write seam).
//!
//! `settings.json` is owned by Claude Code; agent-ways co-owns only its
//! slices: the **hook entries** it ships, its **permission strings**, and the
//! **`theme`** key while the ways-theme mod is wanted (ADR-514), whose earlier
//! value it keeps and restores. Everything else (model, plugins, env,
//! credentials) is the user's and must survive untouched. This is the `kubectl apply` problem — multiple writers, one
//! declarative object, field-level ownership — solved the same way: a **three-way
//! merge** keyed on a persisted *last-applied base*.
//!
//! - **base** — the exact slices we wrote last time ([`Owned`], stored in
//!   `$XDG_STATE/agent-ways/settings-applied.json`).
//! - **ours** — the desired slices (hooks from the app's settings.json; the
//!   static permission set).
//! - **theirs** — the live `settings.json` as it is now.
//!
//! Per owned slice: `result = (theirs − base − ours) ++ ours`. Dropping `base`
//! removes entries we previously added and no longer want; dropping `ours`
//! dedupes a re-apply; keeping the rest preserves the user's own hooks/perms.
//!
//! The merge is **self-auditing**: after writing, [`stripped_user_view`] of the
//! new file must equal that of the backup — i.e. the user's portion is provably
//! unchanged under JSON `Value` (semantic) equality. The whole file is
//! re-serialized via `to_string_pretty`, so the bytes aren't necessarily
//! identical, but `preserve_order` keeps key order stable and the *meaning* of
//! every unmanaged field is held invariant. If it isn't, the write is reverted
//! from the backup — turning a botched merge into a loud failure, not silent
//! corruption.

use crate::cmd::hook_command::{path_key, HookPaths};
use anyhow::{bail, Context, Result};
use serde_json::{Map, Value};
use std::path::Path;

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

/// Whether the last-applied base at `base_path` holds the `theme` key, so a
/// give-back is ours to clean up after.
pub fn owns_theme(base_path: &Path) -> bool {
    base_path.exists() && read_json_or_empty(base_path).map(|v| Owned::from_value(&v).theme.is_some()).unwrap_or(false)
}

/// The app roots the last-applied base at `base_path` records the hooks as
/// rendered for: the installed app, or the checkout `ways manage repair
/// --source` named. None without a base.
pub fn recorded_roots(base_path: &Path) -> Vec<String> {
    if !base_path.exists() {
        return Vec::new();
    }
    read_json_or_empty(base_path).map(|v| Owned::from_value(&v).roots).unwrap_or_default()
}

/// Whether the settings file at `dest_settings` selects `custom:ways`.
pub fn selects_ways_theme(dest_settings: &Path) -> bool {
    read_json_or_empty(dest_settings).is_ok_and(|v| v.get("theme").and_then(Value::as_str) == Some(WAYS_THEME))
}

/// Whether a merge from `live` over these bases may move the `theme` key:
/// one of them owns it, or the live file selects `custom:ways`.
fn theme_may_move(live: &Value, bases: &[&Owned]) -> bool {
    bases.iter().any(|b| b.theme.is_some()) || live.get("theme").and_then(Value::as_str) == Some(WAYS_THEME)
}

/// `strip` with the `theme` key marked ours when the merge may move it, so
/// the self-audit leaves the key out of both views.
fn theme_stripped(mut strip: Owned, theme_moves: bool) -> Owned {
    if theme_moves {
        strip.theme = Some(WAYS_THEME.into());
    }
    strip
}

/// Saves `merged` at `base_path` when it differs from `base`, for a merge
/// that leaves settings.json as it was. A base not yet on disk is written
/// only when the theme record moved.
fn save_moved_base(base_path: &Path, base: &Owned, merged: &Owned) -> Result<()> {
    let theme_moved = (&merged.theme, &merged.prior_theme) != (&base.theme, &base.prior_theme);
    if !theme_moved && !(base_path.exists() && merged.to_value() != base.to_value()) {
        return Ok(());
    }
    if let Some(parent) = base_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    save_json(base_path, &merged.to_value())
}

/// The `theme` key's change from `live` to `merged`, as `from → to`, or none.
pub fn theme_change(live: &Value, merged: &Value) -> Option<String> {
    let (from, to) = (live.get("theme"), merged.get("theme"));
    let shown = |v: Option<&Value>| v.and_then(Value::as_str).map_or("unset".to_string(), |s| format!("\"{s}\""));
    (from != to).then(|| format!("settings.json theme: {} → {}", shown(from), shown(to)))
}

/// The slices agent-ways last applied — the merge base.
#[derive(Debug, Clone, Default)]
pub struct Owned {
    /// Hook entries we wrote, per event (`SessionStart`, `PreToolUse`, …).
    pub hooks: Map<String, Value>,
    /// `permissions.allow` strings we added.
    pub perms: Vec<String>,
    /// `permissions.deny` strings we added (ADR-152).
    pub deny: Vec<String>,
    /// The `theme` value we wrote, while we own the key.
    pub theme: Option<String>,
    /// The `theme` value the key held when we claimed it, restored when we
    /// give it back; none when the key was unset.
    pub prior_theme: Option<String>,
    /// The app roots the hooks were rendered for: the installed app, or the
    /// checkout `ways manage repair --source` named. A hook that runs
    /// `<root>/bin/ways` or a script under `<root>/hooks/` is ours, and
    /// withdrawal removes the shipped hooks rendered for each.
    pub roots: Vec<String>,
}

impl Owned {
    fn from_value(v: &Value) -> Owned {
        let hooks = v.get("hooks").and_then(|h| h.as_object()).cloned().unwrap_or_default();
        let str_vec = |key: &str| {
            v.get(key)
                .and_then(|p| p.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default()
        };
        let theme = v.get("theme").and_then(|t| t.as_str()).map(String::from);
        let prior_theme = v.get("prior_theme").and_then(|t| t.as_str()).map(String::from);
        Owned { hooks, perms: str_vec("perms"), deny: str_vec("deny"), theme, prior_theme, roots: str_vec("roots") }
    }

    fn to_value(&self) -> Value {
        serde_json::json!({
            "hooks": Value::Object(self.hooks.clone()),
            "perms": self.perms,
            "deny": self.deny,
            "theme": self.theme,
            "prior_theme": self.prior_theme,
            "roots": self.roots,
        })
    }
}

/// Result of a merge: the new settings document and the new base to persist.
pub struct Merged {
    pub settings: Value,
    pub base: Owned,
}

/// Three-way merge of our owned slices into `live`, given the desired hooks and
/// the prior base. `want_theme` says the ways-theme mod is wanted here. Pure:
/// no I/O, fully testable.
pub fn merge(
    live: &Value,
    desired_hooks: &Value,
    base: &Owned,
    deny_secrets: bool,
    want_theme: bool,
) -> Result<Merged> {
    merge_impl(live, desired_hooks, base, deny_secrets, want_theme, false)
}

/// The inverse merge (ADR-184 item 4). Hooks are removed by content: an entry
/// goes only when it is one in `shipped_hooks`, raw or quoted: what the app
/// ships, rendered for each root the hooks were rendered for, and gen1's,
/// so a user's hook that the ownership predicate would claim, or that an
/// over-recording base lists, survives. Permissions and deny entries go by the
/// base, which is the only record of what we added there. The result's base
/// is empty. Pure, like `merge`.
pub fn withdraw(live: &Value, shipped_hooks: &Value, base: &Owned) -> Result<Merged> {
    merge_impl(live, shipped_hooks, base, false, false, true)
}

fn merge_impl(
    live: &Value,
    desired_hooks: &Value,
    base: &Owned,
    deny_secrets: bool,
    want_theme: bool,
    withdrawing: bool,
) -> Result<Merged> {
    let mut out = live.as_object().cloned().unwrap_or_default();

    // --- hooks: per-event three-way ---
    let theirs_hooks = live.get("hooks").and_then(|h| h.as_object()).cloned().unwrap_or_default();
    let ours_hooks = desired_hooks.as_object().cloned().unwrap_or_default();

    let mut new_hooks: Map<String, Value> = Map::new();
    // Union of all event keys across theirs and ours, preserving a stable order:
    // their existing events first, then any new ones we introduce.
    let mut events: Vec<String> = theirs_hooks.keys().cloned().collect();
    for k in ours_hooks.keys() {
        if !events.contains(k) {
            events.push(k.clone());
        }
    }

    for event in &events {
        let theirs = theirs_hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let base_entries =
            base.hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let ours = ours_hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        // The form we actually write (command paths quoted, Windows-space safety).
        let ours_quoted: Vec<Value> = ours.iter().map(quote_entry_commands).collect();

        // User entries = theirs minus what we wrote last (base) minus what we're
        // about to write — matched in BOTH raw and quoted form. A settled install
        // stores our hooks quoted, so comparing only against raw `ours` fails to
        // recognize them: with an under-recording base (e.g. one whose hooks were
        // lost) we'd then duplicate every hook on re-apply and trip the self-audit.
        // NB: this byte-match assumes `quote_entry_commands` stays in lockstep with
        // the jq quoting the hook-install path applies (both quote the first token).
        // `entry_is_ours` is the base-independent backstop: it also drops a prior
        // entry of OURS whose command CHANGED (so it matches neither base nor the
        // new `ours`), which byte-matching alone would leave lingering.
        let mut merged: Vec<Value> = if withdrawing {
            // Withdrawal removes exactly what this version ships. The base and
            // the ownership predicate are not consulted: both can name a hook
            // the user wrote (a hook under .claude/hooks/, or a base seeded
            // before #502), and withdrawal must never drop one of those.
            theirs.into_iter().filter(|e| !ours.contains(e) && !ours_quoted.contains(e)).collect()
        } else {
            theirs
                .into_iter()
                .filter(|e| {
                    !base_entries.contains(e)
                        && !ours.contains(e)
                        && !ours_quoted.contains(e)
                        && !entry_is_ours(e, &base.roots)
                })
                .collect()
        };
        if !withdrawing {
            merged.extend(ours_quoted);
        }

        if !merged.is_empty() {
            new_hooks.insert(event.clone(), Value::Array(merged));
        }
    }

    // The base records exactly the (quoted) hook entries we contributed;
    // after a withdrawal, nothing.
    let mut base_hooks: Map<String, Value> = Map::new();
    if !withdrawing {
        for (event, ours) in &ours_hooks {
            if let Some(arr) = ours.as_array() {
                let quoted: Vec<Value> = arr.iter().map(quote_entry_commands).collect();
                base_hooks.insert(event.clone(), Value::Array(quoted));
            }
        }
    }

    if new_hooks.is_empty() {
        out.remove("hooks");
    } else {
        out.insert("hooks".into(), Value::Object(new_hooks));
    }

    // --- permissions.allow: set-union with removal of deprecated-ours ---
    let mut perms_obj = out
        .get("permissions")
        .and_then(|p| p.as_object())
        .cloned()
        .unwrap_or_default();
    let theirs_allow = perms_obj.get("allow").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let theirs_allow_strs: Vec<String> =
        theirs_allow.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    let ours_perms: Vec<String> =
        if withdrawing { Vec::new() } else { WAYS_PERMS.iter().map(|s| s.to_string()).collect() };

    // Keep their entries except ones we previously added and no longer want.
    let deprecated: Vec<String> =
        base.perms.iter().filter(|p| !ours_perms.contains(p)).cloned().collect();
    // Keep every entry of theirs except ones we added before and no longer
    // ship. An entry they already have that we also ship stays where it is,
    // in their order, so the user's view is unchanged; only the missing ones
    // are appended.
    let mut new_allow: Vec<Value> = theirs_allow
        .into_iter()
        .filter(|v| v.as_str().map(|s| !deprecated.iter().any(|d| d == s)).unwrap_or(true))
        .collect();
    for p in &ours_perms {
        if !new_allow.iter().any(|v| v.as_str() == Some(p.as_str())) {
            new_allow.push(Value::String(p.clone()));
        }
    }
    if withdrawing && new_allow.is_empty() {
        perms_obj.remove("allow");
    } else {
        perms_obj.insert("allow".into(), Value::Array(new_allow));
    }

    // --- permissions.deny: same set-union + deprecated-ours cleanup (ADR-152) ---
    // `ours_deny` is empty when the operator opts out (`secret_path_deny: false`),
    // so the opt-out flows through the ordinary deprecated-cleanup: entries we
    // added on a prior reconcile are dropped here, restoring the user's own deny.
    let theirs_deny = perms_obj.get("deny").and_then(|a| a.as_array()).cloned().unwrap_or_default();
    let theirs_deny_strs: Vec<String> =
        theirs_deny.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    let ours_deny: Vec<String> = if deny_secrets && !withdrawing {
        WAYS_DENY.iter().map(|s| s.to_string()).collect()
    } else {
        Vec::new()
    };
    let deprecated_deny: Vec<String> =
        base.deny.iter().filter(|p| !ours_deny.contains(p)).cloned().collect();
    let mut new_deny: Vec<Value> = theirs_deny
        .into_iter()
        .filter(|v| v.as_str().map(|s| !deprecated_deny.iter().any(|d| d == s)).unwrap_or(true))
        .collect();
    for d in &ours_deny {
        if !new_deny.iter().any(|v| v.as_str() == Some(d.as_str())) {
            new_deny.push(Value::String(d.clone()));
        }
    }
    if new_deny.is_empty() {
        perms_obj.remove("deny");
    } else {
        perms_obj.insert("deny".into(), Value::Array(new_deny));
    }

    if withdrawing && perms_obj.is_empty() {
        out.remove("permissions");
    } else {
        out.insert("permissions".into(), Value::Object(perms_obj));
    }

    // --- theme: one scalar, ours while the ways-theme mod is wanted ---
    // Wanting the mod claims the key, keeping what it held to give back. A
    // value set after the claim is the person's later choice: kept, and
    // neither claimed again nor replaced when the key is given back. A live
    // `custom:ways` is the mod's own theme, never a value to give back, so a
    // base lost while it was selected still gives the key up.
    let theirs_theme = live.get("theme").and_then(|t| t.as_str());
    let not_ours = |t: &str| t != WAYS_THEME;
    let changed_since = base.theme.is_some() && theirs_theme.is_some() && theirs_theme != base.theme.as_deref();
    let (theme, prior_theme) = match (want_theme && !withdrawing, &base.theme) {
        (true, None) => {
            out.insert("theme".into(), Value::String(WAYS_THEME.into()));
            (Some(WAYS_THEME.to_string()), theirs_theme.filter(|t| not_ours(t)).map(String::from))
        }
        (true, Some(_)) if !changed_since => {
            out.insert("theme".into(), Value::String(WAYS_THEME.into()));
            (Some(WAYS_THEME.to_string()), base.prior_theme.clone())
        }
        (true, Some(_)) => (base.theme.clone(), base.prior_theme.clone()),
        (false, Some(_)) if !changed_since => {
            match base.prior_theme.as_deref().filter(|p| not_ours(p)) {
                Some(p) => out.insert("theme".into(), Value::String(p.into())),
                None => out.remove("theme"),
            };
            (None, None)
        }
        (false, None) if theirs_theme == Some(WAYS_THEME) => {
            out.remove("theme");
            (None, None)
        }
        (false, _) => (None, None),
    };

    Ok(Merged {
        settings: Value::Object(out),
        // The base records what we added, so withdrawal removes only that:
        // an entry the user already had, unless a prior base claimed it, is
        // theirs and stays out of the record.
        base: Owned {
            hooks: base_hooks,
            perms: ours_perms
                .iter()
                .filter(|p| base.perms.contains(p) || !theirs_allow_strs.contains(p))
                .cloned()
                .collect(),
            deny: ours_deny
                .iter()
                .filter(|d| base.deny.contains(d) || !theirs_deny_strs.contains(d))
                .cloned()
                .collect(),
            theme,
            prior_theme,
            // The caller that renders the hooks names their root.
            roots: Vec::new(),
        },
    })
}

/// The user's portion of a settings doc: everything *except* the slices `base`
/// says we own. Two docs with equal user-views differ only in our fields — the
/// invariant the post-write check asserts.
pub fn stripped_user_view(settings: &Value, base: &Owned) -> Value {
    let mut obj = settings.as_object().cloned().unwrap_or_default();

    // Strip our hook entries per event.
    if let Some(hooks) = obj.get("hooks").and_then(|h| h.as_object()).cloned() {
        let mut user_hooks: Map<String, Value> = Map::new();
        for (event, entries) in &hooks {
            let ours = base.hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
            // Strip our entries by the recorded base AND by structural signature, so
            // a stale/under-recording base can't leave an old-form entry of ours in
            // the user view — which would make before/after asymmetric and trip a
            // spurious revert. See `entry_is_ours`.
            let kept: Vec<Value> = entries
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|e| !ours.contains(e) && !entry_is_ours(e, &base.roots))
                .collect();
            if !kept.is_empty() {
                user_hooks.insert(event.clone(), Value::Array(kept));
            }
        }
        if user_hooks.is_empty() {
            obj.remove("hooks");
        } else {
            obj.insert("hooks".into(), Value::Object(user_hooks));
        }
    }

    // Strip our perms from permissions.allow and our deny baseline from
    // permissions.deny — both are owned slices held invariant by the self-audit.
    if let Some(mut perms) = obj.get("permissions").and_then(|p| p.as_object()).cloned() {
        for (key, owned) in [("allow", &base.perms), ("deny", &base.deny)] {
            if let Some(entries) = perms.get(key).and_then(|a| a.as_array()).cloned() {
                let kept: Vec<Value> = entries
                    .into_iter()
                    .filter(|v| v.as_str().map(|s| !owned.iter().any(|p| p == s)).unwrap_or(true))
                    .collect();
                if kept.is_empty() {
                    perms.remove(key);
                } else {
                    perms.insert(key.into(), Value::Array(kept));
                }
            }
        }
        if perms.is_empty() {
            obj.remove("permissions");
        } else {
            obj.insert("permissions".into(), Value::Object(perms));
        }
    }

    // While we own the key, its value is ours to change: claiming it and
    // giving it back each move the person's view by design.
    if base.theme.is_some() {
        obj.remove("theme");
    }

    Value::Object(obj)
}

/// Union of two owned records. The self-audit strips our contribution from the
/// pre-write `live`; using `prior ∪ new` ensures an under-recording base still
/// strips everything we own (old deprecated entries *and* current ones), so a
/// base whose hooks were lost can't trigger a spurious revert.
fn union_owned(a: &Owned, b: &Owned) -> Owned {
    Owned {
        hooks: union_hooks(&[Value::Object(a.hooks.clone()), Value::Object(b.hooks.clone())]),
        perms: union_vec(&a.perms, &b.perms),
        deny: union_vec(&a.deny, &b.deny),
        theme: b.theme.clone().or_else(|| a.theme.clone()),
        prior_theme: b.prior_theme.clone().or_else(|| a.prior_theme.clone()),
        roots: union_vec(&a.roots, &b.roots),
    }
}

/// `a`, then each string of `b` it lacks.
fn union_vec(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = a.to_vec();
    for x in b {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

/// Quote the first whitespace-bearing command-path token so a `${HOME}` that
/// expands to a spaced Windows path stays one token. Mirrors the jq transform.
fn quote_entry_commands(entry: &Value) -> Value {
    let mut e = entry.clone();
    if let Some(hooks) = e.get_mut("hooks").and_then(|h| h.as_array_mut()) {
        for h in hooks.iter_mut() {
            if let Some(cmd) = h.get("command").and_then(|c| c.as_str()) {
                let quoted = quote_first_token(cmd);
                if let Some(obj) = h.as_object_mut() {
                    obj.insert("command".into(), Value::String(quoted));
                }
            }
        }
    }
    e
}

fn quote_first_token(cmd: &str) -> String {
    if cmd.starts_with('"') {
        return cmd.to_string();
    }
    match cmd.find(' ') {
        None => format!("\"{cmd}\""),
        Some(i) => format!("\"{}\"{}", &cmd[..i], &cmd[i..]),
    }
}

/// The hook entries in a live settings document that are structurally ours,
/// per event, for seeding a first-apply base. Events with none of ours are
/// omitted, so the base records exactly what the merge may replace.
fn seed_ours_from_live(live: &Value, roots: &[String]) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(hooks) = live.get("hooks").and_then(|h| h.as_object()) {
        for (event, entries) in hooks {
            let ours: Vec<Value> = entries
                .as_array()
                .map(|a| a.iter().filter(|e| entry_is_ours(e, roots)).cloned().collect())
                .unwrap_or_default();
            if !ours.is_empty() {
                out.insert(event.clone(), Value::Array(ours));
            }
        }
    }
    out
}

/// Every hook command in a settings.json `hooks` block.
fn commands_of(hooks: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for entries in hooks.as_object().into_iter().flat_map(|m| m.values()).filter_map(Value::as_array) {
        for h in entries.iter().filter_map(|e| e.get("hooks")).filter_map(Value::as_array).flatten() {
            if let Some(c) = h.get("command").and_then(Value::as_str) {
                out.push(c.to_string());
            }
        }
    }
    out
}

/// The executable of every hook command in `settings`, a leading `~`,
/// `$HOME` or `${HOME}` expanded to the home directory: the paths the hooks
/// run.
pub(crate) fn hook_executables(settings: &Value) -> Vec<std::path::PathBuf> {
    let home = ways_core::util::home_dir();
    let expand = |exe: String| {
        for var in ["${HOME}", "$HOME", "~"] {
            if let Some(rest) = exe.strip_prefix(var).filter(|r| r.is_empty() || r.starts_with('/')) {
                return home.join(rest.trim_start_matches('/'));
            }
        }
        std::path::PathBuf::from(exe)
    };
    commands_of(settings.get("hooks").unwrap_or(&Value::Null)).iter().map(|c| expand(exe_token(c))).collect()
}

/// The app roots other than the installed app that `live`'s hooks were
/// rendered for: each root for which a live command equals one of the
/// `templates` rendered for it. A guess, used only with no merge base on
/// disk and only to match entries exactly ([`base_for`],
/// [`withdraw_from_files`]): a base lost after `ways manage repair --source
/// <checkout>` is seeded with the checkout's hooks this way, so the next
/// merge replaces them rather than adding the app's beside them. A guessed
/// root never widens [`command_is_ours`], so a user's own hook that runs
/// the guessed root's `bin/ways` with other arguments stays the user's.
fn rendered_roots(live: &Value, templates: &Value) -> Vec<String> {
    let shipped = commands_of(templates);
    let installed = crate::paths::data_root();
    let mut out: Vec<String> = Vec::new();
    for cmd in commands_of(live.get("hooks").unwrap_or(&Value::Null)) {
        let exe = exe_token(&cmd);
        for t in &shipped {
            let Some(root) = root_for(t, &exe) else { continue };
            let r = Path::new(&root);
            if HookPaths::of_app(r).render(t) == cmd && r != installed && !out.contains(&root) {
                out.push(root);
            }
        }
    }
    out
}

/// The root `template` names if its executable rendered to `exe`: `exe`
/// less the template's path after `{app}`, or after `{bin}` with `/bin`.
fn root_for(template: &str, exe: &str) -> Option<String> {
    let (tail, under_bin) = match template.strip_prefix("{bin}") {
        Some(rest) => (rest, true),
        None => (template.strip_prefix("{app}")?, false),
    };
    let tail = tail.split(char::is_whitespace).next().unwrap_or(tail);
    let suffix = if under_bin { format!("/bin{tail}") } else { tail.to_string() };
    path_key(exe).strip_suffix(&suffix).filter(|r| !r.is_empty()).map(String::from)
}

/// True if a hook *command*'s executable is one agent-ways ships: the app's
/// `bin/ways` or a script under the app's `hooks/`, for the installed app
/// ([`crate::paths::data_root`]) or a recorded root (`roots`, a checkout
/// `ways manage repair --source` named), or gen1's projection, a
/// `.claude/hooks/…` script or a `.claude/bin/…` CLI. Recognising gen1's lets
/// the first merge on a gen1 host replace its hooks rather than run them
/// beside the new ones. Any other path under the app, such as the operator's
/// own `"<app>/bin/attend" notify`, is the operator's. Only the **first
/// (exe) token** is examined (quote-aware), so a user hook that merely passes
/// such a path as an *argument* — e.g.
/// `tail -f ${HOME}/.claude/hooks/ways/x.log` — is NOT mistaken for ours. That
/// distinction is load-bearing: misclassifying a user hook would silently drop
/// it (the self-audit strips it symmetrically, so no revert catches it).
///
/// Both sides compare in [`path_key`]'s form, so a Windows path matches
/// whatever its separators and the case of its drive letter. The
/// shipped-hooks guard test (`shipped_hooks_are_all_recognized_as_ours`)
/// fails loudly if a shipped command ever falls outside this predicate.
fn command_is_ours(cmd: &str, roots: &[String]) -> bool {
    let exe = path_key(&exe_token(cmd));
    let installed = crate::paths::data_root().to_string_lossy().into_owned();
    let runs = |app: &str| {
        let app = path_key(app);
        let app = app.trim_end_matches('/');
        exe == format!("{app}/bin/ways") || exe.starts_with(&format!("{app}/hooks/"))
    };
    std::iter::once(installed.as_str()).chain(roots.iter().map(String::as_str)).any(runs)
        || exe.contains(".claude/hooks/")
        || exe.contains(".claude/bin/")
}

/// The executable token of a hook command: the leading `"`-quoted span when the
/// command is quoted (the form the merge writes, e.g.
/// `"/home/u/.local/share/agent-ways/bin/ways" hook prompt`), read as a shell
/// reads double quotes, else the run up to the first whitespace. Mirrors the
/// tokenization `quote_first_token` and
/// [`HookPaths::render`](crate::cmd::hook_command::HookPaths::render) produce.
fn exe_token(cmd: &str) -> String {
    if let Some(rest) = cmd.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                // A backslash escapes only these inside double quotes; before
                // anything else, a Windows separator among them, it is literal.
                '\\' if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => out.extend(chars.next()),
                c => out.push(c),
            }
        }
        out
    } else {
        cmd.split_whitespace().next().unwrap_or(cmd).to_string()
    }
}

/// True if a hook *entry* is one agent-ways ships: it runs at least one command
/// and **every** command is ours ([`command_is_ours`], with `roots` the
/// recorded app roots).
///
/// This makes hook ownership *self-identifying* — the merge and self-audit can
/// recognize our entries structurally, independent of the persisted base. That
/// matters because the base is only rewritten after a non-no-op apply (the
/// idempotent early-return skips it), so a long run of converged reconciles
/// leaves it stale (e.g. `hooks: {}`). The first update that *changes* a hook
/// then can't attribute the prior (old-command) entry to us via the base, and
/// the self-audit would false-positive "unmanaged field changed" and revert —
/// blocking exactly the updates that ship new hooks. Byte-matching against the
/// base still runs first; this is the base-independent backstop.
///
/// Trade-off: a user hook placed under `.claude/hooks/` or the app's
/// `hooks/` (contrary to the ways model, which extends via `ways/` fragments —
/// not hand-edited settings.json) would be treated as ours. Accepted and
/// documented.
pub(crate) fn entry_is_ours(entry: &Value, roots: &[String]) -> bool {
    match entry.get("hooks").and_then(|h| h.as_array()) {
        Some(cmds) if !cmds.is_empty() => cmds.iter().all(|h| {
            h.get("command").and_then(|c| c.as_str()).is_some_and(|c| command_is_ours(c, roots))
        }),
        _ => false,
    }
}

/// The merge base for a live settings doc. With a last-applied record, that
/// record. Without one, the first apply: seed from the live entries that are
/// structurally ours (`entry_is_ours`, for the installed app and gen1), so a
/// pre-existing agent-ways install is replaced rather than duplicated, and a
/// user's own hooks are never claimed. A live entry equal to one rendered
/// for a root the live hooks were rendered for ([`rendered_roots`] against
/// `templates`, the app's unrendered hooks block) is seeded too, matched
/// exactly; the seed records no roots, so a guessed root claims nothing by
/// shape. Deny seeds empty: agent-ways wrote no `permissions.deny` entries
/// before its secret-path deny baseline, so a matching entry there is the
/// user's.
///
/// References:
/// - ADR-152: the secret-path deny baseline agent-ways writes.
pub fn base_for(live: &Value, base_path: &Path, templates: &Value) -> Result<Owned> {
    if base_path.exists() {
        return Ok(read_json_or_empty(base_path).map(|v| Owned::from_value(&v)).unwrap_or_default());
    }
    // Permissions seed empty, like deny: a `Bash(ways:*)` already in the
    // file may be the user's own, and a seed that claimed it would let a
    // withdrawal remove it. The merge dedups against the constants anyway,
    // so nothing is duplicated; what is lost is only the cleanup of an entry
    // a legacy install added that a later version stops shipping.
    let rendered = root_hooks(templates, &rendered_roots(live, templates));
    let mut matched: Map<String, Value> = Map::new();
    for (event, entries) in live.get("hooks").and_then(|h| h.as_object()).into_iter().flatten() {
        let shipped = rendered.get(event).and_then(Value::as_array).cloned().unwrap_or_default();
        let shipped_quoted: Vec<Value> = shipped.iter().map(quote_entry_commands).collect();
        let exact: Vec<Value> =
            entries.as_array().into_iter().flatten().filter(|e| shipped.contains(e) || shipped_quoted.contains(e)).cloned().collect();
        if !exact.is_empty() {
            matched.insert(event.clone(), Value::Array(exact));
        }
    }
    let seed = Value::Object(seed_ours_from_live(live, &[]));
    Ok(Owned { hooks: union_hooks(&[seed, Value::Object(matched)]), ..Owned::default() })
}

/// A merge or a withdrawal computed in memory: the live settings, the base
/// it ran with, the hooks it wrote or removed, and its result.
pub struct Prepared {
    pub live: Value,
    pub base: Owned,
    pub hooks: Value,
    pub merged: Merged,
}

/// The merge [`apply_to_files`] writes, computed without writing: `paths`
/// renders the hooks of `source_settings` for `dest_settings`, against the
/// base at `base_path`. The result's base records the app it rendered for.
pub fn prepare_merge(source_settings: &Path, paths: &HookPaths, dest_settings: &Path, base_path: &Path, want_theme: bool) -> Result<Prepared> {
    let templates = shipped_templates(source_settings)?;
    let hooks = paths.render_hooks(&templates);
    let live: Value = read_json_or_empty(dest_settings)?;
    let base = base_for(&live, base_path, &templates)?;
    let mut merged = merge(&live, &hooks, &base, crate::config::global().secret_path_deny, want_theme)?;
    merged.base.roots = vec![paths.app.to_string_lossy().into_owned()];
    Ok(Prepared { live, base, hooks, merged })
}

/// The withdrawal [`withdraw_from_files`] writes, computed without writing.
/// With no base on disk the ownership predicate decides what is ours, as on
/// a first apply, and the shipped hooks rendered for each root the live
/// hooks were rendered for go too. `hooks` holds every entry it removes.
pub fn prepare_withdrawal(source_settings: &Path, paths: &HookPaths, dest_settings: &Path, base_path: &Path) -> Result<Prepared> {
    let templates = shipped_templates(source_settings)?;
    let live: Value = read_json_or_empty(dest_settings)?;
    let base = base_for(&live, base_path, &templates)?;
    let guessed = if base_path.exists() { Vec::new() } else { rendered_roots(&live, &templates) };
    let hooks = withdrawn_hooks(&templates, paths, &union_vec(&base.roots, &guessed));
    let merged = withdraw(&live, &hooks, &base)?;
    Ok(Prepared { live, base, hooks, merged })
}

/// Apply the merge to the live files: back up, merge, atomic-write, persist the
/// base, and verify the user's portion is unchanged (reverting if not).
///
/// `source_settings` is the app's settings.json (for the desired hooks), whose
/// commands `paths` renders. `dest_settings` is the live `~/.claude/settings.json`.
/// `base_path` is the persisted last-applied record. `want_theme` says the
/// ways-theme mod is wanted in this target. Returns a one-line summary.
pub fn apply_to_files(
    source_settings: &Path,
    paths: &HookPaths,
    dest_settings: &Path,
    base_path: &Path,
    want_theme: bool,
) -> Result<String> {
    let Prepared { live, base, merged, .. } = prepare_merge(source_settings, paths, dest_settings, base_path, want_theme)?;

    // Idempotent: if nothing changed, don't churn the file or a backup. The
    // base can still move: a give-back of a theme the person replaced, or a
    // claim recorded over a live `custom:ways`.
    if merged.settings == live {
        save_moved_base(base_path, &base, &merged.base)?;
        return Ok("settings.json already up to date".into());
    }

    // Back up the live file before writing.
    let backup = dest_settings.with_extension("json.bak");
    if dest_settings.exists() {
        std::fs::copy(dest_settings, &backup)
            .with_context(|| format!("backing up {}", dest_settings.display()))?;
    }

    // Atomic write (temp + rename) so a crash never leaves a half-written file.
    save_json(dest_settings, &merged.settings)?;

    // Self-audit: the user's view must be identical before and after. Strip OUR
    // contribution from both sides — but from `live` use the union of the prior
    // base and the new base. A base that under-records what we own (e.g. one whose
    // hooks were lost) would otherwise leave our entries in the pre-write view,
    // which `after` correctly drops — a false "unmanaged field changed" revert.
    let after: Value = read_json_or_empty(dest_settings)?;
    let theme_moves = theme_may_move(&live, &[&base, &merged.base]);
    let user_before = stripped_user_view(&live, &theme_stripped(union_owned(&base, &merged.base), theme_moves));
    let user_after = stripped_user_view(&after, &theme_stripped(merged.base.clone(), theme_moves));
    if user_before != user_after {
        // Revert and fail loud — we must never corrupt the user's settings.
        if backup.exists() {
            std::fs::copy(&backup, dest_settings).ok();
        }
        bail!(
            "settings merge changed unmanaged fields — reverted from {}. \
             This is a bug in the merge; the backup is your settings as they were.",
            backup.display()
        );
    }

    // Persist the new base only after a verified write.
    if let Some(parent) = base_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    save_json(base_path, &merged.base.to_value())?;

    Ok(format!(
        "merged settings.json (hooks + {} ways permissions); backup at {}",
        WAYS_PERMS.len(),
        backup.display()
    ))
}

/// Withdraw our slices from a live settings file (ADR-184 item 4): the inverse
/// of `apply_to_files`, with the same backup, atomic write, and self-audit,
/// writing what [`prepare_withdrawal`] computes. Leaves an empty base behind
/// so a later enable starts clean.
pub fn withdraw_from_files(source_settings: &Path, paths: &HookPaths, dest_settings: &Path, base_path: &Path) -> Result<String> {
    let Prepared { live, base, hooks: shipped_hooks, merged } = prepare_withdrawal(source_settings, paths, dest_settings, base_path)?;
    if merged.settings == live {
        save_moved_base(base_path, &base, &merged.base)?;
        return Ok("settings.json holds nothing of ours".into());
    }

    let backup = dest_settings.with_extension("json.bak");
    if dest_settings.exists() {
        std::fs::copy(dest_settings, &backup)
            .with_context(|| format!("backing up {}", dest_settings.display()))?;
    }
    save_json(dest_settings, &merged.settings)?;

    // Self-audit with the notion of ours that withdrawal used: the shipped
    // hooks (raw and quoted) on both sides, the base's permissions on the
    // before side only, since the after side has none. The base's hook list
    // is not the strip set here: an entry it over-records is the user's and
    // was kept on purpose.
    let mut shipped_strip: Map<String, Value> = Map::new();
    if let Some(m) = shipped_hooks.as_object() {
        for (event, arr) in m {
            if let Some(a) = arr.as_array() {
                let mut both: Vec<Value> = a.clone();
                both.extend(a.iter().map(quote_entry_commands));
                shipped_strip.insert(event.clone(), Value::Array(both));
            }
        }
    }
    let after: Value = read_json_or_empty(dest_settings)?;
    let theme_moves = theme_may_move(&live, &[&base]);
    let before_strip = theme_stripped(
        Owned { hooks: shipped_strip.clone(), perms: base.perms.clone(), deny: base.deny.clone(), roots: base.roots.clone(), ..Owned::default() },
        theme_moves,
    );
    let after_strip = theme_stripped(Owned { hooks: shipped_strip, roots: base.roots.clone(), ..Owned::default() }, theme_moves);
    let user_before = stripped_user_view(&live, &before_strip);
    let user_after = stripped_user_view(&after, &after_strip);
    if user_before != user_after {
        if backup.exists() {
            std::fs::copy(&backup, dest_settings).ok();
        }
        bail!(
            "settings withdrawal changed unmanaged fields — reverted from {}. \
             This is a bug in the merge; the backup is your settings as they were.",
            backup.display()
        );
    }

    if let Some(parent) = base_path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    save_json(base_path, &merged.base.to_value())?;
    let survivors = surviving_ours_not_shipped(&after, &shipped_hooks, &base.roots);
    let note = if survivors.is_empty() {
        String::new()
    } else {
        format!(
            "; left in place, ours by shape but not shipped by this version (edited by hand, or from another version): {}",
            survivors.join(", ")
        )
    };
    Ok(format!("withdrew our hooks and permissions from settings.json; backup at {}{note}", backup.display()))
}

/// Hook commands that survived a withdrawal and read as ours by shape yet are
/// not what this version ships: a shipped hook edited by hand, or a hook from
/// a version installed and then upgraded without a reconcile. Named so the
/// operator can see what now points at a removed path.
pub fn surviving_ours_not_shipped(after: &Value, shipped_hooks: &Value, roots: &[String]) -> Vec<String> {
    let empty = Map::new();
    let hooks = after.get("hooks").and_then(|h| h.as_object()).unwrap_or(&empty);
    let shipped = shipped_hooks.as_object().unwrap_or(&empty);
    let mut out = Vec::new();
    for (event, entries) in hooks {
        let ours = shipped.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let ours_quoted: Vec<Value> = ours.iter().map(quote_entry_commands).collect();
        for e in entries.as_array().cloned().unwrap_or_default() {
            if entry_is_ours(&e, roots) && !ours.contains(&e) && !ours_quoted.contains(&e) {
                let cmds: Vec<&str> = e
                    .get("hooks")
                    .and_then(|h| h.as_array())
                    .map(|a| a.iter().filter_map(|h| h.get("command").and_then(|c| c.as_str())).collect())
                    .unwrap_or_default();
                out.push(format!("{event}: {}", cmds.join(" && ")));
            }
        }
    }
    out
}

/// The hooks block the app's settings.json ships, its commands templates
/// that [`HookPaths::render_hooks`] renders into what the merge writes.
pub fn shipped_templates(source_settings: &Path) -> Result<Value> {
    let shipped = read_json_or_empty(source_settings)?;
    Ok(shipped.get("hooks").cloned().unwrap_or(Value::Object(Map::new())))
}

/// gen1's shipped hooks block, as settings.json held it before activation
/// stopped projecting `~/.claude/hooks/ways` and `~/.claude/bin`. Withdrawal
/// removes these entries, raw or quoted as gen1's merge wrote them, so a
/// target disabled while still in gen1 shape keeps no hook that runs a link
/// the withdrawal removes.
fn gen1_hooks() -> Value {
    serde_json::from_str(include_str!("gen1-hooks.json")).unwrap_or(Value::Object(Map::new()))
}

/// Every hook entry withdrawal removes: the shipped `templates` rendered for
/// `paths` and for each of `roots` ([`root_hooks`]), and gen1's shipped
/// hooks.
fn withdrawn_hooks(templates: &Value, paths: &HookPaths, roots: &[String]) -> Value {
    let roots = Value::Object(root_hooks(templates, roots));
    Value::Object(union_hooks(&[paths.render_hooks(templates), roots, gen1_hooks()]))
}

/// The hooks rendered for each of `roots`: the shipped `templates`, and the
/// root's own shipped hooks when it has a settings.json.
fn root_hooks(templates: &Value, roots: &[String]) -> Map<String, Value> {
    let mut sets = Vec::new();
    for root in roots {
        let rendered = HookPaths::of_app(Path::new(root));
        sets.push(rendered.render_hooks(templates));
        if let Ok(own) = shipped_templates(&Path::new(root).join("settings.json")) {
            sets.push(rendered.render_hooks(&own));
        }
    }
    union_hooks(&sets)
}

/// The hooks blocks in `sets` as one, each entry once per event.
fn union_hooks(sets: &[Value]) -> Map<String, Value> {
    let mut out: Map<String, Value> = Map::new();
    for set in sets {
        for (event, entries) in set.as_object().into_iter().flatten() {
            let slot = out.entry(event.clone()).or_insert_with(|| Value::Array(Vec::new()));
            let arr = slot.as_array_mut().expect("an array was inserted");
            for e in entries.as_array().into_iter().flatten() {
                if !arr.contains(e) {
                    arr.push(e.clone());
                }
            }
        }
    }
    out
}

pub(crate) fn read_json_or_empty(p: &Path) -> Result<Value> {
    match std::fs::read_to_string(p) {
        Ok(s) if s.trim().is_empty() => Ok(Value::Object(Map::new())),
        Ok(s) => serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display())),
        Err(_) => Ok(Value::Object(Map::new())),
    }
}

/// Write `v` as pretty JSON to `p` through the shared atomic writer. A `p`
/// that is a symlink (a dotfiles-managed settings.json) is followed, so the
/// link stays a link and the file it names is replaced.
pub(crate) fn save_json(p: &Path, v: &Value) -> Result<()> {
    let body = serde_json::to_string_pretty(v)?;
    let target = agent_settings::writer::resolve(p);
    agent_settings::writer::write_atomic(&target, body).with_context(|| format!("writing {}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The installed app's hook paths, as production renders with.
    fn hp() -> HookPaths {
        HookPaths::installed()
    }

    /// The old writer renamed its temp file over the path itself, so a
    /// settings.json that was a link into a dotfiles checkout became a plain
    /// file and the checkout stopped seeing the change.
    #[cfg(unix)]
    #[test]
    fn save_json_follows_a_linked_settings_file() {
        let d = std::env::temp_dir().join(format!("ways-save-json-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let real = d.join("dotfiles-settings.json");
        std::fs::write(&real, "{}").unwrap();
        let link = d.join("settings.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save_json(&link, &json!({"a": 1})).unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "link kept");
        let back: Value = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert_eq!(back, json!({"a": 1}));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn ours_hooks() -> Value {
        json!({
            "SessionStart": [
                { "matcher": "startup", "hooks": [ { "type": "command", "command": "${HOME}/.claude/hooks/ways/check-setup.sh" } ] }
            ]
        })
    }

    #[test]
    fn fresh_merge_adds_hooks_and_perms() {
        let live = json!({});
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        assert!(m.settings["hooks"]["SessionStart"].is_array());
        let allow = m.settings["permissions"]["allow"].as_array().unwrap();
        assert_eq!(allow.len(), WAYS_PERMS.len());
        assert!(allow.iter().any(|v| v == "Bash(ways:*)"));
    }

    #[test]
    fn merge_is_idempotent() {
        let live = json!({});
        let m1 = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        // Second apply, with the first run's base and its output as the live file.
        let m2 = merge(&m1.settings, &ours_hooks(), &m1.base, false, false).unwrap();
        assert_eq!(m1.settings, m2.settings, "merge must be idempotent");
    }

    #[test]
    fn preserves_unrelated_user_keys() {
        let live = json!({ "model": "opus", "theme": "dark", "permissions": { "deny": ["Bash(rm:*)"] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        assert_eq!(m.settings["model"], "opus");
        assert_eq!(m.settings["theme"], "dark");
        // permissions.deny (user's) survives alongside our allow additions.
        assert_eq!(m.settings["permissions"]["deny"][0], "Bash(rm:*)");
    }

    #[test]
    fn strips_previously_owned_redundant_write_perm() {
        // Migration path (ADR-169): a prior reconcile wrote the old baseline, which
        // included the now-removed redundant `Write(~/.claude/**)` (Edit already
        // covers Write). Its base records that entry and the live file still carries
        // it. On the next reconcile — ours no longer includes it — it must be cleaned
        // up as a deprecated-ours entry, while the user's own allow survives.
        let live = json!({
            "permissions": { "allow": ["Bash(npm:*)", "Edit(~/.claude/**)", "Write(~/.claude/**)"] }
        });
        let base = Owned {
            perms: WAYS_PERMS
                .iter()
                .map(|s| s.to_string())
                .chain(std::iter::once("Write(~/.claude/**)".to_string()))
                .collect(),
            ..Owned::default()
        };
        let m = merge(&live, &ours_hooks(), &base, false, false).unwrap();
        let allow: Vec<String> = m.settings["permissions"]["allow"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v.as_str().map(String::from))
            .collect();
        assert!(!allow.iter().any(|p| p == "Write(~/.claude/**)"), "deprecated Write must be removed: {allow:?}");
        assert!(allow.iter().any(|p| p == "Bash(npm:*)"), "user perm must survive");
        assert!(allow.iter().any(|p| p == "Edit(~/.claude/**)"), "current ours present");
        assert!(!m.base.perms.iter().any(|p| p == "Write(~/.claude/**)"), "new base drops it");
    }

    fn deny_list(settings: &Value) -> Vec<String> {
        settings["permissions"]["deny"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn deny_baseline_added_when_enabled() {
        let m = merge(&json!({}), &ours_hooks(), &Owned::default(), true, false).unwrap();
        let deny = deny_list(&m.settings);
        for want in WAYS_DENY {
            assert!(deny.iter().any(|d| d == want), "missing deny entry {want}");
        }
        assert_eq!(m.base.deny.len(), WAYS_DENY.len(), "base records owned deny");
    }

    #[test]
    fn deny_baseline_absent_when_opted_out() {
        // Opted out + no user deny → no `deny` key written at all.
        let m = merge(&json!({}), &ours_hooks(), &Owned::default(), false, false).unwrap();
        assert!(m.settings["permissions"].get("deny").is_none());
        assert!(m.base.deny.is_empty());
    }

    #[test]
    fn deny_preserves_user_deny_entries() {
        let live = json!({ "permissions": { "deny": ["Bash(rm:*)"] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), true, false).unwrap();
        let deny = deny_list(&m.settings);
        assert!(deny.iter().any(|d| d == "Bash(rm:*)"), "user deny must survive");
        assert!(deny.iter().any(|d| d == "Read(~/.ssh/**)"), "ours added alongside");
    }

    #[test]
    fn strips_previously_owned_redundant_ssh_write_deny() {
        // Deny-side sibling of `strips_previously_owned_redundant_write_perm`: a
        // prior reconcile recorded the old WAYS_DENY (which included the now-removed
        // redundant `Write(~/.ssh/**)`; Edit already covers Write). On the next
        // reconcile it must be cleaned up as deprecated-ours, while the user's own
        // deny and the retained Read/Edit(~/.ssh/**) survive.
        let live = json!({
            "permissions": { "deny": ["Bash(rm:*)", "Read(~/.ssh/**)", "Edit(~/.ssh/**)", "Write(~/.ssh/**)"] }
        });
        let base = Owned {
            deny: WAYS_DENY
                .iter()
                .map(|s| s.to_string())
                .chain(std::iter::once("Write(~/.ssh/**)".to_string()))
                .collect(),
            ..Owned::default()
        };
        let m = merge(&live, &ours_hooks(), &base, true, false).unwrap();
        let deny = deny_list(&m.settings);
        assert!(!deny.iter().any(|d| d == "Write(~/.ssh/**)"), "deprecated ssh Write must be removed: {deny:?}");
        assert!(deny.iter().any(|d| d == "Bash(rm:*)"), "user deny must survive");
        assert!(deny.iter().any(|d| d == "Read(~/.ssh/**)"), "Read deny retained");
        assert!(deny.iter().any(|d| d == "Edit(~/.ssh/**)"), "Edit deny retained");
        assert!(!m.base.deny.iter().any(|d| d == "Write(~/.ssh/**)"), "new base drops it");
    }

    #[test]
    fn opt_out_removes_previously_owned_deny_keeps_user() {
        // A settled install: our baseline is present and recorded in the base.
        let enabled = merge(&json!({ "permissions": { "deny": ["Bash(rm:*)"] } }), &ours_hooks(), &Owned::default(), true, false).unwrap();
        // Now the operator opts out — our owned deny must vanish, the user's stays.
        let opted = merge(&enabled.settings, &ours_hooks(), &enabled.base, false, false).unwrap();
        let deny = deny_list(&opted.settings);
        assert_eq!(deny, vec!["Bash(rm:*)"], "only the user's own deny remains");
        assert!(opted.base.deny.is_empty());
    }

    #[test]
    fn opt_out_first_reconcile_keeps_user_deny_matching_baseline() {
        // Regression (PR #264 review, HIGH): on first reconcile (no base → the
        // seed's deny is EMPTY) with the baseline opted out, a user's own deny that
        // textually matches a WAYS_DENY pattern must NOT be stripped. Seeding the
        // base with WAYS_DENY instead of empty deleted it silently AND passed the
        // self-audit. Owned::default() here stands in for the empty-deny seed.
        let live = json!({ "permissions": { "deny": ["Read(~/.ssh/**)"] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        assert_eq!(
            deny_list(&m.settings),
            vec!["Read(~/.ssh/**)"],
            "a user's own deny matching the baseline survives when opted out"
        );
        // And the self-audit must agree the user's view is unchanged.
        assert_eq!(
            stripped_user_view(&live, &union_owned(&Owned::default(), &m.base)),
            stripped_user_view(&m.settings, &m.base),
        );
    }

    #[test]
    fn deny_is_idempotent() {
        let m1 = merge(&json!({}), &ours_hooks(), &Owned::default(), true, false).unwrap();
        let m2 = merge(&m1.settings, &ours_hooks(), &m1.base, true, false).unwrap();
        assert_eq!(m1.settings, m2.settings, "re-applying the deny baseline is stable");
    }

    #[test]
    fn user_view_invariant_holds_with_deny() {
        // The self-audit: stripping our owned slices from before/after must match.
        let live = json!({ "model": "opus", "permissions": { "deny": ["Bash(rm:*)"] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), true, false).unwrap();
        assert_eq!(
            stripped_user_view(&live, &Owned::default()),
            stripped_user_view(&m.settings, &m.base),
            "the user's portion is provably unchanged under the deny baseline"
        );
    }

    #[test]
    fn preserves_user_authored_hooks() {
        // The key three-way property: a user's own hook entry is NOT clobbered.
        let user_hook = json!({ "matcher": "startup", "hooks": [ { "type": "command", "command": "/usr/local/bin/my-thing" } ] });
        let live = json!({ "hooks": { "SessionStart": [ user_hook.clone() ] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        let entries = m.settings["hooks"]["SessionStart"].as_array().unwrap();
        assert!(entries.contains(&user_hook), "user hook must survive the merge");
        assert!(entries.len() >= 2, "both user and our hook present");
    }

    #[test]
    fn removes_our_deprecated_hooks_but_keeps_user() {
        // base says we previously wrote an old hook; ours no longer has it.
        let old = json!({ "matcher": "startup", "hooks": [ { "type": "command", "command": "${HOME}/.claude/hooks/ways/OLD.sh" } ] });
        let user_hook = json!({ "matcher": "stop", "hooks": [ { "type": "command", "command": "/usr/local/bin/mine" } ] });
        let live = json!({ "hooks": { "SessionStart": [ old.clone() ], "Stop": [ user_hook.clone() ] } });
        let mut base = Owned::default();
        base.hooks.insert("SessionStart".into(), json!([ old.clone() ]));

        let m = merge(&live, &ours_hooks(), &base, false, false).unwrap();
        let ss = m.settings["hooks"]["SessionStart"].as_array().unwrap();
        assert!(!ss.contains(&old), "our deprecated hook must be removed");
        // User's unrelated hook on another event is untouched.
        assert_eq!(m.settings["hooks"]["Stop"][0], user_hook);
    }

    #[test]
    fn user_view_invariant_holds_across_merge() {
        let live = json!({
            "model": "opus",
            "hooks": { "SessionStart": [ { "matcher": "startup", "hooks": [ { "type": "command", "command": "/u/mine" } ] } ] },
            "permissions": { "allow": ["Bash(git:*)"], "deny": ["Bash(rm:*)"] }
        });
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        // Stripping our slices from before and after must yield identical user views.
        let before = stripped_user_view(&live, &Owned::default());
        let after = stripped_user_view(&m.settings, &m.base);
        assert_eq!(before, after, "user portion must be preserved exactly");
    }

    #[test]
    fn quote_first_token_quotes_the_exe_path() {
        // Real inputs carry a LITERAL ${HOME} (no space until the shell expands
        // it), so quoting up to the first space wraps exactly the exe path —
        // keeping a later-expanded "C:\Users\John Doe\..." a single token.
        assert_eq!(
            quote_first_token("${HOME}/.claude/bin/ways corpus --quiet"),
            "\"${HOME}/.claude/bin/ways\" corpus --quiet"
        );
        // No args → the whole command is the exe path.
        assert_eq!(
            quote_first_token("${HOME}/.claude/hooks/ways/check-setup.sh"),
            "\"${HOME}/.claude/hooks/ways/check-setup.sh\""
        );
        // Already quoted → untouched (idempotent).
        assert_eq!(quote_first_token("\"already\" quoted"), "\"already\" quoted");
    }

    #[test]
    fn first_apply_seed_claims_only_our_hooks_and_keeps_the_users() {
        // A fresh 1.0 install into an existing ~/.claude: the user already has
        // hooks of their own, there is no last-applied base, and one stale
        // agent-ways hook is present from an earlier layout. The seed must claim
        // the stale ours (so it is replaced, not duplicated) and nothing else.
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ways-setmerge-seed-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("settings.json");
        let source = dir.join("source.json");
        let base = dir.join("base.json"); // does NOT exist: first apply

        let user_prompt = json!({ "matcher": "", "hooks": [ { "type": "command", "command": "bash ~/.claude/scripts/my-init.sh" } ] });
        let user_stop = json!({ "hooks": [ { "type": "command", "command": "python3 /opt/tools/usage_log.py", "timeout": 5 } ] });
        std::fs::write(&dest, serde_json::to_string(&json!({
            "model": "opus",
            "hooks": {
                "UserPromptSubmit": [ user_prompt.clone() ],
                "SessionStart": [
                    { "matcher": "startup", "hooks": [ { "type": "command", "command": "${HOME}/.claude/hooks/ways/OLD-check.sh" } ] },
                    user_stop.clone()
                ],
                "Stop": [ user_stop.clone() ]
            }
        })).unwrap()).unwrap();
        std::fs::write(&source, serde_json::to_string(&ours_hooks_doc()).unwrap()).unwrap();

        apply_to_files(&source, &hp(), &dest, &base, false).expect("first apply must not abort");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        // Every user hook survives, by identity, in its own event.
        assert_eq!(after["hooks"]["UserPromptSubmit"].as_array().unwrap(), &vec![user_prompt.clone()]);
        assert_eq!(after["hooks"]["Stop"].as_array().unwrap(), &vec![user_stop.clone()]);
        let ss = after["hooks"]["SessionStart"].as_array().unwrap();
        assert!(ss.contains(&user_stop), "user's SessionStart hook must survive alongside ours: {ss:?}");
        // The stale agent-ways hook was replaced, not duplicated.
        let cmds: Vec<&str> = ss.iter().map(|e| e["hooks"][0]["command"].as_str().unwrap()).collect();
        assert!(cmds.iter().any(|c| c.contains("check-setup.sh")), "{cmds:?}");
        assert!(!cmds.iter().any(|c| c.contains("OLD-check.sh")), "{cmds:?}");
        assert_eq!(ss.len(), 2, "one user entry plus one of ours: {ss:?}");

        // The persisted base records only what we wrote: no user entry, no
        // user-only event.
        let base_v: Value = serde_json::from_str(&std::fs::read_to_string(&base).unwrap()).unwrap();
        let base_hooks = base_v["hooks"].as_object().unwrap();
        assert_eq!(base_hooks.keys().collect::<Vec<_>>(), vec!["SessionStart"]);
        assert_eq!(base_hooks["SessionStart"].as_array().unwrap().len(), 1);
        assert!(base_hooks["SessionStart"][0]["hooks"][0]["command"].as_str().unwrap().contains("check-setup.sh"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn seed_from_live_takes_only_structurally_ours() {
        let live = json!({ "hooks": {
            "Stop": [ { "hooks": [ { "type": "command", "command": "echo done" } ] } ],
            "SessionStart": [
                { "hooks": [ { "type": "command", "command": "${HOME}/.claude/hooks/ways/x.sh" } ] },
                { "hooks": [ { "type": "command", "command": "tail -f ${HOME}/.claude/hooks/ways/x.log" } ] }
            ]
        }});
        let seed = seed_ours_from_live(&live, &[]);
        assert_eq!(seed.keys().collect::<Vec<_>>(), vec!["SessionStart"], "user-only events are not seeded");
        let ss = seed["SessionStart"].as_array().unwrap();
        assert_eq!(ss.len(), 1);
        assert_eq!(ss[0]["hooks"][0]["command"], "${HOME}/.claude/hooks/ways/x.sh");
        assert!(seed_ours_from_live(&json!({}), &[]).is_empty());
    }

    fn ours_hooks_doc() -> Value {
        json!({ "hooks": ours_hooks() })
    }

    #[test]
    fn migrating_existing_install_seeds_base_and_passes_self_audit() {
        // Reproduces the north bug: an existing in-place install whose settings.json
        // already holds agent-ways hooks + the ways perms (from the pre-1.0
        // wholesale-replace sync) PLUS user content, with NO last-applied base
        // record (first migration). Without base-seeding the merge duplicated the
        // old hooks and the self-audit aborted the migration.
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir()
            .join(format!("ways-setmerge-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("settings.json");
        let source = dir.join("source.json");
        let base = dir.join("base.json"); // deliberately does NOT exist

        std::fs::write(&dest, serde_json::to_string(&json!({
            "model": "opus",
            "theme": "dark",
            "hooks": { "SessionStart": [ { "matcher": "startup", "hooks": [
                { "type": "command", "command": "${HOME}/.claude/hooks/ways/OLD-check.sh" } ] } ] },
            "permissions": { "allow": ["Bash(ways:*)", "Bash(git:*)"], "deny": ["Bash(rm:*)"] }
        })).unwrap()).unwrap();
        std::fs::write(&source, serde_json::to_string(&json!({
            "hooks": { "SessionStart": [ { "matcher": "startup", "hooks": [
                { "type": "command", "command": "${HOME}/.claude/hooks/ways/check-setup.sh" } ] } ] }
        })).unwrap()).unwrap();

        // Must NOT abort — the self-audit must pass.
        apply_to_files(&source, &hp(), &dest, &base, false).expect("migration settings merge must not abort");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        // User content preserved.
        assert_eq!(after["model"], "opus");
        assert_eq!(after["theme"], "dark");
        assert_eq!(after["permissions"]["deny"][0], "Bash(rm:*)");
        assert!(after["permissions"]["allow"].as_array().unwrap().iter().any(|v| v == "Bash(git:*)"));
        // Our old hook REPLACED by the new one — not duplicated, not lingering.
        let ss = after["hooks"]["SessionStart"].as_array().unwrap();
        assert_eq!(ss.len(), 1, "old agent-ways hook must be replaced, not duplicated: {ss:?}");
        let cmd = ss[0]["hooks"][0]["command"].as_str().unwrap();
        assert!(cmd.contains("check-setup.sh") && !cmd.contains("OLD-check.sh"), "got: {cmd}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reapply_is_idempotent_when_base_hooks_were_lost() {
        // A settled 1.0 install whose persisted base LOST its hooks record
        // (`hooks: {}`, perms still recorded) while the live settings.json already
        // holds our hooks in the QUOTED form a prior merge wrote. Re-applying must
        // not duplicate our hooks and must not trip the self-audit. Before the fix
        // the merge dedup'd `theirs` (quoted) only against raw (unquoted) `ours`, so
        // it duplicated every hook, and the empty base made the strip asymmetric —
        // reverting on every reconcile, forever (base never got corrected).
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ways-setmerge-lostbase-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("settings.json");
        let source = dir.join("source.json");
        let base = dir.join("base.json");

        // Source ships one unquoted hook.
        std::fs::write(&source, serde_json::to_string(&json!({
            "hooks": { "SessionStart": [ { "matcher": "startup", "hooks": [
                { "type": "command", "command": "${HOME}/.claude/hooks/ways/check-setup.sh" } ] } ] }
        })).unwrap()).unwrap();

        // Live already holds our hook QUOTED (a prior successful merge wrote it),
        // plus a genuine user hook and a user perm.
        std::fs::write(&dest, serde_json::to_string(&json!({
            "model": "opus",
            "hooks": { "SessionStart": [
                { "matcher": "startup", "hooks": [ { "type": "command",
                    "command": "\"${HOME}/.claude/hooks/ways/check-setup.sh\"" } ] },
                { "matcher": "startup", "hooks": [ { "type": "command", "command": "/u/mine" } ] }
            ] },
            "permissions": { "allow": ["Bash(git:*)", "Bash(ways:*)", "Bash(attend:*)",
                "Bash(attend-chat:*)", "Bash(way-embed:*)", "Edit(~/.claude/**)", "Write(~/.claude/**)"] }
        })).unwrap()).unwrap();

        // Persisted base EXISTS but its hooks were lost; perms recorded.
        std::fs::write(&base, serde_json::to_string(&json!({
            "hooks": {},
            "perms": WAYS_PERMS
        })).unwrap()).unwrap();

        apply_to_files(&source, &hp(), &dest, &base, false)
            .expect("re-apply with lost base hooks must not abort");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        let ss = after["hooks"]["SessionStart"].as_array().unwrap();
        assert_eq!(ss.len(), 2, "our hook must not be duplicated: {ss:?}");
        assert!(ss.iter().any(|e| e["hooks"][0]["command"] == "/u/mine"), "user hook preserved");
        assert_eq!(after["model"], "opus");
        assert!(after["permissions"]["allow"].as_array().unwrap().iter().any(|v| v == "Bash(git:*)"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_that_changes_our_hooks_with_a_lost_base_converges() {
        // The `north` reconcile failure: an `ways manage update` pulled CHANGED hook
        // definitions while the persisted base was stale (`hooks: {}`, from a long
        // run of no-op reconciles that never rewrote it). Live still held the OLD
        // ways-hook; source shipped a NEW one with a different command. Byte-matching
        // couldn't attribute the old entry to us (not in base, not equal to the new
        // `ours`), so the self-audit saw it as "user content that vanished" and
        // reverted with "settings merge changed unmanaged fields" — blocking exactly
        // the updates that ship new hooks. `entry_is_ours` (structural ownership)
        // fixes it: the old ways-hook is recognized as ours and replaced, not lingered.
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ways-setmerge-changed-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("settings.json");
        let source = dir.join("source.json");
        let base = dir.join("base.json");

        // Source ships the NEW hook command.
        std::fs::write(&source, serde_json::to_string(&json!({
            "hooks": { "SessionStart": [ { "matcher": "startup", "hooks": [
                { "type": "command", "command": "${HOME}/.claude/hooks/ways/check-state.sh" } ] } ] }
        })).unwrap()).unwrap();

        // Live holds the OLD ways-hook (quoted, DIFFERENT command) + a genuine user
        // hook. This is the crux: old command != new command, so quoted/raw dedup
        // against `ours` cannot catch it.
        std::fs::write(&dest, serde_json::to_string(&json!({
            "model": "opus",
            "hooks": { "SessionStart": [
                { "matcher": "startup", "hooks": [ { "type": "command",
                    "command": "\"${HOME}/.claude/hooks/ways/check-setup.sh\"" } ] },
                { "matcher": "stop", "hooks": [ { "type": "command", "command": "/u/mine" } ] }
            ] },
            "permissions": { "allow": ["Bash(git:*)", "Bash(ways:*)", "Bash(attend:*)",
                "Bash(attend-chat:*)", "Bash(way-embed:*)", "Edit(~/.claude/**)", "Write(~/.claude/**)"] }
        })).unwrap()).unwrap();

        // Base is stale: hooks lost, perms recorded.
        std::fs::write(&base, serde_json::to_string(&json!({
            "hooks": {},
            "perms": WAYS_PERMS
        })).unwrap()).unwrap();

        apply_to_files(&source, &hp(), &dest, &base, false)
            .expect("update that changes our hooks must not abort on a stale base");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        let ss = after["hooks"]["SessionStart"].as_array().unwrap();
        // Old ways-hook GONE, new one present, user hook preserved — no duplication.
        assert_eq!(ss.len(), 2, "old ours replaced (not lingered/duplicated): {ss:?}");
        let cmds: Vec<&str> = ss.iter().filter_map(|e| e["hooks"][0]["command"].as_str()).collect();
        assert!(cmds.iter().any(|c| c.contains("check-state.sh")), "new hook present: {cmds:?}");
        assert!(!cmds.iter().any(|c| c.contains("check-setup.sh")), "old hook removed: {cmds:?}");
        assert!(cmds.contains(&"/u/mine"), "user hook preserved: {cmds:?}");
        assert_eq!(after["model"], "opus", "user content preserved");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_hook_that_gains_a_timeout_replaces_the_installed_one() {
        // ADR-704: the check-tool.sh entries shipped without a timeout before
        // they gained one. An install holding the old entry, with a lost base,
        // converges on the new entry, once per event, and keeps the user's hook.
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ways-setmerge-timeout-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (dest, source, base) = (dir.join("settings.json"), dir.join("source.json"), dir.join("base.json"));
        let entry = |timeout: Option<u64>| {
            let mut cmd = json!({ "type": "command", "command": "${HOME}/.claude/hooks/ways/check-tool.sh" });
            if let Some(t) = timeout {
                cmd["timeout"] = json!(t);
            }
            json!({ "matcher": "EnterPlanMode|ExitPlanMode|Workflow", "hooks": [cmd] })
        };
        let user = json!({ "matcher": "Bash", "hooks": [ { "type": "command", "command": "/u/mine" } ] });

        std::fs::write(&source, serde_json::to_string(&json!({
            "hooks": { "PreToolUse": [entry(Some(10))], "PostToolUse": [entry(Some(10))] }
        })).unwrap()).unwrap();
        std::fs::write(&dest, serde_json::to_string(&json!({
            "hooks": { "PreToolUse": [entry(None), user.clone()], "PostToolUse": [entry(None)] },
            "permissions": { "allow": WAYS_PERMS }
        })).unwrap()).unwrap();
        std::fs::write(&base, serde_json::to_string(&json!({ "hooks": {}, "perms": WAYS_PERMS })).unwrap()).unwrap();

        apply_to_files(&source, &hp(), &dest, &base, false).expect("the timeout change must apply");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        for event in ["PreToolUse", "PostToolUse"] {
            let tool: Vec<&Value> = after["hooks"][event]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["hooks"][0]["command"].as_str().is_some_and(|c| c.contains("check-tool.sh")))
                .collect();
            assert_eq!(tool.len(), 1, "{event}: one check-tool.sh entry: {tool:?}");
            assert_eq!(tool[0]["hooks"][0]["timeout"], 10, "{event}: the timeout landed");
        }
        assert!(after["hooks"]["PreToolUse"].as_array().unwrap().contains(&user), "user hook preserved");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_merge_writes_the_app_s_absolute_bin_path() {
        let dir = std::env::temp_dir().join(format!("ways-setmerge-bin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (dest, source, base) = (dir.join("settings.json"), dir.join("source.json"), dir.join("base.json"));
        std::fs::write(&source, r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"{bin}/ways hook stop","timeout":10}]}]}}"#).unwrap();
        let app = HookPaths::of_app(&dir.join("A B/agent-ways"));
        apply_to_files(&source, &app, &dest, &base, false).unwrap();
        let after = read_json_or_empty(&dest).unwrap();
        let want = format!("\"{}\" hook stop", crate::cmd::hook_command::portable(&dir.join("A B/agent-ways/bin/ways")));
        assert_eq!(after["hooks"]["Stop"][0]["hooks"][0]["command"], want.as_str());
        // A second apply finds it current.
        assert_eq!(apply_to_files(&source, &app, &dest, &base, false).unwrap(), "settings.json already up to date");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_is_ours_examines_the_exe_token_only() {
        // Ours: script + CLI, unquoted and quoted-with-args.
        assert!(command_is_ours("${HOME}/.claude/hooks/ways/check-setup.sh", &[]));
        assert!(command_is_ours("\"${HOME}/.claude/hooks/ways/check-setup.sh\"", &[]));
        assert!(command_is_ours("\"${HOME}/.claude/bin/ways\" corpus --quiet", &[]));
        // Sibling CLIs under .claude/bin/ (broadened past just `ways`).
        assert!(command_is_ours("${HOME}/.claude/bin/way-embed match", &[]));
        assert!(command_is_ours("${HOME}/.claude/bin/attend", &[]));
        // Windows backslash form of our path.
        assert!(command_is_ours("\"C:\\Users\\j\\.claude\\hooks\\ways\\c.sh\"", &[]));
        // gen2: a binary or a script under the installed app, as rendered.
        assert!(command_is_ours(&hp().render("{bin}/ways hook prompt"), &[]));
        assert!(command_is_ours(&hp().render("{app}/hooks/ways/check-setup.sh"), &[]));
        // NOT ours: another binary of the app's, the operator's own hook.
        assert!(!command_is_ours(&format!("\"{}\" notify --quiet", crate::paths::bin_root().join("attend").display()), &[]));
        assert!(!command_is_ours(&format!("{} x", crate::paths::data_root().join("tools/x.sh").display()), &[]));
        // A recorded root's `bin/ways` and hooks are ours, its other paths not.
        let roots = ["/work/checkout".to_string()];
        assert!(command_is_ours("\"/work/checkout/bin/ways\" hook prompt", &roots));
        assert!(command_is_ours("\"/work/checkout/hooks/ways/check-setup.sh\"", &roots));
        assert!(!command_is_ours("\"/work/checkout/bin/ways\" hook prompt", &[]));
        assert!(!command_is_ours("\"/work/checkout/bin/attend\" notify", &roots));
        // A Windows root matches whatever its separators and drive case.
        let win = ["c:\\work\\checkout".to_string()];
        assert!(command_is_ours("\"C:/work/checkout/bin/ways\" hook prompt", &win));
        assert!(command_is_ours("\"c:/work/checkout/hooks/ways/check-setup.sh\"", &["C:/work/checkout/".to_string()]));
        assert!(!command_is_ours("\"C:/work/checkout/bin/attend\" notify", &win));
        // NOT ours: the same name elsewhere, or the app's path as an argument.
        assert!(!command_is_ours("/usr/local/bin/ways hook prompt", &[]));
        assert!(!command_is_ours(&format!("cat {}", crate::paths::bin_root().join("ways").display()), &[]));
        // NOT ours: a user command that merely references a projection path as an
        // ARGUMENT — the exe is `tail`, not ours. Must not be swept up (else it is
        // silently deleted with no revert).
        assert!(!command_is_ours("tail -f ${HOME}/.claude/hooks/ways/x.log", &[]));
        assert!(!command_is_ours("cat ${HOME}/.claude/bin/ways", &[]));
        assert!(!command_is_ours("/usr/local/bin/mine", &[]));
    }

    #[test]
    fn entry_is_ours_requires_every_command_ours() {
        let ours = json!({ "hooks": [ { "type": "command",
            "command": "${HOME}/.claude/hooks/ways/a.sh" } ] });
        assert!(entry_is_ours(&ours, &[]));
        // A mixed entry (one ours + one user command) is NOT ours — .all() fails,
        // so the whole entry is preserved rather than dropped.
        let mixed = json!({ "hooks": [
            { "type": "command", "command": "${HOME}/.claude/hooks/ways/a.sh" },
            { "type": "command", "command": "/usr/local/bin/mine" } ] });
        assert!(!entry_is_ours(&mixed, &[]));
        // An empty/absent hooks array is not ours.
        assert!(!entry_is_ours(&json!({ "matcher": "x", "hooks": [] }), &[]));
        assert!(!entry_is_ours(&json!({ "matcher": "x" }), &[]));
    }

    #[test]
    fn merge_preserves_user_hook_referencing_our_path_as_argument() {
        // Regression for the review finding: a genuine user hook whose command
        // takes a projection path as an ARGUMENT must survive the merge untouched.
        let user_hook = json!({ "matcher": "startup", "hooks": [ { "type": "command",
            "command": "tail -f ${HOME}/.claude/hooks/ways/debug.log" } ] });
        let live = json!({ "hooks": { "SessionStart": [ user_hook.clone() ] } });
        let m = merge(&live, &ours_hooks(), &Owned::default(), false, false).unwrap();
        let ss = m.settings["hooks"]["SessionStart"].as_array().unwrap();
        assert!(ss.contains(&user_hook), "user hook (path-as-arg) must survive: {ss:?}");
        // And the self-audit view agrees it's user content on both sides.
        let before = stripped_user_view(&live, &Owned::default());
        let after = stripped_user_view(&m.settings, &m.base);
        assert_eq!(before, after, "user view preserved");
    }

    /// The `hooks` block of the repo's settings.json as it ships, with its
    /// placeholders, or `None` outside a source checkout. Read at run time: a
    /// test binary reused from another checkout keeps the path it was built at.
    fn shipped_templates() -> Option<serde_json::Map<String, Value>> {
        let repo_settings =
            std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())).join("../../settings.json");
        let raw = std::fs::read_to_string(&repo_settings).ok()?;
        let v: Value = serde_json::from_str(&raw).expect("repo settings.json parses");
        v.get("hooks").and_then(|h| h.as_object()).cloned()
    }

    /// The shipped hooks rendered for the installed app, as the merge writes them.
    fn shipped_hooks() -> Option<serde_json::Map<String, Value>> {
        shipped_templates().and_then(|t| hp().render_hooks(&Value::Object(t)).as_object().cloned())
    }

    #[test]
    fn shipped_hooks_are_all_recognized_as_ours() {
        // Guard: every hook agent-ways ships names the app through a
        // placeholder, and once rendered is recognized by `entry_is_ours`.
        // Otherwise structural ownership silently regresses and a stale-base
        // update false-reverts again. Catches a future hook that shells
        // something outside the app.
        let (Some(templates), Some(hooks)) = (shipped_templates(), shipped_hooks()) else { return };
        for (event, entries) in &templates {
            for cmd in entries.as_array().into_iter().flatten().flat_map(|e| e["hooks"].as_array().into_iter().flatten()) {
                let c = cmd["command"].as_str().unwrap_or("");
                assert!(c.starts_with("{bin}/") || c.starts_with("{app}/"), "shipped hook in {event} names no app path: {c}");
            }
        }
        for (event, entries) in &hooks {
            for e in entries.as_array().into_iter().flatten() {
                assert!(entry_is_ours(e, &[]), "shipped hook in {event} not recognized as ours: {e}");
            }
        }
    }

    #[test]
    fn every_shipped_hook_is_time_boxed() {
        // A command without a `timeout` gets Claude Code's 600 s default, so a
        // hung binary stalls the tool call, prompt or session start behind it.
        let Some(hooks) = shipped_hooks() else { return };
        let mut seen = 0;
        for (event, entries) in &hooks {
            for cmd in entries.as_array().into_iter().flatten().flat_map(|e| e["hooks"].as_array().into_iter().flatten()) {
                seen += 1;
                let t = cmd["timeout"].as_u64();
                assert!(t.is_some_and(|t| t > 0 && t < 600), "{event}: {} has no bound below 600 s: {cmd}", cmd["command"]);
            }
        }
        assert!(seen > 20, "read the shipped hooks: {seen} commands");
    }

    #[test]
    fn every_shipped_hook_that_gains_a_timeout_replaces_the_installed_one() {
        // An install whose entries predate their timeouts, with a lost base,
        // converges on what ships: every entry once, each timeout landed, and
        // the user's hook kept. The `ways hook tool` case above, for every event.
        use std::sync::atomic::{AtomicU32, Ordering};
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let Some(shipped) = shipped_hooks() else { return };
        let dir = std::env::temp_dir().join(format!(
            "ways-setmerge-timeouts-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let (dest, source, base) = (dir.join("settings.json"), dir.join("source.json"), dir.join("base.json"));

        let mut installed = Value::Object(shipped.clone());
        let mut stripped = 0;
        for entries in installed.as_object_mut().unwrap().values_mut() {
            for e in entries.as_array_mut().unwrap() {
                for cmd in e["hooks"].as_array_mut().unwrap() {
                    stripped += usize::from(cmd.as_object_mut().unwrap().remove("timeout").is_some());
                }
            }
        }
        assert!(stripped > 20, "the old install lacks the timeouts: {stripped}");
        let user = json!({ "matcher": "Bash", "hooks": [ { "type": "command", "command": "/u/mine" } ] });
        installed["PreToolUse"].as_array_mut().unwrap().push(user.clone());

        std::fs::write(&source, serde_json::to_string(&json!({ "hooks": shipped })).unwrap()).unwrap();
        std::fs::write(&dest, serde_json::to_string(&json!({
            "hooks": installed,
            "permissions": { "allow": WAYS_PERMS }
        })).unwrap()).unwrap();
        std::fs::write(&base, serde_json::to_string(&json!({ "hooks": {}, "perms": WAYS_PERMS })).unwrap()).unwrap();

        apply_to_files(&source, &hp(), &dest, &base, false).expect("the timeout change must apply");

        let after: Value = serde_json::from_str(&std::fs::read_to_string(&dest).unwrap()).unwrap();
        for (event, want) in &shipped {
            let ours: Vec<&Value> = after["hooks"][event].as_array().unwrap().iter().filter(|e| entry_is_ours(e, &[])).collect();
            // The merge installs each command with its path quoted.
            let want: Vec<Value> = want.as_array().unwrap().iter().map(quote_entry_commands).collect();
            let want: Vec<&Value> = want.iter().collect();
            assert_eq!(ours, want, "{event}: the shipped entries, once each, timeouts landed");
        }
        assert!(after["hooks"]["PreToolUse"].as_array().unwrap().contains(&user), "user hook preserved");

        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- the theme key, owned while the ways-theme mod is wanted (ADR-514) ---

    #[test]
    fn a_wanted_theme_mod_selects_its_theme_and_unwanted_removes_it() {
        let on = merge(&json!({ "model": "opus" }), &ours_hooks(), &Owned::default(), false, true).unwrap();
        assert_eq!(on.settings["theme"], WAYS_THEME);
        assert_eq!(on.base.theme.as_deref(), Some(WAYS_THEME));
        assert_eq!(on.settings["model"], "opus");
        // Applied again: nothing moves.
        let again = merge(&on.settings, &ours_hooks(), &on.base, false, true).unwrap();
        assert_eq!(again.settings, on.settings);
        // Uninstalled: the key goes through the base, and the rest stays.
        let off = merge(&on.settings, &ours_hooks(), &on.base, false, false).unwrap();
        assert!(off.settings.get("theme").is_none());
        assert_eq!((off.base.theme, &off.settings["model"]), (None, &json!("opus")));
    }

    #[test]
    fn install_claims_a_theme_the_person_set_and_uninstall_gives_it_back() {
        let live = json!({ "theme": "light", "model": "opus" });
        let on = merge(&live, &ours_hooks(), &Owned::default(), false, true).unwrap();
        assert_eq!(on.settings["theme"], WAYS_THEME);
        assert_eq!(on.base.prior_theme.as_deref(), Some("light"));
        // Applied again: the prior value is kept, nothing moves.
        let again = merge(&on.settings, &ours_hooks(), &on.base, false, true).unwrap();
        assert_eq!((again.settings.clone(), again.base.prior_theme.clone()), (on.settings.clone(), Some("light".into())));
        let off = merge(&again.settings, &ours_hooks(), &again.base, false, false).unwrap();
        assert_eq!((&off.settings["theme"], &off.settings["model"]), (&json!("light"), &json!("opus")));
        assert_eq!((off.base.theme, off.base.prior_theme), (None, None));
    }

    #[test]
    fn a_theme_chosen_after_the_claim_is_kept_through_uninstall() {
        let on = merge(&json!({}), &ours_hooks(), &Owned::default(), false, true).unwrap();
        let mut changed = on.settings.clone();
        changed["theme"] = json!("custom:dracula");
        let kept = merge(&changed, &ours_hooks(), &on.base, false, true).unwrap();
        assert_eq!(kept.settings["theme"], "custom:dracula", "not claimed again");
        let off = merge(&kept.settings, &ours_hooks(), &kept.base, false, false).unwrap();
        assert_eq!(off.settings["theme"], "custom:dracula");
        let gone = withdraw(&changed, &ours_hooks(), &on.base).unwrap();
        assert_eq!(gone.settings["theme"], "custom:dracula");
    }

    #[test]
    fn the_theme_change_is_named_for_the_plan() {
        assert_eq!(theme_change(&json!({ "theme": "light" }), &json!({ "theme": WAYS_THEME })).as_deref(), Some("settings.json theme: \"light\" → \"custom:ways\""));
        assert_eq!(theme_change(&json!({}), &json!({ "theme": WAYS_THEME })).as_deref(), Some("settings.json theme: unset → \"custom:ways\""));
        assert_eq!(theme_change(&json!({ "theme": "dark" }), &json!({ "theme": "dark" })), None);
    }

    #[test]
    fn owns_theme_reads_the_base_on_disk() {
        let dir = std::env::temp_dir().join(format!("ways-owns-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("base.json");
        assert!(!owns_theme(&path));
        save_json(&path, &Owned { theme: Some(WAYS_THEME.into()), ..Owned::default() }.to_value()).unwrap();
        assert!(owns_theme(&path));
        save_json(&path, &Owned::default().to_value()).unwrap();
        assert!(!owns_theme(&path));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn withdrawal_removes_the_theme_it_wrote() {
        let on = merge(&json!({}), &ours_hooks(), &Owned::default(), false, true).unwrap();
        let out = withdraw(&on.settings, &ours_hooks(), &on.base).unwrap();
        assert!(out.settings.get("theme").is_none());
    }

    #[test]
    fn the_user_view_strips_the_theme_only_while_it_is_ours() {
        let base = Owned { theme: Some(WAYS_THEME.into()), ..Owned::default() };
        assert!(stripped_user_view(&json!({ "theme": WAYS_THEME }), &base).get("theme").is_none());
        assert_eq!(stripped_user_view(&json!({ "theme": WAYS_THEME }), &Owned::default())["theme"], WAYS_THEME);
    }

    #[test]
    fn the_base_round_trips_the_theme_and_its_prior_value() {
        let base = Owned { theme: Some(WAYS_THEME.into()), prior_theme: Some("light".into()), ..Owned::default() };
        let back = Owned::from_value(&base.to_value());
        assert_eq!((back.theme.as_deref(), back.prior_theme.as_deref()), (Some(WAYS_THEME), Some("light")));
        assert_eq!(Owned::from_value(&Owned::default().to_value()).prior_theme, None);
    }

    #[test]
    fn applying_with_the_theme_passes_the_self_audit_on_disk() {
        let dir = std::env::temp_dir().join(format!("ways-theme-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dest, base) = (dir.join("src.json"), dir.join("settings.json"), dir.join("base.json"));
        std::fs::write(&src, serde_json::to_string(&json!({ "hooks": ours_hooks() })).unwrap()).unwrap();
        // No earlier value: claimed, then the key goes.
        std::fs::write(&dest, r#"{"model":"opus"}"#).unwrap();
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], WAYS_THEME);
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        let after = read_json_or_empty(&dest).unwrap();
        assert!(after.get("theme").is_none() && after["model"] == "opus", "{after}");
        // An earlier value: claimed over, then given back, the self-audit
        // passing both ways.
        std::fs::write(&dest, r#"{"model":"opus","theme":"light-daltonized"}"#).unwrap();
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], WAYS_THEME);
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], "light-daltonized");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A settings dir whose settings.json already holds our hooks and
    /// permissions, so a later apply that moves only the theme is the one
    /// that changes the file.
    fn settled(name: &str, extra: Value) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("ways-theme-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dest, base) = (dir.join("src.json"), dir.join("settings.json"), dir.join("base.json"));
        std::fs::write(&src, serde_json::to_string(&json!({ "hooks": ours_hooks() })).unwrap()).unwrap();
        std::fs::write(&dest, serde_json::to_string(&extra).unwrap()).unwrap();
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        (dir, src, dest, base)
    }

    fn set_theme(dest: &Path, theme: &str) {
        let mut v = read_json_or_empty(dest).unwrap();
        v["theme"] = json!(theme);
        save_json(dest, &v).unwrap();
    }

    #[test]
    fn a_give_back_that_leaves_the_file_alone_still_moves_the_base() {
        let (dir, src, dest, base) = settled("stale-base", json!({ "theme": "light" }));
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], WAYS_THEME);
        // The person picks dark after the claim: kept while installed.
        set_theme(&dest, "dark");
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], "dark");
        // Uninstalled: dark stays, and the base no longer holds the key.
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], "dark");
        assert!(!owns_theme(&base), "the base still claims the theme: {}", read_json_or_empty(&base).unwrap());
        // Installed again: claimed over dark, which is the value to give back.
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        assert_eq!(read_json_or_empty(&dest).unwrap()["theme"], WAYS_THEME);
        assert_eq!(Owned::from_value(&read_json_or_empty(&base).unwrap()).prior_theme.as_deref(), Some("dark"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_live_ways_theme_with_no_base_is_ours_to_give_back() {
        // The base is lost while the mod is installed: repair records the
        // claim over the live custom:ways, with no prior of its own.
        let (dir, src, dest, base) = settled("lost-base", json!({ "model": "opus" }));
        set_theme(&dest, WAYS_THEME);
        std::fs::remove_file(&base).unwrap();
        apply_to_files(&src, &hp(), &dest, &base, true).unwrap();
        let recorded = Owned::from_value(&read_json_or_empty(&base).unwrap());
        assert_eq!((recorded.theme.as_deref(), recorded.prior_theme.as_deref()), (Some(WAYS_THEME), None));
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        let after = read_json_or_empty(&dest).unwrap();
        assert!(after.get("theme").is_none() && after["model"] == "opus", "{after}");
        // Lost again, and the mod uninstalled before any repair saw it.
        set_theme(&dest, WAYS_THEME);
        std::fs::remove_file(&base).unwrap();
        apply_to_files(&src, &hp(), &dest, &base, false).unwrap();
        assert!(read_json_or_empty(&dest).unwrap().get("theme").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_prior_of_custom_ways_is_never_given_back() {
        let base = Owned { theme: Some(WAYS_THEME.into()), prior_theme: Some(WAYS_THEME.into()), ..Owned::default() };
        let off = merge(&json!({ "theme": WAYS_THEME }), &ours_hooks(), &base, false, false).unwrap();
        assert!(off.settings.get("theme").is_none(), "{}", off.settings);
    }
}
