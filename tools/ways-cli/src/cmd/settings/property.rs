// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Property mode: one key at a time, reporting through exit codes.

use super::*;

// ── property mode ──────────────────────────────────────────────

pub fn get(key: &str, as_json: bool, file: Option<&Path>, project: Option<&Path>, harness: Option<HarnessKind>) -> Out {
    let reg = registry();
    let b = lookup(&reg, key)?;
    let layers = layers_for(file, project, Asked::of(&reg, key).harness(harness))?;
    report(&layers);
    let r = resolve(b.spec, &b.bound, &layers);
    if as_json {
        let mut d = describe(&r, b.spec, &layers, &b.bound);
        d["key"] = json!(r.name);
        println!("{}", serde_json::to_string_pretty(&d).unwrap_or_default());
    } else {
        println!("{}", plain(r.value.as_ref()));
    }
    Ok(())
}

/// The keys under `prefix`. Under a former name they are printed by their
/// former names, with the values in force for the agent it was for: that is
/// how an attend mod or an attend from before the core names asks.
pub fn list(prefix: Option<&str>, as_json: bool, effective: bool, file: Option<&Path>, project: Option<&Path>, harness: Option<HarnessKind>) -> Out {
    let reg = registry();
    let prefix = prefix.unwrap_or("");
    let asked = Asked::of(&reg, prefix);
    let layers = layers_for(file, project, asked.harness(harness))?;
    report(&layers);
    let keys = concrete(&reg, &asked.name, &layers);
    if keys.is_empty() {
        return Err(fail(exit::USAGE, format!("no key under {prefix}; `ways settings list` names the keys")));
    }
    if !as_json {
        for b in &keys {
            let r = resolve(b.spec, &b.bound, &layers);
            if b.spec.kind != Kind::Secret || r.value.is_some() {
                println!("{}={}", asked.spell(&r.name), plain(r.value.as_ref()));
            }
        }
        return Ok(());
    }
    // ADR-185 §3: the stored view holds what the files set, one fragment per
    // file, keyed by its path; --effective holds every key resolved, one
    // fragment per file kind. Each fragment has its file's shape.
    let mut fragment = serde_json::Map::new();
    let mut described = serde_json::Map::new();
    for b in &keys {
        let r = resolve(b.spec, &b.bound, &layers);
        let stored = r.layer.is_some();
        if !effective && !stored {
            continue;
        }
        if let (Some(v), true) = (&r.value, b.spec.computed.is_none()) {
            let (group, at) = match (effective, layer_label(&r, &layers).1) {
                (false, Some(path)) => (path, file_key(b)),
                _ => (b.spec.file.to_string(), r.path.clone()),
            };
            let file = fragment.entry(group).or_insert_with(|| json!({}));
            insert_path(file, &at, to_json(v));
        }
        described.insert(asked.spell(&r.name), describe(&r, b.spec, &layers, &b.bound));
    }
    let doc = json!({ "view": if effective { "effective" } else { "stored" }, "fragment": fragment, "keys": described });
    println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
    Ok(())
}

/// The settings file of the agent home `dir`, for a key written there. It
/// holds the ways file's keys that a user or a target may set.
fn agent_file(b: &Bound, dir: &Path) -> Result<PathBuf, Failure> {
    let path = super::maintain::target_config(dir)?;
    if b.spec.file != ways_core::settings::FILE || is_sensor_key(b) || !matches!(b.spec.scope, Scope::Both | Scope::Machine) {
        return Err(fail(exit::USAGE, format!("{} is not set per agent home; drop --target", b.name())));
    }
    // An option of attend's is written there to reach that home alone.
    let shared = super::retired::targets().iter().find(|t| t.matches_dir(dir)).and_then(shared_with).filter(|_| b.spec.section == ways_core::settings::ATTEND_SECTION);
    if let Some(why) = shared {
        return Err(fail(exit::USAGE, format!("{}: {why}, so no value there is for one home; nothing written. Give the home a settings file of its own, or drop --target to set it for every agent", b.name())));
    }
    Ok(path)
}

/// Writes `key` to the user file, to `project`'s, or to the settings of the
/// agent home `target`. A write for an agent home reports no override: the
/// layers this process reads may be another agent's.
///
/// A key given by a former name is written by its core name. Where that name
/// was one agent's, the write goes to that agent's home, so it reaches no
/// other ([`destination`]).
pub fn set(key: &str, value: &str, project: Option<&Path>, target: Option<&Path>) -> Out {
    let project = resolve_project(project)?;
    let project = project.as_deref();
    let reg = registry();
    let b = lookup(&reg, key)?;
    super::engine::refuse(&b.name())?;
    refuse_mixed_wildcard(&b)?;
    let layers = live_layers(project_dir(project).as_deref());
    let v = b
        .spec
        .parse_cli(value, &layers, &b.bound)
        .map_err(|m| fail(exit::REJECTED, format!("{key}: {m}; `ways settings help {key}`")))?;
    let only = agent_named(&reg, key);
    // Where it goes, before anything is written: a key no home or project
    // keeps is refused for one here, whatever writes it.
    let (path, scope) = match target {
        Some(dir) => {
            refuse_other_agent(&b, key, only, dir)?;
            (agent_file(&b, dir)?, LayerScope::Target)
        }
        None => destination(&b, only, project).map_err(|f| fail(f.code, format!("{key}: {}", f.message.replace("<value>", &crate::cmd::lifecycle::shell_word(value)))))?,
    };
    if b.name() == "gate.engine" {
        // The engine and the judge mod's wanted state, in their order
        // (ADR-512 item 4).
        super::engine::report(&super::write_engine(Some(value))?);
        return report_override(&b, key, &path, project, ways_core::config::current_harness());
    }
    let gone = held_elsewhere(&b, &path);
    write_file(&path, is_sensor_key(&b), &[(file_key(&b), v)]).map_err(|f| fail(f.code, format!("{key}: {}", f.message)))?;
    touched(scope, &path, false);
    if reg.former(key).is_some() {
        let name = b.name();
        let all = format!("`ways settings set {name} {}` sets it for every agent", crate::cmd::lifecycle::shell_word(value));
        match (only, target) {
            (Some(h), None) => eprintln!("{key} is now {name}, set for {} in this home alone{}; {all}", h.registered().name, other_homes(h)),
            (_, Some(_)) => eprintln!("{key} is now {name}, set for this home alone; {all}"),
            (None, None) => eprintln!("{key} is now {name}, which every agent reads"),
        }
    }
    say_removed(&b, &gone);
    let home = own_home_dir(only).or(target.map(Path::to_path_buf));
    super::agents::unavailable(&b.name(), home.as_deref());
    match target {
        Some(_) => Ok(()),
        None => report_override(&b, key, &path, project, only.unwrap_or_else(ways_core::config::current_harness)),
    }
}

/// Exit 4 where the value just written to `path` is not the one `harness`
/// reads.
fn report_override(b: &Bound, key: &str, path: &Path, project: Option<&Path>, harness: HarnessKind) -> Out {
    match overridden(b, path, project, harness) {
        Some(why) => Err(fail(exit::OVERRIDDEN, format!("{key} written to {}, but {why}", path.display()))),
        None => Ok(()),
    }
}

fn own_home_dir(only: Option<HarnessKind>) -> Option<PathBuf> {
    only.and_then(|h| own_home(h).ok()).map(|(dir, _)| dir)
}

/// What a write to one home of `harness` says of its other homes.
fn other_homes(harness: HarnessKind) -> String {
    let own = own_home_dir(Some(harness)).unwrap_or_default();
    let others: Vec<String> =
        super::retired::targets().iter().filter(|t| t.harness_kind() == Some(harness) && !t.matches_dir(&own)).map(|t| t.dir().display().to_string()).collect();
    match others.is_empty() {
        true => String::new(),
        false => format!(" and not in {} (`--target <home>` sets it there)", others.join(", ")),
    }
}

/// Refuse a name that was one agent's for the home `dir` of another.
fn refuse_other_agent(b: &Bound, key: &str, only: Option<HarnessKind>, dir: &Path) -> Out {
    let home = super::retired::targets().iter().find(|t| t.matches_dir(dir)).and_then(|t| t.harness_kind());
    match (only, home) {
        (Some(h), Some(at)) if h != at => Err(fail(
            exit::USAGE,
            format!(
                "{key}: that name is {}'s, and {} is a {} home; nothing written. Name the option {} to change it there",
                h.registered().name,
                dir.display(),
                at.registered().name,
                b.name()
            ),
        )),
        _ => Ok(()),
    }
}

/// Removes `key` from the user file, from `project`'s, or from the settings
/// of the agent home `target`, under every name the file may hold it, which
/// the layer would otherwise still be read by. By a former name that was one
/// agent's, only what that agent alone reads goes ([`unset_for`]).
pub fn unset(key: &str, project: Option<&Path>, target: Option<&Path>) -> Out {
    let project = resolve_project(project)?;
    let project = project.as_deref();
    let reg = registry();
    let b = lookup(&reg, key)?;
    if matches!(b.spec.kind, Kind::ReadOnly | Kind::Secret) {
        return Err(fail(exit::REJECTED, format!("{key} is changed by its action command; `ways settings help {key}`")));
    }
    super::engine::refuse(&b.name())?;
    let only = agent_named(&reg, key);
    let (path, scope) = match (target, only) {
        (Some(dir), _) => {
            refuse_other_agent(&b, key, only, dir)?;
            (agent_file(&b, dir)?, LayerScope::Target)
        }
        (None, Some(harness)) => return unset_for(&b, key, harness, project),
        (None, None) => target_file(&b, project)?,
    };
    if b.name() == "gate.engine" {
        super::engine::report(&super::write_engine(None)?);
    } else {
        let gone = held_elsewhere(&b, &path);
        edit_checked(&path, is_sensor_key(&b), &[(file_key(&b), None)], None, |_| Ok(()))?.map_err(|e| fail(exit::REJECTED, format!("{key}: {e}")))?;
        touched(scope, &path, false);
        say_removed(&b, &gone);
    }
    if target.is_some() {
        return Ok(());
    }
    let layers = live_layers(project_dir(project).as_deref());
    let r = resolve(b.spec, &b.bound, &layers);
    if let Some(p) = r.layer.and_then(|i| layers[i].path.clone()) {
        if is_higher(&layers, &p, &path) {
            return Err(fail(exit::OVERRIDDEN, format!("{key} removed from {}, but {} still sets it", path.display(), p.display())));
        }
    }
    Ok(())
}

/// Take out what `harness` alone reads of `b`: its own former names in the
/// user file, or with `project` in that one, and without it the option in
/// the settings of the agent's home. A value under the core name is every
/// agent's, so it stays, and where it still decides the option, exit 4 names
/// it. So no other agent is switched on or off.
fn unset_for(b: &Bound, key: &str, harness: HarnessKind, project: Option<&Path>) -> Out {
    let schema = &ways_core::settings::SCHEMA;
    let core = file_key(b);
    let olds = schema.spellings(b.spec.file, &core).map(|(_, olds)| olds).unwrap_or_default();
    let own: Vec<Vec<String>> = olds
        .iter()
        .filter(|p| ways_core::settings::FORMER.iter().any(|f| f.agent == harness.as_str() && f.core_form(p).is_some()))
        .cloned()
        .collect();
    let (shared, scope) = match project {
        Some(p) => (ways_core::settings::project_file(p), LayerScope::Project),
        None => (ways_core::paths::user_config(), LayerScope::User),
    };
    let mut files = vec![(shared, scope, own)];
    match own_home(harness) {
        Ok((_, t)) if project.is_none() => files.push((t.config_path(), LayerScope::Target, std::iter::once(core).chain(olds).collect())),
        Err(NoHome::Shared(why)) if project.is_none() => {
            return Err(fail(
                exit::USAGE,
                format!("{key}: that name is {}'s, and {why}; nothing written. `ways settings unset {}` removes it for every agent", harness.registered().name, b.name()),
            ))
        }
        _ => {}
    }
    let layers = live_layers_for(harness, project_dir(project).as_deref());
    let before = resolve(b.spec, &b.bound, &layers).value;
    let mut texts = Vec::new();
    for (path, _, names) in files.iter().filter(|(p, _, _)| p.is_file()) {
        // A file no edit can be made in is reported by its write.
        let text = std::fs::read(path).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
        let Ok(mut doc) = agent_settings::yaml_edit::Doc::parse(text.strip_prefix('\u{feff}').unwrap_or(&text)) else { continue };
        if names.iter().all(|n| doc.unset(n).is_ok()) {
            texts.push((path.clone(), doc.text()));
        }
    }
    if let Some(why) = would_start(&texts, project_dir(project).as_deref(), |_| false) {
        return Err(fail(exit::REJECTED, format!("{key}: nothing written, since this {why}")));
    }
    for (path, scope, names) in &files {
        // A missing file has nothing to take out, and is not made.
        if !path.is_file() {
            continue;
        }
        let (gone, changed) = agent_settings::writer::edit_file(path, header_for(path), |d| {
            let mut gone = Vec::new();
            for n in names {
                if let Some(v) = d.get(n).cloned() {
                    d.unset(n)?;
                    gone.push((n.join("."), v));
                }
            }
            Ok(gone)
        })
        .map_err(write_failed)?;
        if changed {
            touched(*scope, path, false);
        }
        for (n, v) in gone {
            eprintln!("removed {n} ({})", plain(Some(&v)));
        }
    }
    let name = harness.registered().name;
    let layers = live_layers_for(harness, project_dir(project).as_deref());
    let r = resolve(b.spec, &b.bound, &layers);
    let Some(l) = r.layer.map(|i| &layers[i]) else { return Ok(()) };
    let written = files.iter().any(|(p, _, _)| l.path.as_deref() == Some(p));
    let above = files.iter().any(|(p, _, _)| l.path.as_deref().is_some_and(|at| is_higher(&layers, at, p)));
    if !(written || above) {
        return Ok(());
    }
    let at = match l.scope {
        LayerScope::Project => project_dir(project).map(|p| format!(" --project {}", word(&p))).unwrap_or_default(),
        LayerScope::Target => own_home_dir(Some(harness)).map(|p| format!(" --target {}", word(&p))).unwrap_or_default(),
        LayerScope::User => String::new(),
    };
    let whom = if l.scope == LayerScope::Target { "" } else { " for every agent" };
    let file = l.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    let still = if r.value == before { "still" } else { "now" };
    Err(fail(
        exit::OVERRIDDEN,
        format!("{key}: {} is {still} {} for {name}, from {file}; `ways settings unset {}{at}` removes it{whom}", r.name, plain(r.value.as_ref()), r.name),
    ))
}

/// What the file at `path` holds for `b` under another name than the one a
/// write uses: each name with its value.
fn held_elsewhere(b: &Bound, path: &Path) -> Vec<(String, Value)> {
    if b.spec.file != ways_core::settings::FILE {
        return Vec::new();
    }
    let Some((_, olds)) = ways_core::settings::SCHEMA.spellings(b.spec.file, &file_key(b)) else { return Vec::new() };
    let text = std::fs::read(path).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
    let Ok(doc) = agent_settings::load::parse_text(&text, None) else { return Vec::new() };
    olds.into_iter().filter_map(|p| Some((p.join("."), agent_settings::yaml_edit::value_at(&doc, &p)?.clone()))).collect()
}

/// Say on stderr which former names a write of `b` for every agent took out
/// of the file: each could be another agent's value.
fn say_removed(b: &Bound, gone: &[(String, Value)]) {
    for (old, v) in gone {
        eprintln!("removed {old} ({}), which {} replaces", plain(Some(v)), b.name());
    }
}

/// Bare `ways settings`: the settings screens on a terminal, `list` in a
/// pipe (ADR-503 §9).
pub fn bare() -> Out {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
        return super::tui::open(&super::tui::Open::default());
    }
    list(None, false, false, None, None, None)
}

