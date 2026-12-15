// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One sender display form for every attend conduit.
//!
//! A message reaches a session through the drain, which the attend mod
//! polls and the Stop hook runs, and a person reads it in
//! attend-chat. Each renders the sender through this module, so one
//! message wears one name everywhere — `Nickname-instance (project)`,
//! or `Nickname (project)` for the session that holds the bare name —
//! instead of a path in one place and a persona in another (issue #534). The canonical id is the
//! sender's member id, from the line's `from_id` tag or its wire `from`
//! (`claude:<session-id>`); this module is presentation over that key,
//! never a substitute for it.
//!
//! attend-chat draws a two-line chip rather than this one-line label,
//! but its first line comes from the same [`with_instance`] derivation,
//! so a session wears one persona across the sensor, the drain, and
//! the chat TUI. The label and the chip both route through
//! `agent_identity`; this module is the glue that picks the right
//! constructor (user vs. cwd) per sender kind and appends the ADR-129
//! instance suffix.
//!
//! Every renderer takes a `&SnapshotCache`. The instance registry is a
//! file per cwd; the cache collapses lookups to one read per distinct
//! cwd for the lifetime of one pass (a sensor poll, a drain scan, a
//! chat render). Build it fresh per pass and never share across passes
//! — the registry can change between them.
//!
//! References:
//! - ADR-171: the sender's member id is its canonical id.

use agent_identity::signal::Kind;
use agent_identity::{ansi, Identity, Sender};
use agent_theme::Role;
/// Re-exported for the same reason: a caller passes the painter that
/// draws the label, and `Painter::plain()` for machine-carried text.
pub use agent_theme::Painter;
pub use crate::SnapshotCache;

/// Render a sender label from the wire `from`/`cwd` pair, drawn by
/// `painter`, for a sender known only by its `from`: the sender is what
/// `agent_identity::signal::legacy_sender` reads there. A reader that
/// holds the line's typed sender calls [`render_sender`].
pub fn render_sender_label(from: &str, cwd: &str, painter: &Painter, instances: &SnapshotCache) -> String {
    render_sender(agent_identity::signal::legacy_sender(from).as_ref(), from, cwd, painter, instances)
}

/// Render the label of `sender`, whose wire `from` is `from`, working at
/// `cwd`, drawn by `painter`. `sender` comes from the line's typed
/// `from_kind` and `from_id` first (`ParsedSignal::sender`).
///
/// Agents, of any harness, get `Nickname-instance (cwd_basename)` with the
/// nickname in their identity color. Humans get `user (cwd_basename)`
/// styled the same way — keyed on username, not cwd, so the same human
/// shows up consistently across projects. attend itself is shown as
/// `attend (<sensor>)` with no colour. A sender whose kind cannot be told
/// shows the raw `from` value, colored off its own hash.
///
/// A terminal caller passes `agent_theme::painter()`, which is plain when
/// stdout is not a terminal. Machine-carried text (the drain's turn-end
/// injection) passes `Painter::plain()`, so it is
/// escape-free whatever the environment says (#388).
///
/// Scope derivation deliberately differs from `attend-chat::chip::chip_for`:
/// that renderer falls back to the `project` field when `cwd` is
/// empty (because the chat TUI has room for a secondary line and
/// wants the best-effort label). This label is a single-line CLI
/// output where `(home)` is an acceptable empty-cwd marker, so we
/// keep the code simple and ignore `project`. Production signals
/// populate `cwd` either way — the divergence only manifests on
/// hand-crafted signals, which shouldn't be a hot path.
///
/// References:
/// - ADR-420 item 3: readers take the typed fields first.
pub fn render_sender(sender: Option<&Sender>, from: &str, cwd: &str, painter: &Painter, instances: &SnapshotCache) -> String {
    let depth = painter.depth();
    match sender {
        Some(Sender { kind: Kind::Agent, id: member }) => {
            let id = Identity::for_cwd(cwd, depth);
            // The instance suffix: none for the session that holds the bare
            // name, the first live one in its directory, and a short session
            // id for a session with no row.
            //
            // References:
            // - ADR-129, amendment of 2026-11-24: the first live session is bare.
            let primary = with_instance(id.nickname, cwd, member, instances);
            compose(&primary, &id.cwd_basename, &id, painter)
        }
        Some(Sender { kind: Kind::Human, id: member }) => {
            let username = from.strip_prefix("external:").map_or(member.as_str(), |rest| rest.split('@').next().unwrap_or(rest));
            let scope = agent_identity::cwd_basename(cwd);
            let id = Identity::for_user(username, &scope, depth);
            compose(username, &id.cwd_basename, &id, painter)
        }
        Some(Sender { kind: Kind::System, id: sensor }) => {
            // attend itself: one name on every conduit, never a person's or an
            // agent's, and no identity colour.
            agent_identity::signal::system_label(from.strip_prefix(agent_identity::signal::SYSTEM_PREFIX).unwrap_or(sensor))
        }
        None => {
            let scope = agent_identity::cwd_basename(cwd);
            let id = Identity::for_user(from, &scope, depth);
            compose(from, &id.cwd_basename, &id, painter)
        }
    }
}

/// Compose a claude session's name: `<nickname>-<instance>`, the bare
/// nickname for the session that holds the bare name, or
/// `<nickname>·<short id>` when the registry has no entry — a session that
/// runs no sensor host, a headless run, one before it has registered, or
/// an unreadable registry file. [`crate::session_name`] joins them; a
/// single label does not know the other rowless sessions, so the short id
/// is never grown here.
///
/// This is the one derivation of the persona's first line; the
/// sensor, the drain, and the attend-chat chip all call it, so a
/// session cannot wear one suffix on one surface and another
/// elsewhere. Reads through `instances`, which caches per-cwd
/// snapshots for one pass.
///
/// References:
/// - ADR-129: the instance suffix, and the bare name (amendment of
///   2026-11-24).
pub fn with_instance(nickname: &str, cwd: &str, session_id: &str, instances: &SnapshotCache) -> String {
    crate::session_name(nickname, session_id, instances.lookup(cwd, session_id).as_deref(), &[])
}

fn compose(primary: &str, secondary: &str, id: &Identity, painter: &Painter) -> String {
    let coloured = ansi::wrap(primary, &id.palette, id.style, painter);
    format!("{coloured} {}", painter.paint(Role::Muted, format!("({secondary})")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_theme::ColorDepth;
    use crate::Registry;

    /// A cache over an empty registry: no instance suffixes, no
    /// dependence on the test host's `~/.cache`.
    fn empty_cache() -> SnapshotCache {
        let dir = std::env::temp_dir().join(format!(
            "attend-identity-view-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("t")
        ));
        SnapshotCache::with_registry(Registry::with_base(dir))
    }

    #[test]
    fn claude_label_uses_nickname() {
        let label = render_sender_label("claude:abc", "/home/me/repo", &Painter::terminal(ColorDepth::TrueColor), &empty_cache());
        let expected = Identity::for_cwd("/home/me/repo", ColorDepth::TrueColor);
        assert!(
            label.contains(expected.nickname),
            "label {label:?} should carry nickname {:?}",
            expected.nickname
        );
        assert!(label.contains("(repo)"), "label {label:?} missing cwd basename");
    }

    #[test]
    fn external_label_keeps_username() {
        let label = render_sender_label("external:aaron@kitty", "/home/aaron/Projects", &Painter::terminal(ColorDepth::TrueColor), &empty_cache());
        assert!(label.contains("aaron"));
        assert!(label.contains("(Projects)"));
    }

    /// A system sender is attend with its sensor, on every painter, with
    /// no project and no colour.
    #[test]
    fn a_system_sender_is_named_as_attend() {
        let cache = empty_cache();
        for painter in [Painter::plain(), Painter::terminal(ColorDepth::TrueColor)] {
            assert_eq!(render_sender_label("system:ways-update", "/home/me/repo", &painter, &cache), "attend (ways-update)");
        }
    }

    #[test]
    fn unknown_sender_renders_without_panic() {
        let label = render_sender_label("weird-prefix:xyz", "/tmp", &Painter::terminal(ColorDepth::TrueColor), &empty_cache());
        assert!(label.contains("weird-prefix:xyz"));
    }

    #[test]
    fn mono_caps_produces_label_without_color() {
        let label = render_sender_label("claude:abc", "/home/me/repo", &Painter::terminal(ColorDepth::NoColor), &empty_cache());
        // Mono path: no truecolor SGR, but style + reset still present.
        assert!(!label.contains("38;2;"), "mono leaked color: {label:?}");
    }

    /// The first live session is bare, the second wears its suffix, and a
    /// session with no row shows its short session id.
    #[test]
    fn with_instance_is_bare_for_the_first_and_suffixed_for_the_second() {
        let dir = std::env::temp_dir().join(format!("attend-identity-view-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = Registry::with_liveness(dir.clone(), |_| true);
        registry.register("/home/me/repo", "sess-1").unwrap();
        registry.register("/home/me/repo", "sess-2").unwrap();
        let cache = SnapshotCache::with_registry(Registry::with_base(dir.clone()));
        assert_eq!(with_instance("Nick", "/home/me/repo", "sess-1", &cache), "Nick");
        assert_eq!(with_instance("Nick", "/home/me/repo", "sess-2", &cache), "Nick-alpha");
        assert_eq!(with_instance("Nick", "/home/me/repo", "unregistered", &cache), "Nick·unre", "no row: the nickname and a short id");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A session with no registry row (one that runs no sensor host, a
    /// headless run) holds no name: beside the bare holder it shows as its
    /// nickname and the first four characters of its session id.
    #[test]
    fn a_rowless_session_beside_the_bare_holder_renders_distinctly() {
        let dir = std::env::temp_dir().join(format!("attend-identity-view-rowless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = Registry::with_liveness(dir.clone(), |_| true);
        registry.register("/home/me/repo", "sess-bare").unwrap();
        let cache = SnapshotCache::with_registry(Registry::with_base(dir.clone()));
        assert_eq!(with_instance("Nick", "/home/me/repo", "sess-bare", &cache), "Nick");
        assert_eq!(with_instance("Nick", "/home/me/repo", "3fa2c0de-0000-4000-8000-000000000001", &cache), "Nick·3fa2");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn plain_label_is_escape_free_and_matches_styled_text() {
        let cache = empty_cache();
        let plain = render_sender_label("claude:abc", "/home/me/repo", &Painter::plain(), &cache);
        assert!(!plain.contains('\x1b'), "plain leaked ANSI: {plain:?}");
        let expected = Identity::for_cwd("/home/me/repo", ColorDepth::NoColor);
        assert_eq!(plain, format!("{}·abc (repo)", expected.nickname));
    }
}
