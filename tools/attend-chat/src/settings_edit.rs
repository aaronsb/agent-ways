// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the `≡` menu's Settings ▸ lists and writes: attend's
//! `attend.listening`, `attend.keepwarm` and continuity policy
//! (`attend.continuity.*`), ways keys a project can set, then the
//! chat's own `attend.chat.*` keys, which only the user file holds
//! ([`crate::settings`]). Each shows the value in effect and the layer it
//! comes from. A write goes to the file of the place chosen, the user's or a
//! project's, through the agent-settings writer, as `ways settings set <key>
//! <value> [--project <dir>]` writes it: the same file, header and edit.
//!
//! References:
//! - ADR-414: the keepalive policy and its keys under `mods.attend`.
//! - ADR-417: the relay, and the move of the policy's keys under
//!   `mods.attend.continuity`.

use std::path::{Path, PathBuf};

use agent_settings::load::{is_higher, overridden, resolve, Layer, Overridden};
use agent_settings::schema::{KeySpec, Kind, LayerScope, Scope};
use agent_settings::writer::edit_file_within;
use agent_settings::yaml_edit::{Doc, EditError};

use crate::settings::{plain, LOCK_WAIT};

/// The keys of attend's sessions the menu lists, in its order.
pub const MOD_KEYS: &[&str] = &[
    "attend.listening",
    "attend.keepwarm",
    "attend.continuity.keepalive",
    "attend.continuity.max_keepalives",
    "attend.continuity.margin_minutes",
    "attend.continuity.windows",
    "attend.continuity.timezone",
    "attend.continuity.wrap",
    "attend.continuity.wrap_file",
    "attend.continuity.wrap_to",
    "attend.continuity.after_wrap",
    "attend.continuity.after_wrap_keepalives",
    "attend.continuity.wrap_skill",
    "attend.continuity.relay",
    "attend.continuity.relay_at_pct",
    "attend.continuity.hard_at_pct",
    "attend.continuity.max_relays",
];

const CHAT: &str = "attend.chat.";

/// Where a setting is written: the user's file, or a project's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    User,
    /// A project, by its root.
    Project(PathBuf),
}

impl Place {
    /// How the layer picker lists it, with what its file holds:
    /// `user: active`, `project ~/work/x: not set`.
    pub fn label(&self, held: Option<&str>) -> String {
        let held = held.unwrap_or("not set");
        match self {
            Place::User => format!("user: {held}"),
            Place::Project(root) => format!("project {}: {held}", tilde(root)),
        }
    }

    /// The place in a picker's title: `user`, or `project` and the
    /// project's directory name.
    pub fn name(&self) -> String {
        match self {
            Place::User => "user".into(),
            Place::Project(root) => format!("project {}", root.file_name().map_or_else(|| tilde(root), |n| n.to_string_lossy().to_string())),
        }
    }
}

/// A settings file as the bottom bar names it: a project's overlay by its
/// directory's name (`alpha/.agents/ways.yaml`), any other with `~`.
fn short(file: &Path) -> String {
    let root = file.parent().filter(|d| d.ends_with(ways_core::paths::PROJECT_DIR)).and_then(Path::parent);
    match root.and_then(Path::file_name) {
        Some(dir) => format!("{}/{}/{}", dir.to_string_lossy(), ways_core::paths::PROJECT_DIR, file.file_name().unwrap_or_default().to_string_lossy()),
        None => tilde(file),
    }
}

/// `path` with the home directory as `~`.
pub fn tilde(path: &Path) -> String {
    let home = claude_sessions::home_dir();
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// `text` with a leading `~` read as the home directory, as a shell reads it.
pub fn untilde(text: &str) -> PathBuf {
    match text.strip_prefix("~/") {
        Some(rest) => claude_sessions::home_dir().join(rest),
        None if text == "~" => claude_sessions::home_dir(),
        None => PathBuf::from(text),
    }
}

/// A setting as the menu lists it: its name, the value in effect and the
/// layer that value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub value: String,
    pub from: String,
}

impl Setting {
    /// The menu's row: `name = value (layer)`.
    pub fn line(&self) -> String {
        format!("{} = {} ({})", self.name, self.value, self.from)
    }
}

/// The setting a row ([`Setting::line`]) names.
pub fn name_of(line: &str) -> &str {
    line.split(" = ").next().unwrap_or(line)
}

/// A key the menu lists, with the schema that owns it.
enum Key {
    /// A ways key: the user file, a target's, a project's `.agents/ways.yaml`.
    Ways(&'static KeySpec),
    /// One of the chat's own keys, in attend's user file alone.
    Chat(&'static KeySpec),
}

impl Key {
    fn of(name: &str) -> Option<Key> {
        if MOD_KEYS.contains(&name) {
            return ways_core::settings::SCHEMA.keys.iter().find(|k| k.name == name).map(Key::Ways);
        }
        let short = name.strip_prefix(CHAT)?;
        if !crate::settings::KEYS.contains(&short) {
            return None;
        }
        attend_config::SCHEMA.keys.iter().find(|k| k.name == name).map(Key::Chat)
    }

    fn spec(&self) -> &'static KeySpec {
        match self {
            Key::Ways(s) | Key::Chat(s) => s,
        }
    }

    fn path(&self) -> Vec<String> {
        self.spec().path.iter().map(|s| s.to_string()).collect()
    }

    /// The layers the key resolves through at `place`: a project's reads
    /// every layer up to its own file, the user's every layer but a
    /// project's.
    fn layers(&self, place: &Place) -> Vec<Layer> {
        match (self, place) {
            (Key::Ways(_), Place::Project(root)) => ways_core::settings::layers(root),
            (Key::Ways(_), Place::User) => {
                let mut out = ways_core::settings::layers(Path::new(""));
                out.retain(|l| l.scope != LayerScope::Project);
                out
            }
            (Key::Chat(_), _) => vec![attend_config::user_layer()],
        }
    }

    /// The file `place` writes the key to, and the text a new one starts
    /// with: what `ways settings set` writes, `--project` for a project.
    fn file(&self, place: &Place) -> Result<(PathBuf, Option<&'static str>), String> {
        let name = self.spec().name;
        match (self, place) {
            (Key::Ways(s), Place::Project(_)) if matches!(s.scope, Scope::User | Scope::Machine) => {
                Err(format!("{name} is set in the user file, never a project's"))
            }
            (Key::Ways(_), Place::Project(root)) => Ok((ways_core::settings::project_file(root), Some(ways_core::settings::PROJECT_HEADER))),
            (Key::Ways(_), Place::User) => Ok((ways_core::paths::user_config(), None)),
            (Key::Chat(_), Place::Project(_)) => Err(format!("{name} is set in the user file only")),
            (Key::Chat(_), Place::User) => Ok((attend_config::user_path(), Some(attend_config::HEADER))),
        }
    }

    /// `raw` as the schema reads it. `""` typed in an entry dialog is the
    /// empty text itself; `[]` already reads as the empty list.
    fn parse(&self, raw: &str, place: &Place) -> Result<serde_yaml::Value, String> {
        match (self.spec().kind, raw.trim()) {
            (Kind::Text | Kind::Path, "\"\"") => Ok(serde_yaml::Value::String(String::new())),
            _ => self.spec().parse_cli(raw, &self.layers(place), &[]).map_err(|m| format!("{}: {m}", self.spec().name)),
        }
    }

    /// Set the key in `d` under its core name, or with no value remove it,
    /// and clear it under every other name the file may hold.
    ///
    /// References:
    /// - ADR-521 item 1: new writes use the core name.
    fn edit(&self, d: &mut Doc, value: Option<serde_yaml::Value>) -> Result<(), EditError> {
        for (k, v) in ways_core::settings::SCHEMA.edits(self.spec().file, &self.path(), value) {
            match v {
                Some(v) => d.set(&k, &v)?,
                None => d.unset(&k).map(|_| ())?,
            }
        }
        Ok(())
    }

    /// The value in effect at `place`, and the layer it comes from: the
    /// layer's name, or `default`.
    fn effect(&self, place: &Place) -> (String, String) {
        let layers = self.layers(place);
        let r = resolve(self.spec(), &[], &layers);
        let from = r.layer.map_or("default".to_string(), |i| layers[i].name.clone());
        (r.value.as_ref().map(plain).unwrap_or_default(), from)
    }
}

/// The place the chat reads from at `dir`: the project enclosing it, else
/// the user's.
fn here(dir: &Path) -> Place {
    ways_core::settings::project_root(dir).map_or(Place::User, Place::Project)
}

/// Every setting the menu lists, as read from `dir`.
pub fn settings(dir: &Path) -> Vec<Setting> {
    let at = here(dir);
    let names = MOD_KEYS.iter().map(|k| k.to_string()).chain(crate::settings::KEYS.iter().map(|k| format!("{CHAT}{k}")));
    names
        .filter_map(|name| {
            let (value, from) = Key::of(&name)?.effect(&at);
            Some(Setting { name, value, from })
        })
        .collect()
}

/// Whether a project's file can hold `name`.
pub fn per_project(name: &str) -> bool {
    matches!(Key::of(name), Some(Key::Ways(s)) if matches!(s.scope, Scope::Both | Scope::Project))
}

/// Whether `name` is typed in an entry dialog rather than picked: a
/// number, text or a list, which has no fixed values. A list is typed with
/// its entries separated by commas, as `ways settings set` reads one.
pub fn is_typed(name: &str) -> bool {
    matches!(Key::of(name).map(|k| k.spec().kind), Some(Kind::Int { .. } | Kind::Float { .. } | Kind::Text | Kind::Path | Kind::List))
}

/// What an entry dialog takes to write an empty value for `name`, apart
/// from an empty entry, which removes the key: `""` for text, `[]` for a
/// list. An empty value written in a project's file overrides a lower
/// layer's.
pub fn empty_literal(name: &str) -> Option<&'static str> {
    match Key::of(name).map(|k| k.spec().kind) {
        Some(Kind::Text | Kind::Path) => Some("\"\""),
        Some(Kind::List) => Some("[]"),
        _ => None,
    }
}

/// The values `name` takes.
pub fn choices(name: &str) -> Vec<String> {
    match Key::of(name).map(|k| k.spec().kind) {
        Some(Kind::Bool) => vec!["true".into(), "false".into()],
        Some(Kind::Choice(c)) => c.iter().map(|s| s.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// The value `place`'s own file holds for `name`, if it holds one.
pub fn held(name: &str, place: &Place) -> Option<String> {
    let key = Key::of(name)?;
    let (file, _) = key.file(place).ok()?;
    let layer = match key {
        Key::Ways(_) => {
            let scope = if matches!(place, Place::User) { LayerScope::User } else { LayerScope::Project };
            Layer::read(&ways_core::settings::SCHEMA, "file", ways_core::settings::FILE, scope, &file)
        }
        Key::Chat(_) => attend_config::user_layer(),
    };
    layer.get(&key.path()).map(plain)
}

/// The value of `name` in effect at `place`: a project's reads every layer
/// up to its own file; the user's every layer but a project's.
pub fn in_effect(name: &str, place: &Place) -> String {
    Key::of(name).map(|k| k.effect(place).0).unwrap_or_default()
}

/// The projects the layer picker offers: the one enclosing `dir`, then the
/// one enclosing each of `roots` (the live agents' roots), each once.
pub fn projects(dir: &Path, roots: &[String]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let starts = std::iter::once(dir.to_path_buf()).chain(roots.iter().map(PathBuf::from));
    for root in starts.filter_map(|d| ways_core::settings::project_root(&d)) {
        if !out.contains(&root) {
            out.push(root);
        }
    }
    out
}

/// `reach` as the chat says it before a write, short for the bottom bar:
/// whose value it replaces, without the name the file has it under.
/// `starts` says that the write lets an agent start turns.
pub fn reach_text(reach: &ways_core::settings::Reach, starts: bool) -> String {
    let removes: Vec<String> = reach.removes.iter().map(|r| format!("{}'s {}", r.agent, r.value)).collect();
    let removes = if removes.is_empty() { String::new() } else { format!(" · replaces {}", removes.join(", ")) };
    let does = if starts { "may start turns in" } else { "reaches" };
    format!("{does} {}{removes}", reach.agents)
}

/// What a write of `name` at `place` does beyond the value: the agents it
/// reaches and the values under former names it takes out, one of which can
/// be another agent's. `None` for the chat's own keys.
pub fn reach_of(name: &str, place: &Place) -> Option<ways_core::settings::Reach> {
    let (file, _) = Key::of(name)?.file(place).ok()?;
    let user = Layer::read(&ways_core::settings::SCHEMA, "user", ways_core::settings::FILE, LayerScope::User, &ways_core::paths::user_config());
    let targets = user
        .get(&["targets".into()])
        .and_then(|v| serde_yaml::from_value(v.clone()).ok())
        .unwrap_or_else(|| ways_core::config::Config::default().targets());
    let text = std::fs::read(file).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
    ways_core::settings::reach(name, &targets, &agent_settings::load::parse_text(&text, None).unwrap_or_default())
}

/// What to ask before `name` is written at `place`, with `raw` as its value
/// or `None` to remove it: the write lets an agent start turns, reaches more
/// than one, or replaces a value one had under a former name. `None` where nothing
/// needs asking; an error for a value the schema refuses.
pub fn to_ask(name: &str, raw: Option<&str>, place: &Place, dir: &Path) -> Result<Option<String>, String> {
    let key = Key::of(name).ok_or_else(|| format!("{name} is not a setting the chat lists"))?;
    let Some(reach) = reach_of(name, place) else { return Ok(None) };
    let value = raw.map(|r| key.parse(r, place)).transpose()?;
    let (file, _) = key.file(place)?;
    let text = std::fs::read(&file).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
    // A file that does not parse takes no write, which says so.
    let after = Doc::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).and_then(|mut d| key.edit(&mut d, value).map(|()| d.text()));
    let project = match read_at(place, dir) {
        Place::Project(root) => Some(root),
        Place::User => None,
    };
    let starts = after.is_ok_and(|t| !ways_core::settings::started_by(&[(file, t)], project.as_deref()).is_empty());
    let ask = starts || reach.several || !reach.removes.is_empty();
    Ok(ask.then(|| reach_text(&reach, starts)))
}

/// What a write says on the bottom bar, and whether the value written is
/// not the one in effect, which the bar shows as a warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub said: String,
    pub overridden: bool,
}

/// Set `name` to `raw` in `place`'s file. Says what was written and, read
/// where the chat runs (`dir`) or at the project written, what still keeps
/// it from being the value in effect.
pub fn set_at(name: &str, raw: &str, place: &Place, dir: &Path) -> Result<Done, String> {
    let key = Key::of(name).ok_or_else(|| format!("{name} is not a setting the chat lists"))?;
    let (file, header) = key.file(place)?;
    if let Key::Chat(_) = key {
        let short_name = &name[CHAT.len()..];
        return crate::settings::set(name, raw, &file, dir)
            .map(|said| Done { said: format!("{} · {}", said.replacen(short_name, name, 1), tilde(&file)), overridden: false });
    }
    let v = key.parse(raw, place)?;
    let gone = reach_of(name, place).map(|r| r.removes_text()).filter(|r| !r.is_empty());
    let (_, changed) = edit_file_within(&file, header, Some(LOCK_WAIT), |d| key.edit(d, Some(v.clone()))).map_err(|e| format!("{e}; nothing written"))?;
    let set = if changed { "" } else { "already " };
    let gone = gone.map(|g| format!(" · removed {g}")).unwrap_or_default();
    let said = format!("{set}{name} = {} · {}{gone}", plain(&v), short(&file));
    Ok(with_override(said, &key, &read_at(place, dir), &file, false))
}

/// Remove `name` from `place`'s file, under each former name too, since the
/// layer is still read by those. Says what is in
/// effect after, read where the chat runs (`dir`) or at the project
/// written, and which higher file still sets it.
///
/// References:
/// - ADR-417 item 1: a renamed key is read under both names for a while.
pub fn unset_at(name: &str, place: &Place, dir: &Path) -> Result<Done, String> {
    let key = Key::of(name).ok_or_else(|| format!("{name} is not a setting the chat lists"))?;
    let (file, _) = key.file(place)?;
    let removed = reach_of(name, place).map(|r| r.removes_text()).filter(|r| !r.is_empty()).map(|r| format!(" · removed {r}")).unwrap_or_default();
    edit_file_within(&file, None, Some(LOCK_WAIT), |d| key.edit(d, None)).map_err(|e| format!("{e}; nothing written"))?;
    let at = read_at(place, dir);
    let (value, from) = key.effect(&at);
    let said = format!("{name} unset in {}; {value} ({from}) in effect{removed}", short(&file));
    Ok(with_override(said, &key, &at, &file, true))
}

/// Where a write to `place` is read back: the project written, or for the
/// user file the project the chat runs in, which may still set the key.
fn read_at(place: &Place, dir: &Path) -> Place {
    match place {
        Place::User => here(dir),
        Place::Project(_) => place.clone(),
    }
}

/// `said`, with what keeps the key written to `file` from deciding it read
/// at `at` ([`overridden`], as `ways settings set` reports it): the file's
/// section falling back to its defaults, or another file that sets it. With
/// `higher_only` (an unset, which leaves the key to the layers below) only
/// a file above `file` counts, and no fallback.
fn with_override(mut said: String, key: &Key, at: &Place, file: &Path, higher_only: bool) -> Done {
    let layers = key.layers(at);
    let note = match overridden(key.spec(), &[], &layers, file) {
        // An unset leaves the key to the layers below; its file's section
        // failing there says nothing of it, as `ways settings unset` says.
        Some(Overridden::Fallback(f)) if !higher_only => {
            let what = f.key.as_ref().map_or_else(|| f.message.clone(), |k| format!("{k}: {}", f.message));
            let unit = f.unit.as_deref().unwrap_or(key.spec().section);
            Some(format!("not in effect: {unit} falls back to its defaults in {}, {what}", short(file)))
        }
        Some(Overridden::By { path, value, .. }) if !higher_only || is_higher(&layers, &path, file) => {
            Some(format!("{} still sets {}", short(&path), value.as_ref().map(plain).unwrap_or_default()))
        }
        _ => None,
    };
    if let Some(n) = &note {
        said.push_str(&format!(" · {n}"));
    }
    Done { said, overridden: note.is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A fresh home for one test, under the environment lock the caller
    /// holds: `HOME` and `XDG_CONFIG_HOME` in a temp directory, and a
    /// project in it, a git checkout at `home/work/proj`. Bind it to a name
    /// and it removes the directory when the test ends.
    fn home() -> fixture::Home {
        fixture::Home::new()
    }

    mod fixture {
        use super::*;

        /// A test's home directory. Every field is private, the guard that
        /// removes it among them, and the paths are read through methods, so
        /// no pattern (`_` or `..`) can take a path and drop the guard.
        pub(super) struct Home {
            _dir: crate::test_dir::TestDir,
            root: PathBuf,
            proj: PathBuf,
        }

        impl Home {
            /// The temp directory the home is in.
            pub(super) fn root(&self) -> &Path {
                &self.root
            }

            /// The project, a git checkout at `home/work/proj`.
            pub(super) fn proj(&self) -> &Path {
                &self.proj
            }

            pub(super) fn new() -> Home {
                let dir = crate::test_dir::unique("settings-edit");
                std::env::set_var("HOME", dir.join("home"));
                std::env::set_var("XDG_CONFIG_HOME", dir.join("config"));
                std::env::remove_var("CLAUDE_CONFIG_DIR");
                let root = dir.to_path_buf();
                let proj = root.join("home/work/proj");
                fs::create_dir_all(proj.join(".git")).unwrap();
                fs::create_dir_all(proj.join("src")).unwrap();
                Home { _dir: dir, root, proj }
            }
        }
    }

    /// A home that is never bound outlives nothing: a path read off the
    /// call's result itself, or the home given to `_`, drops the guard at
    /// the end of the statement, the directory goes, and what the test
    /// writes after recreates it outside any guard. No pattern can strip
    /// [`fixture::Home`] of a field; this catches the expressions that drop
    /// it whole. The patterns are built from parts, so this test's own
    /// lines do not match them.
    #[test]
    fn no_test_drops_its_home() {
        let source = include_str!("settings_edit.rs");
        let dropping = [["home()", "."].concat(), ["Home::new()", "."].concat(), ["let _ = ", "home()"].concat()];
        let binds = |l: &&str| {
            let l = l.trim_start();
            l.strip_prefix("let ").and_then(|r| r.strip_suffix(" = home();")).is_some_and(|name| name != "_" && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
        };
        assert!(source.lines().filter(binds).count() > 5, "the tests that bind a home by name are read");
        let dropped: Vec<&str> = source.lines().filter(|l| dropping.iter().any(|d| l.contains(d.as_str()))).collect();
        assert!(dropped.is_empty(), "a home dropped at once: {dropped:?}");
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn the_list_names_each_setting_with_its_value_and_the_layer_it_comes_from() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let (root, proj) = (home.root().to_path_buf(), home.proj().to_path_buf());
        write(&ways_core::paths::user_config(), "attend:\n  keepwarm: off\n");
        write(&proj.join(".agents/ways.yaml"), "mods:\n  attend:\n    listening: active\n");
        let lines: Vec<String> = settings(&proj.join("src")).iter().map(Setting::line).collect();
        assert_eq!(
            lines,
            [
                "attend.listening = active (project)",
                "attend.keepwarm = off (user)",
                "attend.continuity.keepalive = true (default)",
                "attend.continuity.max_keepalives = 8 (default)",
                "attend.continuity.margin_minutes = 10 (default)",
                "attend.continuity.windows = daily 00:00-24:00 (default)",
                "attend.continuity.timezone =  (default)",
                "attend.continuity.wrap = transcript (default)",
                "attend.continuity.wrap_file = {state}/wrap/{session}.md (default)",
                "attend.continuity.wrap_to =  (default)",
                "attend.continuity.after_wrap = lapse (default)",
                "attend.continuity.after_wrap_keepalives = 0 (default)",
                "attend.continuity.wrap_skill = wrap stay (default)",
                "attend.continuity.relay = off (default)",
                "attend.continuity.relay_at_pct = 75 (default)",
                "attend.continuity.hard_at_pct = 85 (default)",
                "attend.continuity.max_relays = 5 (default)",
                "attend.chat.tabs.jump = auto (default)",
                "attend.chat.tabs.menu_on_repeat = true (default)",
                "attend.chat.tabs.focus_key = both (default)",
                "attend.chat.mouse = true (default)",
                "attend.chat.sidebar_key = f3 (default)",
                "attend.chat.send_delay = 5 (default)",
                "attend.chat.confirm = true (default)",
            ]
        );
        assert_eq!(name_of(&lines[0]), "attend.listening");
        // Outside any project no project's file is read.
        let outside = settings(&root);
        assert_eq!(outside[0].line(), "attend.listening = dormant (default)");
    }

    #[test]
    fn a_write_lands_in_the_file_of_the_place_chosen() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        let user = ways_core::paths::user_config();
        let said = set_at("attend.listening", "active", &here, &proj).unwrap().said;
        let file = proj.join(".agents/ways.yaml");
        assert_eq!(read(&file), format!("{}attend:\n  listening: active\n", ways_core::settings::PROJECT_HEADER));
        assert!(said.contains("attend.listening = active") && said.contains(".agents/ways.yaml"), "{said}");
        assert!(!user.exists(), "the user file is not touched");
        assert_eq!(held("attend.listening", &here).as_deref(), Some("active"));
        assert_eq!(held("attend.listening", &Place::User), None);

        set_at("attend.keepwarm", "off", &Place::User, &proj).unwrap();
        assert_eq!(read(&user), "attend:\n  keepwarm: off\n");
        assert_eq!(in_effect("attend.keepwarm", &here), "off", "the project reads the user's value");

        // The project's file still decides what is read there.
        let said = set_at("attend.listening", "dormant", &Place::User, &proj).unwrap().said;
        assert!(said.contains("ways.yaml") && said.contains("active"), "names what still sets it: {said}");
        assert_eq!(in_effect("attend.listening", &here), "active");

        let said = unset_at("attend.listening", &here, &proj).unwrap().said;
        assert!(!read(&file).contains("listening"), "{}", read(&file));
        assert_eq!(in_effect("attend.listening", &here), "dormant");
        assert!(said.contains("dormant"), "{said}");
    }

    #[test]
    fn the_chat_keys_are_the_user_files_alone_and_a_bad_value_writes_nothing() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let said = set_at("attend.chat.mouse", "false", &Place::User, &proj).unwrap().said;
        assert!(said.contains("mouse = false"), "{said}");
        assert!(read(&attend_config::user_path()).contains("mouse: false"), "{}", read(&attend_config::user_path()));
        assert_eq!(in_effect("attend.chat.mouse", &Place::User), "false");

        let refused = set_at("attend.chat.mouse", "true", &Place::Project(proj.clone()), &proj).unwrap_err();
        assert!(refused.contains("user file only"), "{refused}");
        assert!(!ways_core::settings::project_file(&proj).exists(), "nothing written in the project");

        let refused = set_at("attend.listening", "loud", &Place::User, &proj).unwrap_err();
        assert!(refused.contains("loud"), "{refused}");
        assert!(!ways_core::paths::user_config().exists(), "nothing written");

        assert_eq!(choices("attend.listening"), ["active", "dormant"]);
        assert_eq!(choices("attend.chat.mouse"), ["true", "false"]);
        assert!(per_project("attend.keepwarm") && !per_project("attend.chat.mouse"));
    }

    /// A write takes out every former name the file holds the option under,
    /// and the bar says which before and after it.
    #[test]
    fn a_write_leaves_no_former_name_and_says_what_it_replaces() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        write(&ways_core::paths::user_config(), "targets:\n  - path: ~/.claude\n    harness: claude-code\n  - path: ~/.codex\n    harness: codex\n");
        let file = proj.join(".agents/ways.yaml");
        let held = "mods:\n  attend:\n    listening: active\n    keepwarm: 'off'\nharnesses:\n  codex:\n    extensions:\n      attend:\n        listening: dormant\n";
        write(&file, held);
        let note = |k: &str, p: &Place| reach_of(k, p).map(|r| reach_text(&r, false));
        let both = "harnesses.codex.extensions.attend.listening: dormant (Codex), mods.attend.listening: active (Claude Code)";
        assert_eq!(note("attend.listening", &here), Some("reaches Claude Code and Codex · replaces Codex's dormant, Claude Code's active".to_string()));
        assert_eq!(read(&file), held, "the note writes nothing");
        let done = set_at("attend.listening", "active", &here, &proj).unwrap();
        assert!(done.said.contains(&format!("removed {both}")), "{}", done.said);
        assert_eq!(read(&file), "mods:\n  attend:\n    keepwarm: 'off'\nattend:\n  listening: active\n");
        // An option one agent acts on, and a key of the chat's own.
        assert_eq!(note("attend.keepwarm", &Place::User).as_deref(), Some("reaches Claude Code"));
        assert_eq!(note("attend.chat.mouse", &Place::User), None);
        write(&file, held);
        assert!(unset_at("attend.listening", &here, &proj).unwrap().said.contains(&format!("removed {both}")));
        assert_eq!(read(&file), "mods:\n  attend:\n    keepwarm: 'off'\n");
    }

    /// A section that fails the schema in the file written falls back to
    /// its defaults there, so the value written is not the one in effect:
    /// the bar says so, as `ways settings set` exits 4.
    #[test]
    fn a_write_the_files_fallback_hides_is_said_not_claimed() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        write(&proj.join(".agents/ways.yaml"), "attend:\n  keepwarm: bogus\n");
        let done = set_at("attend.listening", "active", &here, &proj).unwrap();
        assert!(read(&proj.join(".agents/ways.yaml")).contains("listening: active"), "written");
        assert_eq!(in_effect("attend.listening", &here), "dormant", "and not in effect");
        assert!(done.overridden, "{done:?}");
        assert!(done.said.contains("attend.session falls back") && done.said.contains("bogus"), "{}", done.said);
    }

    /// An unset reports no fallback, as `ways settings unset` does: the key
    /// is gone from the file, so its section failing there says nothing of it.
    #[test]
    fn an_unset_in_a_file_whose_section_falls_back_says_no_fallback() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        write(&proj.join(".agents/ways.yaml"), "mods:\n  attend:\n    listening: active\n    keepwarm: bogus\n");
        let done = unset_at("attend.listening", &here, &proj).unwrap();
        assert!(!read(&proj.join(".agents/ways.yaml")).contains("listening"));
        assert!(!done.overridden && !done.said.contains("not in effect"), "{done:?}");
    }

    /// An unset of a renamed key removes its old name in that file too,
    /// which the dual read would otherwise still find.
    ///
    /// References:
    /// - ADR-417 item 1: a renamed key is read under both names for a while.
    #[test]
    fn an_unset_of_a_renamed_key_removes_its_old_name_too() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        write(&proj.join(".agents/ways.yaml"), "mods:\n  attend:\n    keepalive:\n      enabled: false\n");
        let done = unset_at("attend.continuity.keepalive", &here, &proj).unwrap();
        assert!(!read(&proj.join(".agents/ways.yaml")).contains("enabled"), "{}", read(&proj.join(".agents/ways.yaml")));
        assert!(done.said.contains("true (default) in effect"), "{}", done.said);
    }

    /// Unset in the user file is read where the chat runs: the project
    /// there still sets the key, and the bar says what is in effect there.
    #[test]
    fn an_unset_says_what_the_chats_project_reads() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        write(&ways_core::paths::user_config(), "mods:\n  attend:\n    listening: dormant\n");
        write(&proj.join(".agents/ways.yaml"), "mods:\n  attend:\n    listening: active\n");
        let done = unset_at("attend.listening", &Place::User, &proj.join("src")).unwrap();
        assert!(!read(&ways_core::paths::user_config()).contains("listening"));
        assert!(done.said.contains("active (project) in effect"), "{}", done.said);
        assert!(done.said.contains("proj/.agents/ways.yaml still sets active"), "{}", done.said);
        assert!(done.overridden, "{done:?}");
        // A lower layer the unset falls through to is no override.
        write(&ways_core::paths::user_config(), "mods:\n  attend:\n    listening: dormant\n");
        let done = unset_at("attend.listening", &Place::Project(proj.clone()), &proj).unwrap();
        assert!(done.said.contains("dormant (user) in effect") && !done.overridden, "{done:?}");
    }

    /// A writer that holds the file's lock refuses the write after a bounded
    /// wait, so the screen's thread never hangs on it; nothing is written.
    #[test]
    fn a_held_lock_refuses_the_write_after_a_bounded_wait() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        let here = Place::Project(proj.clone());
        let file = proj.join(".agents/ways.yaml");
        let held = agent_settings::writer::Lock::acquire(&file).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (at, dir) = (here.clone(), proj.clone());
        std::thread::spawn(move || tx.send(set_at("attend.listening", "active", &at, &dir)).unwrap());
        let got = rx.recv_timeout(std::time::Duration::from_secs(6));
        drop(held);
        let refused = got.expect("the write gave up within the wait").unwrap_err();
        assert!(refused.contains("another writer holds it") && refused.contains("nothing written"), "{refused}");
        assert!(!file.exists(), "nothing written");
        let held = agent_settings::writer::Lock::acquire(&attend_config::user_path()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(set_at("attend.chat.mouse", "false", &Place::User, &proj)).unwrap());
        let got = rx.recv_timeout(std::time::Duration::from_secs(6));
        drop(held);
        assert!(got.expect("the chat key's write gave up too").unwrap_err().contains("another writer holds it"));
    }

    #[test]
    fn a_place_names_its_file_with_the_home_as_tilde() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let proj = home.proj().to_path_buf();
        assert_eq!(Place::Project(proj.clone()).label(Some("active")), "project ~/work/proj: active");
        assert_eq!(Place::User.label(None), "user: not set");
        assert_eq!(untilde("~/work/proj"), proj);
    }

    #[test]
    fn the_projects_offered_are_the_chats_then_each_live_agents_once() {
        let _env = crate::test_dir::env_lock();
        let home = home();
        let (root, proj) = (home.root().to_path_buf(), home.proj().to_path_buf());
        let other = root.join("home/work/other");
        write(&other.join(".agents/ways.yaml"), "");
        let roots = [other.join("deep").display().to_string(), proj.display().to_string(), root.join("home/loose").display().to_string()];
        fs::create_dir_all(other.join("deep")).unwrap();
        assert_eq!(projects(&proj.join("src"), &roots), [proj.clone(), other]);
    }
}
