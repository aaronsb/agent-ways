// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The plan, apply and withdraw driver: the only code that writes a
//! harness's files or runs a harness's registration commands.

use crate::base::{BaseStore, DocBase, TargetRecord};
use crate::doc::{self, DocCtx, DocItem, DocOutcome};
use crate::env::{runs_harness, Processes, Runner};
use crate::link::{self, LinkWork};
use crate::plan::{Applied, Blocker, Mode, Plan, State, Step};
use crate::pointer;
use crate::registrar::{self, ExtensionWork, NamedWork};
use crate::template::Roots;
use crate::Error;
use harness_api::activation::{ActivationSpec, CommandLine, Document, Extension, ItemKind, NamedEntry, Registration};
use harness_api::{Facility, Support, PROTOCOL_VERSION};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What the driver reads besides the spec.
pub struct Context<'a> {
    /// This target's base.
    pub base: &'a BaseStore,
    /// The bases of the other targets the run leaves active.
    pub others: &'a [BaseStore],
    pub processes: &'a dyn Processes,
    pub runner: &'a dyn Runner,
    /// Run steps the running-harness rule blocks.
    pub force: bool,
    /// The facility table to read in place of the harness's registry row.
    pub support: Option<&'a dyn Fn(Facility) -> Support>,
}

/// What a run would do in one target, without doing it.
pub fn plan(spec: &ActivationSpec, mode: Mode, ctx: &Context) -> Result<Plan, Error> {
    Ok(Prepared::new(spec, mode, ctx)?.plan())
}

/// Plan, then do every step that changes something and is not blocked.
/// A document is read again just before it is written, and merged again
/// from what it holds then.
pub fn apply(spec: &ActivationSpec, mode: Mode, ctx: &Context) -> Result<Applied, Error> {
    let prepared = Prepared::new(spec, mode, ctx)?;
    let plan = prepared.plan();
    let mut done = Vec::new();
    let mut failed = Vec::new();
    let mut note = |r: Result<Option<String>, String>| match r {
        Ok(Some(line)) => done.push(line),
        Ok(None) => {}
        Err(e) => failed.push(e),
    };
    let roots = prepared.roots.clone();
    let links = |note: &mut dyn FnMut(Result<Option<String>, String>)| {
        for w in &prepared.links {
            note(link::apply(w));
        }
    };
    if mode == Mode::Converge {
        links(&mut note);
    }
    for unit in &prepared.docs {
        note(prepared.apply_doc(unit, ctx));
    }
    for (w, entry, cl) in &prepared.named {
        if w.step.state.changes() {
            note(registrar::apply_named(w, entry, cl, ctx.runner, &roots));
        }
    }
    for (w, ext) in &prepared.extensions {
        if w.step.state.changes() {
            note(registrar::apply_extension(w, ext, ctx.runner, &roots, mode));
        }
    }
    if mode == Mode::Withdraw {
        links(&mut note);
    }
    ctx.base.write_record(&prepared.record_after(mode))?;
    Ok(Applied { plan, done, failed })
}

struct DocUnit<'a> {
    document: Document,
    items: Vec<DocItem<'a>>,
    base: Option<DocBase>,
    outcome: DocOutcome,
    blocked: bool,
}

struct Prepared<'a> {
    spec: &'a ActivationSpec,
    mode: Mode,
    roots: Roots,
    record: TargetRecord,
    unsupported: Vec<Step>,
    links: Vec<LinkWork>,
    docs: Vec<DocUnit<'a>>,
    named: Vec<(NamedWork, &'a NamedEntry, &'a CommandLine)>,
    extensions: Vec<(ExtensionWork, &'a Extension)>,
}

/// Every pointer of `kind` that names a document slice.
fn doc_slice(kind: &ItemKind) -> Option<(&Document, String)> {
    match kind {
        ItemKind::HookEntries(h) => Some((&h.document, h.pointer.clone())),
        ItemKind::StringSet { document, pointer, .. } | ItemKind::Scalar { document, pointer, .. } => Some((document, pointer.clone())),
        ItemKind::NamedEntry(NamedEntry { via: Registration::Document { document, pointer: table }, name, .. }) => Some((document, pointer::child(table, name))),
        _ => None,
    }
}

/// A spec whose items write under a pointer another item protects fails to
/// plan, and so does a spec of another protocol version.
fn validate(spec: &ActivationSpec) -> Result<(), Error> {
    if spec.protocol != PROTOCOL_VERSION {
        return Err(Error(format!("the {} spec speaks protocol {}; this driver speaks {PROTOCOL_VERSION}", spec.harness, spec.protocol)));
    }
    let protected: Vec<(&Document, &str)> = spec
        .items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Protect { document, pointer } => Some((document, pointer.as_str())),
            _ => None,
        })
        .collect();
    for item in &spec.items {
        if let Some((d, ptr)) = doc_slice(&item.kind) {
            if let Some((_, p)) = protected.iter().find(|(pd, p)| pd.path == d.path && pointer::overlaps(p, &ptr)) {
                return Err(Error(format!("the spec writes {}#{ptr}, under {p}, which it protects", d.path)));
            }
        }
    }
    Ok(())
}

/// What the running-harness rule says about a step that writes `writes`.
struct Rule {
    blocker: Option<Blocker>,
    notes: Vec<String>,
}

fn running_rule(spec: &ActivationSpec, writes: Option<&str>, ctx: &Context) -> Rule {
    let mut rule = Rule { blocker: None, notes: Vec::new() };
    let Some(writes) = writes else { return rule };
    if !spec.running.writes.iter().any(|w| link::same_path(Path::new(w), Path::new(writes))) {
        return rule;
    }
    let procs = match ctx.processes.list() {
        Ok(p) => p,
        Err(e) => {
            let why = format!("the processes on this host cannot be listed ({e}), so a running {} cannot be ruled out", spec.harness.registered().name);
            if ctx.force {
                rule.notes.push(format!("applied under --force: {why}"));
            } else {
                rule.blocker = Some(Blocker::Reason(why));
            }
            return rule;
        }
    };
    let ancestors = ctx.processes.ancestors();
    let running: Vec<_> = procs.iter().filter(|p| runs_harness(p, &spec.running.programs, &spec.running.exclude)).collect();
    for p in running.iter().filter(|p| ancestors.contains(&p.pid)) {
        rule.notes.push(format!("the {} session that started this run (pid {}) is open and can still write {writes} during the step", spec.harness.registered().name, p.pid));
    }
    if let Some(p) = running.iter().find(|p| !ancestors.contains(&p.pid)) {
        if ctx.force {
            rule.notes.push(format!("applied under --force while {} runs as pid {}", spec.harness.registered().name, p.pid));
        } else {
            rule.blocker = Some(Blocker::Process { pid: p.pid, argv: p.argv.clone() });
        }
    }
    rule
}

fn block(step: &mut Step, rule: &Rule, spec: &ActivationSpec) {
    step.notes.extend(rule.notes.iter().cloned());
    if let (Some(b), true) = (&rule.blocker, step.state.changes()) {
        step.state = State::Blocked;
        let name = spec.harness.registered().name;
        let who = match b {
            Blocker::Process { pid, .. } => format!("{name} runs as pid {pid}"),
            Blocker::Reason(r) => r.clone(),
        };
        step.detail = format!("{}; blocked: {who}. Close {name} and run the repair again, or add --force", step.detail);
        step.blocked_by = Some(b.clone());
    }
}

impl<'a> Prepared<'a> {
    fn new(spec: &'a ActivationSpec, mode: Mode, ctx: &Context) -> Result<Prepared<'a>, Error> {
        validate(spec)?;
        let record = ctx.base.read_record()?.unwrap_or_default();
        let roots = Roots { app: PathBuf::from(&spec.app), bin: PathBuf::from(&spec.bin) };
        let registered = spec.harness.registered();
        let support = |f: Facility| ctx.support.map_or_else(|| registered.support(f), |s| s(f));
        let mut prepared = Prepared { spec, mode, roots, record, unsupported: Vec::new(), links: Vec::new(), docs: Vec::new(), named: Vec::new(), extensions: Vec::new() };

        let mut supported = Vec::new();
        for item in &spec.items {
            if let Some(f) = item.needs {
                if let Support::Unsupported(reason) = support(f) {
                    let (kind, subject) = describe(&item.kind);
                    let mut step = Step::new(kind, subject, State::Unsupported, format!("{} does not offer {} ({f}): {reason}", registered.name, f.phrase()));
                    step.blocked_by = Some(Blocker::Reason(reason.to_string()));
                    prepared.unsupported.push(step);
                    continue;
                }
            }
            supported.push(&item.kind);
        }

        // Links: the spec's, then those the record names that it dropped.
        let others: BTreeMap<String, String> = ctx.others.iter().filter_map(|o| o.read_record().ok().flatten()).flat_map(|r| r.links).collect();
        let mut seen: Vec<String> = Vec::new();
        for kind in &supported {
            if let ItemKind::Link { path, folder } = kind {
                let current = prepared.roots.app.join(folder);
                let mut ours_under: Vec<PathBuf> = prepared.record.roots.iter().map(|r| Path::new(r).join(folder)).collect();
                ours_under.push(current.clone());
                let want = (mode == Mode::Converge).then_some(current);
                prepared.links.push(link::plan(Path::new(path), want.as_deref(), &ours_under, &others, mode));
                seen.push(path.clone());
            }
        }
        for (path, folder) in &prepared.record.links {
            if !seen.contains(path) {
                prepared.links.push(link::plan(Path::new(path), None, &[PathBuf::from(folder)], &others, Mode::Withdraw));
            }
        }

        // Documents, in the order the spec first names them.
        let mut order: Vec<Document> = Vec::new();
        for kind in &supported {
            if let Some((d, _)) = doc_slice(kind).or_else(|| match kind {
                ItemKind::Protect { document, pointer } => Some((document, pointer.clone())),
                _ => None,
            }) {
                if !order.contains(d) {
                    order.push(d.clone());
                }
            }
        }
        let review = spec.review.as_deref();
        for document in order {
            let items: Vec<DocItem> = supported
                .iter()
                .filter_map(|kind| match kind {
                    ItemKind::HookEntries(h) if h.document == document => Some(DocItem::Hooks(h)),
                    ItemKind::StringSet { document: d, pointer, values } if *d == document => Some(DocItem::Strings { pointer, values }),
                    ItemKind::Scalar { document: d, pointer, value, only_ours } if *d == document => Some(DocItem::Scalar { pointer, value, only_ours: *only_ours }),
                    ItemKind::NamedEntry(e) => match &e.via {
                        Registration::Document { document: d, pointer } if *d == document => Some(DocItem::Named { entry: e, table: pointer }),
                        _ => None,
                    },
                    ItemKind::Protect { document: d, pointer } if *d == document => Some(DocItem::Protect { pointer }),
                    _ => None,
                })
                .collect();
            let base = ctx.base.read_document(&document.path)?;
            let dctx = DocCtx { mode, current: prepared.roots.clone(), recorded: &prepared.record.roots, review };
            let mut outcome = doc::compute(Path::new(&document.path), document.format, &items, base.as_ref(), &dctx)?;
            let rule = running_rule(spec, outcome.changed().then_some(document.path.as_str()), ctx);
            for s in &mut outcome.steps {
                block(s, &rule, spec);
            }
            let blocked = rule.blocker.is_some() && outcome.changed();
            prepared.docs.push(DocUnit { document, items, base, outcome, blocked });
        }

        for kind in &supported {
            match kind {
                ItemKind::NamedEntry(e) => {
                    if let Registration::Command(cl) = &e.via {
                        let mut w = registrar::plan_named(e, cl, mode, prepared.record.named.get(&e.name), ctx.runner, &prepared.roots);
                        let rule = running_rule(spec, w.step.state.changes().then_some(()).and(cl.writes.as_deref()), ctx);
                        block(&mut w.step, &rule, spec);
                        prepared.named.push((w, e, cl));
                    }
                }
                ItemKind::Extension(ext) => {
                    let mut w = registrar::plan_extension(ext, mode, prepared.record.extensions.get(&ext.id), ctx.base, ctx.runner, &prepared.roots, review);
                    let rule = running_rule(spec, w.step.state.changes().then_some(()).and(ext.writes.as_deref()), ctx);
                    block(&mut w.step, &rule, spec);
                    prepared.extensions.push((w, ext));
                }
                _ => {}
            }
        }
        Ok(prepared)
    }

    fn plan(&self) -> Plan {
        let mut steps = self.unsupported.clone();
        let link_steps = self.links.iter().map(|w| w.step.clone());
        let doc_steps = self.docs.iter().flat_map(|u| u.outcome.steps.iter().cloned());
        let named_steps = self.named.iter().map(|(w, ..)| w.step.clone());
        let ext_steps = self.extensions.iter().map(|(w, _)| w.step.clone());
        match self.mode {
            Mode::Converge => {
                steps.extend(link_steps);
                steps.extend(doc_steps);
                steps.extend(named_steps);
                steps.extend(ext_steps);
            }
            Mode::Withdraw => {
                steps.extend(doc_steps);
                steps.extend(named_steps);
                steps.extend(ext_steps);
                steps.extend(link_steps);
            }
        }
        Plan { harness: self.spec.harness, home: self.spec.home.clone(), mode: self.mode, steps }
    }

    /// Write one document: read it again, merge again from what it holds
    /// now, back it up, write it, and check the user's view is unchanged.
    fn apply_doc(&self, unit: &DocUnit, ctx: &Context) -> Result<Option<String>, String> {
        if unit.blocked {
            return Ok(None);
        }
        let path = Path::new(&unit.document.path);
        let dctx = DocCtx { mode: self.mode, current: self.roots.clone(), recorded: &self.record.roots, review: self.spec.review.as_deref() };
        let fresh = doc::compute(path, unit.document.format, &unit.items, unit.base.as_ref(), &dctx).map_err(|e| e.0)?;
        if fresh.changed() {
            let rule = running_rule(self.spec, Some(&unit.document.path), ctx);
            if rule.blocker.is_some() {
                return Err(format!("{} changed since the plan and a running {} now blocks it; run the repair again", path.display(), self.spec.harness.registered().name));
            }
        }
        let new_base = if self.mode == Mode::Withdraw { DocBase::default() } else { fresh.new_base.clone() };
        let save_base = |b: &DocBase| ctx.base.write_document(&unit.document.path, b).map_err(|e| e.0);
        if !fresh.changed() {
            if unit.base.as_ref() != Some(&new_base) && !(unit.base.is_none() && new_base.is_empty()) {
                save_base(&new_base)?;
            }
            return Ok(None);
        }
        let backup = PathBuf::from(format!("{}.bak", path.display()));
        if let Some(text) = &fresh.text {
            std::fs::write(&backup, text).map_err(|e| format!("backing up {}: {e}", path.display()))?;
        }
        let written = fresh.merged.render();
        let target = agent_settings::writer::resolve(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        agent_settings::writer::write_atomic(&target, &written).map_err(|e| format!("writing {}: {e}", target.display()))?;
        let after_text = std::fs::read_to_string(&target).map_err(|e| format!("reading {} back: {e}", target.display()))?;
        let after = crate::codec::Doc::parse(unit.document.format, &after_text, path).map_err(|e| e.0)?;
        if doc::user_view(&fresh.live.view(), &fresh.claims) != doc::user_view(&after.view(), &fresh.claims) {
            if after_text == written {
                match &fresh.text {
                    Some(t) => std::fs::write(&target, t).map_err(|e| format!("restoring {}: {e}", target.display()))?,
                    None => std::fs::remove_file(&target).map_err(|e| format!("removing {}: {e}", target.display()))?,
                }
                return Err(format!("the merge changed fields of {} that are not agent-ways'; reverted from {}. This is a bug in the merge", path.display(), backup.display()));
            }
            return Err(format!("{} changed while it was written and does not hold the user's view it held before; it is left as it is, and the backup is {}", path.display(), backup.display()));
        }
        save_base(&new_base)?;
        Ok(Some(format!("wrote {}; backup at {}", path.display(), backup.display())))
    }

    fn record_after(&self, mode: Mode) -> TargetRecord {
        if mode == Mode::Withdraw {
            return TargetRecord::default();
        }
        let mut record = TargetRecord { roots: vec![self.spec.app.clone()], ..TargetRecord::default() };
        for w in &self.links {
            if let (Some(want), State::Add | State::Keep | State::Replace) = (&w.want, w.step.state) {
                record.links.insert(w.path.display().to_string(), want.display().to_string());
            }
        }
        for (w, e, _) in &self.named {
            let kept = w.step.state == State::Keep && self.record.named.contains_key(&e.name);
            if let (Some(v), true) = (&w.want, matches!(w.step.state, State::Add | State::Replace) || kept) {
                record.named.insert(e.name.clone(), v.clone());
            } else if let (State::Blocked | State::KeptForUser, Some(v)) = (w.step.state, self.record.named.get(&e.name)) {
                record.named.insert(e.name.clone(), v.clone());
            }
        }
        for (w, ext) in &self.extensions {
            let rec = match w.step.state {
                State::Add | State::Refresh | State::Replace | State::Keep => w.record.clone(),
                _ => self.record.extensions.get(&ext.id).cloned(),
            };
            if let Some(r) = rec {
                record.extensions.insert(ext.id.clone(), r);
            }
        }
        record
    }
}

/// An item's kind name and subject, for a step that does not run.
fn describe(kind: &ItemKind) -> (&'static str, String) {
    match kind {
        ItemKind::Link { path, .. } => ("link", path.clone()),
        ItemKind::HookEntries(h) => ("hook-entries", format!("{}#{}", h.document.path, h.pointer)),
        ItemKind::StringSet { document, pointer, .. } => ("string-set", format!("{}#{pointer}", document.path)),
        ItemKind::Scalar { document, pointer, .. } => ("scalar", format!("{}#{pointer}", document.path)),
        ItemKind::NamedEntry(e) => ("named-entry", e.name.clone()),
        ItemKind::Extension(e) => ("extension", e.id.clone()),
        ItemKind::Protect { document, pointer } => ("protect", format!("{}#{pointer}", document.path)),
    }
}
