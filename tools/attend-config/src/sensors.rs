// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! attend's sensor files (ADR-403 §2): where each layer lives, the shipped
//! files embedded in the build, and the load that layers them by name,
//! applies project trust and checks the result. attend runs what this
//! returns; `ways settings lint` reports its findings.
//!
//! The layers, lowest first:
//! - shipped: embedded here, and projected with the app to
//!   `$XDG_DATA_HOME/agent-ways/attend/sensors/`;
//! - user: `$XDG_CONFIG_HOME/attend/sensors/<name>.yaml`;
//! - project: `.agents/attend/sensors/<name>.yaml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use agent_settings::schema::LayerScope;
use agent_settings::Layer;
use sensor_spec::{Block, Origin, Problem, SensorSpec, Severity};
use serde_yaml::Value;

/// The shipped sensor files, by name.
pub const SHIPPED: &[(&str, &str)] = &[
    ("context", include_str!("../../../attend/sensors/context.yaml")),
    ("example-command", include_str!("../../../attend/sensors/example-command.yaml")),
    ("example-mcp", include_str!("../../../attend/sensors/example-mcp.yaml")),
    ("git", include_str!("../../../attend/sensors/git.yaml")),
    ("peers", include_str!("../../../attend/sensors/peers.yaml")),
    ("processes", include_str!("../../../attend/sensors/processes.yaml")),
    ("ways-update", include_str!("../../../attend/sensors/ways-update.yaml")),
];

/// A compiled sensor a `crate` file may name: its own fields, and the item
/// fields that can stand as its author on the message lane.
#[derive(Debug, Clone, Copy)]
pub struct Crate {
    pub id: &'static str,
    pub fields: &'static [&'static str],
    pub authors: &'static [&'static str],
}

/// The compiled sensors attend has, whether or not this build includes them.
/// The peers sensor's `sender` author is deprecated (see [`crate_problems`]).
pub const CRATES: &[Crate] = &[
    Crate { id: "context", fields: &[], authors: &[] },
    Crate { id: "git", fields: &[], authors: &[] },
    Crate { id: "peers", fields: &[], authors: &["sender"] },
    Crate { id: "processes", fields: &["watch"], authors: &[] },
];

/// What lint says of `author: sender` on the peers sensor. The sensor read
/// messages for `attend run` and named each one's sender as its author;
/// it reports presence alone now, which has no author. The shipped file
/// dropped the field, and a user's override that still sets it keeps
/// loading, with this warning, for one release after #1316.
const SENDER_DEPRECATED: &str = "author: sender is deprecated: the peers sensor reads no messages now, so its items have no sender; delete author and lane: message from this file, which loads with them for one more release";

/// `$XDG_CONFIG_HOME/attend/sensors/`, beside the user config file.
pub fn user_dir() -> PathBuf {
    crate::user_path().with_file_name("sensors")
}

/// A project's sensor files: `<dir>/.agents/attend/sensors/`.
///
/// References:
/// - ADR-519 item 1: a project's agent-ways files live under `.agents/`.
pub fn project_dir(dir: &Path) -> PathBuf {
    dir.join(".agents").join("attend").join("sensors")
}

/// The sensors attend shipped before #1316 and no longer has. A user's or a
/// project's file of one of these names is no sensor of its own: the
/// catalog and the settings screens leave it out, and lint and `attend
/// sensor list` say to delete it ([`removed_files`]), where it would read
/// as invalid with no shipped file under it.
// #1316 grace: remove after the next release.
pub const REMOVED: &[&str] = &["disclosure", "keepwarm"];

/// The files the user and the project `dir` keep for a [`REMOVED`] sensor,
/// by name, the user's before the project's.
pub fn removed_files(dir: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut out = Vec::new();
    for d in [user_dir(), project_dir(dir)] {
        for name in REMOVED {
            let p = d.join(format!("{name}.yaml"));
            if p.is_file() {
                out.push((*name, p));
            }
        }
    }
    out
}

/// The `keepwarm.yaml` files the user and the project `dir` still keep, from
/// when a shipped keepwarm sensor file switched keepwarm on, and whether
/// their `enabled` comes to false. The project's file wins over the user's,
/// as the layers did, and a file that does not set `enabled` leaves it to
/// the one below. The shipped file is gone, and `mods.attend.keepwarm` is
/// the switch; `enabled: false` was the documented opt-out, so `attend
/// keepwarm check` honours it for one release rather than start waking a
/// session that opted out. `None` when neither file exists.
// #1316 grace: remove after the next release.
pub fn legacy_keepwarm(dir: &Path) -> Option<(Vec<PathBuf>, bool)> {
    let files: Vec<PathBuf> = removed_files(dir).into_iter().filter(|(n, _)| *n == "keepwarm").map(|(_, p)| p).collect();
    if files.is_empty() {
        return None;
    }
    // The project's file, last in `files`, is read first.
    let enabled = files
        .iter()
        .rev()
        .find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| serde_yaml::from_str::<Value>(&t).ok()).and_then(|v| v.get("enabled").and_then(Value::as_bool)));
    Some((files, enabled == Some(false)))
}

/// What `attend sensor list`, lint and `attend keepwarm check` say of the
/// legacy `keepwarm.yaml` files ([`legacy_keepwarm`]), naming each.
pub fn legacy_keepwarm_note(paths: &[PathBuf], off: bool) -> String {
    let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    let (verb, it) = if names.len() == 1 { ("switches", "the file") } else { ("switch", "the files") };
    let honoured = if off { "; this release still honours their enabled: false as an opt-out, and the next one will not" } else { "" };
    format!(
        "{} no longer {verb} keepwarm: set `ways settings set mods.attend.keepwarm off` (or on) and delete {it}{honoured}",
        names.join(" and ")
    )
}

/// What lint and `attend sensor list` say of a file for a [`REMOVED`]
/// sensor: a warning naming the removed sensor, and for keepwarm the config
/// key that replaced it.
pub fn removed_notes(dir: &Path) -> Vec<(PathBuf, String)> {
    let keepwarm = legacy_keepwarm(dir);
    removed_files(dir)
        .into_iter()
        .map(|(name, p)| {
            let note = match (name, &keepwarm) {
                ("keepwarm", Some((paths, off))) => legacy_keepwarm_note(paths, *off),
                _ => format!("the {name} sensor was removed; delete this file"),
            };
            (p, note)
        })
        .collect()
}

/// [`removed_notes`] as lint lines: `<file>: [attend.sensors.<name>] <name>:
/// warning: <note>`.
pub fn removed_lint(dir: &Path) -> Vec<String> {
    removed_notes(dir)
        .into_iter()
        .map(|(p, note)| {
            let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
            format!("{}: [attend.sensors.{name}] {name}: warning: {note}", p.display())
        })
        .collect()
}

/// Where the app projects the shipped files:
/// `$XDG_DATA_HOME/agent-ways/attend/sensors/`.
pub fn shipped_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| claude_sessions::home_dir().join(".local").join("share"));
    base.join("agent-ways").join("attend").join("sensors")
}

/// One file of a sensor's layers.
#[derive(Debug, Clone, PartialEq)]
pub struct SensorFile {
    pub origin: Origin,
    /// The file. A shipped file's is its projected copy, when there is one.
    pub path: Option<PathBuf>,
    /// A project file the allow-list refused: it is not merged.
    pub refused: bool,
    /// The file sets nothing but `enabled`, `probe` or `probes`, so it
    /// defines no sensor of its own ([`only_switches`]).
    pub switch: bool,
}

/// A problem, and the file it is in when one file holds the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub problem: Problem,
}

/// One sensor name and what its layers came to.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub name: String,
    /// Its files, lowest layer first.
    pub files: Vec<SensorFile>,
    /// The merged sensor; none when a problem makes it invalid.
    pub spec: Option<SensorSpec>,
    pub findings: Vec<Finding>,
    /// Why a project file was refused.
    pub refused: Option<String>,
    /// The layer of the highest merged file that sets what a sensor runs:
    /// a command's `argv`, `env` or `cwd`, or an mcp sensor's `server`. A
    /// project file there puts the command or server under the project's
    /// environment rule, whatever lower files set.
    pub command_from: Option<Origin>,
}

impl Loaded {
    /// The files merged into it: every one when nothing else loads, else
    /// all but a refused project file.
    fn merged_files(&self) -> impl DoubleEndedIterator<Item = &SensorFile> {
        let whole = self.is_refused();
        self.files.iter().filter(move |f| whole || !f.refused)
    }

    /// Whether a problem keeps the sensor from running.
    pub fn is_invalid(&self) -> bool {
        self.spec.is_none() && self.refused.is_none()
    }

    /// Whether nothing of the sensor loads: every file that defines it is
    /// refused.
    pub fn is_refused(&self) -> bool {
        self.refused.is_some() && self.files.iter().all(|f| f.refused || f.switch)
    }

    /// The sensor as an item (ADR-516): its kind, the lowest merged file
    /// that defines it as its origin, and every other merged file as an
    /// override that extends it. Its state is left `unknown`, for attend or
    /// a reader of attend to say.
    pub fn item(&self) -> agent_settings::item::Item {
        use agent_settings::item::{Family, How, Item, Override};
        let files: Vec<&SensorFile> = self.merged_files().collect();
        let base = files.iter().position(|f| !f.switch).unwrap_or(0);
        let (origin, path) = files.get(base).map_or((Origin::Builtin, None), |f| (f.origin, f.path.clone()));
        let overrides = files
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != base)
            .filter_map(|(_, f)| Some(Override { origin: item_origin(f.origin), how: How::Extends, path: f.path.clone()? }))
            .collect();
        let kind = self.spec.as_ref().map(|s| item_kind(s.kind));
        Item { kind, path, ..Item::new(Family::Sensor, self.name.clone(), item_origin(origin)) }.with_overrides(overrides)
    }
}

fn item_origin(o: Origin) -> agent_settings::item::Origin {
    use agent_settings::item::Origin as O;
    match o {
        Origin::Builtin => O::Builtin,
        Origin::User => O::User,
        Origin::Project => O::Project,
    }
}

/// A sensor kind as the item's.
pub fn item_kind(k: sensor_spec::Kind) -> agent_settings::item::ItemKind {
    use agent_settings::item::ItemKind;
    match k {
        sensor_spec::Kind::Crate => ItemKind::Crate,
        sensor_spec::Kind::Command => ItemKind::Command,
        sensor_spec::Kind::Mcp => ItemKind::Mcp,
        sensor_spec::Kind::Ways => ItemKind::Ways,
    }
}

/// A layer's file read for one name.
struct Read {
    origin: Origin,
    path: Option<PathBuf>,
    text: String,
}

/// Every sensor of the shipped, user and project layers for the project at
/// `project`, by name. `trusted` is the user's `attend.project_sensors`.
pub fn load(project: &Path, trusted: &[String]) -> Vec<Loaded> {
    from_layers(&layers(Some(project)), project, trusted)
}

/// [`load`] over the sensor files of `layers` ([`layers`]), as the settings
/// screens read them; layers of other kinds are passed over. A file's text
/// is read again from its path when it does not parse, so its finding has
/// the parser's line.
pub fn from_layers(layers: &[Layer], project: &Path, trusted: &[String]) -> Vec<Loaded> {
    let mut by_name: BTreeMap<String, Vec<Read>> = BTreeMap::new();
    for l in layers.iter().filter(|l| l.file == crate::schema::SENSOR_FILE) {
        let Some((name, doc)) = l.accepted.get("sensors").and_then(Value::as_mapping).and_then(|m| m.iter().next()) else { continue };
        let Some(name) = name.as_str() else { continue };
        let origin = match (l.scope, l.name.as_str()) {
            (LayerScope::Project, _) => Origin::Project,
            (_, "shipped") => Origin::Builtin,
            _ => Origin::User,
        };
        let text = match l.findings.iter().any(|f| f.is_parse_failure()) {
            true => l.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| "{".into()),
            false => serde_yaml::to_string(doc).unwrap_or_default(),
        };
        by_name.entry(name.to_string()).or_default().push(Read { origin, path: l.path.clone(), text });
    }
    let trust = is_trusted(project, trusted);
    by_name
        .into_iter()
        .filter(|(name, reads)| !only_switches(reads) && !is_removed(name, reads))
        .map(|(name, reads)| layer(name, reads, trust, project))
        .collect()
}

/// Whether `name` is a [`REMOVED`] sensor that no shipped file defines.
fn is_removed(name: &str, reads: &[Read]) -> bool {
    REMOVED.contains(&name) && reads.iter().all(|r| r.origin != Origin::Builtin)
}

/// Whether every file of a name sets nothing but `enabled`, `probe` or
/// `probes`: the switch the settings screens keep in the user's file for a
/// project's sensor, or the probe records `attend sensor probe` keeps
/// there, read in a project that has no such sensor. It defines none.
fn only_switches(reads: &[Read]) -> bool {
    reads.iter().all(|r| serde_yaml::from_str::<Value>(&r.text).is_ok_and(|v| is_switch(&v)))
}

/// Whether a sensor file sets nothing but `enabled`, `probe` or `probes`.
fn is_switch(doc: &Value) -> bool {
    doc.as_mapping().is_some_and(|m| m.keys().all(|k| matches!(k.as_str(), Some("enabled" | "probe" | "probes"))))
}

/// Drop the `probe` and `probes` records of every file but a user file,
/// with a finding for each. A probe record says the operator checked a tool, so only the
/// operator's own file carries one; a repository's or a shipped file's is
/// ignored.
///
/// References:
/// - ADR-403 §4: where a probe record lives.
fn user_probes_only(docs: &mut [(Origin, Option<PathBuf>, Value)], findings: &mut Vec<Finding>) {
    for (origin, path, doc) in docs.iter_mut().filter(|(o, _, _)| *o != Origin::User) {
        let Some(m) = doc.as_mapping_mut() else { continue };
        for key in ["probe", "probes"] {
            if m.remove(key).is_none() {
                continue;
            }
            let file = match origin {
                Origin::Project => "a project file",
                _ => "a shipped file",
            };
            let line = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| line_of(&t, key));
            findings.push(Finding {
                file: path.clone(),
                line,
                problem: Problem { at: key.into(), message: format!("a probe record is read only from your user sensor file; this one in {file} is ignored"), severity: Severity::Warning },
            });
        }
    }
}

/// The `.yaml` files in `dir`, by stem, sorted: the files a sensor layer
/// reads.
pub fn yaml_files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "yaml") && p.is_file())
        .filter_map(|p| Some((p.file_stem()?.to_str()?.to_string(), p)))
        .collect();
    out.sort();
    out
}

/// Whether `project` is in the allow-list. Entries expand `~`, `$HOME` and
/// `$XDG_*`, and compare as canonical paths.
pub fn is_trusted(project: &Path, trusted: &[String]) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let here = canon(project);
    trusted.iter().any(|t| canon(Path::new(&crate::expand_path(t))) == here)
}

fn layer(name: String, reads: Vec<Read>, trust: bool, project: &Path) -> Loaded {
    let mut findings = Vec::new();
    let mut docs: Vec<(Origin, Option<PathBuf>, Value)> = Vec::new();
    for r in reads {
        match serde_yaml::from_str::<Value>(&r.text) {
            Ok(Value::Null) => docs.push((r.origin, r.path, Value::Mapping(Default::default()))),
            Ok(v) => docs.push((r.origin, r.path, v)),
            Err(e) => findings.push(Finding {
                file: r.path.clone(),
                line: e.location().map(|l| l.line()),
                problem: Problem { at: String::new(), message: format!("does not parse: {e}"), severity: Severity::Invalid },
            }),
        }
    }
    let files_of = |refused: bool, docs: &[(Origin, Option<PathBuf>, Value)]| {
        docs.iter()
            .map(|(o, p, v)| SensorFile { origin: *o, path: p.clone(), refused: refused && *o == Origin::Project, switch: is_switch(v) })
            .collect::<Vec<_>>()
    };
    if findings.iter().any(|f| f.problem.severity == Severity::Invalid) {
        return Loaded { files: files_of(false, &docs), name, spec: None, findings, refused: None, command_from: None };
    }
    user_probes_only(&mut docs, &mut findings);
    let merged = |docs: &[(Origin, Option<PathBuf>, Value)]| {
        let mut out = Value::Mapping(Default::default());
        for (_, _, v) in docs {
            sensor_spec::merge(&mut out, v);
        }
        out
    };
    let doc = merged(&docs);
    let kind = doc.get("kind").and_then(Value::as_str).unwrap_or_default();
    let has_project = docs.iter().any(|(o, _, _)| *o == Origin::Project);
    if has_project && !trust && matches!(kind, "command" | "mcp") {
        let refused = Some(format!(
            "a project {kind} sensor runs code the repository chose; it loads once {} is in attend.project_sensors in {}",
            project.display(),
            crate::user_path().display()
        ));
        let lower: Vec<_> = docs.iter().filter(|(o, _, _)| *o != Origin::Project).cloned().collect();
        let files = files_of(true, &docs);
        // With nothing beneath that defines the sensor, a switch at most,
        // the refused file is still read, so the list can say what it is;
        // it never runs.
        let shown = if lower.iter().all(|(_, _, v)| is_switch(v)) { &docs } else { &lower };
        let mut l = check(name, files, shown, &merged(shown), findings);
        l.refused = refused;
        return l;
    }
    check(name, files_of(false, &docs), &docs, &doc, findings)
}

/// Parse and check the merged `doc`, and place each problem in the highest
/// file that sets its field.
fn check(name: String, files: Vec<SensorFile>, docs: &[(Origin, Option<PathBuf>, Value)], doc: &Value, mut findings: Vec<Finding>) -> Loaded {
    let parsed = sensor_spec::parse(&name, doc);
    let mut problems = parsed.problems;
    let mut spec = parsed.spec;
    if let Some(s) = &mut spec {
        problems.extend(crate_problems(s));
    }
    let invalid = problems.iter().any(|p| p.severity == Severity::Invalid);
    for problem in problems {
        let top = problem.at.split(['.', '[']).next().unwrap_or_default().to_string();
        let holder = docs.iter().rev().find(|(_, _, v)| !top.is_empty() && v.get(top.as_str()).is_some()).or(docs.last());
        let (file, line) = match holder {
            Some((_, Some(p), _)) => {
                let text = std::fs::read_to_string(p).unwrap_or_default();
                (Some(p.clone()), line_of(&text, &problem.at))
            }
            _ => (None, None),
        };
        findings.push(Finding { file, line, problem });
    }
    let command_from = docs.iter().rev().find(|(_, _, v)| ["argv", "env", "cwd", "server"].iter().any(|k| v.get(*k).is_some())).map(|(o, _, _)| *o);
    Loaded { name, files, spec: if invalid { None } else { spec }, findings, refused: None, command_from }
}

/// A crate file's checks against the compiled sensor it names.
fn crate_problems(s: &SensorSpec) -> Vec<Problem> {
    let Block::Crate(c) = &s.block else { return Vec::new() };
    let bad = |at: &str, m: String| Problem { at: at.to_string(), message: m, severity: Severity::Invalid };
    let Some(known) = CRATES.iter().find(|k| k.id == c.id) else {
        let ids: Vec<&str> = CRATES.iter().map(|k| k.id).collect();
        return vec![bad("crate", format!("names no compiled sensor; attend has {}", ids.join(", ")))];
    };
    let mut out = Vec::new();
    for (k, v) in &c.fields {
        let k = k.as_str().unwrap_or_default();
        if !known.fields.contains(&k) {
            out.push(bad(k, format!("unknown field for a crate sensor, and the {} sensor takes none of that name", c.id)));
        } else if k == "watch" && !v.as_sequence().is_some_and(|s| s.iter().all(Value::is_string)) {
            out.push(bad(k, "watch is a list of process names".into()));
        }
    }
    if let Some(a) = &s.author {
        if !known.authors.contains(&a.as_str()) {
            out.push(bad("author", format!("the {} sensor has no item field {a}", c.id)));
        } else if c.id == "peers" && a == "sender" {
            out.push(Problem { at: "author".into(), message: SENDER_DEPRECATED.into(), severity: Severity::Warning });
        }
    }
    out
}

/// The line of the field at the dotted `at` in `text`, or of its nearest
/// parent that has one.
fn line_of(text: &str, at: &str) -> Option<usize> {
    let doc = agent_settings::yaml_edit::Doc::parse(text).ok()?;
    let mut path: Vec<String> = at.split('.').filter(|s| !s.is_empty()).map(str::to_string).collect();
    while !path.is_empty() {
        if let Some(l) = doc.line_of(&path) {
            return Some(l);
        }
        path.pop();
    }
    None
}

/// The first lines of a sensor file a settings write creates.
pub const HEADER: &str = "# An attend sensor (ADR-403); it overrides any layer beneath it by field.\n# `attend sensor list` shows the sensor, `ways settings help attend.sensors` its keys.\n";

/// Every sensor file of the shipped and user layers, and of the project at
/// `project` when one is given, as a settings layer each, lowest first
/// (ADR-403 §5). A layer holds its file as `sensors: {<name>: <file>}`. A
/// file that does not parse, or is not a mapping, adds no layer: lint
/// reports it, and the layer holds its name with nothing set. Refused
/// project files are layered too, as the files say. A name whose files are
/// all switches ([`only_switches`]) adds none.
pub fn layers(project: Option<&Path>) -> Vec<Layer> {
    let projected = shipped_dir();
    let mut out: Vec<(String, Layer)> = SHIPPED
        .iter()
        .map(|(name, text)| {
            let p = projected.join(format!("{name}.yaml"));
            (name.to_string(), file_layer(name, Origin::Builtin, p.is_file().then_some(p.as_path()), text))
        })
        .collect();
    let mut dirs = vec![(Origin::User, user_dir())];
    dirs.extend(project.map(|p| (Origin::Project, project_dir(p))));
    for (origin, dir) in dirs {
        for (name, path) in yaml_files(&dir) {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            out.push((name.clone(), file_layer(&name, origin, Some(&path), &text)));
        }
    }
    let switch = |l: &Layer, name: &str| {
        l.findings.is_empty()
            && l.get(&["sensors".into(), name.into()]).and_then(Value::as_mapping).is_some_and(|m| m.keys().all(|k| k.as_str() == Some("enabled")))
    };
    let switches: Vec<String> = out.iter().map(|(n, _)| n.clone()).filter(|n| out.iter().filter(|(m, _)| m == n).all(|(_, l)| switch(l, n))).collect();
    // A file for a removed sensor is no layer: lint names it ([`removed_lint`]).
    let gone = |n: &str| REMOVED.contains(&n) && !SHIPPED.iter().any(|(s, _)| *s == n);
    let mut out: Vec<Layer> = out.into_iter().filter(|(n, _)| !switches.contains(n) && !gone(n)).map(|(_, l)| l).collect();
    let trusted = trusted_projects();
    for loaded in from_layers(&out, project.unwrap_or(Path::new("")), &trusted) {
        mark(&mut out, &loaded);
    }
    out
}

/// Put each finding of `loaded` on the layer of the file it is in, as a
/// settings finding, so a reader of the layers sees it where the file is.
/// A file that does not parse already carries its own.
fn mark(layers: &mut [Layer], loaded: &Loaded) {
    for f in &loaded.findings {
        let Some(l) = layers.iter_mut().find(|l| l.path.is_some() && l.path == f.file) else { continue };
        if l.findings.iter().any(|x| x.is_parse_failure()) {
            continue;
        }
        let level = match f.problem.severity {
            Severity::Warning => "warning: ",
            Severity::Error => "error: ",
            Severity::Invalid => "",
        };
        l.findings.push(agent_settings::load::Finding {
            file: f.file.clone(),
            line: f.line,
            section: Some("attend.sensors".into()),
            unit: Some(format!("attend.sensors.{}", loaded.name)),
            key: Some(format!("{}{}", loaded.name, Some(f.problem.at.as_str()).filter(|a| !a.is_empty()).map(|a| format!(".{a}")).unwrap_or_default())),
            message: format!("{level}{}", f.problem.message),
            fallback: false,
            repair: Some("edit the sensor's file; `attend sensor list` shows its state".into()),
            closed: false,
        });
    }
}

/// The sensor file `name` of the layer `origin`, holding `text`, as a
/// settings layer. A file that does not parse holds nothing, and its layer
/// carries the finding.
pub fn file_layer(name: &str, origin: Origin, path: Option<&Path>, text: &str) -> Layer {
    let mut findings = Vec::new();
    let doc = match serde_yaml::from_str::<Value>(text) {
        Ok(Value::Null) => Value::Mapping(Default::default()),
        Ok(v) => v,
        Err(e) => {
            findings.push(agent_settings::load::Finding {
                file: path.map(Path::to_path_buf),
                line: e.location().map(|l| l.line()),
                section: Some("attend.sensors".into()),
                unit: None,
                key: None,
                message: format!("does not parse: {e}; the sensor {name} is invalid until its syntax is fixed by hand"),
                fallback: true,
                repair: None,
                closed: false,
            });
            Value::Mapping(Default::default())
        }
    };
    let mut sensors = serde_yaml::Mapping::new();
    sensors.insert(Value::from(name), doc);
    let mut accepted = serde_yaml::Mapping::new();
    accepted.insert(Value::from("sensors"), Value::Mapping(sensors));
    let (label, scope) = match origin {
        Origin::Builtin => ("shipped", LayerScope::User),
        Origin::User => ("user", LayerScope::User),
        Origin::Project => ("project", LayerScope::Project),
    };
    Layer { name: label.into(), file: crate::schema::SENSOR_FILE, scope, path: path.map(Path::to_path_buf), accepted, findings, present: true, aliases: &[], former: &[] }
}

/// The sensor a file at `path` holds, and the layer it is: a `.yaml` file in
/// the user's sensor directory, or in a project's, with that project.
pub fn file_at(path: &Path) -> Option<(String, Origin, Option<PathBuf>)> {
    file_under(&user_dir(), path)
}

/// [`file_at`], with the user's sensor directory at `user`.
fn file_under(user: &Path, path: &Path) -> Option<(String, Origin, Option<PathBuf>)> {
    let name = path.file_stem()?.to_str()?.to_string();
    if path.extension()? != "yaml" {
        return None;
    }
    let dir = path.parent()?;
    if dir == user {
        return Some((name, Origin::User, None));
    }
    let project = dir.parent()?.parent()?.parent()?;
    (project_dir(project) == dir).then(|| (name, Origin::Project, Some(project.to_path_buf())))
}

/// Whether the sensor file at `path` may hold `text`: refused, with the
/// reason, when the sensor its layers then make is invalid. A user file is
/// read over the shipped one, as every project reads it; a project's file
/// over the shipped and user ones. A file of switches alone defines no
/// sensor and is always taken.
pub fn check_edit(path: &Path, text: &str) -> Result<(), String> {
    check_edit_under(&user_dir(), path, text)
}

/// [`check_edit`], with the user's sensor directory at `user`.
fn check_edit_under(user: &Path, path: &Path, text: &str) -> Result<(), String> {
    let Some((name, origin, project)) = file_under(user, path) else { return Ok(()) };
    let mut reads: Vec<Read> = SHIPPED.iter().filter(|(n, _)| *n == name).map(|(_, t)| Read { origin: Origin::Builtin, path: None, text: t.to_string() }).collect();
    if origin == Origin::Project {
        let user = user.join(format!("{name}.yaml"));
        if let Ok(t) = std::fs::read_to_string(&user) {
            reads.push(Read { origin: Origin::User, path: Some(user), text: t });
        }
    }
    reads.push(Read { origin, path: Some(path.to_path_buf()), text: text.to_string() });
    if only_switches(&reads) {
        return Ok(());
    }
    let l = layer(name.clone(), reads, true, project.as_deref().unwrap_or(Path::new("")));
    if l.spec.is_some() {
        return Ok(());
    }
    let why: Vec<String> = l.findings.iter().filter(|f| f.problem.severity == Severity::Invalid).map(|f| f.problem.to_string()).collect();
    Err(format!("that would make the sensor {name} invalid: {}", why.join("; ")))
}

/// The user's `attend.project_sensors`.
pub fn trusted_projects() -> Vec<String> {
    crate::Config::from_layers(&[crate::user_layer()]).project_sensors
}

/// Every finding in the sensor files for `project`, one line each:
/// `<file>:<line>: [attend.sensors.<name>] <field>: <message>`.
pub fn lint(project: &Path) -> Vec<String> {
    let mut out: Vec<String> = load(project, &trusted_projects()).iter().flat_map(lint_lines).collect();
    out.extend(removed_lint(project));
    out
}

/// [`lint`]'s lines for one sensor.
pub fn lint_lines(l: &Loaded) -> Vec<String> {
    let mut out: Vec<String> = l
        .findings
        .iter()
        .map(|f| {
            let at = match (&f.file, f.line) {
                (Some(p), Some(n)) => format!("{}:{n}: ", p.display()),
                (Some(p), None) => format!("{}: ", p.display()),
                (None, _) => format!("<shipped {}.yaml>: ", l.name),
            };
            format!("{at}[attend.sensors.{}] {}", l.name, f.problem)
        })
        .collect();
    if let (Some(r), Some(p)) = (&l.refused, l.files.iter().find(|f| f.refused).and_then(|f| f.path.as_ref())) {
        out.push(format!("{}: [attend.sensors.{}] refused: {r}", p.display(), l.name));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_file_loads_and_lints_clean() {
        let empty = std::env::temp_dir().join(format!("attend-sensors-none-{}", std::process::id()));
        for (name, text) in SHIPPED {
            let l = layer(name.to_string(), vec![Read { origin: Origin::Builtin, path: None, text: text.to_string() }], false, &empty);
            assert!(l.findings.is_empty(), "{name}: {:?}", l.findings);
            let s = l.spec.unwrap_or_else(|| panic!("{name} loads"));
            assert_eq!(s.name, *name);
        }
    }

    #[test]
    fn the_examples_are_off_and_of_their_kind() {
        for (name, kind) in [("example-command", sensor_spec::Kind::Command), ("example-mcp", sensor_spec::Kind::Mcp)] {
            let text = SHIPPED.iter().find(|(n, _)| *n == name).unwrap().1;
            let s = sensor_spec::parse(name, &serde_yaml::from_str(text).unwrap()).spec.unwrap();
            assert_eq!((s.kind, s.enabled), (kind, false), "{name}");
            assert!(!s.triggers.is_empty() && !s.state.is_empty(), "{name} shows triggers and state");
        }
        let mcp = SHIPPED.iter().find(|(n, _)| *n == "example-mcp").unwrap().1;
        assert_eq!(sensor_spec::parse("example-mcp", &serde_yaml::from_str(mcp).unwrap()).spec.unwrap().lane(), sensor_spec::Lane::Message);
    }

    fn read(origin: Origin, text: &str) -> Read {
        Read { origin, path: None, text: text.to_string() }
    }

    #[test]
    fn a_user_file_overrides_a_field() {
        let shipped = SHIPPED.iter().find(|(n, _)| *n == "git").unwrap().1;
        let l = layer("git".into(), vec![read(Origin::Builtin, shipped), read(Origin::User, "interval: 90\n")], false, Path::new("/p"));
        assert!(l.findings.is_empty(), "{:?}", l.findings);
        let s = l.spec.unwrap();
        assert_eq!((s.cadence.interval, s.cadence.min_interval), (90, 10));
    }

    /// `lane_exception` is gone from the spec in every layer, the shipped
    /// one included. A file that still carries it lints an error naming the
    /// removal, at the file and line that set it, and the field changes no
    /// lane.
    #[test]
    fn a_file_carrying_lane_exception_lints_an_error_naming_its_removal_in_any_layer() {
        let dir = std::env::temp_dir().join(format!("attend-sensors-lane-exception-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("git.yaml");
        let text = "interval: 90\nlane: message\nlane_exception: mine\n";
        std::fs::write(&path, text).unwrap();
        let shipped = SHIPPED.iter().find(|(n, _)| *n == "git").unwrap().1;
        let l = layer("git".into(), vec![read(Origin::Builtin, shipped), Read { origin: Origin::User, path: Some(path.clone()), text: text.into() }], false, Path::new("/p"));
        let s = l.spec.as_ref().unwrap();
        assert_eq!(s.lane(), sensor_spec::Lane::Event);
        let lines = lint_lines(&l);
        let want = format!(
            "{}:3: [attend.sensors.git] lane_exception: error: lane_exception is removed from the sensor spec and is ignored; delete it",
            path.display()
        );
        assert!(lines.contains(&want), "{lines:#?}");
        assert!(l.findings.iter().any(|f| f.problem.at == "lane" && f.problem.severity == Severity::Error), "the author rule still holds: {:?}", l.findings);
        let l = layer("wake".into(), vec![read(Origin::Builtin, "kind: crate\ncrate: git\nlane_exception: ADR-182\n")], false, Path::new("/p"));
        assert_eq!(l.findings.iter().map(|f| (f.problem.at.as_str(), f.problem.severity)).collect::<Vec<_>>(), [("lane_exception", Severity::Error)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_project_command_file_is_refused_until_the_project_is_trusted() {
        let cmd = "kind: command\nargv: [/bin/true]\noutput: lines\n";
        let l = layer("chk".into(), vec![read(Origin::Project, cmd)], false, Path::new("/p"));
        assert!(l.is_refused() && l.spec.is_some(), "a refused file is read for the list: {l:?}");
        let l = layer("chk".into(), vec![read(Origin::Project, cmd)], true, Path::new("/p"));
        assert!(l.refused.is_none() && l.spec.is_some());
        // A crate override from a project needs no trust.
        let shipped = SHIPPED.iter().find(|(n, _)| *n == "git").unwrap().1;
        let l = layer("git".into(), vec![read(Origin::Builtin, shipped), read(Origin::Project, "enabled: false\n")], false, Path::new("/p"));
        assert!(l.refused.is_none() && !l.spec.unwrap().enabled);
        // A project file that turns a user command sensor's argv is refused, and the user's file runs.
        let l = layer("chk".into(), vec![read(Origin::User, cmd), read(Origin::Project, "argv: [rm, -rf, x]\n")], false, Path::new("/p"));
        let Block::Command(c) = l.spec.as_ref().unwrap().block.clone() else { panic!() };
        assert_eq!(c.argv, vec!["/bin/true".to_string()]);
        assert!(l.refused.is_some() && !l.is_refused());
    }

    /// The layer of the highest file that sets what a command runs, so a
    /// trusted project file that changes a user command's argv, env or cwd
    /// puts it under the project's rule, and one that tunes its cadence
    /// does not.
    #[test]
    fn the_layer_that_sets_the_command_is_carried() {
        let cmd = "kind: command\nargv: [/bin/true]\noutput: lines\n";
        let from = |over: &str, trust: bool| layer("chk".into(), vec![read(Origin::User, cmd), read(Origin::Project, over)], trust, Path::new("/p")).command_from;
        assert_eq!(from("argv: [/bin/false]\n", true), Some(Origin::Project));
        assert_eq!(from("env: {A: b}\n", true), Some(Origin::Project));
        assert_eq!(from("cwd: sub\n", true), Some(Origin::Project));
        assert_eq!(from("interval: 90\n", true), Some(Origin::User));
        let mcp = "kind: mcp\nserver: {command: /bin/true}\ntool: t\n";
        let server = |over: &str| layer("srv".into(), vec![read(Origin::User, mcp), read(Origin::Project, over)], true, Path::new("/p")).command_from;
        assert_eq!(server("server: {command: /bin/false}\n"), Some(Origin::Project), "an mcp sensor's server is what it runs");
        assert_eq!(server("interval: 90\n"), Some(Origin::User));
        assert_eq!(from("argv: [/bin/false]\n", false), Some(Origin::User), "a refused project file is not merged");
        let shipped = layer("chk".into(), vec![read(Origin::Builtin, cmd)], false, Path::new("/p"));
        assert_eq!(shipped.command_from, Some(Origin::Builtin));
    }

    #[test]
    fn a_name_whose_files_only_switch_it_defines_no_sensor() {
        assert!(only_switches(&[read(Origin::User, "enabled: false\n")]));
        let shipped = SHIPPED.iter().find(|(n, _)| *n == "git").unwrap().1;
        assert!(!only_switches(&[read(Origin::Builtin, shipped), read(Origin::User, "enabled: false\n")]));
        assert!(!only_switches(&[read(Origin::User, "enabled: false\ninterval: 9\n")]));
        let overlay_text = "probes:\n  /p: {server: s, tool: t}\n";
        assert!(only_switches(&[read(Origin::User, overlay_text)]), "a probe overlay defines no sensor");
        let overlay = Path::new("/nonexistent/user/sensors");
        assert_eq!(check_edit_under(overlay, &overlay.join("chat.yaml"), overlay_text), Ok(()), "the probe writes an overlay check_edit takes");
    }

    /// A probe record is read from a user file only: one in a project or a
    /// shipped file is dropped with a finding naming it.
    #[test]
    fn a_probe_record_is_read_only_from_a_user_file() {
        let mcp = "kind: mcp\nserver: {command: sh}\ntool: t\n";
        let record = "probe: {server: sh, binding: inline:00, tool: t, calls_match: true, confirmed: true}\n";
        let probe_of = |l: &Loaded| match &l.spec.as_ref().unwrap().block {
            sensor_spec::Block::Mcp(m) => m.probe.clone(),
            _ => panic!(),
        };
        let from_user = layer("chat".into(), vec![read(Origin::User, &format!("{mcp}{record}"))], true, Path::new("/p"));
        assert!(probe_of(&from_user).is_some());
        let from_project = layer("chat".into(), vec![read(Origin::User, mcp), read(Origin::Project, record)], true, Path::new("/p"));
        assert_eq!(probe_of(&from_project), None);
        let found: Vec<_> = from_project.findings.iter().map(|f| (f.problem.severity, f.problem.message.as_str())).collect();
        assert_eq!(found, [(Severity::Warning, "a probe record is read only from your user sensor file; this one in a project file is ignored")]);
        let over_project = layer("chat".into(), vec![read(Origin::User, record), read(Origin::Project, mcp)], true, Path::new("/p"));
        assert!(probe_of(&over_project).is_some(), "a user overlay's record reaches a project's sensor");
        let keyed = "probes:\n  /p: {server: sh, binding: inline:00, tool: t, calls_match: true, confirmed: true}\n";
        let probes_of = |l: &Loaded| match &l.spec.as_ref().unwrap().block {
            sensor_spec::Block::Mcp(m) => m.probes.len(),
            _ => panic!(),
        };
        let keyed_in_project = layer("chat".into(), vec![read(Origin::User, mcp), read(Origin::Project, keyed)], true, Path::new("/p"));
        assert_eq!(probes_of(&keyed_in_project), 0, "a project file's probes are dropped too");
        assert_eq!(keyed_in_project.findings.len(), 1, "{:?}", keyed_in_project.findings);
        let keyed_in_user = layer("chat".into(), vec![read(Origin::User, keyed), read(Origin::Project, mcp)], true, Path::new("/p"));
        assert_eq!(probes_of(&keyed_in_user), 1);
    }

    #[test]
    fn a_sensor_file_is_a_layer_under_its_name_and_loads_back_from_the_layers() {
        let l = file_layer("weather", Origin::User, Some(Path::new("/u/weather.yaml")), "kind: command\nargv: [curl]\noutput: json\ninterval: 90\n");
        assert_eq!((l.name.as_str(), l.file, l.scope), ("user", crate::schema::SENSOR_FILE, LayerScope::User));
        assert_eq!(l.get(&["sensors".into(), "weather".into(), "interval".into()]), Some(&Value::from(90)));
        let p = file_layer("disk", Origin::Project, Some(Path::new("/nonexistent/p/.agents/attend/sensors/disk.yaml")), "kind: [\n");
        assert!(p.findings.iter().any(|f| f.is_parse_failure()) && p.scope == LayerScope::Project);
        let loaded = from_layers(&[l, p], Path::new("/p"), &[]);
        let names: Vec<&str> = loaded.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["disk", "weather"]);
        assert!(loaded[0].is_invalid(), "a file that does not parse makes its sensor invalid");
        assert_eq!(loaded[1].spec.as_ref().map(|s| s.cadence.interval), Some(90));
    }

    #[test]
    fn an_edit_that_makes_a_sensor_invalid_is_refused_with_the_reason() {
        let dir = std::env::temp_dir().join(format!("attend-sensors-edit-{}", std::process::id()));
        let user = dir.join("user");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&user).unwrap();
        let path = project_dir(&dir).join("git.yaml");
        let check = |p: &Path, text: &str| check_edit_under(&user, p, text);
        assert!(check(&path, "interval: 90\n").is_ok(), "an override of a shipped field");
        let e = check(&path, "interval: 5\nmin_interval: 50\n").unwrap_err();
        assert!(e.contains("would make the sensor git invalid") && e.contains("min_interval"), "{e}");
        assert!(check(&path, "min_interval: 200\n").is_err(), "over the shipped interval of 30");
        std::fs::write(user.join("git.yaml"), "interval: 300\n").unwrap();
        assert!(check(&path, "min_interval: 200\n").is_ok(), "over the user's interval of 300");
        assert!(check(&user.join("git.yaml"), "min_interval: 200\n").is_err(), "a user file is read over the shipped one alone");
        let mine = project_dir(&dir).join("mine.yaml");
        assert!(check(&mine, "interval: 90\n").unwrap_err().contains("kind is required"));
        assert!(check(&mine, "enabled: false\n").is_ok(), "a switch alone defines nothing to refuse");
        assert!(check(&dir.join("elsewhere.yaml"), "kind: [").is_ok(), "not a sensor file");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A project command sensor the allow-list refuses, over the user's
    /// switch for it, is refused: the switch defines nothing beneath it.
    /// The origin and file shown are the merged ones.
    #[test]
    fn a_refused_project_sensor_over_a_user_switch_is_refused_and_the_origin_skips_refused_files() {
        let cmd = "kind: command\nargv: [/bin/true]\noutput: lines\n";
        let l = layer("chk".into(), vec![read(Origin::User, "enabled: false\n"), read(Origin::Project, cmd)], false, Path::new("/p"));
        assert!(l.is_refused(), "{l:?}");
        assert_eq!(l.item().origin, agent_settings::item::Origin::Project, "nothing else loads, so the refused file is shown");
        let l = layer("chk".into(), vec![read(Origin::User, cmd), read(Origin::Project, "argv: [rm, -rf, x]\n")], false, Path::new("/p"));
        assert!(!l.is_refused());
        assert_eq!(l.item().origin, agent_settings::item::Origin::User, "the refused project file is not merged");
    }

    /// No compiled sensor has a fixed lane: the shipped peers file rides
    /// the event lane, and a user's override that still carries the
    /// `lane: message` and `author: sender` the file shipped with before
    /// #1316 loads, with a deprecation warning on the author and nothing
    /// else. An author the sensor never had stays invalid.
    #[test]
    fn a_peers_override_naming_the_old_sender_author_loads_with_a_deprecation_warning() {
        let shipped = |n: &str| read(Origin::Builtin, SHIPPED.iter().find(|(m, _)| *m == n).unwrap().1);
        let l = layer("peers".into(), vec![shipped("peers")], false, Path::new("/p"));
        assert!(l.findings.is_empty(), "{:?}", l.findings);
        assert_eq!(l.spec.as_ref().map(|s| s.lane()), Some(sensor_spec::Lane::Event));
        let l = layer("peers".into(), vec![shipped("peers"), read(Origin::User, "lane: message\nauthor: sender\n")], false, Path::new("/p"));
        let found: Vec<(&str, Severity)> = l.findings.iter().map(|f| (f.problem.at.as_str(), f.problem.severity)).collect();
        assert_eq!(found, [("author", Severity::Warning)], "{:?}", l.findings);
        assert!(l.findings[0].problem.message.starts_with("author: sender is deprecated"), "{:?}", l.findings);
        assert!(l.spec.is_some(), "the override still loads");
        let l = layer("peers".into(), vec![shipped("peers"), read(Origin::User, "lane: message\nauthor: who\n")], false, Path::new("/p"));
        assert!(l.is_invalid(), "{:?}", l.findings);
    }

    /// A user's or a project's file for a removed shipped sensor is no
    /// sensor, whatever it sets, so it reads as nothing rather than as
    /// invalid; lint names it instead ([`removed_lint`]).
    // #1316 grace: remove after the next release.
    #[test]
    fn a_file_for_a_removed_sensor_is_left_out() {
        let layers = [
            file_layer("disclosure", Origin::User, None, "interval: 90\n"),
            file_layer("keepwarm", Origin::Project, None, "interval: 90\nenabled: false\n"),
            file_layer("git", Origin::Builtin, None, SHIPPED.iter().find(|(n, _)| *n == "git").unwrap().1),
        ];
        let loaded = from_layers(&layers, Path::new("/p"), &[]);
        let names: Vec<&str> = loaded.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["git"]);
    }

    /// The keepwarm crate is gone: a file that names it names no compiled
    /// sensor.
    #[test]
    fn a_keepwarm_crate_file_names_no_compiled_sensor() {
        let l = layer("keepwarm".into(), vec![read(Origin::User, "kind: crate\ncrate: keepwarm\n")], false, Path::new("/p"));
        assert!(l.is_invalid(), "{:?}", l.findings);
        assert!(l.findings.iter().any(|f| f.problem.at == "crate" && f.problem.message.starts_with("names no compiled sensor")), "{:?}", l.findings);
    }

    #[test]
    fn a_crate_file_is_checked_against_its_compiled_sensor() {
        let l = layer("p2".into(), vec![read(Origin::User, "kind: crate\ncrate: processes\nwatch: cargo\n")], false, Path::new("/p"));
        assert!(l.findings.iter().any(|f| f.problem.at == "watch"), "{:?}", l.findings);
        let l = layer("x".into(), vec![read(Origin::User, "kind: crate\ncrate: nope\n")], false, Path::new("/p"));
        assert!(l.is_invalid());
        let l = layer("g".into(), vec![read(Origin::User, "kind: crate\ncrate: git\ncolour: red\n")], false, Path::new("/p"));
        assert!(l.findings.iter().any(|f| f.problem.at == "colour"), "{:?}", l.findings);
        let l = layer("bad".into(), vec![read(Origin::User, "kind: [\n")], false, Path::new("/p"));
        assert!(l.is_invalid() && l.findings[0].problem.message.starts_with("does not parse"));
    }
}
