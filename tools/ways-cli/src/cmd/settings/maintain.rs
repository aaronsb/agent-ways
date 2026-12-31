// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! emit, lint and fix.

use super::*;
use agent_settings::yaml_edit::Doc;

// ── emit, lint, fix ────────────────────────────────────────────

pub fn emit(prefix: Option<&str>, effective: bool, project: Option<&Path>) -> Out {
    let reg = registry();
    let asked = Asked::of(&reg, prefix.unwrap_or(""));
    let prefix = asked.name.as_str();
    let layers = if effective { Some(live_layers_for(asked.harness(None), read_project(project).as_deref())) } else { None };
    if let Some(l) = &layers {
        report(l);
    }
    if reg.concrete(prefix, layers.as_deref().unwrap_or(&[])).is_empty() {
        return Err(fail(exit::USAGE, format!("no key under {prefix}; `ways settings help` lists the sections")));
    }
    let files = reg.emit(prefix, layers.as_deref());
    let notes = choice_notes(&reg, prefix, layers.as_deref());
    let many = files.len() > 1;
    // A key with no value emits no fragment; its note still says the choices.
    for (_, note) in notes.iter().filter(|(f, _)| !files.iter().any(|(e, _)| e == f)) {
        println!("# {note}");
    }
    for (i, (file, v)) in files.iter().enumerate() {
        if many {
            if i > 0 {
                println!("---");
            }
            println!("# {}", file_label(file));
        }
        for (_, note) in notes.iter().filter(|(f, _)| f == file) {
            println!("# {note}");
        }
        print!("{}", serde_yaml::to_string(v).unwrap_or_default());
    }
    Ok(())
}

/// A comment line per computed choice under `prefix`, by file kind: the
/// choices in effect, which the fragment's values cannot show. A key with
/// no value is still noted, since naming one of them is how it is set.
fn choice_notes(reg: &Registry, prefix: &str, layers: Option<&[Layer]>) -> Vec<(&'static str, String)> {
    let computed: Vec<_> = reg.concrete(prefix, layers.unwrap_or(&[])).into_iter().filter(|b| matches!(b.spec.kind, Kind::ChoiceOf { .. })).collect();
    if computed.is_empty() {
        return Vec::new();
    }
    // The choices come from the files, read for the canonical fragment too.
    let canonical = layers.is_none();
    let live;
    let layers = match layers {
        Some(l) => l,
        None => {
            live = live_layers(project_dir(None).as_deref());
            &live
        }
    };
    // The canonical fragment shows each profile as shipped, so an instance's
    // note is read as shipped too: over what the files store it would name
    // the list of a provider the body does not show.
    computed
        .iter()
        .map(|b| {
            let over: &[Layer] = if canonical && !b.bound.is_empty() { &[] } else { layers };
            (b.spec.file, choice_note(&b.name(), b.spec.kind, over, &b.bound))
        })
        .collect()
}

/// The `emit` comment of one computed choice, on one line whatever its
/// source answered: a newline would end the comment and the rest would
/// be read back by `apply` as settings.
pub(super) fn choice_note(name: &str, kind: Kind, layers: &[Layer], bound: &[String]) -> String {
    agent_settings::schema::one_line(&format!("{name}: {}", kind.describe(layers, bound)))
}

pub(super) fn file_label(file: &str) -> &'static str {
    match file {
        f if f == ways_agent_core::settings::FILE => "agent.yaml",
        f if f == attend_config::FILE => "attend/config.yaml (or a project's .agents/attend.yaml)",
        f if f == attend_config::schema::SENSOR_FILE => "attend/sensors/<name>.yaml, one file per sensor (or a project's .agents/attend/sensors/)",
        _ => "config.yaml (or a project's .agents/ways.yaml)",
    }
}

/// Check the files. A finding exits 3; a warning is printed and leaves the
/// exit alone, since the file is valid and loads as written.
///
/// Without `--file`, a section a rename moved ([`retired::MOVES`]) is
/// reported in every file that holds it ([`retired::files_holding`]), not
/// only the files layered here, each with its own fix command. An old
/// section that is still read is a warning.
///
/// References:
/// - ADR-512 item 2: `attend_mod` moves under `mods.attend`.
/// - ADR-417 item 1: `mods.attend.keepalive` moves to `mods.attend.continuity`.
pub fn lint(file: Option<&Path>, project: Option<&Path>) -> Out {
    agent_settings::load::trace("lint");
    let layers = layers_for(file, project, ways_core::config::current_harness())?;
    let held = match file {
        // One file: its own lines, with the fix command for its kind.
        Some(f) => retired::held_by(f),
        None => retired::files_holding(read_project(project).as_deref()),
    };
    let mut n = 0;
    // Findings `fix` can repair; the others name their own repair.
    let mut fixable = 0;
    // A sensor file's findings come with its sensor's, below.
    for l in layers.iter().filter(|l| l.present && l.file != attend_config::schema::SENSOR_FILE) {
        for f in &l.findings {
            // Reported below with the command for its own file.
            if f.section.is_none() && f.key.as_deref() == Some(retired::KEY) && held.iter().any(|h| h.moved == &retired::ATTEND_MOD) {
                continue;
            }
            println!("{f}{}", f.lint_note());
            n += 1;
            fixable += f.lint_note().is_empty() as usize;
        }
        for (is_error, line) in toggle_lines(l, &read_project(project).unwrap_or_else(|| PathBuf::from(crate::util::project_dir()))) {
            // A warning leaves the exit alone, as a key's does.
            n += usize::from(is_error);
            println!("{line}");
        }
    }
    // The continuity keys that relate to each other, as the ways files
    // combine; a warning leaves the exit alone.
    let ways_layers: Vec<_> = layers.iter().filter(|l| l.file == ways_core::settings::FILE).cloned().collect();
    for line in ways_core::settings::continuity_findings(&ways_layers) {
        println!("{line}");
    }
    // attend's sensor files (ADR-403), for the project, with one file alone
    // naming none of them.
    if file.is_none() {
        let dir = read_project(project).unwrap_or_else(|| PathBuf::from(crate::util::project_dir()));
        for line in attend_config::sensors::lint(&dir) {
            // A warning leaves the exit alone, as a key's does.
            if !line.contains(": warning: ") {
                n += 1;
            }
            println!("{line}");
        }
    }
    for t in retired::targets().iter().filter(|t| file.is_none_or(|f| real(f) == real(&t.config_path()))) {
        for line in misplaced(t) {
            println!("{line}");
            n += 1;
        }
    }
    for h in &held {
        println!("{}", h.line());
        // A warning leaves the exit alone: the old section still loads.
        if h.fails() {
            n += 1;
            fixable += 1;
        }
    }
    if n > 0 {
        let s = if n == 1 { "" } else { "s" };
        let how = match fixable {
            0 => "each line names its repair",
            _ if fixable == n => "`ways settings fix <section>` repairs what a section's findings point at",
            _ => "`ways settings fix <section>` repairs what a section's findings point at; a line that names its own repair is not one of them",
        };
        return Err(fail(exit::REJECTED, format!("{n} finding{s}; {how}")));
    }
    Ok(())
}

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A line for each value the settings of the home `t` hold under a name that
/// was another agent's: that file is read for this home alone, so nobody
/// reads it there. The line has the commands that set it where it counts.
///
/// References:
/// - ADR-521 item 1: a value for one agent goes in its home's settings file.
fn misplaced(t: &ways_core::config::Target) -> Vec<String> {
    use ways_core::settings::{ATTEND_SECTION, FORMER, SCHEMA};
    let path = t.config_path();
    let Ok(text) = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()) else { return Vec::new() };
    let Ok(doc) = Doc::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)) else { return Vec::new() };
    let name = |kind: Option<HarnessKind>| kind.map_or("another agent", |h| h.registered().name);
    let mut out = Vec::new();
    for f in FORMER.iter().filter(|f| f.agent != t.harness_name()) {
        for k in SCHEMA.keys_of_section(ATTEND_SECTION) {
            let core: Vec<String> = k.path.iter().map(|s| s.to_string()).collect();
            let Some((at, v)) = f.former_form(&core).and_then(|p| doc.get(&p).cloned().map(|v| (p, v))) else { continue };
            let (key, v) = (at.join("."), crate::cmd::lifecycle::shell_word(&plain(Some(&v))));
            let line = doc.line_of(&at).map(|l| format!(":{l}")).unwrap_or_default();
            out.push(format!(
                "{}{line}: {key}: nothing reads it here, since the name is {}'s and these are the settings of a {} home. \
                 `ways settings set {key} {v}` sets it for {}, and `ways settings set {} {v} --target {}` for this home",
                path.display(),
                name(f.agent.parse().ok()),
                name(t.harness_kind()),
                name(f.agent.parse().ok()),
                k.name,
                word(&t.dir())
            ));
        }
    }
    out
}

/// The lines for the per-way toggles (ADR-131) in a project overlay, each as
/// `(is_error, line)`, key by key in file order, then the ties:
/// - an error for a key whose segment mixes text and a wildcard, which is
///   read literally and so switches nothing;
/// - a warning for a key `dir/*`, which now covers only the ways directly
///   under `dir`, naming the keys that replace it where following them
///   keeps every way's state, else the keys to read it together with;
/// - a warning for a key that names no way the project, the user or the
///   shipped corpus has, so a way renamed since it was written runs again;
/// - a warning for patterns tied at one specificity with opposite values,
///   which resolve to `false`.
///
/// Without the shipped ways the last two are not judged and no `dir/*`
/// replacement is named; `ways status` says so.
fn toggle_lines(l: &Layer, fallback_project: &Path) -> Vec<(bool, String)> {
    use crate::cmd::toggle_check;
    let Some(path) = &l.path else { return Vec::new() };
    let keys = toggle_check::overlay_keys(l);
    if keys.is_empty() {
        return Vec::new();
    }
    let toggles = toggle_check::overlay_toggles(l);
    let ids = toggle_check::judged_ids(&toggle_check::project_of(path, fallback_project));
    let judged: Vec<&str> = keys.iter().map(String::as_str).filter(|k| !toggle_check::mixes_wildcard(k)).collect();
    let unmatched = ids.as_ref().map(|ids| toggle_check::unmatched(judged, ids)).unwrap_or_default();
    let text = String::from_utf8_lossy(&std::fs::read(path).unwrap_or_default()).into_owned();
    let at = |key: &str| format!("{}{}: [ways.project] ways.{key}:", path.display(), toggle_check::line_of(&text, key).map(|n| format!(":{n}")).unwrap_or_default());
    let mut out = Vec::new();
    for key in &keys {
        if toggle_check::mixes_wildcard(key) {
            out.push((true, format!("{} {}", at(key), toggle_check::MIXED_WILDCARD)));
        }
        if let Some(advice) = toggle_check::old_star_advice(key, &toggles, &keys, ids.as_ref()) {
            out.push((false, format!("{} warning: {advice}", at(key))));
        }
        if let Some(u) = unmatched.iter().find(|u| u.key == *key) {
            let hint = u.nearest.as_ref().map(|n| format!("; nearest way: {n}")).unwrap_or_default();
            out.push((false, format!("{} warning: names no way in the project, user or shipped ways, so it switches nothing{hint}", at(key))));
        }
    }
    for (tied, id) in ids.map(|ids| toggle_check::ties(&toggles, &ids)).unwrap_or_default() {
        let (first, rest) = tied.split_first().expect("a tie has two keys");
        out.push((false, format!(
            "{} warning: ties with {} on {id} at the same specificity with the opposite value, so the tie resolves to false",
            at(first),
            rest.iter().map(|k| format!("ways.{k}")).collect::<Vec<_>>().join(", ")
        )));
    }
    out
}

/// A section `fix <arg>` covers, and the entry of it `arg` names when it
/// names one entry of a per-entry section (`mods.attend`).
type Covered = (&'static agent_settings::Schema, &'static agent_settings::SectionSpec, Option<String>);

/// The sections `fix <arg>` covers: the section named exactly, else every
/// section under the prefix, else the per-entry section whose entry `arg`
/// names. `fix gate` is `gate` alone, never `gate.mode`; `fix install` is
/// both `install.*` sections; `fix mods.attend` is the `mods` section's
/// `attend` entry.
fn sections_for(reg: &Registry, arg: &str) -> Vec<Covered> {
    let exact: Vec<_> = reg.sections().filter(|(_, s)| s.name == arg).map(|(sc, s)| (sc, s, None)).collect();
    if !exact.is_empty() {
        return exact;
    }
    let under: Vec<_> = reg.sections().filter(|(_, s)| agent_settings::registry::under(s.name, arg)).map(|(sc, s)| (sc, s, None)).collect();
    if !under.is_empty() {
        return under;
    }
    reg.sections()
        .filter(|(_, s)| s.per_entry)
        .filter_map(|(sc, s)| Some((sc, s, Some(arg.strip_prefix(s.name)?.strip_prefix('.')?.to_string()))))
        .filter(|(_, _, e)| e.as_deref().is_some_and(|e| !e.is_empty()))
        .collect()
}

/// The sections `fix <arg>` covers, with attend's options under each name a
/// file may hold them where `arg` names their section. A former name covers
/// the entry of the agent that had it, and nothing of another agent's.
///
/// References:
/// - ADR-521 item 1: former names are read as their core names.
fn covered_by(reg: &Registry, arg: &str) -> Vec<Covered> {
    use ways_core::settings::{ATTEND_SECTION, FORMER};
    // Claude Code has two names for its entry, which the check reads as one.
    let entry = |f: &Former| {
        let read_as = ways_core::settings::ALIASES.iter().find_map(|a| a.old_form(&f.path.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        let path = read_as.unwrap_or_else(|| f.path.iter().map(|s| s.to_string()).collect());
        reg.section(&path[0]).map(|(sc, s)| (sc, s, Some(path[1..].join("."))))
    };
    if let Some((f, _)) = reg.former(arg) {
        return entry(f).into_iter().collect();
    }
    let mut covered = sections_for(reg, arg);
    if covered.iter().any(|(_, s, _)| s.name == ATTEND_SECTION) {
        for (sc, s, e) in FORMER.iter().filter_map(entry) {
            if !covered.iter().any(|(_, o, oe)| o.name == s.name && (oe.is_none() || *oe == e)) {
                covered.push((sc, s, e));
            }
        }
    }
    covered
}

/// The moved sections `fix <arg>` carries to their new names: all of them
/// where `arg` covers attend's options, or Claude Code's entry of them, whose
/// the old sections were.
fn carries(covered: &[Covered]) -> Vec<&'static retired::Move> {
    let attend = covered.iter().any(|(_, s, e)| s.name == ways_core::settings::ATTEND_SECTION || s.name == "mods" && e.as_deref().is_none_or(|e| e == "attend"));
    retired::MOVES.iter().copied().filter(|_| attend).collect()
}

/// `fix <section|prefix>`: repair what the named sections' findings point
/// at, and nothing else.
///
/// Each failing key path is repaired on its own:
/// - a switch takes its fail-closed reading, so a switch stays off;
/// - a read-only key is left for its action command, which is named;
/// - in a project or target file the bad key is removed, so the layers
///   beneath apply;
/// - in the user file it takes its canonical value, or is removed when it has
///   none;
/// - a key this file may not hold (a project-only toggle in the user file,
///   `targets` in a project file) is removed;
/// - an unknown key, a non-text key, or a value of the wrong shape is
///   removed.
///
/// `fix attend.session` covers attend's options under every name a file may
/// hold them; a former name, such as `fix mods.attend`, covers the entry of
/// the agent that had it. Both, for Claude Code's entry, remove a retired
/// `attend_mod` section, which nothing read, naming each value it held, and
/// move an old `mods.attend.keepalive` section to `attend.continuity` with
/// `enabled` renamed `keepalive`. Each value is written under the new name unless the
/// file already holds one there or under a former name, which stays; fix
/// names each value it dropped, and removes the old section.
///
/// No repair starts an agent: where a section or entry, once repaired, would
/// turn listening on for one that is dormant, it stays as it is, and the
/// command that takes the value out is named.
///
/// An entry's name the section refuses is not repaired: it closes its
/// section, and only a hand edit can say what it meant. fix writes nothing
/// to that file and exits 5.
///
/// A top-level key no section owns is not removed: it may be a typo to
/// correct by hand. `fix ""` reports it and exits 3.
///
/// The file is the user's, the project's with `--project`, or a target's
/// own config with `--target`. It is checked again after the edit; exit 3
/// if a finding remains.
pub fn fix(section: &str, project: Option<&Path>, target: Option<&Path>) -> Out {
    let project = resolve_project(project)?;
    let project = project.as_deref();
    let target_dir = target;
    let target = target.map(target_config).transpose()?;
    let reg = registry();
    let sections = covered_by(&reg, section);
    if sections.is_empty() {
        return Err(fail(exit::USAGE, format!("no section {section}; `ways settings help` lists them")));
    }
    // `mods.<name>` names a mod the app ships.
    if let Some(m) = section.strip_prefix("mods.").map(|r| r.split('.').next().unwrap_or_default()) {
        if !ways_core::settings::MODS.iter().any(|(n, _)| *n == m) {
            let names: Vec<&str> = ways_core::settings::MODS.iter().map(|(n, _)| *n).collect();
            return Err(fail(exit::USAGE, format!("no mod {m}; the shipped mods are {}", names.join(", "))));
        }
    }
    let carry = carries(&sections);
    let mut by_file: Vec<(PathBuf, LayerScope, Vec<Covered>)> = Vec::new();
    for covered in sections {
        let (_, sec, _) = covered;
        let (path, scope) = match &target {
            // A target's config holds ways' sections alone.
            Some(t) if sec.file == ways_core::settings::FILE => (t.clone(), LayerScope::Target),
            Some(_) => continue,
            None => {
                // A section's file: the user's, or with --project the project's.
                // The agent's sections live in the user file alone, --project or not.
                let (scope, at) = match sec.file == ways_agent_core::settings::FILE {
                    true => (Scope::User, None),
                    false => (Scope::Both, project),
                };
                let Some(Ok((path, _))) = file_of(sec.file, scope, at) else { continue };
                let scope = if is_user_file(&path) { LayerScope::User } else { LayerScope::Project };
                (path, scope)
            }
        };
        match by_file.iter_mut().find(|(p, _, _)| *p == path) {
            Some((_, _, list)) => list.push(covered),
            None => by_file.push((path, scope, vec![covered])),
        }
    }
    if by_file.is_empty() {
        let why = match target {
            Some(_) => format!("{section} is not kept in a target's config; drop --target"),
            // Only the sensor files have no file of their section to fix.
            None => format!("{section} is kept in each sensor's own file, which fix does not write; edit the file, and `attend sensor list` shows its state"),
        };
        return Err(fail(exit::USAGE, why));
    }
    let mut left = Vec::new();
    for (path, scope, list) in &by_file {
        let scope = *scope;
        let names: Vec<&str> = list.iter().map(|(_, s, _)| s.name).collect();
        let entries: Vec<(&str, Option<&str>)> = list.iter().map(|(_, s, e)| (s.name, e.as_deref())).collect();
        let file = list[0].1.file;
        let schema = list[0].0;
        let carry_here: &[&retired::Move] = if file == ways_core::settings::FILE { &carry } else { &[] };
        let (refused, (carried, held)) = agent_settings::writer::edit_file(path, None, |d| {
            // A name the section refuses closes it, and may be an off-switch
            // the schema cannot read: only a hand edit can say what it meant.
            // Checked before anything moves, so a refusal writes nothing.
            let before = agent_settings::load::check(schema, file, scope, d.value(), Some(&names));
            if before.has_refused_name() {
                let text = d.text();
                let refused = before.findings(None, Some(path), &text).into_iter().filter(|f| f.closed).collect::<Vec<_>>();
                return Ok((refused, Default::default()));
            }
            // One section or entry after another, then the moves, each kept
            // only where it starts no agent.
            let (mut carried, mut held) = (Vec::new(), Vec::new());
            let starts = |d: &Doc| would_start(&[(path.clone(), d.text())], project_dir(project).as_deref());
            let checked = agent_settings::load::check(schema, file, scope, d.value(), Some(&names));
            let mut units: Vec<Vec<String>> = Vec::new();
            for (sec, key) in checked.failing() {
                // A top-level key no section owns is not this fix's, nor is
                // another entry of a per-entry section.
                let Some(sec) = sec.filter(|sec| in_entry(&entries, sec, &key)) else { continue };
                let unit = unit_of(&reg, sec, &key);
                if !units.contains(&unit) {
                    units.push(unit);
                }
            }
            for unit in units {
                let before = d.clone();
                repair(d, &reg, schema, file, scope, &names, |sec, key| in_entry(&entries, sec, key) && unit_of(&reg, sec, key) == unit)?;
                if let Some(why) = starts(d) {
                    *d = before;
                    held.push((unit.join("."), why));
                }
            }
            for m in carry_here {
                let before = d.clone();
                let c = retired::carry(d, m)?;
                match starts(d) {
                    None => carried.push((*m, c)),
                    Some(why) => {
                        *d = before;
                        held.push((m.old_name(), why));
                    }
                }
            }
            Ok((Vec::new(), (carried, held)))
        })
        .map_err(write_failed)?
        .0;
        if let Some(f) = refused.first() {
            let hint = f.message.split_once("; ").map_or("rename it, or delete it", |(_, h)| h);
            return Err(fail(
                exit::WRITE_FAILED,
                format!("{f}; fix cannot repair an entry's name, so nothing was written. Edit the file by hand: {hint}. Until then the section fails closed in that file"),
            ));
        }
        touched(scope, path, false);
        let at = match (scope, project, target_dir) {
            (LayerScope::Project, Some(p), _) => format!(" --project {}", word(p)),
            (LayerScope::Target, _, Some(t)) => format!(" --target {}", word(t)),
            _ => String::new(),
        };
        for (unit, why) in &held {
            eprintln!("{unit} in {}: left as it is, since the repair {why}. Then run fix again", path.display());
        }
        for (_, c) in &carried {
            for d in &c.dropped {
                eprintln!("{}", d.line(path, &at));
            }
            for (old, into) in &c.comments_dropped {
                eprintln!("dropped the comments inside {old} in {}: the file already has the section {into}, so the values moved one by one", path.display());
            }
        }
        // Check again: what fix could not repair is reported, with its command.
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if let Ok(doc) = agent_settings::load::parse_text(&text, Some(path)) {
            let after = agent_settings::load::check(schema, file, scope, &doc, Some(&names));
            // `fix ""` covers the whole file, so a key no section owns is
            // reported too; fix leaves it, since it may be a typo to correct.
            left.extend(after.findings(None, Some(path), &text).into_iter().filter(|f| match (&f.section, &f.key) {
                (Some(s), Some(k)) => in_entry(&entries, s, &k.split('.').map(str::to_string).collect::<Vec<_>>()),
                (Some(_), None) => true,
                (None, _) => section.is_empty(),
            }));
        }
    }
    if !left.is_empty() {
        for f in &left {
            eprintln!("{}", f.diagnostic("ways"));
        }
        return Err(fail(exit::REJECTED, format!("{} finding(s) fix cannot repair; the line above names the command that can", left.len())));
    }
    Ok(())
}

/// The unit a failing `key` of section `sec` falls back with: its entry, in
/// a section whose entries fall back alone, else the section.
fn unit_of(reg: &Registry, sec: &str, key: &[String]) -> Vec<String> {
    match reg.section(sec).is_some_and(|(_, s)| s.per_entry) {
        true => key.iter().take(2).cloned().collect(),
        false => vec![sec.to_string()],
    }
}

/// Repair in `d` each failing key `covers` takes, given its section and
/// path, as [`fix`] says.
fn repair(
    d: &mut Doc,
    reg: &Registry,
    schema: &agent_settings::Schema,
    file: &str,
    scope: LayerScope,
    names: &[&str],
    covers: impl Fn(&str, &[String]) -> bool,
) -> Result<(), agent_settings::yaml_edit::EditError> {
    let user_file = scope == LayerScope::User;
    let raw = d.value().clone();
    let checked = agent_settings::load::check(schema, file, scope, &raw, Some(names));
    for (sec, key) in checked.failing() {
        if !sec.is_some_and(|sec| covers(sec, &key)) {
            continue;
        }
        // The check reads a key under its second name as the key:
        // the spec is found by the name it reads as, and the repair
        // edits the name the file writes it under.
        //
        // References:
        // - ADR-520 item 4: a mod's key reads under both names.
        // One written under its name before a rename is found by that name.
        let before_rename = || reg.keys().find(|(_, k)| k.file == file && k.is_was_path(&key)).map(|(schema, spec)| Bound { schema, spec, bound: vec![] });
        let spec = reg.lookup_path(file, &key).or_else(before_rename);
        let key = match file == ways_core::settings::FILE {
            true => ways_core::settings::ALIASES
                .iter()
                .find_map(|a| a.new_form(&key))
                .filter(|n| agent_settings::yaml_edit::value_at(&raw, n).is_some())
                .unwrap_or(key),
            false => key,
        };
        let at = agent_settings::yaml_edit::value_at(&raw, &key).cloned();
        match (spec, at) {
            // A key this file may not hold is ignored here anyway:
            // removing it is the repair, whatever its kind.
            (Some(b), _) if !scope.admits(b.spec.scope) => {
                d.unset(&key)?;
            }
            (Some(b), _) if matches!(b.spec.kind, Kind::ReadOnly) => {}
            (Some(b), Some(v)) if b.spec.fail_closed.is_some() && path_is_text(&raw, &key) => {
                match (b.spec.fail_closed.expect("checked"))(&v) {
                    Some(c) => d.set(&key, &c)?,
                    None => {
                        d.unset(&key)?;
                    }
                }
            }
            (Some(b), _) if user_file && path_is_text(&raw, &key) => match b.spec.default_for(&b.bound) {
                Some(c) => d.set(&key, &c)?,
                None => {
                    d.unset(&key)?;
                }
            },
            _ => {
                d.unset(&key)?;
            }
        }
    }
    Ok(())
}

/// Whether a failing `key` of section `sec` is one `fix` was asked to
/// repair: the section is covered whole, or the key sits in the entry
/// named. A key path's first segment is the section's top-level key, and an
/// entry's name may hold dots (`gate.profiles.my.fast`), so the rest of the
/// path is matched as one dotted name.
fn in_entry(entries: &[(&str, Option<&str>)], sec: &str, key: &[String]) -> bool {
    entries.iter().any(|(name, entry)| {
        *name == sec && entry.is_none_or(|e| key.len() > 1 && agent_settings::registry::under(&key[1..].join("."), e))
    })
}

/// The config of the target at `dir`, as `targets:` in the user file names
/// it. A directory that is no target is exit 2.
pub(super) fn target_config(dir: &Path) -> Result<PathBuf, Failure> {
    retired::targets()
        .into_iter()
        .find(|t| t.matches_dir(dir))
        .map(|t| t.config_path())
        .ok_or_else(|| fail(exit::USAGE, format!("--target {}: not a target; `ways manage target list` lists them", dir.display())))
}

/// Whether every segment of `key` names a text key in `raw`. A key written
/// as `123:` is not one; fix removes it rather than write under it.
fn path_is_text(raw: &Value, key: &[String]) -> bool {
    let mut cur = raw;
    for seg in key {
        let Some(m) = cur.as_mapping() else { return true };
        match m.get(seg.as_str()) {
            Some(c) => cur = c,
            None => return !m.keys().any(|k| !k.is_string() && agent_settings::schema::show(k) == *seg),
        }
    }
    true
}
