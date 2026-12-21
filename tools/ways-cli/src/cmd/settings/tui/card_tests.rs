// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Items and their cards: sensors of each kind and layer (attend present,
//! absent and unlisted), a mod in each state, and a bundled, a user and an
//! overriding theme.

use std::path::{Path, PathBuf};

use agent_settings::item::{How, ItemKind, ModState, Origin, Override, SensorState, State as Word, ThemeState};
use agent_settings::load::Layer;
use agent_settings::LayerScope;
use agent_tui::tree::{Card, Node};
use attend_config::sensors::{file_layer, SHIPPED};
use sensor_spec::Origin as From;

use super::card::{shown, to_card};
use super::mods;
use super::{Ctx, Ways};
use crate::cmd::attend_mod::{Degraded, State, ATTEND, JUDGE, THEME};
use crate::cmd::modules::mods::{item as mod_item, Unread};
use crate::cmd::modules::sensors::{self, Attend, Described};
use crate::cmd::modules::themes;
use crate::cmd::mods::{Attention, Overview};

/// A mod's card, as the mod tab draws it.
fn of_mod(m: &crate::cmd::attend_mod::Mod, o: Result<&Overview, Unread>) -> Card {
    to_card(mod_item(m, o))
}

fn home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ways-card-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("proj")).unwrap();
    d
}

fn ctx(home: &Path, sensors: fn() -> Attend) -> Ctx {
    Ctx {
        project: home.join("proj"),
        for_project: true,
        in_project: true,
        home: home.to_path_buf(),
        corpus: home.join("corpus"),
        user_ways: home.join(".config/agent-ways/ways"),
        themes: None,
        xdg_config: home.join(".config"),
        discovery: Default::default(),
        claude: home.join(".claude"),
        judge: || None,
        mods: Vec::new,
        mods_background: false,
        sensors,
    }
}

/// The shipped sensor files, as the settings layers hold them.
fn shipped() -> Vec<Layer> {
    SHIPPED.iter().map(|(n, t)| file_layer(n, From::Builtin, None, t)).collect()
}

/// The shipped files with a user's file for `name` under `home`.
fn with_user(home: &Path, name: &str, text: &str) -> Vec<Layer> {
    let mut l = shipped();
    l.push(file_layer(name, From::User, Some(&home.join(format!(".config/attend/sensors/{name}.yaml"))), text));
    l
}

/// A project's sensor file for `name` under `home`.
fn project_file(home: &Path, name: &str, text: &str) -> Layer {
    file_layer(name, From::Project, Some(&home.join(format!("proj/.agents/attend/sensors/{name}.yaml"))), text)
}

/// attend's user file at `home`, holding `text`.
fn attend_layer(home: &Path, text: &str) -> Layer {
    let path = home.join(".config/attend/config.yaml");
    Layer::from_text(&attend_config::schema::SCHEMA, "user", attend_config::schema::FILE, LayerScope::User, Some(&path), text)
}

fn described() -> Attend {
    let d = |name: &str, kind: &str, state: &str, source: &str, version: Option<&str>| Described {
        name: name.into(),
        kind: kind.into(),
        state: state.into(),
        source: source.into(),
        version: version.map(str::to_string),
        ..Described::default()
    };
    Attend::Listed(vec![
        d("git", "crate", "active", "attend", Some("0.33.0")),
        d("peers", "crate", "active", "sensor-peers", Some("0.6.0")),
        d("processes", "crate", "not compiled", "", None),
        Described { detail: Some("kind command not yet hosted".into()), ..d("weather", "command", "not hosted", "curl", None) },
        Described { detail: Some("poll timed out after 10 s".into()), ..d("context", "crate", "failed", "attend", Some("0.33.0")) },
    ])
}

fn sensors_tab(home: &Path, attend: fn() -> Attend, layers: &[Layer]) -> Node {
    Ways::new(ctx(home, attend)).build(layers).into_iter().find(|t| t.name == "sensors").expect("the sensors tab")
}

fn card<'a>(tab: &'a Node, name: &str) -> &'a Card {
    tab.children.iter().find(|n| n.name == name).and_then(|n| n.card.as_ref()).unwrap_or_else(|| panic!("no card on {name}"))
}

fn row<'a>(c: &'a Card, label: &str) -> Option<&'a str> {
    c.rows.iter().find(|(l, _)| l == label).map(|(_, v)| v.as_str())
}

/// A card's state word.
fn said(c: &Card) -> String {
    c.item.state.word().to_string()
}

fn sensor(s: SensorState) -> Word {
    s.into()
}

#[test]
fn a_shipped_crate_sensor_s_card_names_its_crate_version_and_cadence() {
    let h = home("builtin");
    let tab = sensors_tab(&h, described, &shipped());
    let git = &card(&tab, "git").item;
    assert_eq!((git.origin, git.kind, git.source.as_deref(), git.version.as_deref()), (Origin::Builtin, Some(ItemKind::Crate), Some("attend"), Some("0.33.0")));
    assert_eq!((git.path.as_deref(), git.overrides.as_slice()), (None, &[][..]), "a shipped file read from the build has no path");
    assert_eq!(card(&tab, "git").summary, "tracks dirty files, branch changes, and upstream divergence");
    assert_eq!((git.state, git.state.tone()), (sensor(SensorState::Active), agent_settings::item::Tone::Ok));
    assert_eq!(card(&tab, "git").rows, [("interval".into(), "30s quiet, 10s busy".into()), ("threshold".into(), "2".into()), ("lane".into(), "event".into())]);
    let peers = &card(&tab, "peers").item;
    assert_eq!((peers.source.as_deref(), peers.version.as_deref()), (Some("sensor-peers"), Some("0.6.0")));
    // attend's words read in the family's: `not compiled` and `failed`.
    let processes = &card(&tab, "processes").item;
    assert_eq!((processes.state, processes.source.as_deref()), (sensor(SensorState::NotCompiled), Some("processes")));
    let failed = &card(&tab, "context").item;
    assert_eq!((failed.state, failed.detail.as_deref()), (sensor(SensorState::Failing), Some("poll timed out after 10 s")));
    // The examples ship off. One attend does not list reads from its file:
    // a command's program, where a crate's source is attend's to say.
    let example = &card(&tab, "example-command").item;
    assert_eq!((example.state, example.source.as_deref()), (sensor(SensorState::Off), Some("sh")));
    // A sensor attend does not list reads as unknown, with why.
    let update = &card(&tab, "ways-update").item;
    assert_eq!((update.source.as_deref(), update.state, update.detail.as_deref()), (Some("ways"), sensor(SensorState::Unknown), Some("enabled; attend does not list it")));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn every_sensor_file_is_a_node_in_name_order_with_the_keys_each_sensor_has() {
    let h = home("names");
    let tab = sensors_tab(&h, || Attend::Absent, &shipped());
    let names: Vec<&str> = tab.children.iter().map(|n| n.name.as_str()).collect();
    let mut want: Vec<&str> = SHIPPED.iter().map(|(n, _)| *n).collect();
    want.sort();
    assert_eq!(names, want);
    assert!(tab.children.iter().all(|n| n.card.as_ref().is_some_and(|c| c.item.origin == Origin::Builtin)));
    let rows = |name: &str| tab.children.iter().find(|n| n.name == name).unwrap().children.iter().map(|n| n.name.clone()).collect::<Vec<_>>();
    assert_eq!(rows("git"), ["enabled", "interval", "min_interval", "threshold", "decay_threshold", "lane", "requires"]);
    assert_eq!(rows("processes").last().map(String::as_str), Some("watch"), "a processes crate sensor takes a watch list");
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn a_user_command_sensor_is_listed_with_its_file_and_its_rows_write_that_file() {
    let h = home("command");
    let layers = with_user(&h, "weather", "description: the wind at home\nkind: command\nargv: [curl, -s, https://example.org]\noutput: json\ninterval: 120\n");
    let tab = sensors_tab(&h, described, &layers);
    let node = tab.children.iter().find(|n| n.name == "weather").unwrap();
    let c = node.card.as_ref().unwrap();
    let i = &c.item;
    assert_eq!((i.origin, i.kind, i.version.as_deref(), i.overrides.as_slice()), (Origin::User, Some(ItemKind::Command), None, &[][..]));
    assert_eq!(i.path.as_deref(), Some(Path::new("~/.config/attend/sensors/weather.yaml")));
    assert_eq!((c.summary.as_str(), i.source.as_deref()), ("the wind at home", Some("curl")));
    // A kind attend does not run yet reads `degraded`, in the warn tone,
    // with attend's reason.
    assert_eq!((i.state, i.detail.as_deref()), (sensor(SensorState::Degraded), Some("kind command not yet hosted")));
    assert_eq!(i.state.tone(), agent_settings::item::Tone::Warn);
    assert_eq!(row(c, "interval"), Some("120s quiet, 15s busy"));
    let interval = node.children.iter().find(|n| n.name == "interval").and_then(|n| n.setting.as_ref()).unwrap();
    assert_eq!(interval.value, "120");
    let store = interval.store.as_ref().unwrap();
    assert_eq!((store.key.as_str(), store.layer.as_str()), ("attend.sensors.weather.interval", "user"));
    assert_eq!(store.file, attend_config::sensors::user_dir().join("weather.yaml"));
    // With attend absent the file says what it can.
    let absent = sensors_tab(&h, || Attend::Absent, &layers);
    let c = &card(&absent, "weather").item;
    assert_eq!((c.source.as_deref(), c.state, c.detail.as_deref()), (Some("curl"), sensor(SensorState::Unknown), Some("enabled; attend absent")));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn a_project_mcp_sensor_is_refused_until_the_project_is_trusted() {
    let h = home("mcp");
    let mut layers = shipped();
    layers.push(project_file(&h, "inbox", "kind: mcp\nserver: slack\ntool: list_unread\n"));
    let tab = sensors_tab(&h, || Attend::Absent, &layers);
    let c = &card(&tab, "inbox").item;
    assert_eq!((c.origin, c.kind, c.path.as_deref()), (Origin::Project, Some(ItemKind::Mcp), Some(Path::new("~/proj/.agents/attend/sensors/inbox.yaml"))));
    assert_eq!(c.state, sensor(SensorState::Refused));
    assert!(c.detail.as_deref().is_some_and(|w| w.contains("attend.project_sensors")), "{:?}", c.detail);
    assert_eq!(c.source.as_deref(), Some("slack list_unread"));
    layers.push(attend_layer(&h, &format!("project_sensors: [{}]\n", h.join("proj").display())));
    let trusted = card(&sensors_tab(&h, || Attend::Absent, &layers), "inbox").item.clone();
    assert_eq!((trusted.state, trusted.detail.as_deref()), (sensor(SensorState::Unknown), Some("enabled; attend absent")));
    // attend's own word for it, when it lists it.
    let degraded = || Attend::Listed(vec![Described { name: "inbox".into(), kind: "mcp".into(), state: "degraded".into(), detail: Some("kind mcp not yet hosted".into()), ..Described::default() }]);
    let listed = card(&sensors_tab(&h, degraded, &layers), "inbox").item.clone();
    assert_eq!((listed.state, listed.detail.as_deref()), (sensor(SensorState::Degraded), Some("kind mcp not yet hosted")));
    let _ = std::fs::remove_dir_all(&h);
}

/// ADR-516's addendum: every other layer that changes an item is an
/// override, in layer order, so a user's switch kept for a project's sensor
/// lists ahead of the project origin, and switches it off.
#[test]
fn a_user_switch_under_a_project_sensor_lists_ahead_of_its_origin() {
    let h = home("switch-under-project");
    let mut layers = with_user(&h, "inbox", "enabled: false\n");
    layers.push(project_file(&h, "inbox", "kind: mcp\nserver: slack\ntool: list_unread\n"));
    layers.push(attend_layer(&h, &format!("project_sensors: [{}]\n", h.join("proj").display())));
    let tab = sensors_tab(&h, || Attend::Absent, &layers);
    let c = &card(&tab, "inbox").item;
    let user = Override { origin: Origin::User, how: How::Extends, path: "~/.config/attend/sensors/inbox.yaml".into() };
    assert_eq!((c.origin, c.path.as_deref(), c.overrides.as_slice()), (Origin::Project, Some(Path::new("~/proj/.agents/attend/sensors/inbox.yaml")), std::slice::from_ref(&user)));
    assert_eq!(c.state, sensor(SensorState::Off), "the user's switch is in effect");
    let v = serde_json::to_value(c).unwrap();
    assert_eq!((v["origin"].as_str(), v["overrides"][0]["origin"].as_str(), v["overrides"][0]["how"].as_str()), (Some("project"), Some("user"), Some("extends")));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn an_invalid_sensor_file_shows_why_and_no_kind() {
    let h = home("invalid");
    let tab = sensors_tab(&h, || Attend::Absent, &with_user(&h, "broken", "interval: 30\n"));
    let c = card(&tab, "broken");
    assert_eq!((c.item.kind, c.item.state), (None, sensor(SensorState::Invalid)));
    assert!(c.item.detail.as_deref().is_some_and(|w| w.contains("kind is required")), "{:?}", c.item.detail);
    assert_eq!(c.summary, "a sensor file");
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn a_file_over_a_shipped_sensor_reads_builtin_extended_by_it() {
    let h = home("override");
    let tab = sensors_tab(&h, || Attend::Absent, &with_user(&h, "git", "enabled: false\n"));
    let git = &card(&tab, "git").item;
    let user = Override { origin: Origin::User, how: How::Extends, path: "~/.config/attend/sensors/git.yaml".into() };
    assert_eq!((git.origin, git.path.as_deref(), git.overrides.as_slice()), (Origin::Builtin, None, std::slice::from_ref(&user)));
    assert_eq!(git.state, sensor(SensorState::Off));
    // A project's file extends it too, above the user's.
    let mut layers = with_user(&h, "git", "enabled: false\n");
    layers.push(project_file(&h, "git", "interval: 90\n"));
    let git = card(&sensors_tab(&h, || Attend::Absent, &layers), "git").item.clone();
    let project = Override { origin: Origin::Project, how: How::Extends, path: "~/proj/.agents/attend/sensors/git.yaml".into() };
    assert_eq!((git.origin, git.overrides), (Origin::Builtin, vec![user, project]));
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn attend_s_json_reads_into_described_rows() {
    let rows = sensors::parse(
        r#"[{"family":"sensor","name":"git","kind":"crate","origin":"builtin","path":null,"overrides":[],"source":"attend","version":"0.33.0","state":"active","detail":null,"description":"d","interval":30,"min_interval":10,"threshold":2.0,"lane":"event"}]"#,
    )
    .unwrap();
    assert_eq!((rows[0].source.as_str(), rows[0].version.as_deref(), rows[0].kind.as_str()), ("attend", Some("0.33.0"), "crate"));
    assert_eq!((rows[0].interval, rows[0].min_interval, rows[0].description.as_str()), (Some(30), Some(10), "d"));
    assert_eq!((rows[0].state.as_str(), rows[0].origin.as_str(), rows[0].path.as_deref()), ("active", "builtin", None));
    assert!(sensors::parse("not json").is_none() && sensors::parse("{}").is_none());
}

fn overview(m: crate::cmd::attend_mod::Mod, word: State, installed: &[&str], attention: Option<Degraded>) -> Overview {
    Overview {
        m,
        shipped: Some("0.29.0".into()),
        word,
        rows: vec![],
        older: false,
        claude_code: true,
        attention: attention.map(|why| Attention { dir: "~/.claude".into(), why, fix: "fix".into() }).into_iter().collect(),
        installed: installed.iter().map(|s| s.to_string()).collect(),
        folder: "/home/u/.local/share/agent-ways/plugins".into(),
        wanted: true,
        targets: vec![],
    }
}

#[test]
fn a_mod_s_card_reads_each_state_as_the_notice_does() {
    let c = of_mod(&ATTEND, Ok(&overview(ATTEND, State::Converged, &["0.29.0"], None)));
    let m = &c.item;
    let folder = Path::new("/home/u/.local/share/agent-ways/plugins/attend");
    assert_eq!((m.kind, m.origin, m.path.as_deref()), (Some(ItemKind::Plugin), Origin::Builtin, Some(folder)));
    assert_eq!((m.source.as_deref(), m.version.as_deref()), (Some("attend@agent-ways"), Some("0.29.0")));
    assert_eq!((m.state, m.detail.as_deref()), (ModState::Converged.into(), None));
    let row = |l: &str, v: &str| (l.to_string(), v.to_string());
    assert_eq!(c.rows, [row("installed", "0.29.0"), row("critical", "yes"), row("needs", "Claude Code 2.1.296 or later")]);
    let c = shown(c, Path::new("/home/u"));
    assert_eq!(c.item.path.as_deref(), Some(Path::new("~/.local/share/agent-ways/plugins/attend")));

    for (word, why, said, state) in [
        (State::Drift, Degraded::Missing, "not installed", ModState::Drift),
        (State::Disabled, Degraded::Disabled, "disabled", ModState::Disabled),
        (State::Pending, Degraded::Pending, "pending", ModState::Pending),
    ] {
        let o = overview(ATTEND, word, &[], Some(why));
        let m = of_mod(&ATTEND, Ok(&o)).item;
        assert_eq!((m.state, m.detail), (state.into(), Some(format!("critical: {said}"))));
        assert!(mods::notice(std::slice::from_ref(&o))[1].contains(said), "the card and the notice agree");
        assert_eq!(m.version.as_deref(), Some("0.29.0"));
    }
    let removed = of_mod(&THEME, Ok(&overview(THEME, State::Removed, &[], None)));
    assert_eq!((said(&removed), row_of(&removed, "critical")), ("removed".to_string(), Some("no")));
    let older = Overview { older: true, ..overview(ATTEND, State::Drift, &["0.28.0"], None) };
    assert_eq!(of_mod(&ATTEND, Ok(&older)).item.detail.as_deref(), Some("an installed copy is older"));
    let unwanted = Overview { wanted: false, ..overview(THEME, State::Off, &[], None) };
    let off = of_mod(&THEME, Ok(&unwanted)).item;
    assert_eq!((off.state, off.detail.as_deref()), (ModState::Off.into(), Some("not wanted")));
    // Off and wanted: no target read holds it, or the app does not ship it.
    let detail = |o: Overview| of_mod(&THEME, Ok(&o)).item.detail;
    assert_eq!(detail(overview(THEME, State::Off, &[], None)).as_deref(), Some("no enabled target holds it"));
    assert_eq!(detail(Overview { shipped: None, ..overview(THEME, State::Off, &[], None) }).as_deref(), Some("not shipped in this app"));

    // ways-judge is critical only under the claude-code engine.
    let keyed = Overview { claude_code: false, ..overview(JUDGE, State::Off, &[], None) };
    assert_eq!(row_of(&of_mod(&JUDGE, Ok(&keyed)), "critical"), Some("no: only while gate.engine is claude-code"));
    assert_eq!(row_of(&of_mod(&JUDGE, Ok(&overview(JUDGE, State::Converged, &["0.29.0"], None))), "critical"), Some("yes: gate.engine is claude-code"));

    // Unread: `unknown`, and the detail says where the read stands.
    let reading = of_mod(&ATTEND, Err(Unread::Reading)).item;
    assert_eq!((reading.state, reading.detail.as_deref(), reading.source.as_deref(), reading.version.as_deref()), (ModState::Unknown.into(), Some("reading…"), Some("attend@agent-ways"), None));
    let detail = |u| of_mod(&ATTEND, Err(u)).item.detail;
    assert_eq!((detail(Unread::Failed).as_deref(), detail(Unread::Missing).as_deref()), (Some("state read failed"), Some("state not read")));
    let unread = mod_item(&ATTEND, Err(Unread::Missing));
    assert_eq!((unread.fields.wanted, unread.fields.targets.len()), (None, 0));
}

fn row_of<'a>(c: &'a Card, label: &str) -> Option<&'a str> {
    row(c, label)
}

#[test]
fn a_theme_s_card_names_where_it_comes_from() {
    use agent_theme::Source;
    let nord = agent_theme::BUNDLED.iter().find(|(n, _)| *n == "nord").map(|(_, s)| agent_theme::parse(s).unwrap()).unwrap();
    let dir = Path::new("/home/u/.config/agent-ways/themes");
    let bundled = to_card(themes::item(&nord, Source::Bundled, None, false));
    let b = &bundled.item;
    assert_eq!((b.kind, b.origin, b.path.as_deref(), b.source.as_deref(), b.overrides.as_slice()), (None, Origin::Builtin, None, None, &[][..]));
    assert_eq!((b.name.as_str(), b.state, bundled.title.as_str()), ("nord", ThemeState::Inactive.into(), "Nord"));
    assert_eq!(bundled.summary, "nord · dark · background terminal");
    // The theme tab adds where edits save and the shape it draws with.
    let h = home("theme-rows");
    let ways = Ways::new(ctx(&h, || Attend::Absent));
    let tab = agent_tui::Adapter::theme_card(&ways, &nord, Source::Bundled, None, false, "plain").unwrap();
    assert_eq!(tab.rows, [("saves to".into(), "none: nothing saves".into()), ("shape".into(), "plain (a: shape cycles it)".into())]);
    let _ = std::fs::remove_dir_all(&h);

    let file = dir.join("mine.theme");
    let user = shown(to_card(themes::item(&nord, Source::User, Some(&file), true)), Path::new("/home/u"));
    assert_eq!((user.item.origin, user.item.path.as_deref()), (Origin::User, Some(Path::new("~/.config/agent-ways/themes/mine.theme"))));
    assert_eq!(user.item.state, ThemeState::Active.into());
    // The theme tab says it is a theme, and the state rides the origin line.
    assert!(user.fold_state);

    // A user file that takes a bundled theme's name is that builtin,
    // replaced by the file.
    let over = themes::item(&nord, Source::Override, Some(&dir.join("nord.theme")), false);
    let replaced = Override { origin: Origin::User, how: How::Replaces, path: dir.join("nord.theme") };
    assert_eq!((over.item.origin, over.item.path.as_deref(), over.item.overrides.as_slice()), (Origin::Builtin, None, std::slice::from_ref(&replaced)));
    assert_eq!(over.fields.label.as_deref(), Some("Nord"));

    // A file that does not load is the user's, invalid, with why.
    let errors = [agent_theme::parse("not a theme").unwrap_err().remove(0)];
    let broken = themes::rejected(&dir.join("broken.theme"), &errors);
    assert_eq!((broken.item.name.as_str(), broken.item.origin, broken.item.state), ("broken", Origin::User, ThemeState::Invalid.into()));
    assert_eq!((broken.item.detail.clone(), broken.fields.label.clone()), (Some(errors[0].to_string()), None));
}

#[test]
fn the_mod_tab_puts_the_card_on_each_mod_node() {
    let h = home("modtab");
    let mut c = ctx(&h, || Attend::Absent);
    c.mods = || vec![overview(ATTEND, State::Converged, &["0.29.0"], None)];
    let tab = Ways::new(c).build(&[]).into_iter().find(|t| t.name == "mod").unwrap();
    let names: Vec<(&str, String)> = tab.children.iter().map(|n| (n.name.as_str(), n.card.as_ref().map_or(String::new(), said))).collect();
    let want = |n: &'static str, s: &str| (n, s.to_string());
    // The harnesses section follows Attend, with no card of its own.
    assert_eq!(names, [want("attend", "converged"), want("harnesses", ""), want("ways-judge", "unknown"), want("ways-theme", "unknown"), want("images", "unknown")]);
    let _ = std::fs::remove_dir_all(&h);
}

/// This test binary standing in for an attend that answers as `how` says:
/// `fail` exits 2, as an attend older than `--json` does; `text` exits 0
/// having printed no JSON; `slow` answers too late.
fn stand_in(how: &str) -> std::process::Command {
    let name = format!("{}::stand_in_attend", module_path!().split_once("::").map_or(module_path!(), |(_, rest)| rest));
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    cmd.args([name.as_str(), "--exact", "--ignored", "--test-threads=1"]).env("WAYS_ATTEND_STAND_IN", how);
    cmd
}

#[test]
#[ignore = "the attend that described_by's tests run"]
fn stand_in_attend() {
    match std::env::var("WAYS_ATTEND_STAND_IN").as_deref() {
        Ok("fail") => std::process::exit(2),
        Ok("slow") => std::thread::sleep(std::time::Duration::from_secs(5)),
        _ => {}
    }
}

#[test]
fn an_attend_that_does_not_list_its_sensors_is_told_from_none() {
    let none = Path::new("nonexistent-dir").join("attend-for-a-test");
    assert_eq!(sensors::described_by(std::process::Command::new(none)), Attend::Absent);
    assert_eq!(sensors::described_by(stand_in("fail")), Attend::Unlisted, "a non-zero exit");
    assert_eq!(sensors::described_by(stand_in("text")), Attend::Unlisted, "output that is no JSON");

    let h = home("unlisted");
    let tab = sensors_tab(&h, || Attend::Unlisted, &shipped());
    let git = &card(&tab, "git").item;
    assert_eq!((git.source.as_deref(), git.version.as_deref(), git.state), (None, None, sensor(SensorState::Unknown)));
    assert_eq!(git.detail.as_deref(), Some("enabled; attend did not list its sensors"), "the file's own switch");
    let absent = sensors_tab(&h, || Attend::Absent, &shipped());
    assert_eq!(card(&absent, "git").item.detail.as_deref(), Some("enabled; attend absent"));
    let _ = std::fs::remove_dir_all(&h);
}

/// A sensor a project's file defines is edited in that file, its switch
/// aside; any other sensor, in the user's.
#[test]
fn a_project_sensor_s_rows_write_to_its_file_but_its_switch() {
    let h = home("writes");
    let mut layers = with_user(&h, "mine", "kind: command\nargv: [/opt/mine]\noutput: lines\n");
    layers.push(project_file(&h, "disk", "kind: command\nargv: [df]\noutput: lines\n"));
    layers.push(project_file(&h, "git", "interval: 90\n"));
    let tab = sensors_tab(&h, described, &layers);
    let store = |sensor: &str, key: &str| {
        let node = tab.children.iter().find(|n| n.name == sensor).unwrap();
        node.children.iter().find(|n| n.name == key).and_then(|n| n.setting.as_ref()).and_then(|s| s.store.clone()).unwrap_or_else(|| panic!("{sensor}.{key} has no store"))
    };
    let disk = store("disk", "interval");
    assert_eq!((disk.layer.as_str(), disk.file.as_path()), ("project", h.join("proj/.agents/attend/sensors/disk.yaml").as_path()));
    assert_eq!(store("disk", "threshold").layer, "project");
    // Switching a project's sensor off is each operator's own.
    assert_eq!(store("disk", "enabled").layer, "user");
    assert_eq!(store("mine", "interval").layer, "user");
    // A project's override of a shipped sensor moves none of its keys into
    // the shared file.
    for key in ["enabled", "interval", "lane"] {
        assert_eq!(store("git", key).layer, "user", "git.{key}");
    }
    let _ = std::fs::remove_dir_all(&h);
}

#[test]
fn an_attend_that_does_not_answer_in_time_is_unlisted_and_reaped() {
    let start = std::time::Instant::now();
    assert_eq!(sensors::described_by(stand_in("slow")), Attend::Unlisted);
    let took = start.elapsed();
    assert!(took >= std::time::Duration::from_secs(2) && took < std::time::Duration::from_secs(4), "{took:?}");
}
