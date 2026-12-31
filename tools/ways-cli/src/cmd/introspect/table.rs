// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The replay's ways table and its context lines on agent-tui: the columns
//! `ways session ways` prints (Way, Agent, Epoch, Dist, Trigger, the
//! waypoint, Re-disclose) as ratatui rows, and the token gauge and the
//! counts of what brings the ways back below them. The values and their colours come from `cmd::render`, the
//! same as `ways session ways`; only the drawing differs.

use agent_tui::ratatui::layout::{Alignment, Constraint};
use agent_tui::ratatui::style::{Modifier, Style};
use agent_tui::ratatui::text::{Line, Span};
use agent_tui::ratatui::widgets::{Cell, Row};
use agent_tui::theme;

use super::agents::Agents;
use super::model::{ActiveWay, Fate, Frame};
use crate::cmd::render::{self, WaypointSet};

/// The Agent column's width in a table `inner` cells wide: the widest name
/// of the session's agents, so it holds still across frames, from the
/// header's five cells to sixteen, while Way keeps eighteen. Narrower,
/// Agent gives up cells to eight, then Way, to its twelve. At 80 columns
/// Agent has ten and Way eighteen.
pub(super) fn agent_width(agents: &Agents, inner: usize) -> u16 {
    let widest = agents.widest();
    let room = inner.saturating_sub(HIGHLIGHT + WAY_KEEP + fixed() + GAPS).max(AGENT_MIN);
    widest.clamp(5, AGENT_MAX).min(room) as u16
}

const WAY_MIN: usize = 12;
const WAY_KEEP: usize = 18;
const AGENT_MIN: usize = 8;
const AGENT_MAX: usize = 16;
/// The waypoints this frame draws: the palette's theme set, which the
/// screen's look already dropped where `theme.waypoints` is `default`.
pub(super) fn waypoints() -> WaypointSet {
    let p = theme::current().painter;
    WaypointSet::new(p.waypoints(), p.depth())
}

/// Epoch, Dist, Trigger, the waypoint and Re-disclose.
fn fixed() -> usize {
    5 + 5 + 13 + waypoints().width() + 13
}
/// Two cells between each of the seven columns.
const GAPS: usize = 6 * 2;
/// The selection mark's column.
const HIGHLIGHT: usize = 1;

/// The table's column widths, Way taking what is left.
pub(super) fn widths(agent: u16) -> [Constraint; 7] {
    [
        Constraint::Min(WAY_MIN as u16),
        Constraint::Length(agent),
        Constraint::Length(5),
        Constraint::Length(5),
        Constraint::Length(13),
        Constraint::Length(waypoints().width() as u16),
        Constraint::Length(13),
    ]
}

/// Each fate's mark before a way's name, the theme's event glyph and a
/// space, and the name's colour: the one table both come from, so they
/// agree. Without colour the mark carries it; a fired way has none, and a
/// check's fire has its `✓ check` line.
pub(super) fn look(fate: Fate) -> (String, Style) {
    let ev = theme::events();
    let (mark, style) = match fate {
        Fate::Injected => ("", theme::ok()),
        Fate::Redisclosed => (ev.redisclosed, theme::accent()),
        Fate::CheckFired => ("", theme::info()),
        Fate::WouldBlock => (ev.would_block, theme::warn()),
        Fate::Blocked => (ev.blocked, theme::err()),
        Fate::RefireHeld => (ev.refire_held, theme::muted()),
        Fate::CapHeld => (ev.cap_held, ink(agent_theme::Style::new().role(agent_theme::Role::Alt))),
    };
    (if mark.is_empty() { String::new() } else { format!("{mark} ") }, style)
}

/// A way's name with its fate's mark, in its fate's colour, cut to `width`
/// cells from the left so the leaf stays.
pub(super) fn way_name(w: &ActiveWay, width: usize) -> Span<'static> {
    let (mark, style) = look(Fate::of(w));
    let room = width.saturating_sub(agent_fmt::visible_len(&mark));
    Span::styled(format!("{mark}{}", keep_tail(&w.id, room)), style)
}

/// `id` in at most `width` cells: whole trailing segments after `…/`
/// (`…/docs/adr`), or the leaf's tail after `…` when even it does not fit.
pub(super) fn keep_tail(id: &str, width: usize) -> String {
    let len = |s: &str| s.chars().count();
    if len(id) <= width {
        return id.to_string();
    }
    let segs: Vec<&str> = id.split('/').collect();
    let mut tail = String::new();
    for seg in segs.iter().rev() {
        let next = if tail.is_empty() { seg.to_string() } else { format!("{seg}/{tail}") };
        if len(&next) + 2 > width {
            break;
        }
        tail = next;
    }
    if !tail.is_empty() {
        return format!("…/{tail}");
    }
    let keep = width.saturating_sub(1);
    let chars: Vec<char> = id.chars().collect();
    format!("…{}", chars[chars.len().saturating_sub(keep)..].iter().collect::<String>())
}

/// The Way column's width beside an Agent column `agent_w` wide.
pub(super) fn way_width(inner: usize, agent_w: u16) -> usize {
    inner.saturating_sub(HIGHLIGHT + agent_w as usize + fixed() + GAPS).max(WAY_MIN)
}

/// An agent's name in its colour, cut to `width` display cells: a
/// workflow member keeps the end of its label (`wf·…:judge`), any other the
/// start (`code-revi…`), and a disambiguating short id stays whole
/// (`gene…·a3897`).
pub(super) fn agent_cell(agents: &Agents, id: &str, width: u16) -> Line<'static> {
    let w = width as usize;
    let (base, suffix) = agents.parts(id);
    let suffix = suffix.map(|s| format!("·{s}")).unwrap_or_default();
    let room = w.saturating_sub(agent_fmt::visible_len(&suffix)).max(2);
    let base = match base.strip_prefix("wf·") {
        Some(l) if agent_fmt::visible_len(&base) > room => format!("wf·…{}", tail_cells(l, room.saturating_sub(4))),
        _ => agent_fmt::truncate_visible(&base, room),
    };
    Line::styled(agent_fmt::truncate_visible(&format!("{base}{suffix}"), w), agents.style(id))
}

/// The end of `s` in at most `cells` display cells.
fn tail_cells(s: &str, cells: usize) -> String {
    let mut out: Vec<char> = Vec::new();
    let mut used = 0;
    for c in s.chars().rev() {
        let cw = agent_fmt::visible_len(c.encode_utf8(&mut [0; 4]));
        if used + cw > cells {
            break;
        }
        used += cw;
        out.push(c);
    }
    out.iter().rev().collect()
}


/// An agent-theme style as the frame's palette draws it.
fn ink(s: agent_theme::Style) -> Style {
    theme::current().painter.ratatui(s)
}

pub(super) fn header() -> Row<'static> {
    let right = |t: &'static str| Cell::from(Line::from(t).alignment(Alignment::Right));
    Row::new(vec![Cell::from("Way"), Cell::from("Agent"), right("Epoch"), right("Dist"), Cell::from("Trigger"), Cell::from(render::WAYPOINT_HEADER), Cell::from("Re-disclose")])
        .style(Style::new().add_modifier(Modifier::BOLD))
}

/// The waypoint of a way's cluster, in its colour, padded to the set's
/// width.
fn waypoint(set: &WaypointSet, cluster: usize) -> Span<'static> {
    let glyph = set.glyph(cluster);
    let text = format!("{glyph}{}", " ".repeat(set.width().saturating_sub(agent_tui::wrap::str_width(glyph))));
    match set.color(cluster) {
        Some(c) => Span::styled(text, Style::new().fg(agent_theme::ratatui::color(c))),
        None => Span::raw(text),
    }
}

/// One row per active way of `frame` and agent that fired it: two lines
/// when its check has fired, the second naming the agent the check counted
/// against. The name takes its fate's mark and colour ([`look`]); a way
/// fired or re-disclosed in this frame is bold.
pub(super) fn rows(frame: &Frame, agents: &Agents, agent_w: u16, inner: usize) -> Vec<Row<'static>> {
    let groups = render::return_groups(&frame.ways);
    let way_w = way_width(inner, agent_w);
    let set = waypoints();
    frame
        .ways
        .iter()
        .map(|w| {
            // Distance counts in the agent's own context.
            let epoch = frame.epoch_of(&w.agent);
            let distance = epoch.saturating_sub(w.epoch_fired);
            let (next, next_style) = render::next_cell(w, epoch, &theme::events());
            let mark = w.compactions_left.map_or(Span::raw(" "), |g| waypoint(&set, render::cluster_of(g, &groups, set.len())));
            let mut way = vec![Line::from(way_name(w, way_w))];
            let mut agent = vec![agent_cell(agents, &w.agent, agent_w)];
            if w.check_fires > 0 {
                way.push(Line::styled(format!("  {} ×{} decay {:.2}", theme::events().check, w.check_fires, decay(w.check_fires)), theme::muted()));
                agent.push(agent_cell(agents, &w.agent, agent_w));
            }
            let height = way.len() as u16;
            let style = if w.is_new || w.is_redisclosed { Style::new().add_modifier(Modifier::BOLD) } else { Style::new() };
            Row::new(vec![
                Cell::from(way),
                Cell::from(agent),
                Cell::from(Line::from(w.epoch_fired.to_string()).alignment(Alignment::Right)),
                Cell::from(Line::styled(distance.to_string(), ink(render::distance_style(distance, epoch))).alignment(Alignment::Right)),
                Cell::from(render::format_trigger(&w.trigger)),
                Cell::from(mark),
                Cell::from(Span::styled(next, ink(next_style))),
            ])
            .height(height)
            .style(style)
        })
        .collect()
}

/// A check's decay after `fires` fires.
pub(super) fn decay(fires: u64) -> f64 {
    1.0 / (fires as f64 + 1.0)
}

/// The lines under the table, most useful first: the token gauge, what brings
/// the ways back, and what changed in this frame. Each is `width` columns at most; the caller keeps as many as fit.
pub(super) fn context(frame: &Frame, window_k: Option<u64>, width: usize) -> Vec<(u8, Line<'static>)> {
    let mut out: Vec<(u8, Line<'static>)> = Vec::new();
    if let (Some(tokens_k @ 1..), Some(window_k)) = (frame.token_position_k, window_k) {
        let pct = (tokens_k * 100).checked_div(window_k).unwrap_or(0).min(100);
        let label = format!(" {pct}% ({tokens_k}K / {window_k}K)");
        let bar = width.saturating_sub(label.chars().count()).max(1);
        let filled = (pct as usize * bar / 100).min(bar);
        let style = ink(render::traffic(pct < 50, pct < 75));
        out.push((0, Line::from(vec![Span::styled(format!("{}{}", "█".repeat(filled), "░".repeat(bar - filled)), style), Span::raw(label)])));

        let mut zones: Vec<Span<'static>> = Vec::new();
        for (text, style) in render::zones(&frame.ways, &theme::events()) {
            if !zones.is_empty() {
                zones.push(Span::raw("  "));
            }
            zones.push(Span::styled(text, ink(style)));
        }
        if !zones.is_empty() {
            out.push((1, Line::from(zones)));
        }
    }
    if !frame.new_events.is_empty() {
        // The notes keep `↻`, `✓` and `◌` in JSON; the screen draws the
        // theme's event glyph for each, as the rows do.
        let ev = theme::events();
        let notes: Vec<String> = frame.new_events.iter().map(|e| event_note(e, &ev)).collect();
        let text = agent_fmt::truncate_visible(&format!("+ {}", notes.join(", ")), width);
        out.push((2, Line::styled(text, theme::ok().add_modifier(Modifier::BOLD))));
    }
    // #786: the subagent switch held ways back here, one mark each.
    if !frame.suppressed.is_empty() {
        let each: Vec<String> = frame.suppressed.iter().map(|s| s.label()).collect();
        let text = agent_fmt::truncate_visible(&format!("{} suppressed: {}", theme::events().suppressed, each.join(", ")), width);
        out.push((2, Line::styled(text, theme::warn())));
    }
    out
}

/// A frame's event note as the screen draws it: the `↻`, `✓` and `◌` the
/// notes are recorded with become the theme's re-disclosure, check and
/// would-block glyphs.
fn event_note(note: &str, ev: &agent_theme::Events) -> String {
    for (tag, glyph) in [("↻ ", ev.redisclosed), ("✓ ", ev.check), ("◌ ", ev.would_block)] {
        if let Some(rest) = note.strip_prefix(tag) {
            return format!("{glyph} {rest}");
        }
    }
    note.to_string()
}
