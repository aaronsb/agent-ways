// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways settings` (ADR-503 §9): the ways, agent and attend schemas composed
//! into one tree, read and written through the files.
//!
//! Property mode (`get`, `set`, `unset`, `list`) is terse and reports through
//! exit codes: 0 done, 2 usage or unknown key, 3 rejected by the schema,
//! 4 written but overridden by a higher layer, 5 write failed. A non-zero
//! code prints one line on stderr naming the problem and the next command.
//! Object mode (`apply`) takes a settings object and answers with JSON.
//!
//! `property` holds get, set, unset and list; `object` apply; `maintain`
//! emit, lint and fix; `retired` the files that still hold a retired
//! section; `help` the schema's text; `tui` the settings screens
//! on `agent-tui` (ADR-504 §8). This module holds what they share: the
//! registry, the layers, where a key is written, and the one write path.

pub mod approvals;
pub mod statusline;
pub mod engine;
mod agents;
mod help;
pub mod items;
mod maintain;
mod object;
mod property;
pub mod retired;
pub mod themes;
pub mod tui;

pub use agents::agents;
pub use help::{help, help_text};
pub use maintain::{emit, fix, lint};
pub use object::apply;
pub use engine::{write_engine, write_mod_install};
pub use property::{bare, get, list, set, unset};

use agent_settings::exit;
use agent_settings::load::{resolve, Layer, Resolved};
use agent_settings::yaml_edit::{Doc, EditError};
use agent_settings::{Bound, Former, Kind, LayerScope, Registry, Scope};
use harness_api::HarnessKind;
use serde_json::json;
use serde_yaml::Value;
use std::path::{Path, PathBuf};
use ways_core::settings::Starts;

/// A failure carrying its exit code and the one stderr line.
pub struct Failure {
    pub code: i32,
    pub message: String,
}

pub(super) type Out = Result<(), Failure>;

pub(super) fn fail(code: i32, message: impl Into<String>) -> Failure {
    Failure { code, message: message.into() }
}

/// Run a settings verb and exit with its code.
pub fn exit_with(r: Out) -> ! {
    match r {
        Ok(()) => std::process::exit(exit::OK),
        Err(f) => {
            eprintln!("ways settings: {}", f.message);
            std::process::exit(f.code)
        }
    }
}

pub fn registry() -> Registry {
    Registry::new(vec![&ways_core::settings::SCHEMA, &ways_agent_core::settings::SCHEMA, &attend_config::SCHEMA])
}

/// The schema that owns a file kind.
pub(super) fn schema_of(file: &str) -> &'static agent_settings::Schema {
    match file {
        f if f == ways_agent_core::settings::FILE => &ways_agent_core::settings::SCHEMA,
        f if f == attend_config::FILE || f == attend_config::schema::SENSOR_FILE => &attend_config::SCHEMA,
        _ => &ways_core::settings::SCHEMA,
    }
}

/// Whether `b` is a field of an attend sensor file (ADR-403 §5).
pub(super) fn is_sensor_key(b: &Bound) -> bool {
    b.spec.file == attend_config::schema::SENSOR_FILE
}

/// The path `b` is written at in its file. A sensor file holds one sensor,
/// so its key path drops the `sensors.<name>` its layer reads it under.
pub(super) fn file_key(b: &Bound) -> Vec<String> {
    let path = b.path();
    if is_sensor_key(b) {
        return path[2..].to_vec();
    }
    path
}

/// The sensor keys every sensor of `layers` has, whether or not a file sets
/// them: its switch, cadence, emission and permissions, and for a processes
/// crate sensor its watch list. `concrete` lists only the ones a file sets.
pub(super) fn sensor_keys(reg: &Registry, layers: &[Layer]) -> Vec<Bound> {
    const SHARED: &[&str] = &["enabled", "interval", "min_interval", "threshold", "decay_threshold", "lane", "requires"];
    let mut names: Vec<String> = Vec::new();
    for l in layers.iter().filter(|l| l.file == attend_config::schema::SENSOR_FILE) {
        for n in l.accepted.get("sensors").and_then(Value::as_mapping).into_iter().flat_map(|m| m.keys()).filter_map(Value::as_str) {
            if !names.iter().any(|x| x == n) {
                names.push(n.to_string());
            }
        }
    }
    names.sort();
    let field = |name: &str, f: &str| {
        layers.iter().rev().filter(|l| l.file == attend_config::schema::SENSOR_FILE).find_map(|l| l.get(&["sensors".into(), name.into(), f.into()]).cloned())
    };
    let mut out = Vec::new();
    for n in &names {
        let watches = field(n, "crate").is_some_and(|c| c.as_str() == Some("processes")) || field(n, "watch").is_some();
        for f in SHARED.iter().copied().chain(watches.then_some("watch")) {
            out.extend(reg.lookup(&format!("attend.sensors.{n}.{f}")));
        }
    }
    out
}

/// Every concrete key under `prefix` ([`Registry::concrete`]), with each
/// sensor's keys whether or not a file sets them ([`sensor_keys`]).
pub(super) fn concrete(reg: &Registry, prefix: &str, layers: &[Layer]) -> Vec<Bound> {
    let mut keys = reg.concrete(prefix, layers);
    keys.retain(|b| !is_sensor_key(b));
    let sensors = sensor_keys(reg, layers).into_iter().filter(|b| {
        let n = b.name();
        agent_settings::registry::under(&n, prefix) || (!prefix.is_empty() && b.spec.section == prefix)
    });
    keys.extend(sensors);
    keys
}

/// The file a key of `kind` and `scope` is written to, with the layer scope
/// it is written at: the user's unless a project is given and the key may
/// be set there. `None` for a kind no file holds (the key store).
pub(super) fn file_of(kind: &str, scope: Scope, project: Option<&Path>) -> Option<Result<(PathBuf, LayerScope), Scope>> {
    let known = [ways_agent_core::settings::FILE, ways_core::settings::FILE, attend_config::FILE];
    if !known.contains(&kind) {
        return None;
    }
    if project.is_some() && matches!(scope, Scope::User | Scope::Machine) {
        return Some(Err(scope));
    }
    let to_project = matches!((scope, project), (Scope::Project, _) | (Scope::Both, Some(_)));
    let dir = || project_dir(project).unwrap_or_else(|| PathBuf::from(crate::util::project_dir()));
    Some(Ok(match kind {
        f if f == ways_agent_core::settings::FILE => (ways_agent_core::profile::user_layer_path(), LayerScope::User),
        f if f == ways_core::settings::FILE && to_project => (ways_core::settings::project_file(&dir()), LayerScope::Project),
        f if f == ways_core::settings::FILE => (ways_core::paths::user_config(), LayerScope::User),
        f if f == attend_config::FILE && to_project => (attend_config::project_path(&dir()), LayerScope::Project),
        f if f == attend_config::FILE => (attend_config::user_path(), LayerScope::User),
        _ => return None,
    }))
}

/// Whether `path` is a user file, which `fix` repairs to canonical values.
pub(super) fn is_user_file(path: &Path) -> bool {
    path == ways_core::paths::user_config() || path == ways_agent_core::profile::user_layer_path() || path == attend_config::user_path()
}

/// The project layer a writer reads beside the file it writes: `--project`
/// resolved by [`resolve_project`] at the verb's entry, else
/// [`implicit_project`]. `None` is no project layer.
pub(super) fn project_dir(opt: Option<&Path>) -> Option<PathBuf> {
    opt.map(Path::to_path_buf).or_else(implicit_project)
}

/// The project with no `--project`: `CLAUDE_PROJECT_DIR`, as the hooks read
/// it, else the project enclosing the working directory ([`settings_root_of`]).
/// `None` outside any project.
pub(super) fn implicit_project() -> Option<PathBuf> {
    if let Some(env) = crate::util::env_project_dir() {
        return Some(PathBuf::from(env));
    }
    settings_root_of(Path::new(&crate::util::project_dir()))
}

/// The project root settings resolve `start` to
/// ([`ways_core::settings::project_root`]).
pub(super) fn settings_root_of(start: &Path) -> Option<PathBuf> {
    ways_core::settings::project_root(start)
}

/// What marks a project root, for a message naming why none was found.
fn markers() -> String {
    "a project root holds .agents/; failing that, a .git".to_string()
}

/// `given`, absolute with symlinks resolved, when it is a directory.
pub(super) fn real_dir(given: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let real = std::path::absolute(given).ok();
    #[cfg(not(windows))]
    let real = std::fs::canonicalize(given).ok();
    real.filter(|a| a.is_dir())
}

/// The project layer a reader reads: the root of the project enclosing
/// `--project` ([`settings_root_of`]), else [`implicit_project`]. A
/// `--project` no project encloses reads no project layer, the user, target
/// and default layers intact: the attend mod reads its settings with the
/// session's directory, which may be the home directory or a scratch one.
pub(super) fn read_project(given: Option<&Path>) -> Option<PathBuf> {
    match given {
        Some(p) => real_dir(p).and_then(|r| settings_root_of(&r)),
        None => implicit_project(),
    }
}

/// The project root a writer's `--project` names ([`settings_root_of`]), so
/// `--project .` from a subdirectory is the project. A path that does not
/// exist, or that no project encloses, is exit 2, so no write makes a
/// `.agents/` in a directory that is not a project's.
pub(super) fn resolve_project(given: Option<&Path>) -> Result<Option<PathBuf>, Failure> {
    let Some(p) = given else { return Ok(None) };
    let real = real_dir(p).ok_or_else(|| fail(exit::USAGE, format!("--project {}: no such directory", p.display())))?;
    match settings_root_of(&real) {
        Some(root) => Ok(Some(root)),
        None => Err(fail(exit::USAGE, format!("--project {}: no project encloses {}; {}", p.display(), real.display(), markers()))),
    }
}

/// Whether `dir` is the home directory `home`, which is never a project.
pub(super) fn is_home(dir: &Path, home: &Path) -> bool {
    ways_core::settings::is_home(dir, home)
}

/// The line a write puts on stderr naming the file it touched, so stdout
/// keeps its contract: `project: <path>`, `user: <path>` or
/// `target: <path>` (ADR-510, amending ADR-503 §9).
pub(super) fn touched(scope: LayerScope, path: &Path, dry_run: bool) {
    let layer = match scope {
        LayerScope::Project => "project",
        LayerScope::Target => "target",
        LayerScope::User => "user",
    };
    let note = if dry_run { " (dry run, nothing written)" } else { "" };
    eprintln!("{layer}: {}{note}", path.display());
}

/// The live layers of every file, lowest first, with `project`'s layers
/// when there is a project and none of a project's when there is not.
pub(super) fn live_layers(project: Option<&Path>) -> Vec<Layer> {
    live_layers_for(ways_core::config::current_harness(), project)
}

/// [`live_layers`] as the agent `harness` reads them.
pub(super) fn live_layers_for(harness: HarnessKind, project: Option<&Path>) -> Vec<Layer> {
    agent_settings::load::trace("tree");
    let dir = project.map(Path::to_path_buf).unwrap_or_default();
    let mut out = ways_core::settings::layers_for(harness, &dir);
    out.extend(ways_agent_core::settings::layers());
    out.extend(attend_config::layers(&dir));
    out.extend(attend_config::sensors::layers(project));
    if project.is_none() {
        out.retain(|l| l.scope != LayerScope::Project);
    }
    with_choices(out)
}

/// `layers` with a finding for each stored value a computed choice does not
/// list, which a load, reading one file on its own, cannot check.
pub(super) fn with_choices(mut layers: Vec<Layer>) -> Vec<Layer> {
    let reg = registry();
    agent_settings::load::check_choices(reg.keys().map(|(_, k)| k), &mut layers);
    layers
}

/// One file read on its own (`--file`): `agent.yaml` is the agent kind, a
/// `ways.yaml` a project overlay, an `attend.yaml` attend's project overlay
/// and a `config.yaml` in a directory named `attend` its user file; anything
/// else is a user-scope ways config. A ways file is read as `harness`
/// reads it.
pub(super) fn file_layers(path: &Path, harness: HarnessKind) -> Result<Vec<Layer>, Failure> {
    if !path.is_file() {
        return Err(fail(exit::USAGE, format!("{} is not a file", path.display())));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let in_attend = path.parent().and_then(Path::file_name).is_some_and(|d| d == "attend");
    let layer = if name == "agent.yaml" {
        Layer::read(&ways_agent_core::settings::SCHEMA, "file", ways_agent_core::settings::FILE, LayerScope::User, path)
    } else if name == "attend.yaml" || (in_attend && name == "config.yaml") {
        let scope = if name == "attend.yaml" { LayerScope::Project } else { LayerScope::User };
        Layer::read(&attend_config::SCHEMA, "file", attend_config::FILE, scope, path)
    } else {
        let scope = if name == "ways.yaml" { LayerScope::Project } else { LayerScope::User };
        Layer::read_for(&ways_core::settings::SCHEMA, "file", ways_core::settings::FILE, scope, path, Some(harness.as_str()))
    };
    Ok(with_choices(vec![layer]))
}

/// The layers a reader reads: one file alone, or the live layers with the
/// project `--project` names ([`read_project`]).
pub(super) fn layers_for(file: Option<&Path>, project: Option<&Path>, harness: HarnessKind) -> Result<Vec<Layer>, Failure> {
    match file {
        Some(f) => file_layers(f, harness),
        None => Ok(live_layers_for(harness, read_project(project).as_deref())),
    }
}

/// What a key or a prefix typed by a former name asks for.
pub(super) struct Asked {
    /// The key, prefix or section it names now.
    pub name: String,
    /// The row of the table of former names, where a former name was typed.
    pub former: Option<&'static Former>,
}

impl Asked {
    /// `typed`, read through the table of former names. The former name of
    /// all of attend's options, `mods.attend`, asks for their section: the
    /// prefix `attend` holds the settings of attend's own files too.
    ///
    /// References:
    /// - ADR-521 item 1: former names are read as their core names.
    pub fn of(reg: &Registry, typed: &str) -> Asked {
        match reg.former(typed) {
            Some((f, now)) if now == f.core.join(".") => Asked { name: ways_core::settings::ATTEND_SECTION.into(), former: Some(f) },
            Some((f, now)) => Asked { name: now, former: Some(f) },
            None => Asked { name: typed.to_string(), former: None },
        }
    }

    /// The agent whose value is asked for: the one `given` names, else the
    /// one the former name was for, else the one this process serves.
    pub fn harness(&self, given: Option<HarnessKind>) -> HarnessKind {
        let named = || self.former.and_then(|f| f.agent.parse().ok());
        given.or_else(named).unwrap_or_else(ways_core::config::current_harness)
    }

    /// `key` as the asker spells it: under the former name it asked by, so
    /// a reader from before the core names finds what it looks for.
    pub fn spell(&self, key: &str) -> String {
        let parts: Vec<String> = key.split('.').map(str::to_string).collect();
        self.former.and_then(|f| f.former_form(&parts)).map_or_else(|| key.to_string(), |p| p.join("."))
    }
}

pub(super) fn lookup(reg: &Registry, key: &str) -> Result<Bound, Failure> {
    reg.lookup(key).ok_or_else(|| {
        // A pattern typed as it is written stands for no instance.
        let stands = reg.keys().find(|(_, k)| k.is_pattern() && k.name == key);
        match stands {
            Some((_, k)) => {
                let eg = k.name.replacen('*', k.instances.first().copied().unwrap_or("<name>"), 1);
                fail(exit::USAGE, format!("{key} is a pattern, not a key; name the instance, e.g. {eg}"))
            }
            None => fail(exit::USAGE, format!("unknown key {key}; `ways settings list` names the keys")),
        }
    })
}

/// Refuse a way toggle whose key has a segment mixing text and a wildcard
/// ([`crate::cmd::toggle_check::mixes_wildcard`]), which would be written as
/// a key that matches no way. `set`, `apply` and the screens call it.
pub(super) fn refuse_mixed_wildcard(b: &Bound) -> Result<(), Failure> {
    use crate::cmd::toggle_check::{mixes_wildcard, MIXED_WILDCARD};
    match b.bound.first() {
        Some(k) if b.spec.name == "ways.project.*" && mixes_wildcard(k) => Err(fail(exit::USAGE, format!("{}: {MIXED_WILDCARD}", b.name()))),
        _ => Ok(()),
    }
}

/// A value as `get` and `list` print it: text bare, anything else as JSON.
pub(super) fn plain(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(other) => serde_json::to_string(&to_json(other)).unwrap_or_default(),
    }
}

pub(super) fn to_json(v: &Value) -> serde_json::Value {
    serde_json::to_value(v).unwrap_or(serde_json::Value::Null)
}

pub(super) fn layer_label(r: &Resolved, layers: &[Layer]) -> (String, Option<String>) {
    match r.layer {
        Some(i) => (layers[i].name.clone(), layers[i].path.as_ref().map(|p| p.display().to_string())),
        None if r.value.is_some() && r.default.is_none() => ("computed".into(), None),
        None => ("default".into(), None),
    }
}

/// A key's value as `get --json` and `list --json` describe it. A computed
/// choice adds the choices in effect; every other key's object is as it was.
pub(super) fn describe(r: &Resolved, spec: &agent_settings::KeySpec, layers: &[Layer], bound: &[String]) -> serde_json::Value {
    let (layer, file) = layer_label(r, layers);
    let mut d = json!({
        "value": r.value.as_ref().map(to_json),
        "default": r.default.as_ref().map(to_json),
        "layer": layer,
        "file": file,
    });
    if let Some(o) = options_json(spec, layers, bound) {
        d["options"] = o;
    }
    d
}

/// The choices of a computed choice in effect, as JSON: the list, or
/// `null` when its source could not answer. `None` for any other kind.
pub(super) fn options_json(spec: &agent_settings::KeySpec, layers: &[Layer], bound: &[String]) -> Option<serde_json::Value> {
    if !matches!(spec.kind, Kind::ChoiceOf { .. }) {
        return None;
    }
    Some(match spec.kind.choices(Some(layers), bound) {
        agent_settings::Choices::Of { items, .. } => json!(items),
        _ => serde_json::Value::Null,
    })
}

/// The one agent a key typed as `typed` names: the one that alone read the
/// option under that former name. `None` for a core name, and for the
/// options every agent read under it.
pub(super) fn agent_named(reg: &Registry, typed: &str) -> Option<HarnessKind> {
    let (f, core) = reg.former(typed)?;
    let core: Vec<String> = core.split('.').map(str::to_string).collect();
    f.only(&core)?.parse().ok()
}

/// Why the settings of a home are no place for a value of one agent.
pub(super) enum NoHome {
    /// It is not a target, so it has none.
    Unlisted(String),
    /// Another agent reads the same file.
    Shared(String),
}

/// Who else reads the settings file of the target `t`: every agent, where it
/// is the user file, or another harness whose target names the same one.
pub(super) fn shared_with(t: &ways_core::config::Target) -> Option<String> {
    use ways_core::settings::resolved_file;
    let file = resolved_file(&t.config_path());
    let read_by = |whom: String| Some(format!("{} is also read by {whom}", t.config_path().display()));
    if file == resolved_file(&ways_core::paths::user_config()) {
        return read_by("every agent, as the user file".to_string());
    }
    let others: Vec<HarnessKind> = retired::targets().iter().filter(|o| o.harness_name() != t.harness_name() && resolved_file(&o.config_path()) == file).filter_map(|o| o.harness_kind()).collect();
    if others.is_empty() {
        return None;
    }
    read_by(ways_core::settings::harness_list(others))
}

/// The home of `harness` that this command's environment names, when it is
/// a target whose settings no other agent reads: its directory and the
/// target.
pub(super) fn own_home(harness: HarnessKind) -> Result<(PathBuf, ways_core::config::Target), NoHome> {
    let name = harness.registered().name;
    let dir = ways_core::config::current_home(harness).ok_or_else(|| NoHome::Unlisted(format!("{name} has no home here")))?;
    match retired::targets().into_iter().find(|t| t.harness_kind() == Some(harness) && t.matches_dir(&dir)) {
        Some(t) => match shared_with(&t) {
            Some(why) => Err(NoHome::Shared(why)),
            None => Ok((dir, t)),
        },
        None => Err(NoHome::Unlisted(format!("{} is not a target; `ways manage target add {} --harness {harness} --commit` enrolls it", dir.display(), word(&dir)))),
    }
}

pub(super) fn word(p: &Path) -> String {
    crate::cmd::lifecycle::shell_word(&p.display().to_string())
}

/// Where a write of `b` goes: the user's or the project's file
/// ([`target_file`]), or for the one agent `only`, the settings of its home,
/// which no other agent reads. A project's file has no value for one agent,
/// so there the write is refused.
///
/// References:
/// - ADR-521 item 1: a value for one agent goes in the settings file of its
///   home, under the option's own name.
pub(super) fn destination(b: &Bound, only: Option<HarnessKind>, project: Option<&Path>) -> Result<(PathBuf, LayerScope), Failure> {
    let Some(harness) = only else { return target_file(b, project) };
    let (key, name) = (b.name(), harness.registered().name);
    if let Some(p) = project {
        return Err(fail(
            exit::USAGE,
            format!(
                "that name is {name}'s, and a project's file sets {key} for every agent; nothing written. \
                 `ways settings set {key} <value> --project {}` sets it for all of them there, and `--target <home>` for {name} in every project",
                word(p)
            ),
        ));
    }
    match own_home(harness) {
        Ok((_, t)) => Ok((t.config_path(), LayerScope::Target)),
        Err(NoHome::Unlisted(why) | NoHome::Shared(why)) => Err(fail(exit::USAGE, format!("that name is {name}'s, and {why}; nothing written. `ways settings set {key} <value>` sets it for every agent"))),
    }
}

/// The file a key is written to, and the layer scope it is written at.
pub(super) fn target_file(b: &Bound, project: Option<&Path>) -> Result<(PathBuf, LayerScope), Failure> {
    let name = b.name();
    if is_sensor_key(b) {
        // The sensor's own file at the layer written: a shipped file is
        // never written, and an override starts with the one field.
        attend_config::schema::check_sensor_name(&b.bound[0]).map_err(|m| fail(exit::USAGE, format!("{name}: {m}")))?;
        let file = format!("{}.yaml", b.bound[0]);
        return Ok(match project {
            Some(p) => (attend_config::sensors::project_dir(p).join(file), LayerScope::Project),
            None => (attend_config::sensors::user_dir().join(file), LayerScope::User),
        });
    }
    // The agent's keys live in the user file alone, whatever their scope says.
    let scope = if b.spec.file == ways_agent_core::settings::FILE { Scope::User } else { b.spec.scope };
    match file_of(b.spec.file, scope, project) {
        // With no --project a project file is the enclosing project's; in
        // no project there is none to write.
        Some(Ok((_, LayerScope::Project))) if project.is_none() && implicit_project().is_none() => Err(fail(
            exit::USAGE,
            format!("{name} is set in a project's file, and no project encloses {}; pass --project <dir>", crate::util::project_dir()),
        )),
        Some(Ok(t)) => Ok(t),
        Some(Err(Scope::Machine)) => {
            Err(fail(exit::USAGE, format!("{name} is set in the user file or a target's, never a project's; drop --project")))
        }
        Some(Err(_)) => Err(fail(exit::USAGE, format!("{name} is set in the user file only; drop --project"))),
        None => Err(fail(exit::REJECTED, format!("{name} is not stored in a settings file; `ways settings help {name}`"))),
    }
}

/// Write `values`, each a key path and a typed value, into one settings file
/// in one locked edit. `set` writes through here, and so does the settings
/// screens' apply, so both leave the same bytes. Returns whether the file
/// changed. `sensor` says the values are sensor keys ([`is_sensor_key`]).
pub(super) fn write_file(path: &Path, sensor: bool, values: &[(Vec<String>, Value)]) -> Result<bool, Failure> {
    write_file_checked(path, sensor, values, None, |_| Ok(()))?.map_err(|e| fail(exit::REJECTED, e))
}

/// [`write_file`], with `check` run on the file's text under the writer's
/// lock before anything is set, and the wait for the lock bounded by `wait`
/// when given. When `check` refuses, nothing is written and its reason
/// comes back as the inner error.
pub(super) fn write_file_checked(
    path: &Path,
    sensor: bool,
    values: &[(Vec<String>, Value)],
    wait: Option<std::time::Duration>,
    check: impl FnOnce(&agent_settings::yaml_edit::Doc) -> Result<(), String>,
) -> Result<Result<bool, String>, Failure> {
    let edits: Vec<(Vec<String>, Option<Value>)> = values.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
    edit_checked(path, sensor, &edits, wait, check)
}

/// One locked edit of `path`: each key set to its value, or removed for
/// `None`, once `check` passes on the file as it is. `sensor` says the
/// edits are sensor keys: `path` must then be a sensor file
/// ([`attend_config::sensors::file_at`]), and an edit that would make its
/// sensor invalid writes nothing, the reason coming back as the inner error
/// ([`attend_config::sensors::check_edit`]). So does an edit that would let
/// an agent start turns by an option it does not set ([`would_start`]).
pub(super) fn edit_checked(
    path: &Path,
    sensor: bool,
    edits: &[(Vec<String>, Option<Value>)],
    wait: Option<std::time::Duration>,
    check: impl FnOnce(&Doc) -> Result<(), String>,
) -> Result<Result<bool, String>, Failure> {
    edit_within(path, sensor, edits, wait, check, false)
}

/// [`edit_checked`]. `uninstall` says that the attend mod goes with the edit,
/// so an agent that runs attend by it starts no turn.
fn edit_within(
    path: &Path,
    sensor: bool,
    edits: &[(Vec<String>, Option<Value>)],
    wait: Option<std::time::Duration>,
    check: impl FnOnce(&Doc) -> Result<(), String>,
    uninstall: bool,
) -> Result<Result<bool, String>, Failure> {
    if sensor && attend_config::sensors::file_at(path).is_none() {
        return Err(fail(exit::USAGE, format!("{} is not a sensor file; nothing written", path.display())));
    }
    agent_settings::writer::edit_file_within(path, header_for(path), wait, |d| {
        if let Err(e) = check(d) {
            return Ok(Err(e));
        }
        edited(path, sensor, edits, d, uninstall).map(|r| r.map(|after| *d = after))
    })
    .map(|(r, changed)| r.map(|()| changed))
    .map_err(write_failed)
}

/// Why [`edit_checked`] would refuse `edits` of `path` as it is now; `None`
/// where it would write them. Writes nothing.
pub(super) fn edit_refused(path: &Path, sensor: bool, edits: &[(Vec<String>, Option<Value>)]) -> Result<Option<String>, Failure> {
    let failed = |e| write_failed(agent_settings::writer::WriteError::Edit(path.to_path_buf(), e));
    let text = std::fs::read(path).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
    let doc = Doc::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)).map_err(failed)?;
    Ok(edited(path, sensor, edits, &doc, false).map_err(failed)?.err())
}

/// `d`, the document of `path`, with `edits` made, or why they are refused.
fn edited(path: &Path, sensor: bool, edits: &[(Vec<String>, Option<Value>)], d: &Doc, uninstall: bool) -> Result<Result<Doc, String>, EditError> {
    // A key with another name is written under its present one, and cleared
    // under every other, so the file holds it once.
    //
    // References:
    // - ADR-520 item 4: gen2 writes the new key.
    // - ADR-521 item 1: new writes use the core name.
    let edits: Vec<(Vec<String>, Option<Value>)> = match sensor {
        true => edits.to_vec(),
        false => edits.iter().flat_map(|(k, v)| ways_core::settings::SCHEMA.edits(ways_core::settings::FILE, k, v.clone())).collect(),
    };
    let mut after = d.clone();
    for (k, v) in &edits {
        match v {
            Some(v) => after.set(k, v)?,
            None => after.unset(k).map(|_| ())?,
        }
    }
    if sensor {
        return Ok(attend_config::sensors::check_edit(path, &after.text()).map(|_| after));
    }
    let meant = |s: &Starts| uninstall && s.mod_off || edits.iter().any(|(k, v)| v.is_some() && [s.option, ways_core::settings::ATTEND_SWITCH].contains(&k.join(".").as_str()));
    let refused = would_start(&[(path.to_path_buf(), after.text())], project_of(path).as_deref(), meant);
    Ok(match refused {
        Some(why) => Err(format!("nothing written, since this {why}")),
        None => Ok(after),
    })
}

pub(super) fn header_for(path: &Path) -> Option<&'static str> {
    if attend_config::sensors::file_at(path).is_some() {
        return Some(attend_config::sensors::HEADER);
    }
    if path.file_name().is_some_and(|n| n == "ways.yaml") {
        return Some(ways_core::settings::PROJECT_HEADER);
    }
    (path == attend_config::user_path() || path.file_name().is_some_and(|n| n == "attend.yaml")).then_some(attend_config::HEADER)
}

pub(super) fn write_failed(e: agent_settings::writer::WriteError) -> Failure {
    use agent_settings::writer::WriteError;
    use agent_settings::yaml_edit::EditError;
    match &e {
        // The writer edits text it can parse; a file that does not parse is
        // repaired by hand, and until then it fails closed.
        WriteError::Edit(_, EditError::Parse { .. } | EditError::NotMapping) => fail(
            exit::WRITE_FAILED,
            format!("{e}; nothing written. Fix the file's syntax by hand; until then it fails closed"),
        ),
        _ => fail(exit::WRITE_FAILED, format!("{e}; nothing written")),
    }
}

/// After a write to `written`, whether `b` resolves from somewhere else
/// ([`agent_settings::load::overridden`]).
/// As `harness` reads them.
pub(super) fn overridden(b: &Bound, written: &Path, project: Option<&Path>, harness: HarnessKind) -> Option<String> {
    use agent_settings::load::Overridden;
    let layers = live_layers_for(harness, project_dir(project).as_deref());
    Some(match agent_settings::load::overridden(b.spec, &b.bound, &layers, written)? {
        Overridden::Fallback(f) => format!(
            "{} falls back to canonical in {}: {f}; `ways settings lint` lists the findings",
            f.unit.as_deref().unwrap_or(b.spec.section),
            written.display()
        ),
        Overridden::By { path, name, .. } => format!("{} sets {name}; `ways settings get {name} --json` shows the value in effect", path.display()),
    })
}

/// Whether the layer at `a` sits above the one at `b`.
pub(super) fn is_higher(layers: &[Layer], a: &Path, b: &Path) -> bool {
    agent_settings::load::is_higher(layers, a, b)
}

pub(super) fn insert_path(root: &mut serde_json::Value, path: &[String], v: serde_json::Value) {
    let mut cur = root;
    for seg in &path[..path.len() - 1] {
        if !cur.get(seg).is_some_and(|x| x.is_object()) {
            cur[seg.as_str()] = json!({});
        }
        cur = &mut cur[seg.as_str()];
    }
    cur[path[path.len() - 1].as_str()] = v;
}


/// Print each loaded file's findings on stderr, one line each, as a load
/// on any other command does (ADR-503 §4). stdout stays the value.
pub(super) fn report(layers: &[Layer]) {
    for l in layers.iter().filter(|l| l.present) {
        for f in &l.findings {
            eprintln!("{}", f.diagnostic("ways"));
        }
    }
}

/// The project whose settings file `path` is, else the one this command
/// runs in.
fn project_of(path: &Path) -> Option<PathBuf> {
    let own = path.parent().and_then(Path::parent).filter(|p| ways_core::settings::project_file(p) == path);
    own.map(Path::to_path_buf).or_else(implicit_project)
}

/// What is wrong with writing `texts`, each a settings file and the text it
/// is to hold: `would let <the agents> start turns`, then each value that
/// would come into force and the command that takes it out. `meant` passes
/// over one the caller names itself. `None` where nothing is left.
pub(super) fn would_start(texts: &[(PathBuf, String)], project: Option<&Path>, meant: impl Fn(&Starts) -> bool) -> Option<String> {
    let started: Vec<Starts> = ways_core::settings::started_by(texts, project).into_iter().filter(|s| !meant(s)).collect();
    let mut agents: Vec<HarnessKind> = Vec::new();
    let mut takes_over: Vec<String> = Vec::new();
    for s in &started {
        let at = match s.scope {
            LayerScope::Project => project.map(|p| format!(" --project {}", word(p))).unwrap_or_default(),
            LayerScope::Target => retired::targets().iter().find(|t| t.config_path() == s.file).map(|t| format!(" --target {}", word(&t.dir()))).unwrap_or_default(),
            LayerScope::User => String::new(),
        };
        let line = format!("{}: {} in {} would take over, and `ways settings unset {}{at}` turns it off", s.name, s.value, s.file.display(), s.name);
        if !takes_over.contains(&line) {
            takes_over.push(line);
        }
        if !agents.contains(&s.harness) {
            agents.push(s.harness);
        }
    }
    let agents = ways_core::settings::harness_list(agents);
    (!started.is_empty()).then(|| format!("would let {agents} start turns. {}; then run this again", takes_over.join("; ")))
}

#[cfg(test)]
mod choice_tests {
    use super::*;
    use agent_settings::{DefaultValue, KeySpec};

    /// A source that cannot answer, with a reason a careless one might give.
    fn offline(_: &[Layer], _: &[String]) -> Result<Vec<String>, String> {
        Err("network down\nmode: off\n".into())
    }

    const SPEC: KeySpec = KeySpec {
        name: "gate.profiles.*.model",
        section: "gate.profiles",
        file: "agent",
        path: &["profiles", "*", "model"],
        kind: Kind::ChoiceOf { options: offline, multi: false },
        default: DefaultValue::None,
        instances: &[],
        scope: Scope::User,
        doc: "",
        long: "",
        check: None,
        computed: None,
        fail_closed: None,
        star_instance: false,
        was: None,
    };

    #[test]
    fn a_source_that_cannot_answer_leaves_text_and_says_so_on_one_line() {
        // --json: the key has options, and they are unknown.
        assert_eq!(options_json(&SPEC, &[], &[]), Some(serde_json::Value::Null));
        // emit: one comment line, which apply reads past.
        let note = maintain::choice_note("gate.profiles.anthropic.model", SPEC.kind, &[], &[]);
        assert_eq!(note, "gate.profiles.anthropic.model: text (the choices could not be listed: network down mode: off)");
        let emitted = format!("# {note}\nengine: anthropic\n");
        assert_eq!(serde_yaml::from_str::<Value>(&emitted).unwrap(), serde_yaml::from_str::<Value>("engine: anthropic").unwrap());
        // The screens: typed text, no picker.
        assert!(matches!(tui::build::kind(SPEC.kind, &[], &[]), agent_tui::tree::Kind::Text));
        // And any text is taken.
        assert_eq!(SPEC.parse_cli("claude-x", &[], &["anthropic".to_string()]).unwrap(), Value::from("claude-x"));
    }
}
