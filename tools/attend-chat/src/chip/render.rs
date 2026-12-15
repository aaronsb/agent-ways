// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Sender-chip rendering: pure display facts derived from a signal's
//! sender and its `from`/`project`/`cwd` fields.
//!
//! No IO, no state — everything here is a function of the inputs plus
//! an `instances` cache (read by `with_instance` for the per-session
//! suffix). The chip the renderer ultimately draws is a function of
//! `ChipInfo`.

use agent_identity::signal::Kind;
use agent_identity::{Identity, PaletteEntry, Sender, Style};
use agent_theme::ColorDepth;
use attend_instances::SnapshotCache;
use agent_tui::ratatui::style::Color;
use crate::signal::Signal;

/// Display-layer facts for one signal's sender chip.
pub struct ChipInfo {
    /// First line — bold, colored with the identity palette.
    pub primary: String,
    /// Second line — dim, cwd basename or the broadcast fallback.
    pub secondary: String,
    pub palette: PaletteEntry,
    pub style: Style,
    /// The member id of an agent sender, of any harness; `None` for
    /// humans, attend itself, or unknown prefixes. The chip's group-glyph decoration cross-
    /// references this against `_groups.yaml` membership; for
    /// humans the render call site derives a username membership
    /// key from the wire `from` instead (ADR-170).
    pub session_id: Option<String>,
}

/// The colour of every chip for a signal attend itself wrote: the first
/// categorical colour, the same for every sensor and scope.
pub const ATTEND_PALETTE: PaletteEntry = agent_identity::RICH_PALETTE[agent_identity::CATEGORICAL[0]];

/// Derive the chip for signal `sig`, its sender read from the line's
/// typed `from_kind` and `from_id` first ([`Signal::sender`]).
///
/// Agents get a stable nickname keyed on their full cwd path (see
/// `agent_identity::Identity::for_cwd`) plus an instance suffix
/// resolved through `instances`, whichever harness they run in. Humans keep their username but still pick up a color + style
/// from the identity table so the avatar is visually consistent
/// everywhere the same user shows up. attend itself is named
/// `attend (<sensor>)` in [`ATTEND_PALETTE`].
///
/// `instances` is a per-render cache that collapses repeat lookups
/// for the same cwd into a single registry read. Build it once at
/// the top of a render pass and pass it through to every chip.
///
/// This function never touches the wire format — identity is pure
/// receiver-side rendering. A sender whose kind cannot be told shows
/// its raw `from`.
///
/// References:
/// - ADR-129: the instance suffix.
/// - ADR-420 item 3: readers take the typed fields first.
pub fn chip_of(sig: &Signal, caps: ColorDepth, instances: &SnapshotCache) -> ChipInfo {
    chip(sig.sender(), &sig.from, &sig.project, &sig.cwd, caps, instances)
}

/// Derive the chip for a sender known only by its wire `from`, as
/// [`chip_of`] does for a signal: the sender is what
/// `agent_identity::signal::legacy_sender` reads from `from`.
pub fn chip_for(
    from: &str,
    project: &str,
    cwd: &str,
    caps: ColorDepth,
    instances: &SnapshotCache,
) -> ChipInfo {
    chip(agent_identity::signal::legacy_sender(from), from, project, cwd, caps, instances)
}

fn chip(
    sender: Option<Sender>,
    from: &str,
    project: &str,
    cwd: &str,
    caps: ColorDepth,
    instances: &SnapshotCache,
) -> ChipInfo {
    let scope_src = if cwd.is_empty() { project } else { cwd };
    let scope_segment = scope_src.rsplit('/').next().unwrap_or(scope_src);
    let scope = if scope_segment.is_empty() {
        "broadcast".to_string()
    } else {
        scope_segment.to_string()
    };

    match sender {
        Some(Sender { kind: Kind::Agent, id: member }) => {
            // For agent senders the cwd is the stable identity key. We
            // don't hash the member id — two sequential sessions in the
            // same dir wear the same nickname stem, with a per-session
            // instance suffix appended to disambiguate.
            //
            // References:
            // - ADR-129: the instance suffix.
            let id = Identity::for_cwd(cwd, caps);
            let display = with_instance(id.nickname, cwd, &member, instances);
            ChipInfo {
                primary: display,
                secondary: scope,
                palette: id.palette,
                style: id.style,
                session_id: Some(member),
            }
        }
        Some(Sender { kind: Kind::System, id: sensor }) => {
            // attend itself: named as attend with its sensor, in one colour,
            // never as a person or an agent.
            let sensor = from.strip_prefix(agent_identity::signal::SYSTEM_PREFIX).unwrap_or(&sensor);
            ChipInfo {
                primary: agent_identity::signal::system_label(sensor),
                secondary: scope,
                palette: ATTEND_PALETTE,
                style: Style::default(),
                session_id: None,
            }
        }
        Some(Sender { kind: Kind::Human, id: member }) => {
            // The username as the person typed it, from `from`; the
            // terminal suffix goes ("aaron@kitty" → "aaron") so the chip
            // reads as the human, not their terminal emulator.
            let username = from.strip_prefix("external:").map_or(member.as_str(), |rest| rest.split('@').next().unwrap_or(rest));
            let id = Identity::for_user(username, &scope, caps);
            ChipInfo {
                primary: username.to_string(),
                secondary: scope,
                palette: id.palette,
                style: id.style,
                session_id: None,
            }
        }
        None => {
            // Unknown sender kind — key the color off the raw `from` so
            // different unknowns at least colorise differently instead of
            // all landing on a default.
            let id = Identity::for_user(from, &scope, caps);
            ChipInfo {
                primary: from.to_string(),
                secondary: scope,
                palette: id.palette,
                style: id.style,
                session_id: None,
            }
        }
    }
}

/// A palette entry as a colour at `depth`, through agent-theme's
/// output. Identity colours are the categorical palette and no theme
/// role (ADR-504 §4, §6): rich terminals get the entry's RGB (at 256
/// colours, its nearest index); basic ones get the entry's own ANSI
/// pick, chosen to read well; without colour, the terminal's default.
pub fn color_for(p: PaletteEntry, depth: ColorDepth) -> Color {
    let c = if agent_identity::is_rich(depth) {
        agent_theme::Color::Rgb(agent_theme::Rgb(p.rgb.0, p.rgb.1, p.rgb.2))
    } else {
        agent_theme::Color::Ansi(p.ansi16)
    };
    c.at(depth).map(agent_theme::ratatui::color).unwrap_or(Color::Reset)
}

/// `<nickname>-<instance>` composition (ADR-129) is the shared
/// derivation in `attend_instances::view`: the peers sensor, the drain,
/// and this chip all call the same function, so a session wears one
/// persona on every surface (#534). Re-exported here so the sibling
/// `registry` submodule keeps building the legend's display strings
/// through the chip's own path.
pub(super) use attend_instances::view::with_instance;

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic test session_ids never have registry entries, so a
    /// fresh cache always returns `None` from `lookup` and the suffix
    /// path falls back to bare nicknames.
    fn empty_cache() -> SnapshotCache {
        SnapshotCache::new()
    }

    #[test]
    fn claude_sender_uses_derived_nickname() {
        // A claude in /home/aaron/.claude gets a nickname from the
        // agent-identity pool, scope comes from cwd basename.
        let chip = chip_for(
            "claude:e74a4a4b-7e3b-49bc-8404-216162e54ba8",
            "claude",
            "/home/aaron/.claude",
            ColorDepth::TrueColor,
            &empty_cache(),
        );
        // No registry row: the nickname and a short session id.
        let expected = Identity::for_cwd("/home/aaron/.claude", ColorDepth::TrueColor);
        assert_eq!(chip.primary, format!("{}·e74a", expected.nickname));
        assert_eq!(chip.secondary, ".claude");
    }

    #[test]
    fn claude_nickname_stable_across_session_ids() {
        // Two sequential claudes in the same cwd share the nickname, which
        // is keyed on cwd, not session. Holding no registry row, each shows
        // its own short session id after it.
        let a = chip_for("claude:aaaa-1", "p", "/home/x", ColorDepth::TrueColor, &empty_cache());
        let b = chip_for("claude:bbbb-2", "p", "/home/x", ColorDepth::TrueColor, &empty_cache());
        let nickname = Identity::for_cwd("/home/x", ColorDepth::TrueColor).nickname;
        assert_eq!((a.primary.as_str(), b.primary.as_str()), (format!("{nickname}·aaaa").as_str(), format!("{nickname}·bbbb").as_str()));
    }

    #[test]
    fn scope_prefers_cwd_basename_over_project() {
        let chip = chip_for("external:aaron", "ignored", "/home/aaron/temp", ColorDepth::TrueColor, &empty_cache());
        assert_eq!(chip.secondary, "temp");
    }

    #[test]
    fn external_strips_terminal_suffix() {
        let chip = chip_for("external:aaron@kitty", "proj", "/home/aaron", ColorDepth::TrueColor, &empty_cache());
        assert_eq!(chip.primary, "aaron");
    }

    /// The chip keeps a long scope whole: the feed's header band cuts what
    /// does not fit its row.
    #[test]
    fn scope_is_kept_whole() {
        let chip = chip_for("external:aaron", "x", "/tmp/some-very-long-directory-name", ColorDepth::TrueColor, &empty_cache());
        assert_eq!(chip.secondary, "some-very-long-directory-name");
    }

    /// A system sender's chip names attend and the sensor, in attend's one
    /// colour whatever the sensor or the scope, with no session.
    #[test]
    fn a_system_sender_is_named_as_attend() {
        let a = chip_for("system:ways-update", "proj", "/home/me/proj", ColorDepth::TrueColor, &empty_cache());
        assert_eq!((a.primary.as_str(), a.secondary.as_str(), a.session_id.as_deref()), ("attend (ways-update)", "proj", None));
        let b = chip_for("system:git", "other", "/srv/other", ColorDepth::TrueColor, &empty_cache());
        assert_eq!(b.primary, "attend (git)");
        assert_eq!((a.palette, a.style), (ATTEND_PALETTE, Style::default()));
        assert_eq!((b.palette, b.style), (ATTEND_PALETTE, Style::default()));
    }

    #[test]
    fn unknown_sender_still_colored() {
        // Something that isn't claude: or external: — we don't crash,
        // we show the raw value and pick a color off it.
        let a = chip_for("mystery:abc", "", "/tmp", ColorDepth::TrueColor, &empty_cache());
        let b = chip_for("mystery:xyz", "", "/tmp", ColorDepth::TrueColor, &empty_cache());
        // Different senders → different colors most of the time. We
        // don't assert inequality (palette is finite), just that the
        // code path doesn't panic and produces valid output.
        assert_eq!(a.primary, "mystery:abc");
        assert_eq!(b.primary, "mystery:xyz");
    }

    #[test]
    fn color_for_follows_the_depth() {
        let p = PaletteEntry { rgb: (10, 20, 30), ansi16: 9, name: "test" };
        assert_eq!(color_for(p, ColorDepth::TrueColor), Color::Rgb(10, 20, 30));
        assert!(matches!(color_for(p, ColorDepth::Ansi256), Color::Indexed(_)));
        assert_eq!(color_for(p, ColorDepth::Ansi16), Color::LightRed, "the entry's own ANSI pick");
        assert_eq!(color_for(p, ColorDepth::NoColor), Color::Reset);
    }
}
