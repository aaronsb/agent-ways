// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The plan, apply and withdraw driver: the only code that writes a
//! harness's files or runs a harness's registration commands.

use crate::base::{BaseStore, DocBase, NamedRecord, TargetRecord};
use crate::doc::{self, DocCtx, DocItem, DocOutcome};
use crate::env::{runs_harness, Processes, Runner};
use crate::link::{self, LinkWork};
use crate::plan::{Applied, Blocker, Mode, Plan, State, Step};
use crate::pointer;
use crate::registrar::{self, ExtensionWork, NamedWork};
use crate::template::Roots;
use crate::Error;
use harness_api::activation::{ActivationSpec, Document, Extension, ItemKind, NamedEntry, Registration};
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
    /// The operator asked for this one target, so an extension that was
    /// removed by hand is installed again. A repair or an update that runs
    /// over every target leaves this off.
    pub asked: bool,
    /// The facility table to read in place of the harness's registry row.
    pub support: Option<&'a dyn Fn(Facility) -> Support>,
}

/// What a run would do in one target, without doing it.
pub fn plan(spec: &ActivationSpec, mode: Mode, ctx: &Context) -> Result<Plan, Error> {
    Ok(Prepared::new(spec, mode, ctx)?.plan())
}

/// Plan, then do every step that changes something and is not blocked.
/// A document is read again just before it is written, and merged again
/// from what it holds then. The record written after keeps every entry
/// whose step was blocked, failed or left for the user, so a later run
/// finds it again.
pub fn apply(spec: &ActivationSpec, mode: Mode, ctx: &Context) -> Result<Applied, Error> {
    let prepared = Prepared::new(spec, mode, ctx)?;
    let plan = prepared.plan();
    let mut done = Vec::new();
    let mut failed = Vec::new();
    let mut note = |r: Result<Option<String>, String>| match r {
        Ok(Some(line)) => {
            done.push(line);
            true
        }
        Ok(None) => true,
        Err(e) => {
            failed.push(e);
            false
        }
    };
    let roots = prepared.roots.clone();
    let mut ok = Done {
        links: vec![true; prepared.links.len()],
        docs: vec![true; prepared.docs.len()],
        named: vec![true; prepared.named.len()],
        extensions: vec![true; prepared.extensions.len()],
    };
    if mode == Mode::Converge {
        for (i, w) in prepared.links.iter().enumerate() {
            ok.links[i] = note(link::apply(w));
        }
    }
    for (i, unit) in prepared.docs.iter().enumerate() {
        ok.docs[i] = note(prepared.apply_doc(unit, ctx));
    }
    for (i, u) in prepared.named.iter().enumerate() {
        if u.work.step.state.changes() {
            let Registration::Command(cl) = &u.entry.via else { continue };
            ok.named[i] = note(registrar::apply_named(&u.work, &u.entry, cl, ctx.runner, &roots));
        }
    }
    for (i, u) in prepared.extensions.iter().enumerate() {
        if u.work.step.state.changes() {
            ok.extensions[i] = note(copied(u.copy.as_deref()).and_then(|bak| {
                let done = registrar::apply_extension(&u.work, &u.ext, ctx.runner, &roots, u.mode);
                done.map_err(|e| bak.map_or_else(|| e.clone(), |b| format!("{e}\nThe file from before the commands ran is {}", b.display())))
            }));
        }
    }
    if mode == Mode::Withdraw {
        for (i, w) in prepared.links.iter().enumerate() {
            ok.links[i] = note(link::apply(w));
        }
    }
    ctx.base.write_record(&prepared.record_after(&ok, ctx.base)?)?;
    Ok(Applied { plan, done, failed })
}

/// Which units of a run applied without an error, by position.
struct Done {
    links: Vec<bool>,
    docs: Vec<bool>,
    named: Vec<bool>,
    extensions: Vec<bool>,
}

struct DocUnit<'a> {
    document: Document,
    items: Vec<DocItem<'a>>,
    base: Option<DocBase>,
    outcome: DocOutcome,
    blocked: bool,
    /// Why a slice of an item left out as unsupported is withdrawn, by
    /// pointer.
    why: BTreeMap<String, String>,
}

/// A named entry registered through a harness's command line: one the spec
/// names, or one the record holds that the spec no longer reaches, which
/// is withdrawn.
struct NamedUnit {
    work: NamedWork,
    entry: NamedEntry,
}

/// An extension the spec names, or one the record holds that the spec no
/// longer reaches, which is withdrawn (`mode`).
struct ExtensionUnit {
    work: ExtensionWork,
    ext: Extension,
    mode: Mode,
    /// The document its commands rewrite, to copy before they run.
    copy: Option<PathBuf>,
}

struct Prepared<'a> {
    spec: &'a ActivationSpec,
    mode: Mode,
    roots: Roots,
    record: TargetRecord,
    unsupported: Vec<Step>,
    /// The document slices of each item left out as unsupported, with the
    /// reason: what the record holds of them is withdrawn for it.
    unsupported_slices: Vec<(Document, String, String)>,
    links: Vec<LinkWork>,
    docs: Vec<DocUnit<'a>>,
    named: Vec<NamedUnit>,
    extensions: Vec<ExtensionUnit>,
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

/// Where the backup of the document at `path` goes.
fn backup_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak", path.display()))
}

/// Copy `doc`, with its permissions, to its backup. An empty document is
/// not copied: a write cut short leaves one, and the backup from before
/// that write is the one worth keeping.
fn copied(doc: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let Some(doc) = doc.filter(|d| has_text(d)) else { return Ok(None) };
    let backup = backup_path(doc);
    std::fs::copy(doc, &backup).map_err(|e| format!("backing up {}: {e}", doc.display()))?;
    Ok(Some(backup))
}

fn has_text(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() > 0)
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
        step.detail = format!("{}; blocked: {who}. Close {name} and run this again", step.detail);
        step.forceable = true;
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
        let mut prepared = Prepared { spec, mode, roots, record, unsupported: Vec::new(), unsupported_slices: Vec::new(), links: Vec::new(), docs: Vec::new(), named: Vec::new(), extensions: Vec::new() };

        // The items this run converges. A withdrawal reaches every item,
        // whatever the facility table says; converging leaves out an item
        // whose facility is unsupported, and what the record holds of it is
        // withdrawn below as of an item the spec dropped.
        let mut supported = Vec::new();
        for item in &spec.items {
            if let (Mode::Converge, Some(f)) = (mode, item.needs) {
                if let Support::Unsupported(reason) = support(f) {
                    let (kind, subject) = describe(&item.kind);
                    let why = format!("{} does not offer {} ({f}): {reason}", registered.name, f.phrase());
                    if let Some((d, ptr)) = doc_slice(&item.kind) {
                        prepared.unsupported_slices.push((d.clone(), ptr, why.clone()));
                    }
                    let mut step = Step::new(kind, subject, State::Unsupported, why);
                    step.blocked_by = Some(Blocker::Reason(reason.to_string()));
                    prepared.unsupported.push(step);
                    continue;
                }
            }
            supported.push(&item.kind);
        }

        // Links: the spec's, then those the record names that it dropped.
        // A record of another target that cannot be read keeps every link a
        // withdrawal would remove.
        let mut others: BTreeMap<String, String> = BTreeMap::new();
        let mut unread: Vec<String> = Vec::new();
        for o in ctx.others {
            match o.read_record() {
                Ok(r) => others.extend(r.into_iter().flat_map(|r| r.links)),
                Err(e) => unread.push(e.0),
            }
        }
        let mut seen: Vec<String> = Vec::new();
        for kind in &supported {
            if let ItemKind::Link { path, folder } = kind {
                let current = prepared.roots.app.join(folder);
                let mut ours_under: Vec<PathBuf> = prepared.record.roots.iter().map(|r| Path::new(&r.app).join(folder)).collect();
                ours_under.push(current.clone());
                let want = (mode == Mode::Converge).then_some(current);
                prepared.links.push(link::plan(Path::new(path), want.as_deref(), &ours_under, &others, &unread, mode));
                seen.push(path.clone());
            }
        }
        for (path, folder) in &prepared.record.links {
            if !seen.contains(path) {
                prepared.links.push(link::plan(Path::new(path), None, &[PathBuf::from(folder)], &others, &unread, Mode::Withdraw));
            }
        }

        // Documents, in the order the spec first names them, then each
        // document the record holds a base for that the spec no longer
        // reaches: the merge withdraws every slice its base records.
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
        for (path, format) in &prepared.record.documents {
            if !order.iter().any(|d| d.path == *path) {
                order.push(Document { path: path.clone(), format: *format });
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
            let why: BTreeMap<String, String> = prepared.unsupported_slices.iter().filter(|(d, ..)| *d == document).map(|(_, p, w)| (p.clone(), w.clone())).collect();
            let dctx = DocCtx { mode, current: prepared.roots.clone(), recorded: &prepared.record.roots, review, why: &why };
            let mut outcome = doc::compute(Path::new(&document.path), document.format, &items, base.as_ref(), &dctx)?;
            let rule = running_rule(spec, outcome.changed().then_some(document.path.as_str()), ctx);
            for s in &mut outcome.steps {
                block(s, &rule, spec);
            }
            let blocked = rule.blocker.is_some() && outcome.changed();
            prepared.docs.push(DocUnit { document, items, base, outcome, blocked, why });
        }

        // Named entries and extensions through the command line: the
        // spec's, then each the record holds that the spec no longer
        // reaches, withdrawn with the item the record kept.
        let mut named: Vec<(&NamedEntry, Mode)> = Vec::new();
        let mut extensions: Vec<(&Extension, Mode)> = Vec::new();
        for kind in &supported {
            match kind {
                ItemKind::NamedEntry(e) if matches!(e.via, Registration::Command(_)) => named.push((e, mode)),
                ItemKind::Extension(ext) => extensions.push((ext, mode)),
                _ => {}
            }
        }
        let record = &prepared.record;
        let dropped_named: Vec<&NamedEntry> = record.named.values().map(|r| &r.item).filter(|e| !named.iter().any(|(n, _)| n.name == e.name)).collect();
        let dropped_ext: Vec<&Extension> = record.extensions.values().filter_map(|r| r.item.as_ref()).filter(|x| !extensions.iter().any(|(e, _)| e.id == x.id)).collect();
        named.extend(dropped_named.into_iter().map(|e| (e, Mode::Withdraw)));
        extensions.extend(dropped_ext.into_iter().map(|x| (x, Mode::Withdraw)));
        let mut named_units = Vec::new();
        for (e, m) in named {
            let Registration::Command(cl) = &e.via else { continue };
            let mut w = registrar::plan_named(e, cl, m, record.named.get(&e.name).map(|r| &r.value), ctx.runner, &prepared.roots);
            let rule = running_rule(spec, w.step.state.changes().then_some(()).and(cl.writes.as_deref()), ctx);
            block(&mut w.step, &rule, spec);
            named_units.push(NamedUnit { work: w, entry: e.clone() });
        }
        let mut ext_units = Vec::new();
        for (ext, m) in extensions {
            let mut w = registrar::plan_extension(ext, m, record.extensions.get(&ext.id), ctx, &prepared.roots, review);
            // Writing a bundle's files again runs no command, so it writes
            // no document of the harness.
            let runs = w.step.state.changes() && !w.calls.is_empty();
            let rule = running_rule(spec, runs.then_some(()).and(ext.writes.as_deref()), ctx);
            block(&mut w.step, &rule, spec);
            // The commands rewrite the whole document with no lock, and force
            // runs them while the harness may write it too.
            let copy = ext.writes.as_ref().filter(|_| ctx.force && runs).map(PathBuf::from);
            if let Some(doc) = copy.as_ref().filter(|d| has_text(d)) {
                w.step.notes.push(format!("{} rewrites {}, which is first copied to {}", ext.program, doc.display(), backup_path(doc).display()));
            }
            if w.step.state == State::Blocked {
                // A blocked install has no new hooks to review yet.
                w.step.review.clear();
            } else if let Some(place) = review.filter(|_| !w.step.review.is_empty()) {
                w.step.notes.push(format!(
                    "Open {} and review the {} hooks in {place}. Trust only the commands you approve.",
                    registered.name, ext.id
                ));
            }
            ext_units.push(ExtensionUnit { work: w, ext: ext.clone(), mode: m, copy });
        }
        prepared.named = named_units;
        prepared.extensions = ext_units;
        Ok(prepared)
    }

    fn plan(&self) -> Plan {
        let mut steps = self.unsupported.clone();
        let link_steps = self.links.iter().map(|w| w.step.clone());
        let doc_steps = self.docs.iter().flat_map(|u| u.outcome.steps.iter().cloned());
        let named_steps = self.named.iter().map(|u| u.work.step.clone());
        let ext_steps = self.extensions.iter().map(|u| u.work.step.clone());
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
        let dctx = DocCtx { mode: self.mode, current: self.roots.clone(), recorded: &self.record.roots, review: self.spec.review.as_deref(), why: &unit.why };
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
        let backup = backup_path(path);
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

    /// The record after an apply. An entry is recorded afresh when its step
    /// converged it, kept as the old record has it when its step was
    /// blocked, failed or left for the user, and dropped when its step
    /// removed it or found it absent. The earlier roots stay while a
    /// document or link rendered for them may still be on disk.
    fn record_after(&self, ok: &Done, store: &BaseStore) -> Result<TargetRecord, Error> {
        let held = |state: State, ok: bool| !ok || matches!(state, State::Blocked | State::KeptForUser);
        let mut record = TargetRecord::default();
        let mut stale = false;
        for (w, &ok) in self.links.iter().zip(&ok.links) {
            let key = w.path.display().to_string();
            match &w.want {
                Some(want) if ok && matches!(w.step.state, State::Add | State::Keep | State::Replace) => {
                    record.links.insert(key, want.display().to_string());
                }
                _ if held(w.step.state, ok) => {
                    if let Some(prev) = self.record.links.get(&key) {
                        record.links.insert(key, prev.clone());
                        stale = true;
                    }
                }
                _ => {}
            }
        }
        for (u, &ok) in self.docs.iter().zip(&ok.docs) {
            stale |= u.blocked || !ok;
            if store.read_document(&u.document.path)?.is_some_and(|b| !b.is_empty()) {
                record.documents.insert(u.document.path.clone(), u.document.format);
            }
        }
        for (u, &ok) in self.named.iter().zip(&ok.named) {
            let (state, name) = (u.work.step.state, &u.entry.name);
            let prev = self.record.named.get(name);
            let fresh = self.mode == Mode::Converge && ok && (matches!(state, State::Add | State::Replace) || (state == State::Keep && prev.is_some()));
            match &u.work.want {
                Some(v) if fresh => {
                    record.named.insert(name.clone(), NamedRecord { value: v.clone(), item: u.entry.clone() });
                }
                _ if held(state, ok) => {
                    if let Some(p) = prev {
                        record.named.insert(name.clone(), p.clone());
                    }
                }
                _ => {}
            }
        }
        for (u, &ok) in self.extensions.iter().zip(&ok.extensions) {
            let state = u.work.step.state;
            let fresh = u.mode == Mode::Converge && ok && matches!(state, State::Add | State::Refresh | State::Replace | State::Keep);
            let rec = if fresh {
                u.work.record.clone()
            } else if held(state, ok) {
                self.record.extensions.get(&u.ext.id).cloned()
            } else {
                None
            };
            if let Some(r) = rec {
                record.extensions.insert(u.ext.id.clone(), r);
            }
        }
        // An extension recorded without its item cannot be reached, so its
        // record stays as it is.
        for (id, r) in &self.record.extensions {
            if r.item.is_none() && !self.extensions.iter().any(|u| u.ext.id == *id) {
                record.extensions.insert(id.clone(), r.clone());
            }
        }
        let mut roots = Vec::new();
        if self.mode == Mode::Converge || !record.is_empty() {
            roots.push(self.roots.record());
        }
        if stale || (self.mode == Mode::Withdraw && !record.is_empty()) {
            for r in &self.record.roots {
                if !roots.contains(r) {
                    roots.push(r.clone());
                }
            }
        }
        record.roots = roots;
        Ok(record)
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
