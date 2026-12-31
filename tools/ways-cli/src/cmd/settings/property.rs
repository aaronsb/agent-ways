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
    Ok(path)
}

/// Writes `key` to the user file, to `project`'s, or to the settings of the
/// agent home `target`. A write for an agent home reports no override: the
/// layers this process reads may be another agent's.
///
/// A key given by a former name is written by its core name, and what the
/// write says on stderr names both ([`renamed`]).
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
    if let Some(dir) = target {
        let path = agent_file(&b, dir)?;
        let gone = held_elsewhere(&b, &path);
        write_file(&path, false, &[(file_key(&b), v)]).map_err(|f| fail(f.code, format!("{key}: {}", f.message)))?;
        touched(LayerScope::Target, &path, false);
        renamed(&reg, key, &b, &gone, LayerScope::Target);
        super::agents::unavailable(&b.name(), Some(dir));
        return Ok(());
    }
    let (path, scope) = target_file(&b, project)?;
    if b.name() == "gate.engine" {
        // The engine and the judge mod's wanted state, in their order
        // (ADR-512 item 4).
        super::engine::report(&super::write_engine(Some(value))?);
    } else {
        let gone = held_elsewhere(&b, &path);
        write_file(&path, is_sensor_key(&b), &[(file_key(&b), v)]).map_err(|f| fail(f.code, format!("{key}: {}", f.message)))?;
        touched(scope, &path, false);
        renamed(&reg, key, &b, &gone, scope);
        super::agents::unavailable(&b.name(), None);
    }
    if let Some(why) = overridden(&b, &path, project) {
        return Err(fail(exit::OVERRIDDEN, format!("{key} written to {}, but {why}", path.display())));
    }
    Ok(())
}

pub fn unset(key: &str, project: Option<&Path>, target: Option<&Path>) -> Out {
    let project = resolve_project(project)?;
    let project = project.as_deref();
    let reg = registry();
    let b = lookup(&reg, key)?;
    if matches!(b.spec.kind, Kind::ReadOnly | Kind::Secret) {
        return Err(fail(exit::REJECTED, format!("{key} is changed by its action command; `ways settings help {key}`")));
    }
    super::engine::refuse(&b.name())?;
    let (path, scope) = match target {
        Some(dir) => (agent_file(&b, dir)?, LayerScope::Target),
        None => target_file(&b, project)?,
    };
    if b.name() == "gate.engine" {
        super::engine::report(&super::write_engine(None)?);
    } else {
        // The edit clears every name the file may hold the key under, which
        // the layer would otherwise still be read by.
        let gone = held_elsewhere(&b, &path);
        edit_checked(&path, is_sensor_key(&b), &[(file_key(&b), None)], None, |_| Ok(()))?.map_err(|e| fail(exit::REJECTED, format!("{key}: {e}")))?;
        touched(scope, &path, false);
        renamed(&reg, key, &b, &gone, scope);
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

/// Say on stderr that `key`, a former name, is `b` now, and which former
/// names the write took out of the file. A core option holds for every
/// agent, so either can change what another agent reads.
///
/// References:
/// - ADR-521 item 1: new writes use the core name, and a value for one
///   agent goes in the settings file of its home.
fn renamed(reg: &Registry, key: &str, b: &Bound, gone: &[(String, Value)], scope: LayerScope) {
    let name = b.name();
    if reg.former(key).is_some() {
        let whom = match scope {
            LayerScope::Target => "",
            LayerScope::Project => ", which every agent reads in this project",
            LayerScope::User => ", which every agent reads; `--target <home>` sets it for one",
        };
        eprintln!("{key} is now {name}{whom}");
    }
    for (old, v) in gone {
        eprintln!("removed {old} ({}), which {name} replaces", plain(Some(v)));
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

