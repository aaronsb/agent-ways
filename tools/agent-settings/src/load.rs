// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Per-section checking and layered loading (ADR-503 §3-5).
//!
//! A file is parsed once. Each top-level key belongs to a section, and the
//! section is the fallback unit, except in a per-entry section, where each
//! entry of its mapping or item of its list is. A unit any of whose values
//! fails the schema is dropped from that file's layer, so its keys resolve
//! from the layers beneath, which end at canonical. Every other unit loads as
//! written. A diagnostic names the file, line and section, and is built only
//! when something fails. A top-level key no section owns is reported and
//! changes nothing else.
//!
//! Switches that turn something off fail closed (the ADR-503 addendum): a key
//! with a fail-closed reading takes it when its unit fails. A file that does
//! not parse fails closed as a whole: it sets nothing, and every switch in
//! its scope reads off ([`closed_file`]).

use crate::schema::{Former, KeySpec, LayerScope, Schema, SectionSpec};
use crate::yaml_edit::{self, Doc};
use serde_yaml::{Mapping, Value};
use std::path::{Path, PathBuf};

/// One problem in one file. `fallback` is set when it dropped a unit (a
/// section, or one entry of a per-entry section) from the file's layer, or,
/// with no unit, when the whole file did not parse.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub file: Option<PathBuf>,
    pub line: Option<usize>,
    pub section: Option<String>,
    /// The unit that fell back: the section, `<section>.<entry>`, or
    /// `<section>[<index>]`.
    pub unit: Option<String>,
    pub key: Option<String>,
    pub message: String,
    pub fallback: bool,
    /// The command that repairs the section when `fix` cannot.
    pub repair: Option<String>,
    /// An entry's name the section refuses: the section failed closed in
    /// this file, every switch it holds reads off, and only a hand edit of
    /// the name repairs it (`fix` refuses).
    pub closed: bool,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let file = self.file.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "<input>".into());
        write!(f, "{file}")?;
        if let Some(l) = self.line {
            write!(f, ":{l}")?;
        }
        write!(f, ":")?;
        if let Some(s) = &self.section {
            write!(f, " [{s}]")?;
        }
        if let Some(k) = &self.key {
            write!(f, " {k}")?;
        }
        if self.section.is_some() || self.key.is_some() {
            write!(f, ":")?;
        }
        write!(f, " {}", self.message)
    }
}

impl Finding {
    /// Whether the whole file failed to parse.
    pub fn is_parse_failure(&self) -> bool {
        self.fallback && self.unit.is_none()
    }

    /// The one-line stderr form: the finding, what it dropped, and the repair.
    pub fn diagnostic(&self, tool: &str) -> String {
        let fix = |s: &str| match &self.repair {
            Some(r) => format!("{r} repairs it"),
            None => format!("`ways settings fix {s}` repairs it"),
        };
        match (&self.section, &self.unit, self.fallback) {
            (Some(s), _, true) if self.closed => format!(
                "[{tool}] settings: {self}; a name that names nothing closes section {s} in this file: every \
                 switch it holds reads off, and nothing else in it is read, until the name is edited by hand \
                 (`ways settings fix` cannot repair a name)"
            ),
            (Some(s), Some(u), true) if u != s => format!(
                "[{tool}] settings: {self}; entry {u} is ignored, so it resolves from the layers beneath \
                 (a switch whose own value is bad reads off). `ways settings lint` lists the findings, {}",
                fix(s)
            ),
            (Some(s), _, true) => format!(
                "[{tool}] settings: {self}; section {s} is ignored in this file, so its keys resolve from the \
                 layers beneath, ending at canonical (a switch whose own value is bad reads off). \
                 `ways settings lint` lists the findings, {}",
                fix(s)
            ),
            // A value that loads but names nothing in its list.
            (_, _, false) if self.repair.is_some() => format!("[{tool}] settings: {self}{}", self.lint_note()),
            _ => format!("[{tool}] settings: {self}"),
        }
    }

    /// What `lint` adds after the finding: the repair of a value that
    /// loads, which `fix` does not touch. Empty for every other finding.
    pub fn lint_note(&self) -> String {
        match (&self.repair, self.fallback) {
            (Some(r), false) => format!("; it loads as written, and {r} repairs it"),
            _ => String::new(),
        }
    }
}

/// A check failure: the section and unit it dropped, and the key path and
/// message of the value that failed.
#[derive(Debug, Clone)]
struct Failure {
    section: Option<&'static str>,
    repair: Option<&'static str>,
    unit: Option<String>,
    path: Vec<String>,
    message: String,
    /// A refused entry name, which closes its section.
    closed: bool,
    /// The file holds the option twice, and this value is not the one read.
    twice: bool,
}

/// The outcome of checking one parsed file.
#[derive(Debug, Clone, Default)]
pub struct Checked {
    /// The top-level keys of every unit that passed, plus the fail-closed
    /// readings of the switches in units that failed.
    pub accepted: Mapping,
    /// Units that fell back: section names, `<section>.<entry>`, or
    /// `<section>[<index>]`.
    pub failed: Vec<String>,
    failures: Vec<Failure>,
}

impl Checked {
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }

    /// The key paths that failed, with their section's name; for `fix`.
    pub fn failing(&self) -> Vec<(Option<&'static str>, Vec<String>)> {
        self.failures.iter().filter(|f| !f.twice).map(|f| (f.section, f.path.clone())).collect()
    }

    /// Whether an entry's name was refused, closing its section: a finding
    /// only a hand edit repairs.
    pub fn has_refused_name(&self) -> bool {
        self.failures.iter().any(|f| f.closed)
    }

    /// The findings, with line numbers looked up in `text`.
    pub fn findings(&self, schema_name: Option<&str>, file: Option<&Path>, text: &str) -> Vec<Finding> {
        let doc = Doc::parse(text).ok();
        self.failures
            .iter()
            .map(|f| {
                let mut message = f.message.clone();
                if f.section.is_none() {
                    if let Some(n) = schema_name {
                        message = format!("{message} ({n})");
                    }
                }
                Finding {
                    file: file.map(Path::to_path_buf),
                    line: doc.as_ref().and_then(|d| d.line_of(&f.path)),
                    section: f.section.map(str::to_string),
                    unit: f.unit.clone(),
                    key: (!f.path.is_empty()).then(|| f.path.join(".")),
                    message,
                    fallback: f.unit.as_ref().is_some_and(|u| self.failed.contains(u)),
                    // A key in a file that may not hold it is removed by fix,
                    // whatever command owns it elsewhere. A refused name is
                    // repaired by hand only.
                    repair: match f.closed {
                        true => Some("editing the name by hand".to_string()),
                        false if f.twice => f.repair.map(|k| format!("`ways settings set {k} <value>`, which leaves the one,")),
                        false => f.repair.filter(|_| !f.message.ends_with(" file only")).map(str::to_string),
                    },
                    closed: f.closed,
                }
            })
            .collect()
    }

    fn fail(&mut self, section: &SectionSpec, unit: String, errs: Vec<(Vec<String>, String)>) {
        if !self.failed.contains(&unit) {
            self.failed.push(unit.clone());
        }
        self.failures.extend(errs.into_iter().map(|(path, message)| Failure {
            section: Some(section.name),
            repair: section.repair,
            unit: Some(unit.clone()),
            path,
            message,
            closed: false,
            twice: false,
        }));
    }
}

/// Parse a settings file's text. A parse failure is one finding on the line
/// the parser names; the whole file then fails closed ([`closed_file`]).
pub fn parse_text(text: &str, file: Option<&Path>) -> Result<Value, Box<Finding>> {
    // One leading byte-order mark is not content. Stripped here, a valid file
    // parses, and a broken one reports its real cause and line rather than
    // the parser's "more than one document".
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    yaml_edit::parse(text).map_err(|e| {
        let (line, message) = match e {
            yaml_edit::EditError::Parse { line, message } => (line, format!("does not parse: {message}")),
            other => (None, other.to_string()),
        };
        Box::new(Finding {
            file: file.map(Path::to_path_buf),
            line,
            section: None,
            unit: None,
            key: None,
            message: format!(
                "{message}; the whole file fails closed until its syntax is fixed by hand: it sets nothing, \
                 and every switch in its scope is off"
            ),
            fallback: true,
            repair: None,
            closed: false,
        })
    })
}

/// The specs a schema checks in one file kind, and the former names a file
/// of that kind may hold them under.
struct Keys<'a> {
    specs: Vec<&'a KeySpec>,
    former: &'a [Former],
}

impl<'a> Keys<'a> {
    fn of(schema: &'a Schema, file: &str) -> Keys<'a> {
        Keys {
            specs: schema.keys.iter().filter(|k| k.file == file && k.computed.is_none()).collect(),
            former: schema.file(file).map(|f| f.former).unwrap_or(&[]),
        }
    }

    /// The key a value at `path` is held to: the one `path` names as a
    /// former name, else the one stored there or once stored there.
    fn at(&self, path: &[String]) -> Option<&'a KeySpec> {
        let find = |p: &[String]| self.specs.iter().copied().find(|k| k.match_path(p).is_some() || k.is_was_path(p));
        Former::core_of(self.former, path).and_then(|c| find(&c)).or_else(|| find(path))
    }

    /// Whether a key is stored below `path`.
    fn below(&self, path: &[String]) -> bool {
        let below = |kp: &[&str], path: &[String]| kp.len() > path.len() && kp.iter().zip(path.iter()).all(|(p, s)| *p == "*" || p == s);
        let core = Former::core_of(self.former, path);
        self.specs.iter().any(|k| below(k.path, path) || k.was.is_some_and(|w| below(w, path)) || core.as_ref().is_some_and(|c| below(k.path, c)))
            || self.former.iter().any(|f| below(f.path, path))
    }
}

/// The fail-closed reading of the raw value at `path`, if its key has one.
/// A mapping no key names is a unit with keys inside it: it keeps the closed
/// reading of each switch in it, so a bad value beside a switch never
/// switches it back on.
fn closed(keys: &Keys, scope: LayerScope, path: &[String], raw: &Value) -> Option<Value> {
    if let Some(k) = keys.at(path) {
        if !scope.admits(k.scope) {
            return None;
        }
        return (k.fail_closed?)(raw);
    }
    let mut out = Mapping::new();
    for (ck, cv) in raw.as_mapping()? {
        let Some(s) = ck.as_str() else { continue };
        let mut at = path.to_vec();
        at.push(s.to_string());
        if let Some(c) = closed(keys, scope, &at, cv) {
            out.insert(ck.clone(), c);
        }
    }
    (!out.is_empty()).then_some(Value::Mapping(out))
}

/// Check a parsed file of kind `file` at `scope` against `schema`. With
/// `only`, the sections not named are skipped: not checked and not loaded.
/// A top-level key no section owns is reported either way.
pub fn check(schema: &Schema, file: &str, scope: LayerScope, doc: &Value, only: Option<&[&str]>) -> Checked {
    trace_sections(schema, file, only);
    let mut out = Checked::default();
    let aliases = schema.file(file).map(|f| f.aliases).unwrap_or(&[]);
    let raw = doc;
    let read_as = |p: &[String]| aliases.iter().find_map(|a| a.old_form(p)).unwrap_or_else(|| p.to_vec());
    let folded;
    let doc = if aliases.is_empty() {
        doc
    } else {
        folded = fold_aliases(aliases, doc);
        &folded
    };
    let Some(root) = doc.as_mapping() else { return out };
    let keys = Keys::of(schema, file);
    let retired = schema.file(file).map(|f| f.retired).unwrap_or(&[]);
    let mut closed_tops: Vec<(Value, Value)> = Vec::new();
    for (k, v) in root {
        let Some(top) = k.as_str() else {
            out.failures.push(Failure {
                section: None,
                repair: None,
                unit: None,
                path: vec![crate::schema::show(k)],
                message: "a top-level key is not text; it is ignored".to_string(),
                closed: false,
                twice: false,
            });
            continue;
        };
        let Some(sec) = schema.section_of_top(file, top) else {
            let explained = match (retired.iter().any(|(r, _)| *r == top), schema.file(file).and_then(|f| f.explain)) {
                (true, Some(explain)) => explain(top, v, scope),
                _ => Vec::new(),
            };
            if !explained.is_empty() {
                for (path, message) in explained {
                    out.failures.push(Failure { section: None, repair: None, unit: None, path, message, closed: false, twice: false });
                }
                continue;
            }
            let message = match retired.iter().find(|(r, _)| *r == top) {
                Some((_, m)) => (*m).to_string(),
                None => "unknown key; it is ignored".to_string(),
            };
            out.failures.push(Failure { section: None, repair: None, unit: None, path: vec![top.to_string()], message, closed: false, twice: false });
            continue;
        };
        if only.is_some_and(|o| !o.contains(&sec.name)) {
            continue;
        }
        let v = &strip_retired(retired, sec, top, v, &mut out);
        let mut accepted = v.clone();
        match (sec.per_entry, v) {
            (true, Value::Mapping(m)) => {
                let kept = accepted.as_mapping_mut().expect("a mapping");
                // Names the section accepted, and the units with a name it refused.
                let mut names: Vec<String> = Vec::new();
                let mut refused: Vec<String> = Vec::new();
                for (ek, ev) in m {
                    let mut errs = Vec::new();
                    let entry = match ek.as_str() {
                        Some(e) => e.to_string(),
                        None => {
                            let e = crate::schema::show(ek);
                            errs.push((vec![top.to_string(), e.clone()], "a key is not text".to_string()));
                            e
                        }
                    };
                    let path = vec![top.to_string(), entry.clone()];
                    // A name the section refuses drops its entry whole: it
                    // names nothing, so no switch in it is kept either.
                    let named = match (errs.is_empty(), sec.entry) {
                        (true, Some(c)) => c(&entry).map_err(|m| errs.push((path.clone(), m))).is_ok(),
                        (named, _) => named,
                    };
                    match named {
                        true => names.push(entry.clone()),
                        false if ek.is_string() => refused.push(format!("{}.{entry}", sec.name)),
                        false => {}
                    }
                    // Each of the section's units below an entry is checked on
                    // its own: a bad one falls back alone, and a good one
                    // stays when the rest of the entry falls back.
                    let (rest, units) = split_units(sec.units, ev);
                    let mut good: Vec<(Vec<String>, Value)> = Vec::new();
                    let mut unit_failed = false;
                    if errs.is_empty() {
                        check_tree(&keys, scope, &mut path.clone(), &rest, &mut errs);
                        for (at, v) in units {
                            let full: Vec<String> = path.iter().chain(&at).cloned().collect();
                            let mut unit_errs = Vec::new();
                            check_tree(&keys, scope, &mut full.clone(), &v, &mut unit_errs);
                            if unit_errs.is_empty() {
                                good.push((at, v));
                                continue;
                            }
                            unit_failed = true;
                            out.fail(sec, format!("{}.{entry}.{}", sec.name, at.join(".")), unit_errs);
                            if let Some(c) = closed(&keys, scope, &full, &v) {
                                good.push((at, c));
                            }
                        }
                    }
                    let entry_failed = !errs.is_empty();
                    if entry_failed {
                        out.fail(sec, format!("{}.{entry}", sec.name), errs);
                    }
                    if entry_failed || unit_failed {
                        let mut v = match (named, entry_failed) {
                            (false, _) => None,
                            (true, true) => closed(&keys, scope, &path, &rest),
                            (true, false) => Some(rest),
                        };
                        for (at, u) in good.into_iter().filter(|_| named) {
                            if let Some(m) = v.get_or_insert_with(|| Value::Mapping(Mapping::new())).as_mapping_mut() {
                                set_in(m, &at, u);
                            }
                        }
                        match v {
                            Some(v) => kept.insert(ek.clone(), v),
                            None => kept.remove(ek),
                        };
                    }
                }
                // A refused name fails the section closed in this file (the
                // operator's decision in #733, under the ADR-503 addendum's
                // whole-file rule): it may be an off-switch the schema cannot
                // read, so every switch the section holds reads off, for each
                // name it declares and each name this file gives, and nothing
                // the file says in it is read.
                if !refused.is_empty() {
                    for f in out.failures.iter_mut().filter(|f| f.unit.as_ref().is_some_and(|u| refused.contains(u))) {
                        f.closed = true;
                    }
                    if !out.failed.iter().any(|u| u == sec.name) {
                        out.failed.push(sec.name.to_string());
                    }
                    closed_tops.push((k.clone(), Value::Mapping(closed_entries(&keys, scope, sec, &names))));
                }
            }
            (true, Value::Sequence(items)) => {
                let path = vec![top.to_string()];
                let mut kept = Vec::new();
                for (i, item) in items.iter().enumerate() {
                    let mut errs = Vec::new();
                    check_tree(&keys, scope, &mut path.clone(), &Value::Sequence(vec![item.clone()]), &mut errs);
                    if errs.is_empty() {
                        kept.push(item.clone());
                        continue;
                    }
                    out.fail(sec, format!("{}[{i}]", sec.name), errs);
                    if let Some(Value::Sequence(c)) = closed(&keys, scope, &path, &Value::Sequence(vec![item.clone()])) {
                        kept.extend(c);
                    }
                }
                accepted = Value::Sequence(kept);
            }
            _ => {
                let mut errs = Vec::new();
                check_tree(&keys, scope, &mut vec![top.to_string()], v, &mut errs);
                if !errs.is_empty() {
                    out.fail(sec, sec.name.to_string(), errs);
                    if let Some(c) = closed(&keys, scope, &[top.to_string()], v) {
                        closed_tops.push((k.clone(), c));
                    }
                }
            }
        }
        out.accepted.insert(k.clone(), accepted);
    }
    // A whole-section failure drops every top-level key the section owns;
    // a switch among them keeps its fail-closed reading.
    let failed = out.failed.clone();
    out.accepted.retain(|k, _| {
        k.as_str().and_then(|t| schema.section_of_top(file, t)).is_none_or(|sec| !failed.iter().any(|u| u == sec.name))
    });
    for (k, c) in closed_tops {
        out.accepted.insert(k, c);
    }
    disagreements(&keys, raw, only, read_as, &mut out);
    out
}

/// Report each value of `raw` under a former name of a core option that no
/// agent reads there and that differs from the value read instead: the file
/// holds the option twice, and the higher name alone counts, also where its
/// section failed and neither value is read. The finding itself drops
/// nothing. `read_as` is the path the check accepted a path's value at.
///
/// References:
/// - ADR-521 item 1: former names are read as their core names.
fn disagreements(keys: &Keys, raw: &Value, only: Option<&[&str]>, read_as: impl Fn(&[String]) -> Vec<String>, out: &mut Checked) {
    if keys.former.is_empty() {
        return;
    }
    for k in keys.specs.iter().filter(|k| !k.is_pattern() && only.is_none_or(|o| o.contains(&k.section))) {
        let core: Vec<String> = k.path.iter().map(|s| s.to_string()).collect();
        let held: Vec<(&Former, Vec<String>, &Value)> = keys
            .former
            .iter()
            .filter_map(|f| f.former_form(&core).map(|p| (f, p)))
            .filter_map(|(f, p)| yaml_edit::value_at(raw, &p).map(|v| (f, p, v)))
            .collect();
        let core_value = yaml_edit::value_at(raw, &core);
        for (i, (f, p, v)) in held.iter().enumerate() {
            // The names above this one that every reader of this one reads.
            let read = core_value.map(|cv| (&core, cv)).or_else(|| {
                held[..i].iter().find(|(above, _, _)| above.agent == f.agent).map(|(_, ap, av)| (ap, *av))
            });
            let Some((by, value)) = read.filter(|(_, value)| value != v) else { continue };
            let is_read = yaml_edit::value_at(&Value::Mapping(out.accepted.clone()), &read_as(by)) == Some(value);
            let which = match is_read {
                true => ", which is the one read",
                false => "; neither is read, since its section falls back in this file",
            };
            out.failures.push(Failure {
                section: Some(k.section),
                repair: is_read.then_some(k.name),
                unit: None,
                path: p.clone(),
                message: format!("is {}, and {} in the same file is {}{which}", crate::schema::show(v), by.join("."), crate::schema::show(value)),
                closed: false,
                twice: true,
            });
        }
    }
}

/// The options `doc` sets by their core names, each at its core path, and at
/// the path its name before a rename folds to ([`KeySpec::was`]).
fn core_set(schema: &Schema, file: &str, table: &[Former], doc: &Value) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for k in schema.keys.iter().filter(|k| k.file == file && !k.is_pattern()) {
        let core: Vec<String> = k.path.iter().map(|s| s.to_string()).collect();
        if table.iter().any(|f| f.former_form(&core).is_some()) && yaml_edit::value_at(doc, &core).is_some() {
            out.extend(k.was_path().and_then(|w| Former::core_of(table, &w)));
            out.push(core);
        }
    }
    out
}

/// `doc` with each alias's subtree folded into the subtree it is read as:
/// the leaves under `path` laid over those under `reads_as`, so where both
/// set a leaf the one under `path` wins, and `path` then removed, with any
/// mapping it leaves empty. A value under `path` that is not a mapping
/// replaces the one under `reads_as` whole.
///
/// References:
/// - ADR-520 item 4: the new key wins when both are set.
pub fn fold_aliases(aliases: &[crate::schema::Alias], doc: &Value) -> Value {
    let mut out = doc.clone();
    for a in aliases {
        let new: Vec<String> = a.path.iter().map(|s| s.to_string()).collect();
        let Some(v) = yaml_edit::value_at(&out, &new).cloned() else { continue };
        remove_path(&mut out, &new);
        let old: Vec<String> = a.reads_as.iter().map(|s| s.to_string()).collect();
        let merged = match yaml_edit::value_at(&out, &old) {
            Some(under) => overlay(under, &v),
            None => v,
        };
        if let Some(root) = out.as_mapping_mut() {
            set_in(root, &old, merged);
        }
    }
    out
}

/// `top` laid over `base`: mappings merge key by key, and anything else in
/// `top` replaces what `base` has.
fn overlay(base: &Value, top: &Value) -> Value {
    match (base, top) {
        (Value::Mapping(b), Value::Mapping(t)) => {
            let mut m = b.clone();
            for (k, tv) in t {
                let v = match m.get(k) {
                    Some(bv) => overlay(bv, tv),
                    None => tv.clone(),
                };
                m.insert(k.clone(), v);
            }
            Value::Mapping(m)
        }
        _ => top.clone(),
    }
}

/// Remove `path` from `v`, then each mapping above it the removal left empty.
pub(crate) fn remove_path(v: &mut Value, path: &[String]) {
    let Some((first, rest)) = path.split_first() else { return };
    let Some(m) = v.as_mapping_mut() else { return };
    if rest.is_empty() {
        m.remove(first.as_str());
        return;
    }
    if let Some(child) = m.get_mut(first.as_str()) {
        remove_path(child, rest);
        if child.as_mapping().is_some_and(Mapping::is_empty) {
            m.remove(first.as_str());
        }
    }
}

/// `v`, the value of the top-level key `top`, with each retired key below
/// it removed. Each one found is reported at its own path and fails no
/// unit, so the entry around it loads.
fn strip_retired(retired: &[(&str, &str)], sec: &SectionSpec, top: &str, v: &Value, out: &mut Checked) -> Value {
    let mut v = v.clone();
    for (name, message) in retired {
        let path: Vec<String> = name.split('.').map(str::to_string).collect();
        let Some((last, between)) = path[1..].split_last().filter(|_| path[0] == top) else { continue };
        let parent = between.iter().try_fold(&mut v, |cur, seg| cur.as_mapping_mut()?.get_mut(seg.as_str()));
        if parent.and_then(Value::as_mapping_mut).and_then(|m| m.remove(last.as_str())).is_some() {
            out.failures.push(Failure { section: Some(sec.name), repair: None, unit: None, path, message: (*message).to_string(), closed: false, twice: false });
        }
    }
    v
}

fn check_tree(keys: &Keys, scope: LayerScope, path: &mut Vec<String>, v: &Value, errs: &mut Vec<(Vec<String>, String)>) {
    if let Some(k) = keys.at(path) {
        if !scope.admits(k.scope) {
            errs.push((path.clone(), format!("{} is set in the {} file only", k.name, k.scope.as_str())));
        } else if let Err(m) = k.check_value(v) {
            errs.push((path.clone(), m));
        }
        return;
    }
    if !keys.below(path) {
        errs.push((path.clone(), "unknown key".into()));
        return;
    }
    match v {
        Value::Null => {}
        Value::Mapping(m) => {
            for (kk, vv) in m {
                let Some(s) = kk.as_str() else {
                    let mut at = path.clone();
                    at.push(crate::schema::show(kk));
                    errs.push((at, "a key is not text".to_string()));
                    continue;
                };
                path.push(s.to_string());
                check_tree(keys, scope, path, vv, errs);
                path.pop();
            }
        }
        other => errs.push((path.clone(), format!("expected a mapping, found {}", crate::schema::show(other)))),
    }
}

/// An entry's value with each of `units` taken out, and those taken out
/// with their paths below the entry ([`SectionSpec::units`]).
fn split_units(units: &[&[&str]], entry: &Value) -> (Value, Vec<(Vec<String>, Value)>) {
    let mut rest = entry.clone();
    let mut out = Vec::new();
    for unit in units {
        let Some((last, between)) = unit.split_last() else { continue };
        let parent = between.iter().try_fold(&mut rest, |cur, seg| cur.as_mapping_mut()?.get_mut(*seg));
        if let Some(v) = parent.and_then(Value::as_mapping_mut).and_then(|m| m.remove(*last)) {
            out.push((unit.iter().map(|s| s.to_string()).collect(), v));
        }
    }
    (rest, out)
}

/// Set `v` at `path` under `root`, making the mappings between.
fn set_in(root: &mut Mapping, path: &[String], v: Value) {
    let (last, parents) = path.split_last().expect("a key has a path");
    let mut cur = root;
    for seg in parents {
        if !cur.get(seg.as_str()).is_some_and(Value::is_mapping) {
            cur.insert(Value::String(seg.clone()), Value::Mapping(Mapping::new()));
        }
        cur = cur.get_mut(seg.as_str()).and_then(Value::as_mapping_mut).expect("a mapping");
    }
    cur.insert(Value::String(last.clone()), v);
}

/// The bindings a key's closed reading is written for when nothing in the
/// file can be read: none for a fixed name, each declared instance for a
/// pattern with one wildcard. A pattern with no instances names nothing.
fn closed_bindings(k: &KeySpec) -> Vec<Vec<String>> {
    match k.name.matches('*').count() {
        0 => vec![vec![]],
        1 => k.instances.iter().map(|i| vec![i.to_string()]).collect(),
        _ => vec![],
    }
}

/// A per-entry section closed whole: for each entry name, its declared
/// instances and `names`, every fail-closed switch in the entry at its
/// reading of no value. The value under the section's top-level key.
fn closed_entries(keys: &Keys, scope: LayerScope, sec: &SectionSpec, names: &[String]) -> Mapping {
    let mut out = Mapping::new();
    for k in keys.specs.iter().filter(|k| k.section == sec.name && scope.admits(k.scope) && k.path.len() >= 2 && k.path[1] == "*") {
        let Some(c) = k.fail_closed.and_then(|f| f(&Value::Null)) else { continue };
        let mut all: Vec<String> = k.instances.iter().map(|s| s.to_string()).collect();
        all.extend(names.iter().filter(|n| !k.instances.contains(&n.as_str())).cloned());
        for n in all {
            let path = k.bind(&[n]).1;
            set_in(&mut out, &path[1..], c.clone());
        }
    }
    out
}

// ── a file that does not parse ─────────────────────────────────

/// What a file that does not parse contributes to its layer: nothing it
/// says, and every switch in its scope closed ("whole file fails closed",
/// the operator's decision in #713, recorded in the ADR-503 addendum). Each
/// switch takes its fail-closed reading of no value: `enabled` off, the
/// gate's `mode` off, `secret_path_deny` on, an empty `targets` list where
/// the scope holds one. A switch with a pattern name is closed for each
/// instance its key declares (attend's built-in sensors); a name only a file
/// could give (a per-way toggle, a sensor of your own) cannot be read from a
/// file that does not parse, and `enabled: false` already switches every way
/// in that scope off.
pub fn closed_file(schema: &Schema, file: &str, scope: LayerScope, only: Option<&[&str]>) -> Mapping {
    let mut out = Mapping::new();
    for k in Keys::of(schema, file).specs {
        if !scope.admits(k.scope) || only.is_some_and(|o| !o.contains(&k.section)) {
            continue;
        }
        let Some(c) = k.fail_closed.and_then(|f| f(&Value::Null)) else { continue };
        for b in closed_bindings(k) {
            set_in(&mut out, &k.bind(&b).1, c.clone());
        }
    }
    out
}

// ── trace ──────────────────────────────────────────────────────

/// `WAYS_SETTINGS_TRACE=1` prints each load to stderr, so a test can see
/// what a hook path loads (ADR-503 §5). Read once per process.
fn tracing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WAYS_SETTINGS_TRACE").is_some_and(|v| !v.is_empty()))
}

/// `load-sections <component>:<file> [names]` for a load that names its
/// sections, `load-all <component>:<file>` for one that takes the whole file.
fn trace_sections(schema: &Schema, file: &str, only: Option<&[&str]>) {
    if tracing() {
        match only {
            Some(o) => eprintln!("settings-trace: load-sections {}:{file} [{}]", schema.component, o.join(",")),
            None => eprintln!("settings-trace: load-all {}:{file}", schema.component),
        }
    }
}

/// Record a full-tree operation (list, lint, emit) in the trace.
pub fn trace(what: &str) {
    if tracing() {
        eprintln!("settings-trace: {what}");
    }
}

// ── layers ─────────────────────────────────────────────────────

/// One source of values: a file at a scope, already checked.
#[derive(Debug, Clone)]
pub struct Layer {
    /// `user`, `project`, `target`, `file`.
    pub name: String,
    pub file: &'static str,
    pub scope: LayerScope,
    pub path: Option<PathBuf>,
    /// Sections that passed, by top-level key.
    pub accepted: Mapping,
    /// Every finding in the file, with lines.
    pub findings: Vec<Finding>,
    /// Whether a file was there to read.
    pub present: bool,
    /// The file kind's aliases: a read of a path under one reads the path
    /// it is read as, where [`check`] folded it.
    pub aliases: &'static [crate::schema::Alias],
    /// The file kind's former names, whose values `accepted` holds at their
    /// core paths for the agent the file was read for.
    pub former: &'static [Former],
}

impl Layer {
    /// Read and check a file. A missing file is an empty, clean layer.
    ///
    /// A former name of a core option counts for the agent it was for, the
    /// first of the file kind's table; [`Layer::read_for`] names another.
    pub fn read(schema: &Schema, name: &str, file: &'static str, scope: LayerScope, path: &Path) -> Layer {
        Layer::read_for(schema, name, file, scope, path, None)
    }

    /// [`Layer::read`] for `agent`, by its harness's stored name.
    pub fn read_for(schema: &Schema, name: &str, file: &'static str, scope: LayerScope, path: &Path, agent: Option<&str>) -> Layer {
        // Read lossily: a stray byte must not hide the switches in the file.
        let text = std::fs::read(path).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
        let present = text.is_some();
        let mut layer = Layer::from_text_for(schema, name, file, scope, Some(path), text.as_deref().unwrap_or(""), agent);
        layer.present = present;
        layer
    }

    pub fn from_text(schema: &Schema, name: &str, file: &'static str, scope: LayerScope, path: Option<&Path>, text: &str) -> Layer {
        Layer::from_text_for(schema, name, file, scope, path, text, None)
    }

    /// [`Layer::from_text`] for `agent`, as [`Layer::read_for`].
    pub fn from_text_for(schema: &Schema, name: &str, file: &'static str, scope: LayerScope, path: Option<&Path>, text: &str, agent: Option<&str>) -> Layer {
        let table = schema.file(file).map(|f| f.former).unwrap_or(&[]);
        let mut set = Vec::new();
        let (mut accepted, findings) = match parse_text(text, path) {
            Ok(doc) => {
                if !table.is_empty() {
                    set = core_set(schema, file, table, &doc);
                }
                let c = check(schema, file, scope, &doc, None);
                let f = if c.is_clean() { Vec::new() } else { c.findings(None, path, text) };
                (c.accepted, f)
            }
            Err(f) => (closed_file(schema, file, scope, None), vec![*f]),
        };
        let aliases = schema.file(file).map(|f| f.aliases).unwrap_or(&[]);
        let former = table;
        if let Some(first) = former.first() {
            Former::fold(former, agent.unwrap_or(first.agent), scope, &set, &mut accepted);
        }
        Layer { name: name.into(), file, scope, path: path.map(Path::to_path_buf), accepted, findings, present: true, aliases, former }
    }

    /// The value at `path` in what the file holds after its check. A path
    /// under an alias reads the path it is read as, and a former name its
    /// core path, so every name reads the same value.
    pub fn get(&self, path: &[String]) -> Option<&Value> {
        let old = self.aliases.iter().find_map(|a| a.old_form(path));
        let path = old.as_deref().unwrap_or(path);
        match Former::core_of(self.former, path) {
            Some(core) => self.get_at(&core),
            None => self.get_at(path),
        }
    }

    fn get_at(&self, path: &[String]) -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        let v = self.accepted.get(first.as_str())?;
        yaml_edit::value_at(v, rest)
    }
}

/// A key's resolved value and where it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub name: String,
    pub path: Vec<String>,
    pub value: Option<Value>,
    pub default: Option<Value>,
    /// Index into the layers; `None` when the value is the default.
    pub layer: Option<usize>,
}

/// Resolve one bound key through `layers`, lowest first.
pub fn resolve(spec: &KeySpec, bound: &[String], layers: &[Layer]) -> Resolved {
    let (name, path) = spec.bind(bound);
    let default = spec.default_for(bound);
    if let Some(c) = spec.computed {
        return Resolved { name, path, value: Some(c(bound)), default, layer: None };
    }
    let mut value = default.clone();
    let mut from = None;
    for (i, l) in layers.iter().enumerate() {
        if l.file != spec.file || !l.scope.admits(spec.scope) {
            continue;
        }
        // The key's own path first; its name before a rename where this
        // layer does not set the new one.
        //
        // References:
        // - ADR-417 item 1: a renamed key is read under both names for a while.
        if let Some(v) = l.get(&path).or_else(|| spec.was_path().and_then(|w| l.get(&w))) {
            value = Some(v.clone());
            from = Some(i);
        }
    }
    Resolved { name, path, value, default, layer: from }
}

/// Why a key does not read back from a file it was just written to.
#[derive(Debug, Clone, PartialEq)]
pub enum Overridden {
    /// The written file's section for the key failed the schema, so the
    /// whole section falls back to canonical there: the finding that
    /// dropped it.
    Fallback(Finding),
    /// Another layer, the file at `path`, decides the key, as `name`, with
    /// `value`.
    By { path: PathBuf, name: String, value: Option<Value> },
}

/// After a write of `spec` (bound to `bound`) to the file at `written`,
/// read through `layers`, why the value in effect does not come from that
/// file: its section falls back there, or another file sets the key.
/// `None` when the written file decides it, or when no file sets it.
/// `ways settings set` and attend-chat's Settings menu say the same thing
/// from this.
pub fn overridden(spec: &KeySpec, bound: &[String], layers: &[Layer], written: &Path) -> Option<Overridden> {
    let r = resolve(spec, bound, layers);
    let from = r.layer.and_then(|i| layers[i].path.clone());
    if from.as_deref() == Some(written) {
        return None;
    }
    let written_layer = layers.iter().find(|l| l.path.as_deref() == Some(written));
    if let Some(f) = written_layer.and_then(|l| l.findings.iter().find(|f| f.section.as_deref() == Some(spec.section) && f.fallback)) {
        return Some(Overridden::Fallback(f.clone()));
    }
    from.map(|path| Overridden::By { path, name: r.name, value: r.value })
}

/// Whether the layer at `a` sits above the one at `b` in `layers`; a file
/// `layers` does not read counts as below every file it does.
pub fn is_higher(layers: &[Layer], a: &Path, b: &Path) -> bool {
    let pos = |p: &Path| layers.iter().position(|l| l.path.as_deref() == Some(p));
    match (pos(a), pos(b)) {
        (Some(x), Some(y)) => x > y,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Check each stored value of a computed choice against its list over all
/// `layers`, adding a finding to the layer that holds a value the list
/// lacks. A load checks one file on its own, so it cannot; `lint` and the
/// screens read these. The value still loads: the finding reports it and
/// drops nothing.
pub fn check_choices<'a>(keys: impl IntoIterator<Item = &'a KeySpec>, layers: &mut [Layer]) {
    let mut found: Vec<(usize, Finding)> = Vec::new();
    for k in keys.into_iter().filter(|k| matches!(k.kind, crate::schema::Kind::ChoiceOf { .. })) {
        for (i, l) in layers.iter().enumerate().filter(|(_, l)| l.file == k.file && l.scope.admits(k.scope)) {
            for b in bindings(k, std::slice::from_ref(l)) {
                let (name, path) = k.bind(&b);
                let Some(v) = l.get(&path) else { continue };
                let Err(message) = k.check_value_in(v, Some(layers), &b) else { continue };
                let line = l
                    .path
                    .as_ref()
                    .and_then(|p| std::fs::read(p).ok())
                    .and_then(|t| Doc::parse(&String::from_utf8_lossy(&t)).ok())
                    .and_then(|d| d.line_of(&path));
                found.push((
                    i,
                    Finding {
                        file: l.path.clone(),
                        line,
                        section: Some(k.section.to_string()),
                        unit: None,
                        key: Some(path.join(".")),
                        message,
                        fallback: false,
                        // `fix` repairs what a load drops; this value loads,
                        // so setting a listed one is the repair, and naming
                        // it keeps the screens from offering `fix`.
                        repair: Some(format!("`ways settings set {name} <choice>`")),
                        closed: false,
                    },
                ));
            }
        }
    }
    for (i, f) in found {
        layers[i].findings.push(f);
    }
}

/// Every binding of a key: its declared instances plus any a layer sets.
pub fn bindings(spec: &KeySpec, layers: &[Layer]) -> Vec<Vec<String>> {
    if !spec.is_pattern() {
        return vec![vec![]];
    }
    let mut out: Vec<Vec<String>> = spec.instances.iter().map(|i| vec![i.to_string()]).collect();
    for l in layers.iter().filter(|l| l.file == spec.file && l.scope.admits(spec.scope)) {
        let root = Value::Mapping(l.accepted.clone());
        collect_bindings(&root, spec.path, &mut Vec::new(), &mut out);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|b| seen.insert(b.clone()));
    out
}

fn collect_bindings(v: &Value, pat: &[&str], bound: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let Some((first, rest)) = pat.split_first() else {
        out.push(bound.clone());
        return;
    };
    let Some(m) = v.as_mapping() else { return };
    if *first == "*" {
        for (k, child) in m {
            if let Some(k) = k.as_str() {
                bound.push(k.to_string());
                collect_bindings(child, rest, bound, out);
                bound.pop();
            }
        }
    } else if let Some(child) = m.get(*first) {
        collect_bindings(child, rest, bound, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::*;

    const SECTIONS: &[SectionSpec] = &[
        SectionSpec { per_entry: false, units: &[], entry: None, repair: None, name: "general", file: "cfg", top: &["language"], columns: None, doc: "" },
        SectionSpec { per_entry: false, units: &[], entry: None, repair: None, name: "matching", file: "cfg", top: &["prob", "presets"], columns: None, doc: "" },
        SectionSpec { per_entry: true, units: &[], entry: None, repair: None, name: "toggles", file: "cfg", top: &["ways"], columns: None, doc: "" },
    ];
    const BASE: KeySpec = KeySpec {
        name: "general.language",
        section: "general",
        file: "cfg",
        path: &["language"],
        kind: Kind::Text,
        default: DefaultValue::Yaml("auto"),
        instances: &[],
        scope: Scope::Both,
        doc: "",
        long: "",
        check: None,
        computed: None,
        fail_closed: None,
        star_instance: false,
        was: None,
    };
    const KEYS: &[KeySpec] = &[
        BASE,
        KeySpec { name: "matching.prob", section: "matching", path: &["prob"], kind: Kind::Float { min: 0.0, max: 1.0 }, default: DefaultValue::Yaml("0.5"), ..BASE },
        KeySpec { name: "matching.presets.*", section: "matching", path: &["presets", "*"], kind: Kind::Float { min: 0.0, max: 1.0 }, instances: &["normal"], default: DefaultValue::Yaml("0.15"), ..BASE },
        KeySpec { name: "ways.project.*", section: "toggles", path: &["ways", "*"], kind: Kind::Toggle, scope: Scope::Project, default: DefaultValue::Yaml("true"), ..BASE },
    ];
    const SCHEMA: Schema = Schema { component: "t", files: &[FileSpec { id: "cfg", retired: &[("old_key", "old_key was retired; use prob"), ("presets.old", "presets.old was retired; use presets.normal")], explain: None, aliases: &[], former: &[] }], sections: SECTIONS, keys: KEYS };

    fn layer(name: &str, scope: LayerScope, text: &str) -> Layer {
        Layer::from_text(&SCHEMA, name, "cfg", scope, Some(Path::new(&format!("/{name}.yaml"))), text)
    }

    #[test]
    fn a_failing_section_falls_back_and_the_rest_load() {
        let l = layer("user", LayerScope::User, "language: es\nprob: 1.5\npresets:\n  normal: 0.2\n");
        assert_eq!(l.get(&["language".into()]), Some(&Value::String("es".into())));
        assert_eq!(l.get(&["prob".into()]), None);
        assert_eq!(l.get(&["presets".into(), "normal".into()]), None, "the whole section falls back");
        let f = &l.findings[0];
        assert_eq!((f.line, f.section.as_deref(), f.key.as_deref(), f.fallback), (Some(2), Some("matching"), Some("prob"), true));
        assert!(f.to_string().starts_with("/user.yaml:2: [matching] prob: 1.5 is outside"), "{f}");
    }

    /// After a write of `matching.prob`: nothing when the written file
    /// decides it or no file sets it; the higher file that sets it; or the
    /// finding that makes the written file's section fall back.
    #[test]
    fn overridden_names_a_fallback_a_higher_file_or_nothing() {
        let (user, project) = (Path::new("/user.yaml"), Path::new("/project.yaml"));
        let prob = &KEYS[1];
        let layers = vec![layer("user", LayerScope::User, "prob: 0.4\n"), layer("project", LayerScope::Project, "")];
        assert_eq!(overridden(prob, &[], &layers, user), None, "the written file decides");
        assert_eq!(overridden(prob, &[], &[layer("project", LayerScope::Project, "")], project), None, "no file sets it");

        let layers = vec![layer("user", LayerScope::User, "prob: 0.4\n"), layer("project", LayerScope::Project, "prob: 0.9\n")];
        assert_eq!(
            overridden(prob, &[], &layers, user),
            Some(Overridden::By { path: PathBuf::from("/project.yaml"), name: "matching.prob".into(), value: Some(serde_yaml::from_str("0.9").unwrap()) })
        );

        let layers = vec![layer("user", LayerScope::User, "prob: 0.4\n"), layer("project", LayerScope::Project, "prob: 0.9\npresets:\n  normal: 7\n")];
        match overridden(prob, &[], &layers, project) {
            Some(Overridden::Fallback(f)) => {
                assert_eq!((f.section.as_deref(), f.fallback, f.file.as_deref()), (Some("matching"), true, Some(project)), "{f}");
                assert!(f.message.contains('7'), "{f}");
            }
            other => panic!("the project's matching section falls back: {other:?}"),
        }
    }

    /// A file later in the layers is higher; a file the layers do not read
    /// is below every one they do.
    #[test]
    fn is_higher_follows_the_layer_order_and_puts_an_unread_file_lowest() {
        let layers = vec![layer("user", LayerScope::User, ""), layer("project", LayerScope::Project, "")];
        let (user, project, elsewhere) = (Path::new("/user.yaml"), Path::new("/project.yaml"), Path::new("/elsewhere.yaml"));
        assert!(is_higher(&layers, project, user));
        assert!(!is_higher(&layers, user, project));
        assert!(!is_higher(&layers, user, user));
        assert!(is_higher(&layers, user, elsewhere));
        assert!(!is_higher(&layers, elsewhere, user));
    }

    /// A renamed key reads its old path where a layer does not set the new
    /// one, the new path wins inside one layer, and an old name in a higher
    /// layer beats a new name in a lower one. The old path loads, checked as
    /// the key, and a bad value there fails its section.
    ///
    /// References:
    /// - ADR-417 item 1: a renamed key is read under both names for a while.
    #[test]
    fn a_renamed_key_reads_its_old_path_layer_by_layer() {
        const RENAMED: KeySpec = KeySpec { name: "matching.prob", section: "matching", path: &["prob"], kind: Kind::Float { min: 0.0, max: 1.0 }, default: DefaultValue::Yaml("0.5"), was: Some(&["presets", "oldprob"]), ..BASE };
        let old_only = layer("user", LayerScope::User, "presets:\n  oldprob: 0.25\n");
        assert!(old_only.findings.is_empty(), "{:?}", old_only.findings);
        assert_eq!(resolve(&RENAMED, &[], std::slice::from_ref(&old_only)).value, Some(Value::from(0.25)));
        let both = layer("user", LayerScope::User, "prob: 0.75\npresets:\n  oldprob: 0.25\n");
        assert_eq!(resolve(&RENAMED, &[], &[both]).value, Some(Value::from(0.75)), "the new path wins in one layer");
        let user_new = layer("user", LayerScope::User, "prob: 0.75\n");
        let project_old = layer("project", LayerScope::Project, "presets:\n  oldprob: 0.25\n");
        let r = resolve(&RENAMED, &[], &[user_new, project_old]);
        assert_eq!((r.value, r.layer), (Some(Value::from(0.25)), Some(1)), "an old name in a higher layer wins");
        let bad = layer("user", LayerScope::User, "presets:\n  oldprob: 3\n");
        assert!(bad.findings.iter().any(|f| f.fallback), "{:?}", bad.findings);
    }

    #[test]
    fn unknown_keys_fail_their_section_and_retired_ones_only_report() {
        let l = layer("user", LayerScope::User, "presets:\n  normal: 0.2\n  typo: x\nold_key: 1\nmystery: 2\n");
        assert!(l.get(&["presets".into()]).is_none());
        let msgs: Vec<String> = l.findings.iter().map(|f| format!("{:?} {}", f.key, f.message)).collect();
        assert!(msgs.iter().any(|m| m.contains("old_key was retired")), "{msgs:?}");
        assert!(msgs.iter().any(|m| m.contains("mystery") && m.contains("unknown key")), "{msgs:?}");
        let typo = l.findings.iter().find(|f| f.key.as_deref() == Some("presets.typo")).unwrap();
        assert_eq!(typo.line, Some(3));
        assert!(!l.findings.iter().find(|f| f.key.as_deref() == Some("mystery")).unwrap().fallback);
    }

    /// A retired key below the top level reports on its line, and the
    /// section around it loads without it.
    #[test]
    fn a_retired_key_below_the_top_reports_and_its_section_loads() {
        let l = layer("user", LayerScope::User, "presets:\n  normal: 0.2\n  old: 0.3\n");
        assert_eq!(l.get(&["presets".into(), "normal".into()]), Some(&Value::from(0.2)));
        assert_eq!(l.get(&["presets".into(), "old".into()]), None);
        let f: Vec<_> = l.findings.iter().map(|f| (f.line, f.key.as_deref(), f.fallback, f.to_string())).collect();
        assert_eq!(f, [(Some(3), Some("presets.old"), false, "/user.yaml:3: [matching] presets.old: presets.old was retired; use presets.normal".to_string())]);
    }

    #[test]
    fn an_explained_retired_key_reports_each_old_key_on_its_line() {
        fn explain(top: &str, v: &Value, scope: LayerScope) -> Vec<(Vec<String>, String)> {
            let keys: Vec<String> = v.as_mapping().map(|m| m.keys().filter_map(|k| k.as_str().map(str::to_string)).collect()).unwrap_or_default();
            keys.into_iter().map(|k| (vec![top.to_string(), k.clone()], format!("write {k} elsewhere ({scope:?})"))).collect()
        }
        static S: Schema = Schema { component: "t", files: &[FileSpec { id: "cfg", retired: &[("old_key", "old_key was retired")], explain: Some(explain), aliases: &[], former: &[] }], sections: SECTIONS, keys: KEYS };
        let l = Layer::from_text(&S, "user", "cfg", LayerScope::User, Some(Path::new("/u.yaml")), "prob: 0.4\nold_key:\n  a: 1\n  b: 2\n");
        let got: Vec<(Option<usize>, String)> = l.findings.iter().map(|f| (f.line, f.to_string())).collect();
        assert_eq!(got, vec![(Some(3), "/u.yaml:3: old_key.a: write a elsewhere (User)".to_string()), (Some(4), "/u.yaml:4: old_key.b: write b elsewhere (User)".to_string())]);
        assert_eq!(l.get(&["prob".into()]), Some(&Value::from(0.4)));
    }

    #[test]
    fn a_unit_below_an_entry_falls_back_alone() {
        static SECTIONS: &[SectionSpec] = &[SectionSpec {
            per_entry: true,
            units: &[&["judgements"]],
            entry: None,
            repair: None,
            name: "gate.profiles",
            file: "cfg",
            top: &["profiles"],
            columns: None,
            doc: "",
        }];
        const P: KeySpec = KeySpec { name: "gate.profiles.*.threshold", section: "gate.profiles", path: &["profiles", "*", "threshold"], kind: Kind::Float { min: 0.0, max: 1.0 }, ..BASE };
        static KEYS: &[KeySpec] = &[P, KeySpec { name: "gate.profiles.*.judgements.continuance.max_tokens", path: &["profiles", "*", "judgements", "continuance", "max_tokens"], kind: Kind::Int { min: 1, max: 9 }, ..P }];
        static S: Schema = Schema { component: "t", files: &[FileSpec { id: "cfg", retired: &[], explain: None, aliases: &[], former: &[] }], sections: SECTIONS, keys: KEYS };
        let read = |text: &str| Layer::from_text(&S, "user", "cfg", LayerScope::User, None, text);
        let at = |l: &Layer, p: &[&str]| l.get(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>()).cloned();
        let max = ["profiles", "a", "judgements", "continuance", "max_tokens"];
        // A bad unit: its finding names the unit, and the entry's other keys load.
        let l = read("profiles:\n  a:\n    threshold: 0.4\n    judgements:\n      continuance:\n        max_tokens: lots\n");
        let f: Vec<_> = l.findings.iter().map(|f| (f.unit.as_deref(), f.fallback, f.line)).collect();
        assert_eq!(f, [(Some("gate.profiles.a.judgements"), true, Some(6))]);
        assert_eq!((at(&l, &["profiles", "a", "threshold"]), at(&l, &max)), (Some(Value::from(0.4)), None));
        // An unknown key in the unit is the unit's too.
        let l = read("profiles:\n  a:\n    threshold: 0.4\n    judgements:\n      kontinuance: 1\n");
        assert_eq!(l.findings[0].unit.as_deref(), Some("gate.profiles.a.judgements"));
        assert_eq!(at(&l, &["profiles", "a", "threshold"]), Some(Value::from(0.4)));
        // A bad entry: the entry falls back, and its good unit loads.
        let l = read("profiles:\n  a:\n    threshold: 7\n    judgements:\n      continuance:\n        max_tokens: 3\n");
        assert_eq!(l.findings.iter().map(|f| f.unit.as_deref()).collect::<Vec<_>>(), [Some("gate.profiles.a")]);
        assert_eq!((at(&l, &["profiles", "a", "threshold"]), at(&l, &max)), (None, Some(Value::from(3))));
        // Both good: the entry loads as written.
        let l = read("profiles:\n  a:\n    threshold: 0.4\n    judgements:\n      continuance:\n        max_tokens: 3\n");
        assert!(l.findings.is_empty());
        assert_eq!(at(&l, &max), Some(Value::from(3)));
    }

    #[test]
    fn a_project_only_key_in_the_user_file_is_a_finding() {
        let l = layer("user", LayerScope::User, "ways:\n  a/b: false\n");
        assert!(l.get(&["ways".into(), "a/b".into()]).is_none());
        let p = layer("project", LayerScope::Project, "ways:\n  a/b: {enabled: false}\n");
        assert!(p.findings.is_empty());
    }

    #[test]
    fn provenance_names_the_winning_layer_and_falls_through_a_bad_one() {
        let layers = vec![
            layer("user", LayerScope::User, "prob: 0.4\nlanguage: es\n"),
            layer("project", LayerScope::Project, "prob: 7\nlanguage: ja\n"),
        ];
        let r = resolve(&KEYS[1], &[], &layers);
        assert_eq!((r.value, r.layer), (Some(serde_yaml::from_str("0.4").unwrap()), Some(0)));
        let r = resolve(&KEYS[0], &[], &layers);
        assert_eq!((r.value, r.layer), (Some(Value::String("ja".into())), Some(1)));
        let r = resolve(&KEYS[0], &[], &[]);
        assert_eq!((r.value, r.layer), (Some(Value::String("auto".into())), None));
        let b = bindings(&KEYS[2], &[layer("user", LayerScope::User, "presets:\n  rare: 0.3\n")]);
        assert_eq!(b, vec![vec!["normal".to_string()], vec!["rare".to_string()]]);
    }

    #[test]
    fn a_parse_error_falls_back_every_section_and_names_the_line() {
        let l = layer("user", LayerScope::User, "language: es\nprob: [\n");
        assert!(l.accepted.is_empty());
        assert_eq!(l.findings.len(), 1);
        assert!(l.findings[0].line.is_some());
        assert!(l.findings[0].message.contains("does not parse"));
    }

    #[test]
    fn only_skips_the_sections_not_named() {
        let doc: Value = serde_yaml::from_str("language: 3\nprob: 0.2\n").unwrap();
        let c = check(&SCHEMA, "cfg", LayerScope::User, &doc, Some(&["matching"]));
        assert!(c.is_clean(), "the broken general section is not read");
        assert!(c.accepted.get("language").is_none());
        assert!(c.accepted.get("prob").is_some());
    }

    #[test]
    fn a_per_entry_section_drops_only_the_bad_entry() {
        let p = layer("project", LayerScope::Project, "ways:\n  a/b: false\n  c/d: maybe\n  e/f: {enabled: false}\n");
        assert_eq!(p.get(&["ways".into(), "a/b".into()]), Some(&Value::Bool(false)));
        assert_eq!(p.get(&["ways".into(), "e/f".into(), "enabled".into()]), Some(&Value::Bool(false)));
        assert_eq!(p.get(&["ways".into(), "c/d".into()]), None);
        let f = &p.findings[0];
        assert_eq!((f.unit.as_deref(), f.fallback, f.line), (Some("toggles.c/d"), true, Some(3)));
        assert!(f.diagnostic("t").contains("entry toggles.c/d is ignored"), "{}", f.diagnostic("t"));
    }

    #[test]
    fn an_unknown_top_level_key_is_reported_on_a_sectioned_load() {
        let doc: Value = serde_yaml::from_str("mdoe: off\nprob: 0.2\n").unwrap();
        let c = check(&SCHEMA, "cfg", LayerScope::User, &doc, Some(&["matching"]));
        let f = c.findings(None, None, "mdoe: off\nprob: 0.2\n");
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].key.as_deref(), f[0].fallback, f[0].line), (Some("mdoe"), false, Some(1)));
        assert!(c.accepted.get("prob").is_some());
    }

    #[test]
    fn the_fallback_diagnostic_says_the_keys_fall_through() {
        let l = layer("user", LayerScope::User, "prob: 3\n");
        let d = l.findings[0].diagnostic("t");
        assert!(d.contains("resolve from the layers beneath, ending at canonical"), "{d}");
        assert!(!d.contains("falls back to canonical"), "{d}");
    }

    #[test]
    fn a_file_that_does_not_parse_contributes_only_closed_switches() {
        const SW: &[KeySpec] = &[
            KeySpec { name: "general.on", path: &["on"], kind: Kind::Bool, default: DefaultValue::Yaml("true"), fail_closed: Some(|v| (v != &Value::Bool(true)).then_some(Value::Bool(false))), ..BASE },
            KeySpec { name: "matching.prob", section: "matching", path: &["prob"], kind: Kind::Float { min: 0.0, max: 1.0 }, ..BASE },
        ];
        static S: Schema = Schema { component: "t", files: &[FileSpec { id: "cfg", retired: &[], explain: None, aliases: &[], former: &[] }], sections: SECTIONS, keys: SW };
        // Every value the text holds is dropped, readable or not; the switch is off.
        let l = Layer::from_text(&S, "p", "cfg", LayerScope::Project, None, "on: true\nprob: 0.2\nx: [\n");
        assert_eq!(l.accepted, serde_yaml::from_str::<Mapping>("on: false").unwrap());
        assert!(l.findings[0].is_parse_failure() && l.findings[0].message.contains("whole file fails closed"));
        assert_eq!(closed_file(&S, "cfg", LayerScope::Project, Some(&["matching"])), Mapping::new());
    }

    #[test]
    fn loading_never_panics_on_arbitrary_bytes() {
        // The loader's entry point over generated bytes, valid UTF-8 or not
        // (read lossily, as Layer::read does).
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        const BYTES: &[u8] = b"enabled:false true-[]{}\"'#\t \n\r\n,|>&*!?.~\xef\xbb\xbf\xc3\xb1\xff\xfe";
        for _ in 0..5_000 {
            let len = (next() % 64) as usize;
            let bytes: Vec<u8> = (0..len).map(|_| BYTES[(next() % BYTES.len() as u64) as usize]).collect();
            let text = String::from_utf8_lossy(&bytes);
            let l = Layer::from_text(&SCHEMA, "f", "cfg", LayerScope::Project, Some(Path::new("/f.yaml")), &text);
            for f in &l.findings {
                let _ = f.diagnostic("t");
            }
        }
    }

    /// A per-entry section of units with a switch inside each, and a section
    /// whose switch sits under its top-level key: the shape of attend's
    /// `sensors:` and `cleanup:`.
    mod nested {
        use super::*;

        fn closed_off(v: &Value) -> Option<Value> {
            (v != &Value::Bool(true)).then_some(Value::Bool(false))
        }

        fn plain_name(n: &str) -> Result<(), String> {
            match n.chars().next() {
                Some(c) if c.is_ascii_alphanumeric() => Ok(()),
                _ => Err(format!("'{n}' is not a sensor name")),
            }
        }

        const SECTIONS: &[SectionSpec] = &[
            SectionSpec { per_entry: true, units: &[], entry: Some(plain_name), repair: None, name: "sensors", file: "cfg", top: &["sensors"], columns: None, doc: "" },
            SectionSpec { per_entry: false, units: &[], entry: None, repair: None, name: "cleanup", file: "cfg", top: &["cleanup"], columns: None, doc: "" },
        ];
        const KEYS: &[KeySpec] = &[
            KeySpec { name: "sensors.*.enabled", section: "sensors", path: &["sensors", "*", "enabled"], kind: Kind::Bool, default: DefaultValue::Yaml("true"), fail_closed: Some(closed_off), instances: &["a", "b"], ..BASE },
            KeySpec { name: "sensors.*.interval", section: "sensors", path: &["sensors", "*", "interval"], kind: Kind::Int { min: 1, max: 60 }, ..BASE },
            KeySpec { name: "cleanup.enabled", section: "cleanup", path: &["cleanup", "enabled"], kind: Kind::Bool, default: DefaultValue::Yaml("true"), fail_closed: Some(closed_off), ..BASE },
            KeySpec { name: "cleanup.interval", section: "cleanup", path: &["cleanup", "interval"], kind: Kind::Int { min: 1, max: 60 }, ..BASE },
        ];
        static S: Schema = Schema { component: "t", files: &[FileSpec { id: "cfg", retired: &[], explain: None, aliases: &[], former: &[] }], sections: SECTIONS, keys: KEYS };

        fn read(text: &str) -> Layer {
            Layer::from_text(&S, "p", "cfg", LayerScope::Project, Some(Path::new("/p.yaml")), text)
        }

        fn get(l: &Layer, p: &str) -> Option<Value> {
            l.get(&p.split('.').map(str::to_string).collect::<Vec<_>>()).cloned()
        }

        fn yaml(s: &str) -> Option<Value> {
            Some(serde_yaml::from_str(s).unwrap())
        }

        #[test]
        fn a_failed_unit_keeps_the_closed_reading_of_a_switch_inside_it() {
            let l = read("sensors:\n  git: {enabled: maybe, interval: 5}\n  ps: {enabled: false, interval: 99}\n  ok: {interval: 3}\ncleanup:\n  enabled: 2\n  interval: 5\n");
            assert_eq!(get(&l, "sensors.git"), yaml("{enabled: false}"), "a bad switch reads off; its neighbour falls through");
            assert_eq!(get(&l, "sensors.ps"), yaml("{enabled: false}"), "a good off stays off beside a bad value");
            assert_eq!(get(&l, "sensors.ok.interval"), yaml("3"));
            assert_eq!(get(&l, "cleanup"), yaml("{enabled: false}"), "a section's nested switch fails closed too");
            // A switch that reads on has no closed reading: its unit falls through.
            let l = read("sensors:\n  git: {enabled: true, interval: 99}\n");
            assert_eq!(get(&l, "sensors.git"), None);
        }

        #[test]
        fn a_name_the_section_refuses_closes_the_section_in_that_file() {
            // `-ps` may be an off-switch the schema cannot read: the section
            // fails closed. Each declared instance and each name the file
            // gives reads off; nothing the file says in the section is read.
            let l = read("sensors:\n  -ps:\n  +mine: {enabled: true}\n  git: {interval: 4, enabled: true}\n");
            assert_eq!(get(&l, "sensors"), yaml("{a: {enabled: false}, b: {enabled: false}, git: {enabled: false}}"));
            let f: Vec<_> = l.findings.iter().map(|f| (f.unit.clone().unwrap_or_default(), f.line, f.message.clone(), f.closed)).collect();
            assert_eq!(f[0], ("sensors.-ps".into(), Some(2), "'-ps' is not a sensor name".into(), true), "{f:?}");
            assert_eq!((f[1].0.as_str(), f[1].3), ("sensors.+mine", true));
            let d = l.findings[0].diagnostic("t");
            assert!(d.contains("closes section sensors in this file") && d.contains("edited by hand"), "{d}");
            assert!(!d.contains("a switch stays off") && !d.contains("resolves from the layers beneath"), "{d}");
            // A refused name is repaired by hand only: the TUI offers no fix.
            assert!(l.findings[0].repair.is_some());
        }

        #[test]
        fn a_file_that_does_not_parse_closes_each_declared_instance() {
            let l = read("sensors:\n  a:\n    enabled: true\nx: [\n");
            assert_eq!(get(&l, "sensors"), yaml("{a: {enabled: false}, b: {enabled: false}}"));
            assert_eq!(get(&l, "cleanup"), yaml("{enabled: false}"));
        }
    }

    #[test]
    fn a_stored_value_a_computed_choice_lacks_is_a_finding_that_drops_nothing() {
        // The choices: `auto`, then every preset the layers name.
        fn presets(layers: &[Layer], _: &[String]) -> Result<Vec<String>, String> {
            let mut out = vec!["auto".to_string()];
            for l in layers {
                if let Some(Value::Mapping(m)) = l.accepted.get("presets") {
                    out.extend(m.keys().filter_map(Value::as_str).map(str::to_string));
                }
            }
            Ok(out)
        }
        let keys = [KeySpec { kind: Kind::ChoiceOf { options: presets, multi: false }, ..BASE }];
        let mut layers = vec![
            layer("user", LayerScope::User, "language: rare\npresets:\n  rare: 0.3\n"),
            layer("project", LayerScope::Project, "language: gone\n"),
        ];
        check_choices(&keys, &mut layers);
        assert!(layers[0].findings.is_empty(), "a preset another section of the file names");
        let f = &layers[1].findings[0];
        assert_eq!((f.key.as_deref(), f.fallback, f.section.as_deref()), (Some("language"), false, Some("general")));
        assert_eq!(f.message, "expected one of auto, rare, found 'gone'");
        assert_eq!(f.repair.as_deref(), Some("`ways settings set general.language <choice>`"));
        let d = f.diagnostic("t");
        assert!(d.ends_with("found 'gone'; it loads as written, and `ways settings set general.language <choice>` repairs it"), "{d}");
        assert!(!d.contains("resolve from the layers beneath") && !d.contains("ways settings fix"), "{d}");
        assert_eq!(layers[1].get(&["language".into()]), Some(&Value::String("gone".into())), "the value still loads");
    }

    #[test]
    fn a_byte_order_mark_is_not_content() {
        let l = layer("p", LayerScope::Project, "\u{feff}prob: 0.2\n");
        assert!(l.findings.is_empty(), "{:?}", l.findings);
        assert_eq!(l.get(&["prob".into()]), Some(&serde_yaml::from_str::<Value>("0.2").unwrap()));
        // With a real syntax error the file still fails closed, and the finding
        // names the error's line and cause, not "more than one document".
        let l = layer("p", LayerScope::Project, "\u{feff}prob: 0.2\nx: [\n");
        let f = &l.findings[0];
        assert!(f.is_parse_failure());
        assert!(f.line.is_some(), "{f}");
        assert!(!f.message.contains("more than one document"), "{f}");
    }
}
