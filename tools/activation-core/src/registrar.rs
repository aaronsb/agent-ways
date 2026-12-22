// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The command-line registrar: entries and extensions a harness's own
//! command line manages.
//!
//! The registrar reads first and runs a command only when something must
//! change, because a harness's command can rewrite a whole configuration
//! file even when nothing in it changes. After a write it reads again and
//! reports an entry that is missing or different.

use crate::base::{BaseStore, ExtensionRecord};
use crate::codec::Doc;
use crate::doc::named_decision;
use crate::driver::Context;
use crate::env::Runner;
use crate::link::same_path;
use crate::plan::{Blocker, Mode, State, Step};
use crate::pointer;
use crate::template::Roots;
use harness_api::activation::{Bundle, CommandLine, EnvVar, Extension, Listing, NamedEntry, Read};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn env_of(env: &[EnvVar], roots: &Roots) -> Vec<(String, String)> {
    env.iter().map(|e| (e.name.clone(), roots.plain(&e.value))).collect()
}

fn fill(args: &[String], vars: &[(&str, &str)], roots: &Roots) -> Vec<String> {
    args.iter()
        .map(|a| {
            let mut s = roots.plain(a);
            for (k, v) in vars {
                s = s.replace(&format!("{{{k}}}"), v);
            }
            s
        })
        .collect()
}

fn run(runner: &dyn Runner, program: &str, args: &[String], env: &[(String, String)]) -> Result<String, String> {
    let out = runner.run(program, args, env)?;
    if out.success {
        Ok(out.stdout)
    } else {
        Err(format!("`{program} {}` failed: {}", args.join(" "), out.stderr.trim()))
    }
}

/// A named entry reached through the harness's command line.
pub(crate) struct NamedWork {
    pub step: Step,
    pub calls: Vec<Vec<String>>,
    pub want: Option<Value>,
}

fn read_named(entry: &NamedEntry, cl: &CommandLine, runner: &dyn Runner, roots: &Roots) -> Result<Option<Value>, String> {
    match &cl.read {
        Read::Document { document, pointer: table } => {
            let path = Path::new(&document.path);
            let text = match std::fs::read_to_string(path) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("reading {}: {e}", path.display())),
            };
            let doc = Doc::parse(document.format, &text, path).map_err(|e| e.0)?;
            Ok(doc.get(&pointer::child(table, &entry.name)))
        }
        Read::Command { args, pointer: at } => {
            let args = fill(args, &[("name", &entry.name)], roots);
            let out = runner.run(&cl.program, &args, &env_of(&cl.env, roots))?;
            if !out.success {
                return Ok(None);
            }
            let v: Value = serde_json::from_str(&out.stdout).map_err(|e| format!("`{} {}` printed no JSON: {e}", cl.program, args.join(" ")))?;
            Ok(pointer::get(&v, at).cloned())
        }
    }
}

pub(crate) fn plan_named(entry: &NamedEntry, cl: &CommandLine, mode: Mode, recorded: Option<&Value>, runner: &dyn Runner, roots: &Roots) -> NamedWork {
    let want = (mode == Mode::Converge).then(|| roots.plain_value(&entry.value));
    let subject = format!("{} ({})", entry.name, cl.program);
    let current = match read_named(entry, cl, runner, roots) {
        Ok(c) => c,
        Err(e) => {
            let mut step = Step::new("named-entry", subject, State::Blocked, format!("could not read {}: {e}", entry.name));
            step.blocked_by = Some(Blocker::Reason(e));
            return NamedWork { step, calls: Vec::new(), want };
        }
    };
    let (state, detail) = named_decision(entry, current.as_ref(), want.as_ref(), recorded);
    let json = want.as_ref().map(|w| w.to_string()).unwrap_or_default();
    let vars = [("name", entry.name.as_str()), ("json", json.as_str())];
    let calls = match state {
        State::Add => vec![fill(&cl.add, &vars, roots)],
        State::Replace => vec![fill(&cl.remove, &vars, roots), fill(&cl.add, &vars, roots)],
        State::Remove => vec![fill(&cl.remove, &vars, roots)],
        _ => Vec::new(),
    };
    NamedWork { step: Step::new("named-entry", subject, state, detail), calls, want }
}

pub(crate) fn apply_named(w: &NamedWork, entry: &NamedEntry, cl: &CommandLine, runner: &dyn Runner, roots: &Roots) -> Result<Option<String>, String> {
    if w.calls.is_empty() {
        return Ok(None);
    }
    let env = env_of(&cl.env, roots);
    for args in &w.calls {
        run(runner, &cl.program, args, &env)?;
    }
    let now = read_named(entry, cl, runner, roots)?;
    match (&w.want, now) {
        (Some(want), Some(now)) if now == *want => Ok(Some(format!("registered {}", entry.name))),
        (Some(_), other) => Err(format!("after the write, {} reads {}", entry.name, other.map_or("absent".into(), |v| v.to_string()))),
        (None, None) => Ok(Some(format!("removed {}", entry.name))),
        (None, Some(v)) => Err(format!("after the removal, {} still reads {v}", entry.name)),
    }
}

/// An extension's files rendered, and its version.
pub(crate) struct Rendered {
    pub dir: PathBuf,
    pub files: Vec<(String, String)>,
    pub version: String,
}

/// FNV-1a over the files, in path order: changes exactly when a file does.
fn content_hash(files: &[(String, String)]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut sorted: Vec<&(String, String)> = files.iter().collect();
    sorted.sort();
    for (p, c) in sorted {
        for b in p.bytes().chain([0]).chain(c.bytes()).chain([0]) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

pub(crate) fn render(ext: &Extension, store: &BaseStore, roots: &Roots) -> Rendered {
    match &ext.bundle {
        Bundle::Shipped { folder, version } => Rendered { dir: roots.app.join(folder), files: Vec::new(), version: version.clone() },
        Bundle::Rendered { files, version } => {
            let plain: Vec<(String, String)> = files.iter().map(|f| (f.path.clone(), roots.plain(&f.content))).collect();
            let version = version.replace("{hash}", &content_hash(&plain));
            let files = plain.into_iter().map(|(p, c)| (p, c.replace("{version}", &version))).collect();
            Rendered { dir: store.bundle_dir(&ext.marketplace), files, version }
        }
    }
}

fn listing(l: &Listing, program: &str, env: &[(String, String)], runner: &dyn Runner, vars: &[(&str, &str)], roots: &Roots) -> Result<BTreeMap<String, String>, String> {
    let args = fill(&l.args, vars, roots);
    let out = run(runner, program, &args, env)?;
    let v: Value = serde_json::from_str(&out).map_err(|e| format!("`{program} {}` printed no JSON: {e}", args.join(" ")))?;
    let items = pointer::get(&v, &l.array).and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(items
        .iter()
        .filter_map(|i| {
            let k = pointer::get(i, &l.key)?.as_str()?.to_string();
            let val = pointer::get(i, &l.value).and_then(|x| x.as_str().map(str::to_string).or_else(|| (!x.is_null()).then(|| x.to_string()))).unwrap_or_default();
            Some((k, val))
        })
        .collect())
}

/// The leading dotted version in `out`, such as `2.1.309` in
/// `2.1.309 (Tool)`.
fn version_in(out: &str) -> Option<String> {
    out.split_whitespace()
        .map(|w| w.trim_start_matches('v'))
        .find(|w| w.split('.').count() >= 2 && w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())))
        .map(str::to_string)
}

/// Whether dotted version `a` is older than `b`.
fn older(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a) < parts(b)
}

/// One extension's plan: the step, the calls in order, and what the record
/// becomes.
pub(crate) struct ExtensionWork {
    pub step: Step,
    pub rendered: Rendered,
    pub write_files: bool,
    pub calls: Vec<Vec<String>>,
    pub record: Option<ExtensionRecord>,
}

pub(crate) fn plan_extension(ext: &Extension, mode: Mode, recorded: Option<&ExtensionRecord>, ctx: &Context, roots: &Roots, review: Option<&str>) -> ExtensionWork {
    let runner = ctx.runner;
    let rendered = render(ext, ctx.base, roots);
    let dir = rendered.dir.display().to_string();
    let listed = ext.listed.replace("{id}", &ext.id).replace("{marketplace}", &ext.marketplace);
    let vars = [("id", ext.id.as_str()), ("marketplace", ext.marketplace.as_str()), ("dir", dir.as_str()), ("listed", listed.as_str())];
    let env = env_of(&ext.env, roots);
    let subject = format!("{listed} ({})", ext.program);
    let blocked = |why: String, rendered: Rendered| {
        let mut step = Step::new("extension", subject.clone(), State::Blocked, why.clone());
        step.blocked_by = Some(Blocker::Reason(why));
        ExtensionWork { step, rendered, write_files: false, calls: Vec::new(), record: recorded.cloned() }
    };
    if let (Mode::Converge, Some(floor)) = (mode, &ext.floor) {
        let out = run(runner, &ext.program, &fill(&floor.args, &vars, roots), &env);
        match out.as_deref().ok().and_then(version_in) {
            Some(v) if !older(&v, &floor.min) => {}
            Some(v) => return blocked(format!("pending: {} {v} is older than {}, the oldest that can run {}", ext.program, floor.min, ext.id), rendered),
            None => return blocked(format!("pending: could not read the version of {}", ext.program), rendered),
        }
    }
    let markets = match listing(&ext.markets, &ext.program, &env, runner, &vars, roots) {
        Ok(m) => m,
        Err(e) => return blocked(format!("could not list marketplaces: {e}"), rendered),
    };
    let plugins = match listing(&ext.list, &ext.program, &env, runner, &vars, roots) {
        Ok(m) => m,
        Err(e) => return blocked(format!("could not list extensions: {e}"), rendered),
    };
    let f = |args: &[String]| fill(args, &vars, roots);
    let recorded_dir = recorded.and_then(|r| r.marketplace_dir.clone());
    let market = markets.get(&ext.marketplace);
    let market_ours = market.is_some_and(|src| same_path(Path::new(src), &rendered.dir) || recorded_dir.as_deref().is_some_and(|r| same_path(Path::new(src), Path::new(r))));
    let installed = plugins.get(&listed);
    let mut calls = Vec::new();

    if mode == Mode::Withdraw {
        if market.is_some() && !market_ours {
            let step = Step::new("extension", subject, State::KeptForUser, format!("the {} marketplace is not agent-ways'; it and its extensions are left as they are", ext.marketplace));
            return ExtensionWork { step, rendered, write_files: false, calls, record: None };
        }
        if installed.is_some() {
            calls.push(f(&ext.remove));
        }
        if market_ours {
            calls.push(f(&ext.market_remove));
        }
        let state = if calls.is_empty() { State::Keep } else { State::Remove };
        let step = Step::new("extension", subject, state, if calls.is_empty() { "not installed".to_string() } else { format!("remove {listed} and its marketplace") });
        return ExtensionWork { step, rendered, write_files: false, calls, record: None };
    }

    // The record says it was installed and the harness no longer lists it. The
    // user may have removed it, or an open harness may have written back a
    // configuration from before the install. The listing cannot tell the two
    // apart, so only a request for this target puts it back.
    let removed = !ctx.asked && installed.is_none() && recorded.is_some_and(|r| r.installed);
    let keep_out = || Step::new("extension", subject.clone(), State::KeptForUser, format!("{listed} was removed by hand; `ways manage target add` on this home installs it again"));
    let files_differ = rendered.files.iter().any(|(p, c)| std::fs::read_to_string(rendered.dir.join(p)).ok().as_deref() != Some(c.as_str()));
    let record = Some(ExtensionRecord { marketplace_dir: Some(dir.clone()), installed: true, version: Some(rendered.version.clone()), item: Some(ext.clone()) });
    let (state, detail) = match market {
        Some(src) if !market_ours => {
            let step = Step::new("extension", subject, State::KeptForUser, format!("a {} marketplace from {src}, which agent-ways did not add, is configured; it is left as it is", ext.marketplace));
            return ExtensionWork { step, rendered, write_files: false, calls, record: recorded.cloned() };
        }
        Some(src) if !same_path(Path::new(src), &rendered.dir) => {
            calls.push(f(&ext.market_remove));
            calls.push(f(&ext.market_add));
            calls.push(f(&ext.add));
            (State::Replace, format!("move the {} marketplace from {src} to {dir} and install {listed} again", ext.marketplace))
        }
        None => {
            if removed {
                return ExtensionWork { step: keep_out(), rendered, write_files: false, calls, record: recorded.cloned() };
            }
            calls.push(f(&ext.market_add));
            if installed.is_some_and(|v| *v == rendered.version) {
                (State::Add, format!("add the {} marketplace", ext.marketplace))
            } else {
                if installed.is_some() {
                    calls.push(f(&ext.remove));
                }
                calls.push(f(&ext.add));
                (State::Add, format!("install {listed} {}", rendered.version))
            }
        }
        Some(_) => match installed {
            None if removed => {
                return ExtensionWork { step: keep_out(), rendered, write_files: false, calls, record: recorded.cloned() };
            }
            None => {
                calls.push(f(&ext.add));
                (State::Add, format!("install {listed} {}", rendered.version))
            }
            Some(v) if *v == rendered.version && !files_differ => (State::Keep, format!("{listed} {v} is installed")),
            // The version follows the files, so the harness has these files
            // already: writing them again is enough, and no command runs.
            Some(v) if *v == rendered.version => (State::Refresh, format!("write the files of {listed} {v} again, which differ on disk")),
            Some(v) => {
                match &ext.update {
                    Some(u) => calls.push(f(u)),
                    None => {
                        calls.push(f(&ext.remove));
                        calls.push(f(&ext.add));
                    }
                }
                (State::Refresh, format!("bring {listed} from {v} to {}", rendered.version))
            }
        },
    };
    let mut step = Step::new("extension", subject, state, detail);
    if let (Some(place), true) = (review, state.changes()) {
        if ext.review_hooks.is_empty() {
            step.review.push(format!("every hook of {listed} awaits review in {place}"));
        } else {
            for event in &ext.review_hooks {
                step.review.push(format!("{event} of {listed} awaits review in {place}"));
            }
        }
    }
    ExtensionWork { step, write_files: files_differ && state.changes(), rendered, calls, record }
}

pub(crate) fn apply_extension(w: &ExtensionWork, ext: &Extension, runner: &dyn Runner, roots: &Roots, mode: Mode) -> Result<Option<String>, String> {
    if w.write_files || (mode == Mode::Converge && w.step.state.changes() && !w.rendered.files.is_empty()) {
        let _ = std::fs::remove_dir_all(&w.rendered.dir);
        for (p, c) in &w.rendered.files {
            let path = w.rendered.dir.join(p);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
            }
            std::fs::write(&path, c).map_err(|e| format!("writing {}: {e}", path.display()))?;
        }
    }
    if w.calls.is_empty() {
        return Ok(w.write_files.then(|| format!("wrote the files of {} in {} again", ext.id, w.rendered.dir.display())));
    }
    let env = env_of(&ext.env, roots);
    for args in &w.calls {
        run(runner, &ext.program, args, &env)?;
    }
    if mode == Mode::Withdraw && !w.rendered.files.is_empty() {
        let _ = std::fs::remove_dir_all(&w.rendered.dir);
    }
    let listed = ext.listed.replace("{id}", &ext.id).replace("{marketplace}", &ext.marketplace);
    let dir = w.rendered.dir.display().to_string();
    let vars = [("id", ext.id.as_str()), ("marketplace", ext.marketplace.as_str()), ("dir", dir.as_str()), ("listed", listed.as_str())];
    let now = listing(&ext.list, &ext.program, &env, runner, &vars, roots)?;
    match (mode, now.get(&listed)) {
        (Mode::Converge, Some(v)) if *v == w.rendered.version => Ok(Some(format!("installed {listed} {v}"))),
        (Mode::Converge, other) => Err(format!("after the write, {listed} lists {}", other.map_or("nothing", |v| v.as_str()))),
        (Mode::Withdraw, None) => Ok(Some(format!("removed {listed}"))),
        (Mode::Withdraw, Some(v)) => Err(format!("after the removal, {listed} still lists {v}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_and_compared_by_number() {
        assert_eq!(version_in("2.1.309 (Tool)").as_deref(), Some("2.1.309"));
        assert_eq!(version_in("tool-cli 0.178.0").as_deref(), Some("0.178.0"));
        assert_eq!(version_in("no version"), None);
        assert!(older("2.1.9", "2.1.10") && !older("2.1.10", "2.1.9") && !older("1.0", "1.0"));
    }

    #[test]
    fn the_bundle_hash_follows_every_file() {
        let a = vec![("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string())];
        let b = vec![("b".to_string(), "2".to_string()), ("a".to_string(), "1".to_string())];
        let c = vec![("a".to_string(), "1".to_string()), ("b".to_string(), "3".to_string())];
        assert_eq!(content_hash(&a), content_hash(&b), "order does not matter");
        assert_ne!(content_hash(&a), content_hash(&c));
    }
}
