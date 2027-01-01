// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The guided flows through the real app: keys, clicks, the queue and the
//! review, over a fixture home. Nothing here runs `ways`: the adapter
//! serves the flows over the fixture and logs what an apply would do.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use agent_tui::flow::Flow;
use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use agent_tui::testkit::{render, rows};
use agent_tui::tree::{Node, Queued};
use agent_tui::{Adapter, App, Write};

use super::flows::testkit::Fixture;
use super::flows::{self, Env};
use super::{mods, Ctx, Ways};

/// Serves the flows over a fixture and logs each command an apply runs.
struct Fixtured {
    env: Env,
    ran: Rc<RefCell<Vec<String>>>,
}

impl Adapter for Fixtured {
    fn write(&mut self, _: &Path, _: &[Write]) -> Result<(), String> {
        Ok(())
    }
    fn run(&mut self, q: &Queued) -> Result<(), String> {
        self.ran.borrow_mut().push(q.command.clone());
        Ok(())
    }
    fn flow(&self, name: &str) -> Option<Flow> {
        flows::flow(&self.env, name)
    }
}

/// The real tabs, built from the registry with no settings file, over the
/// fixture's (empty) corpus.
fn roots(fx: &Fixture) -> Vec<Node> {
    let ctx = Ctx {
        project: fx.root.join("work/current"),
        for_project: true,
        in_project: true,
        home: fx.root.clone(),
        corpus: fx.root.join("corpus"),
        user_ways: fx.root.join(".config/agent-ways/ways"),
        themes: None,
        xdg_config: fx.root.join(".config"),
        discovery: Default::default(),
        claude: fx.root.join(".claude"),
        judge: || None,
        mods: Vec::new,
        sensors: || crate::cmd::modules::sensors::Attend::Absent,
        mods_background: false,
    };
    // The shipped sensor files are a layer every install has.
    let shipped: Vec<_> = attend_config::sensors::SHIPPED.iter().map(|(n, t)| attend_config::sensors::file_layer(n, sensor_spec::Origin::Builtin, None, t)).collect();
    // This fixture has no enabled harness homes. Do not discover the developer's.
    Ways::with_approvals(ctx, Some(Vec::new())).build(&shipped)
}

fn app_with(fx: &Fixture, env: Env) -> (App, Rc<RefCell<Vec<String>>>) {
    let ran = Rc::new(RefCell::new(Vec::new()));
    (App::new("t", roots(fx)).adapter(Fixtured { env, ran: ran.clone() }), ran)
}

fn app(fx: &Fixture) -> App {
    app_with(fx, fx.env()).0
}

fn press(app: &mut App, ks: &[KeyCode]) {
    for k in ks {
        assert!(app.key(KeyEvent::new(*k, KeyModifiers::NONE)));
    }
}

fn type_str(app: &mut App, s: &str) {
    for c in s.chars() {
        press(app, &[KeyCode::Char(c)]);
    }
}

fn frame(app: &mut App, w: u16, h: u16) -> Vec<String> {
    rows(&render(app, w, h))
}

fn text(app: &mut App) -> String {
    frame(app, 100, 30).join("\n")
}

fn find(app: &mut App, needle: &str) -> (u16, u16) {
    for (y, line) in frame(app, 100, 30).iter().enumerate() {
        if let Some(b) = line.find(needle) {
            return (line[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{}", text(app));
}

fn click_text(app: &mut App, needle: &str) {
    let (x, y) = find(app, needle);
    app.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: x + 1, row: y, modifiers: KeyModifiers::NONE });
}

fn flow(app: &App) -> &Flow {
    app.flow().expect("a flow is open")
}

fn queue(app: &App) -> Vec<String> {
    app.queued().iter().map(|q| q.command.clone()).collect()
}

/// The install tab, with the flow open from the `targets` row's menu.
fn activate(fx: &Fixture) -> App {
    let mut app = app(fx);
    press(&mut app, &[KeyCode::Char('4'), KeyCode::Char('a'), KeyCode::Enter]);
    app
}

fn nodes(n: &Node) -> Vec<&Node> {
    std::iter::once(n).chain(n.children.iter().flat_map(nodes)).collect()
}

#[test]
fn an_engine_no_profile_names_is_a_finding_set_repairs_not_fix() {
    let fx = Fixture::home();
    let path = fx.root.join(".config/agent-ways/agent.yaml");
    let schema = &ways_agent_core::settings::SCHEMA;
    let layer = agent_settings::Layer::from_text(schema, "user", ways_agent_core::settings::FILE, agent_settings::LayerScope::User, Some(&path), "engine: gone\n");
    let layers = super::super::with_choices(vec![layer]);
    let roots = Ways::new(ctx_of(&fx)).build(&layers);
    let gate = roots.iter().find(|r| r.name == "gate").expect("a gate tab");
    let findings = nodes(gate).into_iter().find(|n| n.name == "findings").expect("a findings group");
    let row = &findings.children[0];
    assert!(row.finding.as_deref().is_some_and(|f| f.contains("expected one of anthropic, openrouter, claude-code, found 'gone'")), "{:?}", row.finding);
    assert!(row.actions.is_empty(), "no `fix`: it would change nothing");
    assert!(row.doc.contains("`ways settings set gate.engine <choice>` repairs it") && row.doc.contains("loads as written"), "{}", row.doc);
    assert!(!findings.doc.contains("A section with a finding falls through"), "{}", findings.doc);
}

#[test]
fn every_action_on_every_tab_has_one_key_of_its_own() {
    let fx = Fixture::home();
    let roots = roots(&fx);
    let with_actions: Vec<&Node> = roots.iter().flat_map(nodes).filter(|n| !n.actions.is_empty()).collect();
    assert!(with_actions.len() >= 3, "the sweep reached the install and gate actions");
    for n in with_actions {
        let bad = agent_tui::tree::key_conflicts(&n.actions);
        assert!(bad.is_empty(), "{}: {bad:?}", n.name);
    }
}

#[test]
fn the_footer_names_the_selection_s_actions_and_their_keys_run_them() {
    let fx = Fixture::home();
    let mut app = app(&fx);
    press(&mut app, &[KeyCode::Char('4')]);
    let last = frame(&mut app, 100, 30).last().cloned().unwrap();
    assert!(last.contains("t set up agents · M manual path · s search home"), "{last}");
    press(&mut app, &[KeyCode::Char('M')]);
    assert!(text(&mut app).contains("path ▏"));
    press(&mut app, &[KeyCode::Esc, KeyCode::Esc, KeyCode::Char('t')]);
    assert_eq!(flow(&app).key, "install.targets");
}

#[test]
fn the_install_tab_launches_the_activation_flow_from_its_menu() {
    let fx = Fixture::home();
    let mut app = activate(&fx);
    let t = text(&mut app);
    assert!(t.contains("Install Ways + Attend in agent homes") && t.contains("1 pick · 2 preview · 3 confirm"), "{t}");
    for want in ["~/.claude-work", "available", "~/.claude ", "enabled", "Other…", "Next (Enter)", "Cancel (q)"] {
        assert!(t.contains(want), "{want} missing:\n{t}");
    }
    assert!(!t.contains("Back (Esc)"), "no Back on the first step");
    assert_eq!(flow(&app).key, "install.targets");
}

#[test]
fn next_back_and_cancel_by_key() {
    let fx = Fixture::home();
    let mut app = activate(&fx);
    // The first row, ~/.claude, is active and cannot be picked; Next says so.
    press(&mut app, &[KeyCode::Right]);
    assert_eq!(flow(&app).step(), 0);
    assert!(text(&mut app).contains("nothing picked yet"));
    press(&mut app, &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Right]);
    assert_eq!(flow(&app).step(), 1);
    let t = text(&mut app);
    assert!(t.contains("plan for") && t.contains("Back (Esc)") && t.contains("2 preview"), "{t}");
    press(&mut app, &[KeyCode::Right]);
    assert_eq!(flow(&app).step(), 2);
    assert!(text(&mut app).contains("Finish (Enter)"));
    press(&mut app, &[KeyCode::Esc, KeyCode::Esc]);
    assert_eq!((flow(&app).step(), flow(&app).picked_ids().len()), (0, 1), "back twice returns to the pick with it kept");
    press(&mut app, &[KeyCode::Esc]);
    assert!(app.flow().is_none(), "Esc on the first step cancels");
    assert!(queue(&app).is_empty() && app.message().contains("cancelled"));
}

#[test]
fn cancel_anywhere_queues_nothing() {
    let fx = Fixture::home();
    for steps in 0..3 {
        let mut app = activate(&fx);
        press(&mut app, &[KeyCode::Down, KeyCode::Char(' ')]);
        press(&mut app, &vec![KeyCode::Right; steps]);
        assert_eq!(flow(&app).step(), steps);
        click_text(&mut app, "Cancel (q)");
        assert!(app.flow().is_none() && queue(&app).is_empty() && app.pending() == 0, "step {steps}");
    }
    let mut app = activate(&fx);
    press(&mut app, &[KeyCode::Down, KeyCode::Enter, KeyCode::Right, KeyCode::Char('q')]);
    assert!(app.flow().is_none() && queue(&app).is_empty());
    let mut app = activate(&fx);
    assert!(app.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
    assert!(app.flow().is_none() && !app.guarding(), "^C drops the flow without the quit prompt");
}

#[test]
fn multi_select_by_key_and_other_by_typed_path() {
    let fx = Fixture::home();
    fx.dir("extra/.claude-x");
    fx.file("extra/.claude-x/settings.json", "{}");
    let mut app = activate(&fx);
    press(&mut app, &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Down, KeyCode::Char(' ')]);
    assert_eq!(flow(&app).picked_ids().len(), 2);
    press(&mut app, &[KeyCode::End, KeyCode::Enter]);
    assert!(text(&mut app).contains("path ▏"));
    type_str(&mut app, &format!("{}/extra/.claude-x", fx.root.display()));
    press(&mut app, &[KeyCode::Enter]);
    assert_eq!(flow(&app).picked_ids().len(), 3);
    assert!(text(&mut app).contains("extra/.claude-x"));
    press(&mut app, &[KeyCode::Right, KeyCode::Right, KeyCode::Enter]);
    let q = queue(&app);
    assert_eq!(q.len(), 3, "{q:?}");
    assert!(q.iter().all(|c| c.starts_with("ways manage target add ")), "{q:?}");
}

/// A path as a queued command line carries it.
fn arg(p: &Path) -> String {
    agent_tui::tree::quote(&p.display().to_string())
}

#[test]
fn a_finished_flow_queues_on_its_tab_and_the_review_applies_it() {
    let fx = Fixture::home();
    let (mut app, ran) = app_with(&fx, fx.env());
    press(&mut app, &[KeyCode::Char('4'), KeyCode::Char('a'), KeyCode::Enter]);
    press(&mut app, &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Right, KeyCode::Right, KeyCode::Enter]);
    assert!(app.flow().is_none());
    let q = app.queued();
    assert_eq!(q.len(), 1);
    // Discovery queues the canonical home, which can differ from the
    // temporary directory spelling on Windows and macOS.
    let home = fx.root.join(".claude-work").canonicalize().unwrap();
    let expected = format!("ways manage target add {} --harness claude-code --commit", arg(&home));
    assert_eq!(q[0].command, expected);
    assert!(q[0].confirm && q[0].key == "install.targets");
    assert_eq!((app.pending_in(3), app.pending_in(0)), (1, 0), "it counts on the install tab only");
    press(&mut app, &[KeyCode::Char('w')]);
    let t = text(&mut app);
    assert!(t.contains("review") && t.contains("queued") && t.contains("$ ways mana") && t.contains('▲'), "{t}");
    press(&mut app, &[KeyCode::Down]);
    let t = text(&mut app);
    assert!(t.contains("asks") && t.contains("yes: it is"), "{t}");
    press(&mut app, &[KeyCode::Char('a')]);
    agent_tui::testkit::finish_apply(&mut app);
    assert_eq!(*ran.borrow(), [expected]);
    assert_eq!(app.pending(), 0);
}

#[test]
fn a_disabled_recorded_target_is_enabled_not_added() {
    let fx = Fixture::home();
    let off = fx.dir("elsewhere/.claude-off");
    let mut env = fx.env();
    env.targets = vec![crate::config::Target {enabled: false, ..crate::config::Target::new(off.display().to_string())}];
    let (mut app, _) = app_with(&fx, env);
    press(&mut app, &[KeyCode::Char('4'), KeyCode::Char('a'), KeyCode::Enter]);
    assert!(text(&mut app).contains("disabled"));
    press(&mut app, &[KeyCode::Char(' '), KeyCode::Right, KeyCode::Right, KeyCode::Enter]);
    assert_eq!(queue(&app)[0], format!("ways manage target enable {} --commit", arg(&off.canonicalize().unwrap())));
}

#[test]
fn clicks_pick_a_row_open_other_press_next_and_back() {
    let fx = Fixture::home();
    let mut app = activate(&fx);
    click_text(&mut app, "~/.claude-work");
    assert_eq!(flow(&app).picked_ids().len(), 1);
    click_text(&mut app, "Other…");
    assert!(text(&mut app).contains("path ▏"), "a click on Other opens the path entry");
    click_text(&mut app, "Next (Enter)");
    assert_eq!(flow(&app).step(), 0, "buttons other than Cancel wait while typing");
    press(&mut app, &[KeyCode::Esc]);
    // Next does what Enter does: on Other… it opens the path entry again.
    click_text(&mut app, "Next (Enter)");
    assert!(text(&mut app).contains("path ▏"), "Next on Other… opens the path entry");
    press(&mut app, &[KeyCode::Esc, KeyCode::Up]);
    click_text(&mut app, "Next (Enter)");
    assert_eq!(flow(&app).step(), 1);
    click_text(&mut app, "Back (Esc)");
    assert_eq!(flow(&app).step(), 0);
    click_text(&mut app, "Next (Enter)");
    click_text(&mut app, "Next (Enter)");
    click_text(&mut app, "Finish (Enter)");
    assert_eq!(queue(&app).len(), 1);
}

#[test]
fn the_preview_scrolls_with_keys_and_the_wheel() {
    let fx = Fixture::home();
    let mut app = activate(&fx);
    press(&mut app, &[KeyCode::Down, KeyCode::Char(' '), KeyCode::Down, KeyCode::Char(' '), KeyCode::Right]);
    let wheel = |app: &mut App, kind| {
        frame(app, 100, 24);
        app.mouse(MouseEvent { kind, column: 10, row: 10, modifiers: KeyModifiers::NONE });
    };
    assert!(text(&mut app).contains("lines 1-"), "the footer places the view");
    wheel(&mut app, MouseEventKind::ScrollDown);
    press(&mut app, &[KeyCode::Down]);
    assert!(text(&mut app).contains("lines 3-"), "{}", text(&mut app));
    wheel(&mut app, MouseEventKind::ScrollUp);
    press(&mut app, &[KeyCode::PageDown]);
    let last = text(&mut app);
    assert!(last.contains("--force") || last.contains("move a hook"), "{last}");
}

#[test]
fn the_project_flow_queues_init_and_the_checkbox_adds_enable() {
    let fx = Fixture::home();
    fx.dir("work/current/.git");
    let mut app = app(&fx);
    press(&mut app, &[KeyCode::Char('1'), KeyCode::Char('a'), KeyCode::Enter]);
    let t = text(&mut app);
    assert!(t.contains("set up agent-ways in a project") && t.contains("current directory") && t.contains("none"), "{t}");
    assert_eq!(flow(&app).key, "ways");
    press(&mut app, &[KeyCode::Char(' '), KeyCode::Right]);
    let t = text(&mut app);
    // The MEMORY.md line names a long path; init_preview's own test checks it.
    for want in ["ways init --project", ".agents/ways/", ".agents/ways.yaml", ".agents/.gitignore", "_template.md"] {
        assert!(t.contains(want), "{want}:\n{t}");
    }
    press(&mut app, &[KeyCode::Right]);
    // A long path is cut in the middle of the line, so only its head is sure to show.
    assert!(text(&mut app).contains("$ ways init --pro"));
    click_text(&mut app, "also set ways.enabled");
    assert!(text(&mut app).contains("[x] also set ways.enabled"));
    press(&mut app, &[KeyCode::Enter]);
    let dir = fx.root.join("work/current");
    assert_eq!(queue(&app), [format!("ways init --project {}", arg(&dir)), format!("ways settings set ways.enabled true --project {}", arg(&dir))]);
    assert_eq!(app.pending_in(0), 2);
}

#[test]
fn a_project_init_would_skip_queues_nothing() {
    let fx = Fixture::home();
    let mut app = app(&fx);
    press(&mut app, &[KeyCode::Char('a'), KeyCode::Enter, KeyCode::Char(' '), KeyCode::Right]);
    assert!(text(&mut app).contains("init does nothing"));
    press(&mut app, &[KeyCode::Right]);
    assert!(text(&mut app).contains("nothing: this choice has no command to queue"));
    press(&mut app, &[KeyCode::Enter]);
    assert!(queue(&app).is_empty() && app.message().contains("nothing to queue"));
}

#[test]
fn the_flow_fits_80x25() {
    let fx = Fixture::home();
    let mut app = activate(&fx);
    let f = frame(&mut app, 80, 25);
    assert!(f.iter().any(|l| l.contains("Next (Enter)")) && f.iter().any(|l| l.contains("1 pick · 2 preview · 3 confirm")));
    press(&mut app, &[KeyCode::Down, KeyCode::Enter]);
    assert!(frame(&mut app, 80, 25).iter().any(|l| l.contains("Back (Esc)")));
}

#[test]
fn the_tabs_are_the_registry_roots_with_a_toggle_per_corpus_way() {
    let fx = Fixture::home();
    for id in ["a/one", "a/one/two", "b/three"] {
        let name = id.rsplit('/').next().unwrap();
        fx.file(&format!("corpus/{id}/{name}.md"), &format!("---\ndescription: {name}\n---\n"));
    }
    let r = roots(&fx);
    assert_eq!(r.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["ways", "matching", "gate", "install", "attend", "sensors", "mod"]);
    // attend's tabs: its sections, and a group per sensor on the next one.
    // The loose keys, attend.listening and attend.project_sensors among them,
    // sit in the tab's settings.
    assert_eq!(r[4].children.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["settings", "continuity", "governor", "engagement", "cleanup", "chat"]);
    assert_eq!(r[5].children.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), attend_config::sensors::SHIPPED.iter().map(|(n, _)| *n).collect::<Vec<_>>());
    let project = r[0].children.iter().find(|n| n.name == "project").expect("the per-way toggles");
    let shipped = project.children.iter().find(|n| n.name == "shipped").expect("shipped ways in their own section");
    assert!(shipped.section, "a scope section is no part of the keys");
    let one = &shipped.children.iter().find(|n| n.name == "a").unwrap().children[0];
    assert_eq!(one.name, "one");
    let s = one.setting.as_ref().expect("a way is a toggle");
    assert_eq!((s.value.as_str(), s.store.as_ref().map(|st| st.key.as_str())), ("true", Some("ways.project.a/one")));
    assert_eq!(one.children[0].name, "two", "a way with ways under it is both a toggle and a group");
    assert!(PathBuf::from(&s.store.as_ref().unwrap().file).ends_with("work/current/.agents/ways.yaml"), "a toggle writes the project file");
    assert!(r[3].children.iter().any(|n| n.name == "targets" && !n.actions.is_empty()));
    assert!(r.iter().all(|t| t.children.iter().all(|n| n.name != "theme")), "the theme keys belong to the theme tab");
    // The theme section is declared once, in agent-theme, and its shapes are the screens' own.
    assert_eq!(agent_theme::settings::SHAPES, agent_tui::theme::Shape::NAMES);
}

fn section<'a>(project: &'a Node, name: &str) -> &'a Node {
    project.children.iter().find(|n| n.name == name).unwrap_or_else(|| panic!("no {name} section"))
}

#[test]
fn the_ways_tab_lists_every_scope_each_way_once_where_it_wins() {
    let fx = Fixture::home();
    let way = |root: &str, id: &str, extra: &str| {
        let name = id.rsplit('/').next().unwrap();
        fx.file(&format!("{root}/{id}/{name}.md"), &format!("---\ndescription: {name} from {root}\n{extra}---\n"));
    };
    way("corpus", "a/one", "");
    way("corpus", "b/three", "");
    way(".config/agent-ways/ways", "b/three", "vocabulary: mine\n");
    way("work/current/.agents/ways", "api/dual", "pattern: \\bapi\\b\nmacro: prepend\n");
    fx.file("work/current/.agents/ways/api/dual/macro.sh", "#!/bin/sh\n# says what the API is\ncurl -s localhost/api\n");
    let r = roots(&fx);
    let project = r[0].children.iter().find(|n| n.name == "project").unwrap();
    let names: Vec<&str> = project.children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["this project", "your ways", "shipped"], "scopes in precedence order");
    let mine = &section(project, "your ways").children[0].children[0];
    assert_eq!(mine.name, "three");
    assert!(section(project, "shipped").children.iter().all(|d| d.name != "b"), "a user way shadows the shipped one");
    assert!(mine.about.contains("three from .config/agent-ways/ways") && mine.about.contains("vocabulary mine"), "{}", mine.about);
    let dual = &section(project, "this project").children[0].children[0];
    let st = dual.setting.as_ref().unwrap().store.as_ref().unwrap();
    assert_eq!(st.key, "ways.project.api/dual", "a project way's switch has the same key as any other");
    assert!(dual.about.contains("pattern    \\bapi\\b") && dual.about.contains("macro      prepend") && dual.about.contains("curl -s localhost/api"), "{}", dual.about);
    assert!(!dual.about.contains("says what"), "the macro's comments are not what it runs");
    assert_eq!(section(project, "this project").about, "1 way, 0 switched off as loaded.");
    assert!(dual.about.contains("from       this project"), "{}", dual.about);
}

#[test]
fn a_project_without_ways_says_how_to_add_them() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    let r = roots(&fx);
    let project = r[0].children.iter().find(|n| n.name == "project").unwrap();
    let none = &section(project, "this project").children[0];
    assert_eq!(none.setting.as_ref().unwrap().value, "none · ways init");
    assert_eq!(section(project, "this project").about, "0 ways, 0 switched off as loaded.", "the placeholder is no way");
}

#[test]
fn a_way_file_is_found_by_its_frontmatter_whatever_its_name() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    fx.file("work/current/.agents/ways/api/dual/way.md", "---\ndescription: named way.md\nscope: agent, subagent\n---\n");
    let r = roots(&fx);
    let project = r[0].children.iter().find(|n| n.name == "project").unwrap();
    let dual = &section(project, "this project").children[0].children[0];
    assert!(dual.about.starts_with("named way.md") && dual.about.contains("scope      agent, subagent"), "{}", dual.about);
}

#[test]
fn a_switch_for_a_way_no_root_holds_is_listed_as_not_found() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    fx.file("work/current/.agents/ways.yaml", "ways:\n  gone/old: false\n");
    // The project's file only: the user layer would read this machine's config.
    let file = fx.root.join("work/current/.agents/ways.yaml");
    let project = agent_settings::Layer::read(&ways_core::settings::SCHEMA, "project", ways_core::settings::FILE, agent_settings::LayerScope::Project, &file);
    let ctx = Ctx {
        project: fx.root.join("work/current"),
        for_project: true,
        in_project: true,
        home: fx.root.clone(),
        corpus: fx.root.join("corpus"),
        user_ways: fx.root.join(".config/agent-ways/ways"),
        themes: None,
        xdg_config: fx.root.join(".config"),
        discovery: Default::default(),
        claude: fx.root.join(".claude"),
        judge: || None,
        mods: Vec::new,
        sensors: || crate::cmd::modules::sensors::Attend::Absent,
        mods_background: false,
    };
    let r = Ways::new(ctx).build(&[project]);
    let project = r[0].children.iter().find(|n| n.name == "project").unwrap();
    let gone = &section(project, "not found").children[0].children[0];
    assert_eq!(gone.setting.as_ref().unwrap().store.as_ref().unwrap().key, "ways.project.gone/old");
    assert_eq!(section(project, "not found").about, "1 way, 1 switched off as loaded.");
}

// ── other projects' ways ───────────────────────────────────────

fn ctx_of(fx: &Fixture) -> Ctx {
    Ctx {
        project: fx.root.join("work/current"),
        for_project: true,
        in_project: true,
        home: fx.root.clone(),
        corpus: fx.root.join("corpus"),
        user_ways: fx.root.join(".config/agent-ways/ways"),
        themes: None,
        xdg_config: fx.root.join(".config"),
        discovery: Default::default(),
        claude: fx.root.join(".claude"),
        judge: || None,
        mods: Vec::new,
        sensors: || crate::cmd::modules::sensors::Attend::Absent,
        mods_background: false,
    }
}

/// A project Claude Code knows, at `rel` under the fixture, with `ways`.
fn known(fx: &Fixture, rel: &str, ways: &[&str]) -> PathBuf {
    let dir = fx.dir(rel);
    let path = dir.display().to_string();
    // Serialized, not formatted: a Windows path's backslashes need escaping.
    let index = serde_json::json!({ "originalPath": path }).to_string();
    fx.file(&format!(".claude/projects/{}/sessions-index.json", claude_sessions::project_slug(&path)), &index);
    fx.dir(&format!("{rel}/.agents/ways"));
    for id in ways {
        let name = id.rsplit('/').next().unwrap();
        fx.file(&format!("{rel}/.agents/ways/{id}/{name}.md"), &format!("---\ndescription: {name} of {rel}\n---\n"));
    }
    dir
}

fn project_group(r: &[Node]) -> &Node {
    r[0].children.iter().find(|n| n.name == "project").unwrap()
}

fn others(r: &[Node]) -> &Node {
    section(project_group(r), "other projects")
}

/// The key the ways tab's view action runs, as the footer names it.
fn view_key(r: &[Node]) -> char {
    let actions = &r[0].actions;
    let i = actions.iter().position(|a| matches!(a.arg, agent_tui::tree::Arg::View(_))).expect("the ways tab has a view action");
    agent_tui::tree::action_keys(actions)[i].expect("a key of its own")
}

#[test]
fn the_view_action_switches_between_this_project_and_every_known_one() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    known(&fx, "work/current", &["mine/here"]);
    known(&fx, "work/other", &["api/dual", "api/dual/deep"]);
    known(&fx, "lab/third", &["x/y"]);
    let mut ways = Ways::new(ctx_of(&fx));
    let r = ways.build(&[]);
    assert!(others(&r).section, "the other projects gather under a header after this one's scopes");
    assert_eq!(project_group(&r).children.last().unwrap().name, "other projects");
    let hint = &others(&r).children[..];
    assert_eq!(hint.len(), 1, "one row stands for them all");
    let k = view_key(&r);
    assert_eq!(hint[0].setting.as_ref().unwrap().value, format!("3 ways · {k} shows them"), "this project's own ways are not counted");
    assert!(hint[0].doc.contains(&format!("3 more ways in 2 other projects. The projects: all action ({k})")), "{}", hint[0].doc);

    assert_eq!(ways.view("projects", &[]), Ok(Some("all projects shown".into())));
    let r = ways.build(&[]);
    let names: Vec<&str> = others(&r).children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["other", "third"], "a group per other project, by name");
    assert!(r[0].actions.iter().any(|a| a.label == "projects: this one"));
    assert_eq!(view_key(&r), k, "one key switches both ways");
    let other = section(others(&r), "other");
    assert!(!other.section, "a project's name is part of its ways' keys");
    assert_eq!(other.columns, Some(("way".into(), "enabled".into())));
    assert!(other.doc.contains("writes ~/work/other/.agents/ways.yaml"), "{}", other.doc);
    assert_eq!(other.about, "2 ways, 0 switched off as loaded.");
    let keys: Vec<String> = agent_tui::tree::keyed(&r).into_iter().map(|(_, k)| k).collect();
    assert!(keys.contains(&"ways.project.other.api.dual.deep".to_string()), "{keys:?}");

    assert_eq!(ways.view("projects", &[]), Ok(Some("this project shown".into())));
    assert_eq!(others(&ways.build(&[])).children[0].name, "(hidden)");
}

#[test]
fn another_project_s_switch_reads_and_writes_that_project_s_file() {
    let fx = Fixture::home();
    let other = known(&fx, "work/other", &["api/dual", "api/rest"]);
    fx.file("work/other/.agents/ways.yaml", "ways:\n  api/rest: false\n");
    let mut ways = Ways::new(ctx_of(&fx));
    ways.view("projects", &[]).unwrap();
    let r = ways.build(&[]);
    let api = &section(others(&r), "other").children[0];
    let (dual, rest) = (&api.children[0], &api.children[1]);
    let file = other.join(".agents/ways.yaml");
    let st = rest.setting.as_ref().unwrap();
    assert_eq!((st.value.as_str(), st.default.as_deref()), ("false", Some("true")), "the value is that project's");
    assert_eq!(dual.setting.as_ref().unwrap().value, "true", "absent means on");
    let store = st.store.as_ref().unwrap();
    assert_eq!((store.file.as_path(), store.key.as_str(), store.shown.as_str()), (file.as_path(), "ways.project.api/rest", "~/work/other/.agents/ways.yaml"));
    assert!(rest.about.contains("from       another project") && rest.about.contains("root       ~/work/other/.agents/ways"), "{}", rest.about);
    // The write lands in that project's file, never this one's.
    let dstore = dual.setting.as_ref().unwrap().store.clone().unwrap();
    ways.write(&file, &[Write { store: &dstore, value: "false", loaded: "true" }]).expect("another project's file takes the write");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "ways:\n  api/rest: false\n  api/dual: false\n");
    assert!(!fx.root.join("work/current/.agents/ways.yaml").exists());
    // An outside change to that file is caught against the file itself.
    let e = ways.write(&file, &[Write { store: &dstore, value: "true", loaded: "true" }]).expect_err("it is false on disk now");
    assert!(e.contains("ways.project.api/dual is false on disk"), "{e}");
}

#[test]
fn no_hint_when_no_other_project_has_ways() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    known(&fx, "work/current", &["mine/here"]);
    known(&fx, "work/empty", &[]);
    let r = roots(&fx);
    assert!(project_group(&r).children.iter().all(|n| n.name != "other projects"), "a project whose ways dir is empty has no ways");
}

#[test]
fn the_screen_watches_each_providers_model_cache() {
    let fx = Fixture::home();
    let ways = Ways::new(ctx_of(&fx));
    ways.layers();
    let watched = ways.watched.borrow().clone();
    let dir = ways_agent_core::models::cache_dir();
    for p in ways_agent_core::profile::Provider::ALL {
        assert!(watched.contains(&ways_agent_core::models::cache_path(&dir, p)), "{p}: {watched:?}");
    }
}

#[test]
fn projects_of_one_name_are_told_apart_by_their_parent() {
    let fx = Fixture::home();
    known(&fx, "a/app", &["x/y"]);
    known(&fx, "b/app", &["x/y"]);
    known(&fx, "c/api", &["x/y"]);
    fx.file("work/current/.agents/ways/api/dual/dual.md", "---\ndescription: d\n---\n");
    let mut ways = Ways::new(ctx_of(&fx));
    ways.view("projects", &[]).unwrap();
    let r = ways.build(&[]);
    let names: Vec<&str> = others(&r).children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["a/app", "b/app", "c/api"], "`api` is this project's way, so the project named api takes its parent");
}

#[test]
fn a_dotted_project_name_never_shares_a_key_with_another_project_s_way() {
    let fx = Fixture::home();
    known(&fx, "work/foo", &["js/x"]);
    known(&fx, "work/foo.js", &["x"]);
    let mut ways = Ways::new(ctx_of(&fx));
    ways.view("projects", &[]).unwrap();
    let r = ways.build(&[]);
    let names: Vec<&str> = others(&r).children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["foo", "foo·js"]);
    let keys: Vec<String> = agent_tui::tree::keyed(&r).into_iter().map(|(_, k)| k).filter(|k| k.ends_with(".x")).collect();
    assert_eq!(keys, ["ways.project.foo.js.x", "ways.project.foo·js.x"], "each way keeps a key of its own");
}

#[test]
fn back_to_this_project_is_refused_while_an_edit_elsewhere_is_pending() {
    let fx = Fixture::home();
    fx.file("corpus/a/one/one.md", "---\ndescription: one\n---\n");
    known(&fx, "work/other", &["api/dual"]);
    let mut ways = Ways::new(ctx_of(&fx));
    ways.view("projects", &[]).unwrap();
    let r = ways.build(&[]);
    let elsewhere = section(others(&r), "other").children[0].children[0].setting.clone().unwrap().store.unwrap();
    let here = section(project_group(&r), "shipped").children[0].children[0].setting.clone().unwrap().store.unwrap();
    let e = ways.view("projects", &[&here, &elsewhere]).expect_err("the edit to work/other would be dropped");
    assert_eq!(e, "1 pending change to other projects' ways.yaml would be dropped; review and apply, or undo, it first");
    assert!(ways.title("ways").unwrap().starts_with(" all projects · "), "the view stays");
    assert!(ways.view("projects", &[&here]).is_ok(), "an edit to this project's file shows in both views");
    assert!(ways.title("ways").unwrap().starts_with(" this project · "));
    assert!(!ways.title("matching").unwrap().contains("this project"), "only the ways tab has views");
}

#[test]
fn a_view_switch_finds_the_other_projects_again() {
    let fx = Fixture::home();
    known(&fx, "work/other", &["api/dual"]);
    let mut ways = Ways::new(ctx_of(&fx));
    assert_eq!(ways.others().len(), 1);
    known(&fx, "work/later", &["x/y"]);
    assert_eq!(ways.others().len(), 1, "kept between builds");
    ways.view("projects", &[]).unwrap();
    assert_eq!(ways.others().len(), 2);
}

#[test]
fn a_write_to_a_ways_yaml_no_known_project_owns_is_refused() {
    let fx = Fixture::home();
    known(&fx, "work/other", &["api/dual"]);
    let mut ways = Ways::new(ctx_of(&fx));
    let file = fx.root.join("stray/.agents/ways.yaml");
    let st = agent_tui::tree::Setting::new(agent_tui::tree::Kind::Bool, "true", "default").store("project", file.clone(), "ways.project.api/dual").store.unwrap();
    let e = ways.write(&file, &[Write { store: &st, value: "false", loaded: "true" }]).expect_err("no known project owns it");
    assert!(e.contains("stray/.agents/ways.yaml is the ways.yaml of neither this project nor one Claude Code knows"), "{e}");
    assert!(!file.exists());
}

#[test]
fn a_write_of_a_way_toggle_with_a_mixed_segment_is_refused() {
    let fx = Fixture::home();
    let mut ways = Ways::new(ctx_of(&fx));
    let file = fx.root.join("stray/.agents/ways.yaml");
    let st = agent_tui::tree::Setting::new(agent_tui::tree::Kind::Bool, "true", "default").store("project", file.clone(), "ways.project.doc*").store.unwrap();
    let e = ways.write(&file, &[Write { store: &st, value: "false", loaded: "true" }]).expect_err("a mixed segment is refused");
    assert_eq!(e, format!("ways.project.doc*: {}", crate::cmd::toggle_check::MIXED_WILDCARD));
    assert!(!file.exists());
}

// ── the adapter's write, under the real paths ──────────────────
//
// `Ways::write` finds its files through the environment, which tests in one
// process must not change. Each check runs as a child of this test binary
// with HOME and every XDG directory in a fixture of its own.

fn in_fixture(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ways-tui-adapter-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home/.config/agent-ways")).unwrap();
    std::fs::create_dir_all(root.join("home/proj")).unwrap();
    let name = format!("{}::{test}", module_path!().split_once("::").map_or(module_path!(), |(_, rest)| rest));
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name.as_str(), "--exact", "--ignored", "--test-threads=1"])
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("home/.config"))
        .env("XDG_DATA_HOME", root.join("home/.local/share"))
        .env("XDG_STATE_HOME", root.join("home/.local/state"))
        .env("XDG_CACHE_HOME", root.join("home/.cache"))
        .env("WAYS_TUI_FIXTURE", &root)
        .env("WAYS_SETTINGS_RUNNER", root.join("runner.sh"))
        .env("CLAUDE_PROJECT_DIR", root.join("home/proj"))
        .env("WAYS_TUI_ADAPTER_CHILD", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{test} in its fixture:\n{text}{}", String::from_utf8_lossy(&out.stderr));
    root
}

/// The adapter over the fixture the parent set up; `None` outside it.
fn child() -> Option<(Ways, PathBuf)> {
    std::env::var_os("WAYS_TUI_ADAPTER_CHILD")?;
    Some((Ways::new(Ctx::from_env(None)), ways_core::paths::user_config()))
}

fn store(key: &str, file: &Path) -> agent_tui::tree::Store {
    agent_tui::tree::Setting::new(agent_tui::tree::Kind::Text, "", "user").store("user", file.to_path_buf(), key).store.unwrap()
}

#[test]
#[ignore = "run by a_value_write_to_a_broken_file_is_refused"]
fn child_refuses_a_broken_file() {
    let Some((mut ways, user)) = child() else { return };
    let broken = "near_miss_margin: 0.2\nmatching: [unclosed\n";
    std::fs::write(&user, broken).unwrap();
    let st = store("matching.near_miss_margin", &user);
    let e = ways.write(&user, &[Write { store: &st, value: "0.1", loaded: "0.05" }]).expect_err("a broken file takes no write");
    assert!(e.contains("does not parse, so it fails closed and takes no write"), "{e}");
    assert_eq!(std::fs::read_to_string(&user).unwrap(), broken, "the file is untouched");
}

#[test]
fn a_value_write_to_a_broken_file_is_refused() {
    let _ = std::fs::remove_dir_all(in_fixture("child_refuses_a_broken_file"));
}

#[test]
#[ignore = "run by a_write_never_overwrites_an_outside_change"]
fn child_refuses_a_changed_value() {
    let Some((mut ways, user)) = child() else { return };
    // The tree read 0.05 (the default); another writer has since set 0.3.
    std::fs::write(&user, "# by hand\nnear_miss_margin: 0.3\n").unwrap();
    let st = store("matching.near_miss_margin", &user);
    let e = ways.write(&user, &[Write { store: &st, value: "0.1", loaded: "0.05" }]).expect_err("an outside change is not overwritten");
    assert!(e.contains("matching.near_miss_margin is 0.3 on disk, not the 0.05 it was read as"), "{e}");
    assert_eq!(std::fs::read_to_string(&user).unwrap(), "# by hand\nnear_miss_margin: 0.3\n");
    // Read as it now is, the write goes through.
    ways.write(&user, &[Write { store: &st, value: "0.1", loaded: "0.3" }]).expect("the value read is the one on disk");
    assert_eq!(std::fs::read_to_string(&user).unwrap(), "# by hand\nnear_miss_margin: 0.1\n");
}

#[test]
fn a_write_never_overwrites_an_outside_change() {
    let _ = std::fs::remove_dir_all(in_fixture("child_refuses_a_changed_value"));
}

#[test]
#[ignore = "run by a_write_waits_a_bounded_time_for_a_held_lock"]
fn child_gives_up_on_a_held_lock() {
    let Some((mut ways, user)) = child() else { return };
    std::fs::write(&user, "near_miss_margin: 0.05\n").unwrap();
    let held = agent_settings::writer::Lock::acquire(&user).unwrap();
    let st = store("matching.near_miss_margin", &user);
    let start = std::time::Instant::now();
    let e = ways.write(&user, &[Write { store: &st, value: "0.1", loaded: "0.05" }]).expect_err("a held lock is not waited on forever");
    assert!(start.elapsed() < std::time::Duration::from_secs(4), "{:?}", start.elapsed());
    assert!(e.contains("another writer holds it"), "{e}");
    drop(held);
    assert_eq!(std::fs::read_to_string(&user).unwrap(), "near_miss_margin: 0.05\n");
}

#[test]
fn a_write_waits_a_bounded_time_for_a_held_lock() {
    let _ = std::fs::remove_dir_all(in_fixture("child_gives_up_on_a_held_lock"));
}

/// The pid a stand-in wrote to `pidfile` with `echo $! > pidfile`. The
/// shell creates the file empty before `echo` writes the line, so the file
/// existing is not the pid being there: wait for the whole line.
#[cfg(unix)]
fn written_pid(pidfile: &Path) -> String {
    let start = std::time::Instant::now();
    loop {
        let text = std::fs::read_to_string(pidfile).unwrap_or_default();
        if let Some(pid) = text.strip_suffix('\n').filter(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit())) {
            return pid.to_string();
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10), "{} was not written: {text:?}", pidfile.display());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(unix)]
#[test]
#[ignore = "run by stopping_a_command_ends_what_it_started_at_once"]
fn child_stops_a_command_and_its_children() {
    let Some((mut ways, _)) = child() else { return };
    let root = PathBuf::from(std::env::var_os("WAYS_TUI_FIXTURE").unwrap());
    let pidfile = root.join("sleep.pid");
    // A stand-in that does not exec: it starts a process and waits on it.
    std::fs::write(root.join("runner.sh"), format!("#!/bin/sh\nsleep 45 &\necho $! > {}\nwait\n", pidfile.display())).unwrap();
    std::fs::set_permissions(root.join("runner.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut job = ways.start(&Queued::new("gate", "check", "ways agent key check", false));
    let sleep: u32 = written_pid(&pidfile).parse().unwrap();
    assert!(job.poll().is_none(), "still running");
    let start = std::time::Instant::now();
    job.stop();
    let ended = job.poll();
    assert!(start.elapsed() < std::time::Duration::from_secs(1), "the stop waited on the command's child: {:?}", start.elapsed());
    assert!(matches!(ended, Some(Err(_))), "{ended:?}");
    // The stop reaps the command it started, not that command's child: the
    // kill reaches the child asynchronously, and nothing here can wait on a
    // process it did not start. So its end is polled for, bounded: gone from
    // /proc, or past running (`Z` awaiting its reaper, `X` being torn down).
    let state_of = |stat: &str| stat.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().next().map(str::to_string));
    let start = std::time::Instant::now();
    let stat = loop {
        let stat = std::fs::read_to_string(format!("/proc/{sleep}/stat")).unwrap_or_default();
        let ended = state_of(&stat).is_none_or(|s| s == "Z" || s == "X");
        if ended || start.elapsed() > std::time::Duration::from_secs(10) {
            break stat;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert!(state_of(&stat).is_none_or(|s| s == "Z" || s == "X"), "the process the command started is still running: {stat}");
}

#[cfg(unix)]
#[test]
fn stopping_a_command_ends_what_it_started_at_once() {
    let _ = std::fs::remove_dir_all(in_fixture("child_stops_a_command_and_its_children"));
}

// Linux: macOS has no setsid command.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "run by a_stop_does_not_wait_on_a_process_that_left_the_group"]
fn child_does_not_wait_on_a_process_out_of_the_group() {
    let Some((mut ways, _)) = child() else { return };
    let root = PathBuf::from(std::env::var_os("WAYS_TUI_FIXTURE").unwrap());
    let pidfile = root.join("stray.pid");
    // A process in a session of its own still holds the command's pipes;
    // killing the group cannot reach it.
    std::fs::write(root.join("runner.sh"), format!("#!/bin/sh\nsetsid sleep 45 &\necho $! > {}\nwait\n", pidfile.display())).unwrap();
    std::fs::set_permissions(root.join("runner.sh"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut job = ways.start(&Queued::new("gate", "check", "ways agent key check", false));
    let stray = written_pid(&pidfile);
    let start = std::time::Instant::now();
    job.stop();
    let ended = job.poll();
    let took = start.elapsed();
    let _ = std::process::Command::new("kill").args(["-9", &stray]).status();
    assert!(took < std::time::Duration::from_secs(1), "the stop waited on output a stray process holds: {took:?}");
    assert!(matches!(ended, Some(Err(_))), "{ended:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_stop_does_not_wait_on_a_process_that_left_the_group() {
    let _ = std::fs::remove_dir_all(in_fixture("child_does_not_wait_on_a_process_out_of_the_group"));
}

#[test]
fn home_shows_as_tilde_only_where_it_is_a_whole_path() {
    let t = |s: &str| super::build::home_as_tilde(s, "/home/al");
    assert_eq!(t("/home/al/.config/x.yaml: bad"), "~/.config/x.yaml: bad");
    assert_eq!(t("in /home/al"), "in ~");
    assert_eq!(t("/home/al: no"), "~: no");
    assert_eq!(t("/home/alice/x and /home/al/y"), "/home/alice/x and ~/y", "another user's home is not this one's");
    assert_eq!(t("/home/al.bak/x"), "/home/al.bak/x");
    assert_eq!(t("/mnt/home/al/x"), "/mnt/home/al/x", "a path that only contains it");
    assert_eq!(t("'/home/al/a b'"), "'~/a b'");
    // Punctuation after it ends the path.
    assert_eq!(t("found in /home/al."), "found in ~.");
    assert_eq!(t("(/home/al), /home/al, /home/al;"), "(~), ~, ~;");
    assert_eq!(t("/home/al..x"), "/home/al..x");
    assert_eq!(super::build::home_as_tilde("/home/al/x", "/"), "/home/al/x");
}

#[cfg(unix)]
#[test]
fn a_home_reached_through_a_symlink_shows_as_tilde_in_its_canonical_form_too() {
    // As on macOS, where a temp HOME under /var/folders is /private/var/folders.
    let root = std::env::temp_dir().join(format!("ways-tui-symlinked-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let real = root.join("real-home");
    std::fs::create_dir_all(real.join("work-claude")).unwrap();
    let link = root.join("link-home");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let canonical = std::fs::canonicalize(&real).unwrap().display().to_string();
    let t = |s: &str| super::build::tilde_home(s, &link);
    assert_eq!(t(&format!("plan for {canonical}/work-claude")), "plan for ~/work-claude");
    assert_eq!(t(&format!("{}/x", link.display())), "~/x", "the home as given still shows as ~");
    assert_eq!(t(&format!("{canonical}-other/x")), format!("{canonical}-other/x"), "at a path boundary only");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_pattern_switch_shows_its_ways_off_and_is_not_listed_as_not_found() {
    let fx = Fixture::home();
    for id in ["a/one", "a/two", "b/three"] {
        let name = id.rsplit('/').next().unwrap();
        fx.file(&format!("corpus/{id}/{name}.md"), &format!("---\ndescription: {name}\n---\n"));
    }
    fx.file("work/current/.agents/ways.yaml", "ways:\n  a/**: false\n  a/two: true\n");
    let file = fx.root.join("work/current/.agents/ways.yaml");
    let project = agent_settings::Layer::read(&ways_core::settings::SCHEMA, "project", ways_core::settings::FILE, agent_settings::LayerScope::Project, &file);
    let ctx = Ctx {
        project: fx.root.join("work/current"),
        for_project: true,
        in_project: true,
        home: fx.root.clone(),
        corpus: fx.root.join("corpus"),
        user_ways: fx.root.join(".config/agent-ways/ways"),
        themes: None,
        xdg_config: fx.root.join(".config"),
        discovery: Default::default(),
        claude: fx.root.join(".claude"),
        judge: || None,
        mods: Vec::new,
        sensors: || crate::cmd::modules::sensors::Attend::Absent,
        mods_background: false,
    };
    let r = Ways::new(ctx).build(&[project]);
    let project = r[0].children.iter().find(|n| n.name == "project").unwrap();
    let shipped = section(project, "shipped");
    let a = shipped.children.iter().find(|n| n.name == "a").unwrap();
    let loaded = |name: &str| a.children.iter().find(|n| n.name == name).unwrap().setting.as_ref().unwrap().loaded.clone();
    assert_eq!(loaded("one"), "false", "off under the pattern, as a session treats it");
    assert_eq!(loaded("two"), "true", "its own switch overrides the pattern");
    // one is off; two (explicit on) and three are on; the pattern row is no way.
    assert_eq!(shipped.about, "3 ways, 1 switched off as loaded.");
    let patterns = section(project, "patterns");
    assert_eq!(patterns.children[0].children[0].setting.as_ref().unwrap().store.as_ref().unwrap().key, "ways.project.a/**");
    assert!(project.children.iter().all(|n| n.name != "not found"), "a pattern is not a missing way");
}

/// Opened without a project, the screens write listening and keepwarm to
/// the user file, as `ways settings set` does; the home directory is never a
/// project.
#[test]
fn the_attend_tab_opened_without_a_project_writes_the_user_file() {
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.for_project = false;
    let ways = Ways::new(ctx);
    let tabs = ways.build(&[]);
    let tab = tabs.iter().find(|t| t.name == "attend").expect("attend's tab");
    let project_file = fx.root.join("work/current/.agents/ways.yaml");
    for key in ["listening", "keepwarm"] {
        let store = leaf(tab, key).and_then(|n| n.setting.as_ref()).and_then(|s| s.store.clone()).unwrap();
        assert_ne!(store.file, project_file, "{key} goes to the user file");
        assert!(store.file.ends_with("agent-ways/config.yaml"), "{key}: {}", store.file.display());
    }
    assert!(!super::opened_for_project(None, &fx.root));
    assert!(!super::opened_for_project(Some(&fx.root), &fx.root), "home is never a project");
    assert!(super::opened_for_project(Some(&fx.root.join("work/current")), &fx.root));
}

fn leaf<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if node.name == name && node.setting.is_some() {
        return Some(node);
    }
    node.children.iter().find_map(|c| leaf(c, name))
}

// The write checks the value against the live layers, the user file among
// them, so it runs in a fixture of its own: the operator's own
// `attend.listening` must not decide it.
#[test]
#[ignore = "run by the_attend_tab_writes_how_this_project_starts_to_its_own_file"]
fn child_writes_how_this_project_starts() {
    let Some((mut ways, user)) = child() else { return };
    std::fs::write(&user, "# the user's own\n").unwrap();
    let tabs = ways.build(&ways.layers());
    let tab_of = |name: &str| tabs.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("{name}"));
    let project_file = ways.ctx.project.join(".agents/ways.yaml");
    let store_in = |tab: &str, name: &str| leaf(tab_of(tab), name).and_then(|n| n.setting.as_ref()).and_then(|s| s.store.clone()).unwrap_or_else(|| panic!("{name}"));
    for key in ["listening", "keepwarm"] {
        assert_eq!(store_in("attend", key).file, project_file, "{key} goes to this project's ways.yaml");
    }
    let install = store_in("mod", "install");
    assert_eq!(install.key, "attend.install");
    assert_ne!(install.file, project_file, "install is set in the user or a target's file, never a project's");
    let listening = store_in("attend", "listening");
    ways.write(&project_file, &[Write { store: &listening, value: "active", loaded: "dormant" }]).expect("the project's file takes it");
    // Under the core name.
    //
    // References:
    // - ADR-521 item 1: new writes use the core name.
    assert!(std::fs::read_to_string(&project_file).unwrap().ends_with("attend:\n  listening: active\n"));
    assert_eq!(std::fs::read_to_string(&user).unwrap(), "# the user's own\n", "the user file is untouched");
}

#[test]
fn the_attend_tab_writes_how_this_project_starts_to_its_own_file() {
    let _ = std::fs::remove_dir_all(in_fixture("child_writes_how_this_project_starts"));
}

// The home row's L action reads the settings of the home itself above the
// user file, as the agent there does, and writes that home alone.
#[test]
#[ignore = "run by the_home_rows_listening_is_the_homes_own"]
fn child_reads_a_homes_own_listening() {
    let Some((_, user)) = child() else { return };
    let home = claude_sessions::home_dir();
    for d in [".claude", ".codex"] {
        std::fs::create_dir_all(home.join(d)).unwrap();
    }
    let own = |d: &str| home.join(format!("{d}.yaml"));
    // Windows writes the home as `'~\.claude'`.
    let command = |c: &str| c.replace('\\', "/").replace('\'', "");
    let mut text = "mods:\n  attend:\n    listening: active\ntargets:\n".to_string();
    for (d, h) in [(".claude", "claude-code"), (".codex", "codex")] {
        text.push_str(&format!("  - path: ~/{d}\n    harness: {h}\n    config: {}\n", own(d).display()));
    }
    std::fs::write(&user, text).unwrap();
    let says = |dir: &str| {
        let ways = Ways::new(Ctx::from_env(None));
        let tabs = ways.build(&ways.layers());
        let all: Vec<&Node> = tabs.iter().flat_map(|t| nodes(t)).collect();
        let row = all.iter().find(|n| n.name.contains(dir) && n.actions.iter().any(|a| a.command.contains("attend.listening"))).unwrap_or_else(|| panic!("{dir}"));
        let action = row.actions.iter().find(|a| a.command.contains("attend.listening")).unwrap();
        (row.doc.split("Attend · ").nth(1).unwrap().split(' ').next().unwrap().to_string(), command(&action.command))
    };
    // The user file's former name is Claude Code's alone.
    assert_eq!(says(".claude"), ("active".into(), "ways settings set attend.listening dormant --target ~/.claude".into()));
    assert_eq!(says(".codex"), ("dormant".into(), "ways settings set attend.listening active --target ~/.codex".into()));
    // Each home's own file is above it.
    std::fs::write(own(".claude"), "attend:\n  listening: dormant\n").unwrap();
    std::fs::write(own(".codex"), "attend:\n  listening: active\n").unwrap();
    assert_eq!(says(".claude").0, "dormant");
    assert_eq!(says(".codex").0, "active");
}

#[test]
fn the_home_rows_listening_is_the_homes_own() {
    let _ = std::fs::remove_dir_all(in_fixture("child_reads_a_homes_own_listening"));
}

// The title names the layers each tab writes, so a write to the user file
// shows as one before it is made.
#[test]
#[ignore = "run by each_tab_s_title_names_the_layers_it_writes"]
fn child_titles_name_the_layers_written() {
    let Some((ways, _)) = child() else { return };
    let project = super::build::tilde(&ways.ctx.project, &ways.ctx.home);
    let t = |w: &Ways, tab: &str| w.title(tab).unwrap();
    assert_eq!(t(&ways, "attend"), format!(" writes project+user — {project} "), "opened for a project, how it starts goes to the project");
    assert_eq!(t(&ways, "mod"), format!(" writes user — {project} "));
    assert_eq!(t(&ways, "matching"), format!(" writes user — {project} "));
    assert_eq!(t(&ways, "gate"), format!(" writes user — {project} "));
    assert_eq!(t(&ways, "ways"), format!(" this project · writes project+user — {project} "), "the view comes first");
    // Opened for no project, attend's keys all go to the user file.
    let user_only = Ways::new(Ctx { for_project: false, ..ways.ctx.clone() });
    assert_eq!(t(&user_only, "attend"), format!(" writes user — {project} "));
    // In no project, a project's keys have no file: the title names none.
    let nowhere = Ways::new(Ctx { in_project: false, ..ways.ctx.clone() });
    assert_eq!(t(&nowhere, "attend"), format!(" writes user — {project} "));
}

#[test]
fn each_tab_s_title_names_the_layers_it_writes() {
    let _ = std::fs::remove_dir_all(in_fixture("child_titles_name_the_layers_written"));
}

// A sensor a project's file defines: the sensors tab names the project
// among the files it writes, and an edit to the sensor lands in the
// project's sensor file, all but its switch, which goes to the user's. An
// edit that would make the sensor invalid writes nothing.
#[test]
#[ignore = "run by a_project_sensor_s_edit_lands_in_the_project_file"]
fn child_writes_a_project_sensor_to_the_project() {
    let Some((mut ways, _)) = child() else { return };
    let file = attend_config::sensors::project_dir(&ways.ctx.project).join("disk.yaml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "kind: command\nargv: [df, -h]\noutput: lines\ninterval: 90\n").unwrap();
    let title = ways.title("sensors").unwrap();
    assert!(title.contains("writes project+user"), "{title}");
    let interval = store("attend.sensors.disk.interval", &file);
    ways.write(&file, &[Write { store: &interval, value: "120", loaded: "90" }]).expect("the project's file takes it");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("interval: 120") && text.contains("argv: [df, -h]"), "{text}");
    // A busy interval past the quiet one makes the sensor invalid.
    let min = store("attend.sensors.disk.min_interval", &file);
    let invalid = ways.write(&file, &[Write { store: &min, value: "500", loaded: "15" }]).unwrap_err();
    assert!(invalid.contains("would make the sensor disk invalid") && invalid.contains("min_interval"), "{invalid}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("min_interval"), "nothing written");
    // Its switch is the operator's own: the project's file takes no write of
    // it, and the user's sensor file does.
    let enabled = store("attend.sensors.disk.enabled", &file);
    let refused = ways.write(&file, &[Write { store: &enabled, value: "false", loaded: "true" }]).unwrap_err();
    assert!(refused.contains("is written to"), "{refused}");
    assert!(!std::fs::read_to_string(&file).unwrap().contains("enabled"), "nothing written");
    let user = attend_config::sensors::user_dir().join("disk.yaml");
    let switch = store("attend.sensors.disk.enabled", &user);
    ways.write(&user, &[Write { store: &switch, value: "false", loaded: "true" }]).expect("the user's file takes the switch");
    assert!(std::fs::read_to_string(&user).unwrap().ends_with("enabled: false\n"));
}

#[test]
fn a_project_sensor_s_edit_lands_in_the_project_file() {
    let _ = std::fs::remove_dir_all(in_fixture("child_writes_a_project_sensor_to_the_project"));
}

// A provider key pasted into its rotate entry, as the terminal sends a
// bracketed paste with the line break it was copied with, reaches the
// command's stdin. It runs in a fixture of its own, where a key file makes
// the key present, so the node offers rotate.
#[test]
#[ignore = "run by a_pasted_key_reaches_the_rotate_entry"]
fn child_takes_a_pasted_key_into_rotate() {
    let Some((ways, _)) = child() else { return };
    let file = ways_agent_core::keys::key_path(ways_agent_core::profile::Provider::Anthropic);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "sk-ant-old").unwrap();
    let mut app = App::new("t", ways.build(&ways.layers()));
    press(&mut app, &[KeyCode::Char('/')]);
    type_str(&mut app, "keys.anthropic");
    press(&mut app, &[KeyCode::Enter, KeyCode::End, KeyCode::Enter, KeyCode::Char('a'), KeyCode::Enter]);
    assert!(app.masked(), "rotate opened its masked entry:\n{}", text(&mut app));
    app.paste("sk-ant-pasted-new\n");
    assert!(!text(&mut app).contains("sk-ant-pasted-new"), "the pasted key never shows");
    press(&mut app, &[KeyCode::Enter]);
    let q = app.queued();
    assert_eq!(q.len(), 1);
    assert_eq!(q[0].command, "ways agent key rotate --provider anthropic < <stdin>");
    assert_eq!(q[0].stdin.as_ref().map(|s| s.reveal()), Some("sk-ant-pasted-new"), "the paste, trimmed, rides to stdin");
}

#[test]
fn a_pasted_key_reaches_the_rotate_entry() {
    let _ = std::fs::remove_dir_all(in_fixture("child_takes_a_pasted_key_into_rotate"));
}

// ── the mod tab's level per mod (ADR-512 item 6) ───────────────

/// attend removed by hand in one of two targets, and ways-judge pending
/// under gate.engine: claude-code.
fn mod_states() -> Vec<crate::cmd::mods::Overview> {
    use crate::cmd::attend_mod::{Degraded, State, ATTEND, IMAGES, JUDGE, THEME};
    use crate::cmd::mods::Attention;
    vec![
        crate::cmd::mods::Overview {
            m: ATTEND,
            shipped: Some("0.29.0".into()),
            word: State::Removed,
            rows: vec![
                ("~/.claude".into(), "installed · 0.29.0".into(), "installed 0.29.0, enabled".into()),
                ("~/.claude-work".into(), "removed · install false here".into(), "removed by hand or kept out; install false in this target's config".into()),
            ],
            older: false,
            claude_code: true,
            attention: vec![Attention { dir: "~/.claude-work".into(), why: Degraded::Missing, fix: "the install action, `ways manage mod install attend --commit`, installs it".into() }],
            installed: vec!["0.29.0".into()],
            folder: "/home/u/.local/share/agent-ways/plugins".into(),
            wanted: true,
            targets: vec![],
        },
        crate::cmd::mods::Overview {
            m: JUDGE,
            shipped: Some("1.43.0".into()),
            word: State::Pending,
            rows: vec![("~/.claude".into(), "pending · 2.1.300 < 2.1.304".into(), "pending: Claude Code 2.1.300 is below 2.1.304".into())],
            older: false,
            claude_code: true,
            attention: vec![Attention {
                dir: "~/.claude".into(),
                why: Degraded::Pending,
                fix: "upgrade Claude Code to 2.1.304 or later, then `ways manage update --commit`".into(),
            }],
            installed: vec![],
            folder: "/home/u/.local/share/agent-ways/plugins".into(),
            wanted: true,
            targets: vec![],
        },
        crate::cmd::mods::Overview {
            m: THEME,
            shipped: Some("1.45.0".into()),
            word: State::Removed,
            rows: vec![("~/.claude".into(), "removed · install false".into(), "removed: mods.ways-theme.install is false".into())],
            older: false,
            claude_code: true,
            attention: vec![],
            installed: vec![],
            folder: "/home/u/.local/share/agent-ways/plugins".into(),
            wanted: true,
            targets: vec![],
        },
        crate::cmd::mods::Overview {
            m: IMAGES,
            shipped: Some("1.48.0".into()),
            word: State::Converged,
            rows: vec![("~/.claude".into(), "installed · 1.48.0".into(), "installed 1.48.0, enabled".into())],
            older: false,
            claude_code: true,
            attention: vec![],
            installed: vec!["1.48.0".into()],
            folder: "/home/u/.local/share/agent-ways/plugins".into(),
            wanted: true,
            targets: vec![],
        },
    ]
}

/// The same, with attend's installed copy older than the shipped one and
/// a key engine chosen.
fn mod_states_older() -> Vec<crate::cmd::mods::Overview> {
    let mut s = mod_states();
    s[0].older = true;
    s[0].word = crate::cmd::attend_mod::State::Drift;
    for o in s.iter_mut() {
        o.claude_code = false;
    }
    // Under a key engine ways-judge is not critical.
    s[1].attention.clear();
    s
}

fn mod_tab(fx: &Fixture, mods: fn() -> Vec<crate::cmd::mods::Overview>) -> Node {
    let mut ctx = ctx_of(fx);
    ctx.mods = mods;
    Ways::new(ctx).build(&[]).into_iter().find(|t| t.name == "mod").expect("the mod tab")
}

fn labels(n: &Node) -> Vec<&str> {
    n.actions.iter().map(|a| a.label.as_str()).collect()
}

#[test]
fn the_mod_tab_has_a_node_per_mod_with_its_state_targets_settings_and_actions() {
    let fx = Fixture::home();
    let tab = mod_tab(&fx, mod_states);
    let names: Vec<&str> = tab.children.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["attend", "harnesses", "ways-judge", "ways-theme", "images"]);
    // The harnesses section after Attend: a group per registered harness,
    // drawn from the schema with no code per harness.
    let harnesses = &tab.children[1];
    assert_eq!(harnesses.children.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["claude-code", "codex"]);
    // Headed by their own names, not the tab's, and open.
    assert_eq!((harnesses.heading.as_deref(), harnesses.open), (Some("harnesses"), true));
    assert_eq!(harnesses.children[1].heading.as_deref(), Some("harnesses.codex"));
    let shipped = |h: &Node| h.children.iter().find(|n| n.name == "extensions").and_then(|n| n.setting.as_ref()).map(|s| s.value.clone());
    assert_eq!(shipped(&harnesses.children[0]).as_deref(), Some("attend, ways-judge, ways-theme, images"));
    assert_eq!(shipped(&harnesses.children[1]).as_deref(), Some("agent-ways"));
    let attend = &tab.children[0];
    assert_eq!(attend.columns, Some((String::new(), "0.29.0  removed".to_string())));
    // A read-only row per enabled target, first, then the settings.
    let rows: Vec<(&str, &str)> = attend.children[..2].iter().map(|n| (n.name.as_str(), n.setting.as_ref().unwrap().value.as_str())).collect();
    assert_eq!(rows, [("~/.claude", "installed · 0.29.0"), ("~/.claude-work", "removed · install false here")]);
    assert!(attend.children[0].doc.starts_with("installed 0.29.0, enabled"), "the detail pane says it in full");
    assert!(attend.children[..2].iter().all(|n| matches!(n.setting.as_ref().unwrap().kind, agent_tui::tree::Kind::ReadOnly)));
    assert!(leaf(attend, "install").is_some() && leaf(attend, "listening").is_none(), "what every agent shares is on attend's tab");
    assert_eq!(labels(attend), ["check", "install", "uninstall", "repair"]);
    let cmds: Vec<&str> = attend.actions.iter().map(|a| a.command.as_str()).collect();
    assert_eq!(
        cmds,
        [
            "ways manage mod check attend",
            "ways manage mod install attend --commit",
            "ways manage mod uninstall attend --commit",
            "ways manage mod repair attend --commit"
        ]
    );
    let check = &attend.actions[0];
    assert!(check.reads && !check.confirm, "check reads and verifies");
    for a in &attend.actions[1..] {
        assert!(a.confirm && a.touches.contains("each enabled target"), "{}: {}", a.label, a.touches);
    }

    // ways-judge under claude-code: no uninstall, and no install while it
    // is wanted; the user config's install follows the engine.
    let judge = &tab.children[2];
    assert_eq!(judge.columns, Some((String::new(), "1.43.0  pending".to_string())));
    assert_eq!(judge.children[0].setting.as_ref().unwrap().value, "pending · 2.1.300 < 2.1.304");
    assert_eq!(labels(judge), ["check", "repair"]);
    let install = leaf(judge, "install").expect("the judge's install row");
    let s = install.setting.as_ref().unwrap();
    assert!(!s.editable(), "set with gate.engine");
    assert!(s.locked.as_deref().is_some_and(|w| w.contains("gate.engine on the gate tab")), "{:?}", s.locked);
    assert!(agent_tui::tree::key_conflicts(&attend.actions).is_empty() && agent_tui::tree::key_conflicts(&judge.actions).is_empty());
}

#[test]
fn repair_reads_update_for_an_older_copy_and_the_judge_install_names_the_engine() {
    let fx = Fixture::home();
    let tab = mod_tab(&fx, mod_states_older);
    let attend = &tab.children[0];
    assert_eq!(labels(attend), ["check", "install", "uninstall", "update"]);
    assert_eq!(attend.actions[3].command, "ways manage mod repair attend --commit");
    assert!(attend.actions[3].doc.contains("older than the shipped 0.29.0"), "{}", attend.actions[3].doc);
    // Under a key engine ways-judge can be installed (the engine choice)
    // and uninstalled.
    let judge = &tab.children[2];
    assert_eq!(labels(judge), ["check", "install", "uninstall", "repair"]);
    let install = &judge.actions[1];
    assert!(install.doc.contains("Sets gate.engine to claude-code") && install.touches.contains("gate.engine in agent.yaml"), "{}", install.doc);
}

/// A critical mod that does not run carries a finding naming why and the
/// fix, on its node and on the row of the target concerned; ways-theme,
/// not critical, carries none.
#[test]
fn a_critical_mod_that_does_not_run_says_why_on_its_rows() {
    let fx = Fixture::home();
    let tab = mod_tab(&fx, mod_states);
    let attend = &tab.children[0];
    assert_eq!(attend.children[0].finding, None, "installed in ~/.claude");
    assert_eq!(
        attend.children[1].finding.as_deref(),
        Some("attend is critical and not installed here. Fix: the install action, `ways manage mod install attend --commit`, installs it.")
    );
    assert_eq!(
        attend.finding.as_deref(),
        Some("attend is critical and not installed in ~/.claude-work. Fix: the install action, `ways manage mod install attend --commit`, installs it.")
    );
    let judge = &tab.children[2];
    assert!(judge.children[0].finding.as_deref().is_some_and(|f| f.starts_with("ways-judge is critical and pending here. Fix: upgrade Claude Code")), "{:?}", judge.children[0].finding);
    let theme = &tab.children[3];
    assert!(theme.finding.is_none() && theme.children[0].finding.is_none());
}

/// The bar's notice: one mod by name and why, several by count, each
/// longer form pointing at the mod tab; none with nothing degraded.
#[test]
fn the_notice_names_one_degraded_mod_and_counts_several() {
    let states = mod_states();
    assert_eq!(mods::notice(&states), ["2 mods degraded · see mod tab", "2 mods degraded"]);
    assert_eq!(mods::notice(&states[1..]), ["ways-judge pending · see mod tab", "ways-judge pending", "1 mod degraded"]);
    let mut pending = states[..1].to_vec();
    pending[0].attention[0].why = crate::cmd::attend_mod::Degraded::Pending;
    assert_eq!(mods::notice(&pending), ["attend pending · see mod tab", "attend pending"], "a count form no shorter is left out");
    assert!(mods::notice(&states[2..]).is_empty(), "ways-theme removed is not degraded");
    assert!(mods::notice(&mod_states_older()[1..]).is_empty(), "ways-judge under a key engine");
}

/// The screens draw the notice at the bottom bar's right end, and none
/// when the mods are healthy.
#[test]
fn the_bottom_bar_ends_with_the_degraded_notice() {
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.mods = mod_states;
    let ways = Ways::new(ctx);
    let roots = ways.build(&[]);
    let mut app = App::new("t", roots).adapter(ways);
    let bar = frame(&mut app, 120, 30).pop().unwrap();
    assert!(bar.ends_with("⚠ 2 mods degraded · see mod tab "), "{bar}");

    let mut ctx = ctx_of(&fx);
    ctx.mods = Vec::new;
    let ways = Ways::new(ctx);
    let roots = ways.build(&[]);
    let mut app = App::new("t", roots).adapter(ways);
    assert!(!frame(&mut app, 120, 30).pop().unwrap().contains('⚠'));
}

/// Read in the background, the notice comes from the last read that
/// landed: none while the first read runs, then the read's.
#[test]
fn the_background_notice_follows_the_read_that_landed() {
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.mods = slow_mod_states;
    ctx.mods_background = true;
    let ways = Ways::new(ctx).with_mods_fresh(std::time::Duration::from_millis(1));
    let before = ways.stamp();
    assert!(ways.notice().is_empty(), "nothing read yet");
    let start = std::time::Instant::now();
    while ways.stamp() == before {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the read never landed");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(ways.notice(), ["2 mods degraded · see mod tab", "2 mods degraded"]);
}

#[test]
fn a_mod_whose_state_was_not_read_says_so() {
    let fx = Fixture::home();
    let tab = mod_tab(&fx, Vec::new);
    let mods: Vec<&Node> = tab.children.iter().filter(|n| n.name != "harnesses").collect();
    assert_eq!(mods.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["attend", "ways-judge", "ways-theme", "images"]);
    assert!(mods.iter().all(|n| n.columns == Some((String::new(), "state not read".to_string())) && labels(n) == ["check"]));
}

#[test]
fn the_mod_tab_s_install_action_queues_its_command_after_a_confirm() {
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.mods = mod_states;
    let roots = Ways::new(ctx).build(&[]);
    let ran = Rc::new(RefCell::new(Vec::new()));
    let mut app = App::new("t", roots).adapter(Fixtured { env: fx.env(), ran: ran.clone() });
    press(&mut app, &[KeyCode::Char('7')]);
    let t = text(&mut app);
    assert!(t.contains("attend") && t.contains("0.29.0  removed") && t.contains("1.43.0  pending"), "{t}");
    press(&mut app, &[KeyCode::Char('i')]);
    assert!(queue(&app).is_empty(), "install asks first:\n{}", text(&mut app));
    press(&mut app, &[KeyCode::Char('y')]);
    assert_eq!(queue(&app), ["ways manage mod install attend --commit"]);
}

/// A read that takes longer than the first build waits.
fn slow_mod_states() -> Vec<crate::cmd::mods::Overview> {
    std::thread::sleep(std::time::Duration::from_millis(600));
    mod_states()
}

/// The live read calls Claude Code, so the screens read the mods in the
/// background: a quick read shows in the first build; a slow one leaves the
/// tab saying so, and its landing moves the stamp, so the tree reloads with
/// it.
#[test]
fn the_mod_tab_reads_its_state_in_the_background() {
    let fx = Fixture::home();
    let tab = |w: &Ways| w.build(&[]).into_iter().find(|t| t.name == "mod").unwrap();
    let mut ctx = ctx_of(&fx);
    ctx.mods = mod_states;
    ctx.mods_background = true;
    let quick = Ways::new(ctx);
    assert_eq!(tab(&quick).children[0].columns, Some((String::new(), "0.29.0  removed".to_string())));

    let mut ctx = ctx_of(&fx);
    ctx.mods = slow_mod_states;
    ctx.mods_background = true;
    let ways = Ways::new(ctx);
    let first = tab(&ways);
    let before = ways.stamp();
    assert_eq!(first.children[0].columns, Some((String::new(), "reading…".to_string())));
    let start = std::time::Instant::now();
    while ways.stamp() == before {
        assert!(start.elapsed() < std::time::Duration::from_secs(30), "the read never landed");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(tab(&ways).children[0].columns, Some((String::new(), "0.29.0  removed".to_string())));
}

/// Review of the mod tab: every target row carries its mod's actions, both
/// mods' `install` rows are headed by their full key, and an unread state
/// still offers `check`.
#[test]
fn target_rows_carry_the_actions_and_install_rows_name_their_mod() {
    let fx = Fixture::home();
    let tab = mod_tab(&fx, mod_states);
    for m in tab.children.iter().filter(|n| n.name != "harnesses") {
        let row = &m.children[0];
        assert_eq!(labels(row), labels(m), "{}: {}", m.name, row.name);
        let install = leaf(m, "install").unwrap();
        assert_eq!(install.heading.as_deref(), Some(ways_core::settings::mod_install_key(&m.name).as_str()));
    }
    let unread = mod_tab(&fx, Vec::new);
    assert!(unread.children.iter().filter(|n| n.name != "harnesses").all(|n| labels(n) == ["check"]), "check needs no read");
}

static SLOW_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A read slower than the first build's 300 ms wait, counting each run.
fn counted_slow_states() -> Vec<crate::cmd::mods::Overview> {
    SLOW_READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_secs(1));
    mod_states()
}

/// Review of the mod tab, finding 1: driven as the shell drives it (stamp,
/// then reload when it moves), the read settles at one: the reload its
/// landing causes owes no other, even with no window at all between reads,
/// and the bottom bar is told the stamp moved for the mods, not for a file
/// (finding 4). It waits on the landing, not on the clock.
#[test]
fn a_landed_read_reloads_once_and_starts_no_other() {
    use agent_tui::Adapter as _;
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.mods = counted_slow_states;
    ctx.mods_background = true;
    let mut ways = Ways::new(ctx).with_mods_fresh(std::time::Duration::ZERO);
    let _ = ways.build(&[]);
    let mut last = ways.stamp();
    let mut said = Vec::new();
    let mut step = |ways: &mut Ways, said: &mut Vec<Option<String>>| {
        let now = ways.stamp();
        if now != last {
            said.push(ways.stamp_moved());
            let _ = ways.reload();
            last = ways.stamp();
        }
    };
    let start = std::time::Instant::now();
    while said.is_empty() && start.elapsed() < std::time::Duration::from_secs(30) {
        step(&mut ways, &mut said);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // Had the reload owed a read, it would have started at once: look again.
    for _ in 0..50 {
        step(&mut ways, &mut said);
    }
    assert_eq!(SLOW_READS.load(std::sync::atomic::Ordering::SeqCst), 1, "the read settled at one");
    assert_eq!(said, [Some("mod state updated".to_string())], "one reload, said as a mod read");
}

/// Re-review finding A: the two mods' rows had one key each (`mod.install`,
/// `mod.~/.claude`), so a reload kept the later mod's value over a pending
/// edit to the earlier one and moved the cursor between them. Each mod's
/// rows now carry the mod in their key, and an edit survives a reload.
#[test]
fn each_mods_rows_have_their_own_keys_and_an_edit_survives_a_reload() {
    let fx = Fixture::home();
    let mut ctx = ctx_of(&fx);
    ctx.for_project = false;
    ctx.mods = mod_states;
    let ways = Ways::new(ctx);
    let roots = ways.roots();
    let t = roots.iter().position(|r| r.name == "mod").unwrap();
    let path_of = |roots: &[Node], m: usize, name: &str| {
        let g = roots[t].children.iter().position(|c| c.name == ["attend", "ways-judge"][m]).unwrap();
        let i = roots[t].children[g].children.iter().position(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
        vec![t, g, i]
    };
    let keys: Vec<String> = [(0, "install"), (1, "install"), (0, "~/.claude"), (1, "~/.claude")]
        .iter()
        .map(|(m, n)| agent_tui::tree::key(&roots, &path_of(&roots, *m, n)))
        .collect();
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 4, "{keys:?}");
    let mut app = App::new("t", roots).adapter(ways);
    let p = path_of(&app.roots, 0, "install");
    agent_tui::tree::get_mut(&mut app.roots, &p).setting.as_mut().unwrap().value = "false".into();
    assert_eq!(app.pending(), 1);
    let _ = app.reload();
    let p = path_of(&app.roots, 0, "install");
    assert_eq!(agent_tui::tree::get(&app.roots, &p).setting.as_ref().unwrap().value, "false", "the pending edit is kept");
    assert_eq!(app.pending(), 1);
}

#[test]
fn a_completed_search_reaches_the_tree_on_the_next_watch() {
    let fx = Fixture::home();
    fx.file("profiles/hidden/config.toml", "");
    fx.dir("profiles/hidden/sessions");
    let ways = Ways::new(ctx_of(&fx));
    let mut app = App::new("test", ways.roots()).adapter(ways).on_tab(3);
    assert!(!text(&mut app).contains("profiles/hidden"));
    press(&mut app, &[KeyCode::Char('s')]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.watch();
        if app.message().contains("Search complete") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{}", text(&mut app));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(frame(&mut app, 148, 40).join("\n").contains("Codex · ~/profiles/hidden"));
    assert_eq!(app.pending(), 0);
}
