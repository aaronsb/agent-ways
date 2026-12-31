// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Property mode: one key at a time, reporting through exit codes.

use super::*;

// ── property mode ──────────────────────────────────────────────

pub fn get(key: &str, as_json: bool, file: Option<&Path>, project: Option<&Path>) -> Out {
    let reg = registry();
    let b = lookup(&reg, key)?;
    let layers = layers_for(file, project)?;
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

pub fn list(prefix: Option<&str>, as_json: bool, effective: bool, file: Option<&Path>, project: Option<&Path>) -> Out {
    let reg = registry();
    let prefix = prefix.unwrap_or("");
    let layers = layers_for(file, project)?;
    report(&layers);
    let keys = concrete(&reg, prefix, &layers);
    if keys.is_empty() {
        return Err(fail(exit::USAGE, format!("no key under {prefix}; `ways settings list` names the keys")));
    }
    if !as_json {
        for b in &keys {
            let r = resolve(b.spec, &b.bound, &layers);
            if b.spec.kind != Kind::Secret || r.value.is_some() {
                println!("{}={}", r.name, plain(r.value.as_ref()));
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
        described.insert(r.name.clone(), describe(&r, b.spec, &layers, &b.bound));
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
        write_file(&path, false, &[(file_key(&b), v)]).map_err(|f| fail(f.code, format!("{key}: {}", f.message)))?;
        touched(LayerScope::Target, &path, false);
        return Ok(());
    }
    let (path, scope) = target_file(&b, project)?;
    if b.name() == "gate.engine" {
        // The engine and the judge mod's wanted state, in their order
        // (ADR-512 item 4).
        super::engine::report(&super::write_engine(Some(value))?);
    } else {
        write_file(&path, is_sensor_key(&b), &[(file_key(&b), v)]).map_err(|f| fail(f.code, format!("{key}: {}", f.message)))?;
        touched(scope, &path, false);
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
        // A renamed key goes under its old name too, which the layer would
        // otherwise still be read by.
        //
        // References:
        // - ADR-417 item 1: a renamed key is read under both names for a while.
        let mut edits = vec![(file_key(&b), None)];
        edits.extend(b.spec.was_path().map(|w| (w, None)));
        edit_checked(&path, is_sensor_key(&b), &edits, None, |_| Ok(()))?.map_err(|e| fail(exit::REJECTED, format!("{key}: {e}")))?;
        touched(scope, &path, false);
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

/// Bare `ways settings`: the settings screens on a terminal, `list` in a
/// pipe (ADR-503 §9).
pub fn bare() -> Out {
    use std::io::IsTerminal;
    if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
        return super::tui::open(&super::tui::Open::default());
    }
    list(None, false, false, None, None)
}

