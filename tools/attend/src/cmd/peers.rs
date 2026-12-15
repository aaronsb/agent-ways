// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend peer list` — list the live sessions, of every harness, and their
//! channels.
//! The listing is `verbs::peers`; this renders it. `attend peer resolve`
//! renders `verbs::resolve`.

use crate::verbs::peers::{self, Agent};
use crate::verbs::resolve::{self, MatchedBy};
use agent_identity::{ansi, Identity};
use agent_theme::Painter;

pub(crate) fn cmd_peers(json: bool) {
    let p = peers::peers();
    if json {
        crate::cmd::print_json(&p);
        return;
    }
    let painter = agent_theme::painter();
    let caps = painter.depth();

    // Scope per row, this session first: the cwd basename, extended only
    // where two live sessions would otherwise wear the same label.
    let roster = peers::roster(&p.me, &p.peers);
    let scopes = peers::scopes(&roster);

    let mut t = agent_fmt::Table::new(&["Focus", "Agent", "Status", "Context"]);
    // Pinned: [`fit_scope`] already shortened each label to the cap from the
    // left, and narrowing would cut the tail it kept.
    t.max_width(1, agent_column_cap(&roster, &scopes));
    t.pin(1);

    // Self-row Focus cell: "(self)" identifies which row IS the runner of
    // `attend peer list`, without using the literal string "project" — that
    // priming caused agents to reach for `attend message send --channel project`
    // and silently land signals in an empty `@project/` room.
    t.add_owned(vec![
        "(self)".to_string(),
        render_agent_label(&p.me, &scopes[0], caps, &painter),
        p.me.status.clone(),
        context_cell(p.me.context_pct),
    ]);

    // Show named groups we're focused on
    for c in &p.channels {
        let pin_marker = if c.pinned { " (pinned)" } else { "" };
        let label = format!("{}{pin_marker}", c.name);
        t.add(vec![&label, "(you)", "", ""]);
    }

    // Show peers
    if !p.peers.is_empty() {
        t.add(vec!["", "", "", ""]);
        for (peer, scope) in p.peers.iter().zip(&scopes[1..]) {
            // Same-cwd peers previously rendered "(project)" in the
            // Focus column — a string that primed agents into running
            // `attend message send --channel project`, a group nobody had
            // joined. "(here)" pairs with the self row's "(self)"
            // marker, preserves the same-cwd visual scan, and uses
            // parentheses to make clear it is not a focus group name.
            let focus_label = if peer.here { "(here)".to_string() } else { String::new() };
            t.add_owned(vec![
                focus_label,
                render_agent_label(peer, scope, caps, &painter),
                peer.status.clone(),
                context_cell(peer.context_pct),
            ]);
        }
    }

    let mut out = t.render();

    // Who is in each of this session's channels, so a member sees who
    // joined before anyone posts.
    for c in &p.channels {
        agent_fmt::say!(out, "  #{}: {}", c.name, c.members.join(", "));
    }

    // The channel count is the explicit channels this session joined; the
    // "(self)" row is not one.
    agent_fmt::say!(
        out,
        "  {} agent(s), {} channel(s)",
        p.peers.len() + 1,
        p.channels.len()
    );
    agent_fmt::print_block(&out);
}

/// `attend peer resolve <target>`: the live sessions `target` names, one
/// line each (name, short id, status, liveness, cwd), then the operator's
/// member id. Which rule matched goes to stderr. Exits 3 when nothing
/// matched and 2 for an empty target.
pub(crate) fn cmd_resolve(target: &str, json: bool) {
    if target.trim().is_empty() {
        crate::cmd::refuse_usage("attend peer resolve: the target is empty; give a session id, an agent name or a path", "empty target", json);
    }
    let r = resolve::resolve(target);
    if json {
        crate::cmd::print_json(&r);
    } else {
        let name_w = r.sessions.iter().map(|s| s.name.chars().count()).max().unwrap_or(0);
        let status_w = r.sessions.iter().map(|s| s.status.chars().count()).max().unwrap_or(0);
        // resolve returns only live sessions, so each line says `live`.
        for s in &r.sessions {
            let short: String = s.session_id.chars().take(8).collect();
            println!("{:<name_w$}  {short:<8}  {:<status_w$}  live  {}", s.name, s.status, s.cwd);
        }
        println!("operator: {}", r.operator);
        eprintln!("{}", match_note(&r));
    }
    if r.sessions.is_empty() {
        std::process::exit(3);
    }
}

/// How `peer resolve` matched, or why nothing matched, in one line.
fn match_note(r: &resolve::Resolved) -> String {
    let root = r.root.as_deref().unwrap_or_default();
    let under = if r.repo { format!("at or under the repository root {root}") } else { format!("at or under {root}") };
    match (r.matched_by, &r.root) {
        (Some(MatchedBy::Id), _) => "matched by session id".to_string(),
        (Some(MatchedBy::Name), _) => "matched by agent name".to_string(),
        (Some(MatchedBy::Path), _) => format!("matched by path: the sessions working {under}"),
        (None, Some(_)) => format!("no live session works {under}"),
        (None, None) => format!("no live session has the id or name {:?}, and it is no directory", r.target),
    }
}

/// The "Context" cell: the fill as a whole percent, or blank when the
/// figure is unknown, so an unknown fill does not read as an empty window.
fn context_cell(pct: Option<f64>) -> String {
    pct.map(|p| format!("{p:.0}%")).unwrap_or_default()
}

/// The "Agent" column's width cap. 28 holds a name and a basename; a row
/// whose scope was extended to tell two sessions apart gets room for it, up
/// to [`AGENT_COLUMN_MAX`], since the table's truncation would cut the tail
/// that differs.
fn agent_column_cap(roster: &[&Agent], scopes: &[String]) -> usize {
    roster
        .iter()
        .zip(scopes)
        .filter(|(a, s)| **s != agent_identity::cwd_basename(&a.cwd) || harness_tag(a).is_some())
        .map(|(a, s)| label_len(&a.name, s) + harness_tag(a).map_or(0, |t| t.chars().count() + 1))
        .fold(28, usize::max)
        .min(AGENT_COLUMN_MAX)
}

/// The widest an extended "Agent" cell grows, so a long parent folder cannot
/// push the row past the terminal. [`fit_scope`] shortens the scope to fit.
const AGENT_COLUMN_MAX: usize = 48;

/// Visible length of `name (scope)`.
fn label_len(name: &str, scope: &str) -> usize {
    name.chars().count() + scope.chars().count() + 3
}

/// `scope`, shortened from the left with `…` when `name (scope)` would pass
/// [`AGENT_COLUMN_MAX`]. The tail is kept: the basename and the session-id
/// prefix are the parts that tell two sessions apart.
fn fit_scope<'a>(name: &str, scope: &'a str) -> std::borrow::Cow<'a, str> {
    if label_len(name, scope) <= AGENT_COLUMN_MAX {
        return std::borrow::Cow::Borrowed(scope);
    }
    let keep = AGENT_COLUMN_MAX.saturating_sub(name.chars().count() + 4);
    let skip = scope.chars().count() - keep;
    std::borrow::Cow::Owned(format!("…{}", scope.chars().skip(skip).collect::<String>()))
}

/// Compose the "Agent" column cell: the name (with instance suffix when
/// present, ADR-129) in identity color, then `scope` in parens in dim. The
/// scope is the cwd basename unless [`peers::scopes`] extended it to tell
/// two sessions apart. The agent-fmt table measures visible length correctly
/// even with ANSI codes embedded, so we can style freely without breaking
/// alignment.
///
/// The suffix is part of the name before color wrapping, so the whole
/// `Tamsin-alpha` token shares the identity color — keeps the visual scan
/// tight and matches the wire identity (a single addressable name, not a
/// colored stem with a plain tail).
fn render_agent_label(agent: &Agent, scope: &str, caps: agent_theme::ColorDepth, painter: &Painter) -> String {
    let id = Identity::for_cwd(&agent.cwd, caps);
    let nick = ansi::wrap(&agent.name, &id.palette, id.style, painter);
    let dim_scope = painter.paint(agent_theme::Role::Muted, format!("({})", fit_scope(&agent.name, scope)));
    match harness_tag(agent) {
        Some(tag) => format!("{nick} {dim_scope} {}", painter.paint(agent_theme::Role::Muted, tag)),
        None => format!("{nick} {dim_scope}"),
    }
}

/// The harness after a session's label, `[codex]`, for a session of any
/// harness but Claude Code. A Claude Code session's row reads as it always
/// has, and so does a process no session owns.
///
/// References:
/// - ADR-420 item 3: the harness is a display column, not part of the name.
fn harness_tag(agent: &Agent) -> Option<String> {
    agent.harness.filter(|h| *h != harness_api::HarnessKind::ClaudeCode).map(|h| format!("[{h}]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(sid: &str, cwd: &str, name: &str) -> Agent {
        Agent {
            session_id: Some(sid.to_string()),
            cwd: cwd.to_string(),
            name: name.to_string(),
            nickname: name.to_string(),
            instance: None,
            status: "waiting".to_string(),
            finished: None,
            context_pct: None,
            timezone: None,
            here: false,
            harness: Some(harness_api::HarnessKind::ClaudeCode),
        }
    }

    fn labels(agents: &[Agent]) -> Vec<String> {
        let roster: Vec<&Agent> = agents.iter().collect();
        let scopes = peers::scopes(&roster);
        let painter = Painter::plain();
        roster.iter().zip(&scopes).map(|(a, s)| render_agent_label(a, s, painter.depth(), &painter)).collect()
    }

    #[test]
    fn a_context_figure_renders_as_a_percent_and_no_figure_renders_blank() {
        assert_eq!(context_cell(Some(33.6)), "34%");
        assert_eq!(context_cell(Some(0.4)), "0%");
        assert_eq!(context_cell(None), "");
    }

    #[test]
    fn labels_without_a_collision_are_name_and_basename() {
        let agents = [
            agent("aaaaaaaa-1", "/home/a/praecipio/ai-workstation-ops", "Clelia"),
            agent("bbbbbbbb-2", "/home/a/over-the-hill", "Clelia"),
            agent("cccccccc-3", "/home/a/app", "McKay"),
        ];
        assert_eq!(labels(&agents), ["Clelia (ai-workstation-ops)", "Clelia (over-the-hill)", "McKay (app)"]);
        let roster: Vec<&Agent> = agents.iter().collect();
        assert_eq!(agent_column_cap(&roster, &peers::scopes(&roster)), 28);
    }

    /// A session of another harness carries its harness after the label;
    /// a Claude Code row, and a process no session owns, read as before.
    #[test]
    fn only_a_row_of_another_harness_is_tagged() {
        let mut agents = [agent("aaaaaaaa-1", "/w/proj", "Clelia"), agent("bbbbbbbb-2", "/w/proj", "Clelia-alpha"), agent("cccccccc-3", "/w/other", "McKay")];
        agents[1].harness = Some(harness_api::HarnessKind::Codex);
        agents[2].harness = None;
        assert_eq!(labels(&agents), ["Clelia (proj)", "Clelia-alpha (proj) [codex]", "McKay (other)"]);
    }

    #[test]
    fn colliding_labels_are_told_apart_and_fit_the_column() {
        let agents = [
            agent("aaaaaaaa-1111", "/x/praecipio/app", "Clelia-alpha"),
            agent("bbbbbbbb-2222", "/y/praecipio/app", "Clelia-alpha"),
            agent("cccccccc-3333", "/z/personal/app", "Clelia-alpha"),
        ];
        let got = labels(&agents);
        assert_eq!(
            got,
            [
                "Clelia-alpha (praecipio/app aaaaaaaa)",
                "Clelia-alpha (praecipio/app bbbbbbbb)",
                "Clelia-alpha (personal/app)",
            ]
        );
        let roster: Vec<&Agent> = agents.iter().collect();
        assert_eq!(agent_column_cap(&roster, &peers::scopes(&roster)), got[0].len());
    }

    #[test]
    fn a_long_extended_label_is_shortened_from_the_left_to_the_column_max() {
        let agents = [
            agent("aaaaaaaa-1111", "/x/a-very-long-client-folder-name-indeed/app", "Clelia-alpha"),
            agent("bbbbbbbb-2222", "/y/a-very-long-client-folder-name-indeed/app", "Clelia-alpha"),
        ];
        let got = labels(&agents);
        assert_eq!(got[0], "Clelia-alpha (…-folder-name-indeed/app aaaaaaaa)");
        assert_eq!(got[1], "Clelia-alpha (…-folder-name-indeed/app bbbbbbbb)");
        assert!(got.iter().all(|l| l.chars().count() == AGENT_COLUMN_MAX));
        let roster: Vec<&Agent> = agents.iter().collect();
        assert_eq!(agent_column_cap(&roster, &peers::scopes(&roster)), AGENT_COLUMN_MAX);
    }
}
