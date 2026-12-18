// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The merge-with-base of one document: every item a spec has in it,
//! computed from the document as read and the base, with the claims the
//! self-audit strips.
//!
//! The rules generalise the three-way merge `ways-cli` runs today for the
//! first harness's settings file, slice by slice:
//!
//! - Hook entries: in each event, the entries the base records, the
//!   entries the spec wants (raw or with the command quoted as the merge
//!   writes it) and the entries the ownership predicate claims are taken
//!   out, and the wanted entries are appended. Withdrawal removes exactly
//!   the shipped entries, rendered for each root the base records (or, with
//!   no base, each root the live entries were rendered for), the root's own
//!   copy of the shipped table, and the earlier forms; it consults neither
//!   the base nor the predicate, which can name a user's hook.
//! - Strings: the strings the base records and the spec no longer wants
//!   leave; wanted strings that are missing are appended; the base records
//!   only strings that were not there before.
//! - Scalars: the value is written and the user's value kept in the base,
//!   restored on withdrawal; a value the user set after ours is theirs.
//! - Named entries: added, kept, or replaced when the base or the predicate
//!   says the present entry is ours; any other entry of that name is the
//!   user's.
//! - Protected pointers are never written and never compared.
//! - A table a withdrawal empties is removed when agent-ways created it,
//!   and left in place, empty, when it was the user's before agent-ways
//!   first wrote into it, as the base records.

use crate::base::{DocBase, Root, ScalarBase};
use crate::codec::Doc;
use crate::plan::{Mode, State, Step};
use crate::pointer;
use crate::template::{exe_token, path_key, quote_first_token, roots_for, Roots};
use crate::Error;
use harness_api::activation::{Format, HookEntries, NamedEntry, Owned};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// One item of a document, as the merge sees it.
pub(crate) enum DocItem<'a> {
    Hooks(&'a HookEntries),
    Strings { pointer: &'a str, values: &'a [String] },
    Scalar { pointer: &'a str, value: &'a Value, only_ours: bool },
    Named { entry: &'a NamedEntry, table: &'a str },
    Protect { pointer: &'a str },
}

impl DocItem<'_> {
    pub(crate) fn pointer(&self) -> String {
        match self {
            DocItem::Hooks(h) => h.pointer.clone(),
            DocItem::Strings { pointer, .. } | DocItem::Scalar { pointer, .. } | DocItem::Protect { pointer } => pointer.to_string(),
            DocItem::Named { entry, table } => pointer::child(table, &entry.name),
        }
    }
}

/// What the merge reads besides the document.
pub(crate) struct DocCtx<'a> {
    pub mode: Mode,
    pub current: Roots,
    /// The roots the target's record names.
    pub recorded: &'a [Root],
    pub review: Option<&'a str>,
    /// Why the base's slice at a pointer is withdrawn when no item names
    /// it: an item left out as unsupported. A slice not listed here is of
    /// an item the spec no longer ships.
    pub why: &'a BTreeMap<String, String>,
}

impl DocCtx<'_> {
    /// The detail of a step that withdraws the base's slice at `ptr`, which
    /// no item names: the reason its item was left out, or `shipped`.
    fn dropped(&self, ptr: &str, shipped: &str) -> String {
        match self.why.get(ptr) {
            Some(w) => format!("withdrawn: {w}"),
            None => shipped.to_string(),
        }
    }
}

/// One document's merge.
pub(crate) struct DocOutcome {
    /// The text read; `None` when the file is absent.
    pub text: Option<String>,
    pub live: Doc,
    pub merged: Doc,
    pub new_base: DocBase,
    pub steps: Vec<Step>,
    pub claims: Claims,
}

impl DocOutcome {
    pub(crate) fn changed(&self) -> bool {
        self.merged.view() != self.live.view()
    }
}

/// What the self-audit strips from both sides: the slices agent-ways
/// co-owns.
#[derive(Default)]
pub(crate) struct Claims {
    hooks: Vec<HookClaim>,
    strings: Vec<(String, Vec<String>)>,
    pointers: Vec<String>,
}

struct HookClaim {
    pointer: String,
    entries: Map<String, Value>,
    shape: Shape,
}

/// Where an entry's commands are, and the ownership predicate over them.
#[derive(Clone)]
struct Shape {
    handlers: String,
    command: String,
    rules: Vec<Rule>,
}

#[derive(Clone)]
enum Rule {
    Exact(String),
    Prefix(String),
    Contains(String),
}

impl Shape {
    fn of(h: &HookEntries, roots: &[Roots]) -> Shape {
        let mut rules = Vec::new();
        for o in &h.owned {
            match o {
                Owned::Contains(s) => rules.push(Rule::Contains(s.clone())),
                Owned::Exact(t) => rules.extend(roots.iter().map(|r| Rule::Exact(path_key(&r.plain(t))))),
                Owned::Prefix(t) => rules.extend(roots.iter().map(|r| Rule::Prefix(path_key(&r.plain(t))))),
            }
        }
        Shape { handlers: h.handlers.clone(), command: h.command.clone(), rules }
    }

    fn bare(handlers: &str, command: &str) -> Shape {
        Shape { handlers: handlers.into(), command: command.into(), rules: Vec::new() }
    }

    fn commands(&self, entry: &Value) -> Vec<String> {
        pointer::get(entry, &self.handlers)
            .and_then(Value::as_array)
            .map(|hs| hs.iter().filter_map(|h| h.get(&self.command).and_then(Value::as_str).map(str::to_string)).collect())
            .unwrap_or_default()
    }

    /// An entry is ours when it runs at least one command and every one of
    /// them runs an executable the predicate claims.
    fn is_ours(&self, entry: &Value) -> bool {
        let Some(hs) = pointer::get(entry, &self.handlers).and_then(Value::as_array) else { return false };
        !hs.is_empty()
            && !self.rules.is_empty()
            && hs.iter().all(|h| {
                h.get(&self.command).and_then(Value::as_str).is_some_and(|c| {
                    let exe = path_key(&exe_token(c));
                    self.rules.iter().any(|r| match r {
                        Rule::Exact(p) => exe == *p,
                        Rule::Prefix(p) => exe.starts_with(p.as_str()),
                        Rule::Contains(s) => exe.contains(s.as_str()),
                    })
                })
            })
    }

    fn map_commands(&self, entry: &Value, f: impl Fn(&str) -> String) -> Value {
        let mut e = entry.clone();
        let segs = pointer::segments(&self.handlers);
        let mut cur = &mut e;
        for s in &segs {
            match cur.get_mut(s.as_str()) {
                Some(next) => cur = next,
                None => return e.clone(),
            }
        }
        if let Some(hs) = cur.as_array_mut() {
            for h in hs.iter_mut() {
                if let Some(c) = h.get(&self.command).and_then(Value::as_str).map(&f) {
                    h[self.command.as_str()] = Value::String(c);
                }
            }
        }
        e
    }

    fn quoted(&self, entry: &Value) -> Value {
        self.map_commands(entry, quote_first_token)
    }

    fn rendered(&self, entry: &Value, roots: &Roots) -> Value {
        self.map_commands(entry, |c| roots.command(c))
    }

    fn line(&self, event: &str, entry: &Value) -> String {
        format!("{event}: {}", self.commands(entry).join(" && "))
    }
}

/// Compute the merge of `items` into the document at `path`.
pub(crate) fn compute(path: &Path, format: Format, items: &[DocItem], base: Option<&DocBase>, ctx: &DocCtx) -> Result<DocOutcome, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(Error(format!("reading {}: {e}", path.display()))),
    };
    let live = Doc::parse(format, text.as_deref().unwrap_or(""), path)?;
    let mut merged = live.clone();
    let empty = DocBase::default();
    let old = base.unwrap_or(&empty);
    let mut new_base = DocBase::default();
    let mut steps = Vec::new();
    let mut claims = Claims::default();
    let doc = path.display().to_string();

    let mut roots = vec![ctx.current.clone()];
    for r in ctx.recorded.iter().map(Roots::of_record) {
        if !roots.contains(&r) {
            roots.push(r);
        }
    }

    // The tables the user had before agent-ways wrote into them: those the
    // base records, and, while converging or with no base, each table an
    // item writes into that the document holds and under which the base
    // records no slice of ours. With no base nothing shows who created a
    // table, so a withdrawal keeps each the document holds, empty.
    let mut existing = old.existing.clone();
    if ctx.mode == Mode::Converge || base.is_none() {
        let slices: Vec<&String> = old.hooks.keys().chain(old.strings.keys()).chain(old.scalars.keys()).chain(old.named.keys()).collect();
        for c in items.iter().flat_map(DocItem::tables) {
            if !existing.contains(&c) && live.get(&c).is_some() && !slices.iter().any(|p| under(p, &c)) {
                existing.push(c);
            }
        }
    }
    new_base.existing = existing.clone();

    let mut covered: Vec<String> = Vec::new();
    for item in items {
        covered.push(item.pointer());
        match item {
            DocItem::Hooks(h) => {
                let (step, claim, slice) = hooks(&mut merged, h, old.hooks.get(&h.pointer), base.is_some(), &roots, &existing, ctx, &doc);
                steps.extend(step);
                claims.hooks.push(claim);
                if !slice.is_empty() {
                    new_base.hooks.insert(h.pointer.clone(), slice);
                }
            }
            DocItem::Strings { pointer, values } => {
                let wanted: &[String] = if ctx.mode == Mode::Converge { values } else { &[] };
                let (step, kept) = strings(&mut merged, pointer, wanted, old.strings.get(*pointer), ctx.mode, &existing, &doc);
                steps.push(step);
                claims.strings.push((pointer.to_string(), union(old.strings.get(*pointer).map_or(&[][..], |v| v), &kept)));
                if !kept.is_empty() {
                    new_base.strings.insert(pointer.to_string(), kept);
                }
            }
            DocItem::Scalar { pointer, value, only_ours } => {
                let want = (ctx.mode == Mode::Converge).then(|| ctx.current.plain_value(value));
                let (step, slice) = scalar(&mut merged, pointer, want.as_ref(), value, *only_ours, old.scalars.get(*pointer), &doc);
                steps.push(step);
                claims.pointers.push(pointer.to_string());
                if let Some(s) = slice {
                    new_base.scalars.insert(pointer.to_string(), s);
                }
            }
            DocItem::Named { entry, table } => {
                let at = pointer::child(table, &entry.name);
                let want = (ctx.mode == Mode::Converge).then(|| ctx.current.plain_value(&entry.value));
                let current = merged.get(&at);
                let (state, detail) = named_decision(entry, current.as_ref(), want.as_ref(), old.named.get(&at));
                match state {
                    State::Add | State::Replace => merged.set(&at, want.clone().expect("converging")),
                    State::Remove => merged.remove(&at),
                    _ => {}
                }
                if let (Some(w), true) = (want, matches!(state, State::Add | State::Replace) || (state == State::Keep && old.named.contains_key(&at))) {
                    new_base.named.insert(at.clone(), w);
                }
                claims.pointers.push(at.clone());
                steps.push(Step::new("named-entry", format!("{doc}#{at}"), state, detail));
            }
            DocItem::Protect { pointer } => {
                claims.pointers.push(pointer.to_string());
            }
        }
    }

    // Slices the base records that no item names any more: withdrawn.
    for (ptr, events) in &old.hooks {
        if covered.contains(ptr) || events.is_empty() {
            continue;
        }
        let shape = Shape::bare("/hooks", "command");
        let removal: Map<String, Value> = events.iter().map(|(e, v)| (e.clone(), Value::Array(both_forms(v.as_array().map_or(&[][..], |a| a), &shape)))).collect();
        let changed = strip_hooks(&mut merged, ptr, &removal, &shape, false, &existing);
        claims.hooks.push(HookClaim { pointer: ptr.clone(), entries: removal, shape });
        steps.push(Step::new("hook-entries", format!("{doc}#{ptr}"), if changed { State::Remove } else { State::Keep }, ctx.dropped(ptr, "entries the spec no longer ships")));
    }
    for (ptr, recorded) in &old.strings {
        if covered.contains(ptr) {
            continue;
        }
        let (mut step, _) = strings(&mut merged, ptr, &[], Some(recorded), Mode::Withdraw, &existing, &doc);
        claims.strings.push((ptr.clone(), recorded.clone()));
        if let Some(w) = ctx.why.get(ptr) {
            step.detail = format!("{}: {w}", step.detail);
        }
        steps.push(step);
    }
    for (ptr, s) in &old.scalars {
        if covered.contains(ptr) {
            continue;
        }
        let (mut step, _) = scalar(&mut merged, ptr, None, &s.value, false, Some(s), &doc);
        claims.pointers.push(ptr.clone());
        if let Some(w) = ctx.why.get(ptr) {
            step.detail = format!("{}: {w}", step.detail);
        }
        steps.push(step);
    }
    for (ptr, v) in &old.named {
        if covered.contains(ptr) {
            continue;
        }
        let state = if merged.get(ptr).as_ref() == Some(v) {
            merged.remove(ptr);
            State::Remove
        } else {
            State::Keep
        };
        claims.pointers.push(ptr.clone());
        steps.push(Step::new("named-entry", format!("{doc}#{ptr}"), state, ctx.dropped(ptr, "an entry the spec no longer ships")));
    }

    Ok(DocOutcome { text, live, merged, new_base, steps, claims })
}

/// Whether pointer `p` is `table` or lies under it.
fn under(p: &str, table: &str) -> bool {
    let (p, t) = (pointer::segments(p), pointer::segments(table));
    p.len() >= t.len() && p[..t.len()] == t[..]
}

/// Each pointer above `ptr`, outermost first, the document root left out.
fn ancestors(ptr: &str) -> Vec<String> {
    let segs = pointer::segments(ptr);
    (1..segs.len()).map(|n| segs[..n].iter().map(|s| pointer::child("", s)).collect()).collect()
}

impl DocItem<'_> {
    /// The tables (and, for strings, the list) the item writes into.
    fn tables(&self) -> Vec<String> {
        let ptr = self.pointer();
        let mut out = ancestors(&ptr);
        if matches!(self, DocItem::Hooks(_) | DocItem::Strings { .. }) {
            out.push(ptr);
        }
        out
    }
}

/// Remove the value at `ptr` that a withdrawal emptied, unless it was the
/// user's before agent-ways wrote there; then it stays, empty.
fn drop_emptied(doc: &mut Doc, ptr: &str, existing: &[String], empty: Value) {
    if existing.iter().any(|e| e == ptr) {
        doc.set(ptr, empty);
    } else {
        doc.remove(ptr);
    }
}

fn union(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = a.to_vec();
    out.extend(b.iter().filter(|x| !a.contains(x)).cloned());
    out
}

/// Each entry raw and with its commands quoted as the merge writes them.
fn both_forms(entries: &[Value], shape: &Shape) -> Vec<Value> {
    let mut out: Vec<Value> = entries.to_vec();
    for e in entries {
        let q = shape.quoted(e);
        if !out.contains(&q) {
            out.push(q);
        }
    }
    out
}

/// Remove from the table at `ptr` every entry in `removal` (and, with
/// `predicate`, every entry the shape's predicate claims). Returns whether
/// anything changed.
fn strip_hooks(doc: &mut Doc, ptr: &str, removal: &Map<String, Value>, shape: &Shape, predicate: bool, existing: &[String]) -> bool {
    let Some(Value::Object(table)) = doc.get(ptr) else { return false };
    let mut out = Map::new();
    for (event, entries) in &table {
        let gone = removal.get(event).and_then(Value::as_array).cloned().unwrap_or_default();
        let kept: Vec<Value> = entries
            .as_array()
            .map(|a| a.iter().filter(|e| !gone.contains(e) && !(predicate && shape.is_ours(e))).cloned().collect())
            .unwrap_or_default();
        if !kept.is_empty() {
            out.insert(event.clone(), Value::Array(kept));
        }
    }
    if out == table {
        return false;
    }
    if out.is_empty() {
        drop_emptied(doc, ptr, existing, Value::Object(Map::new()));
    } else {
        doc.set(ptr, Value::Object(out));
    }
    true
}

/// Each event's entries, rendered for `roots`.
fn render_events(events: &[harness_api::activation::EventEntries], shape: &Shape, roots: &Roots) -> Map<String, Value> {
    let mut out = Map::new();
    for ev in events {
        let rendered: Vec<Value> = ev.entries.iter().map(|e| shape.rendered(e, roots)).collect();
        match out.get_mut(&ev.event) {
            Some(Value::Array(a)) => a.extend(rendered),
            _ => {
                out.insert(ev.event.clone(), Value::Array(rendered));
            }
        }
    }
    out
}

/// The roots `table`'s entries were rendered for, other than those in
/// `known`: each root for which a live command equals a shipped template
/// rendered for it, read beside `like`, the roots of this run. A guess,
/// used only with no base on disk, and only to match entries exactly; a
/// guessed root never widens the predicate.
fn guessed_roots(table: &Map<String, Value>, h: &HookEntries, shape: &Shape, known: &[Roots], like: &Roots) -> Vec<Roots> {
    let templates: Vec<String> = h.events.iter().flat_map(|ev| ev.entries.iter().flat_map(|e| shape.commands(e))).collect();
    let mut out: Vec<Roots> = Vec::new();
    for entries in table.values().filter_map(Value::as_array) {
        for cmd in entries.iter().flat_map(|e| shape.commands(e)) {
            let exe = exe_token(&cmd);
            for t in &templates {
                let Some(r) = roots_for(t, &exe, like) else { continue };
                if r.command(t) == cmd && !known.contains(&r) && !out.contains(&r) {
                    out.push(r);
                }
            }
        }
    }
    out
}

/// The positions of the user's entries, by event, in `table`.
fn user_positions(table: &Map<String, Value>, is_user: impl Fn(&str, &Value) -> bool) -> Vec<(String, Value, usize)> {
    let mut out = Vec::new();
    for (event, entries) in table {
        for (i, e) in entries.as_array().into_iter().flatten().enumerate() {
            if is_user(event, e) {
                out.push((event.clone(), e.clone(), i));
            }
        }
    }
    out
}

fn moved_lines(before: &[(String, Value, usize)], after: &Map<String, Value>, shape: &Shape) -> Vec<String> {
    let mut out = Vec::new();
    for (event, entry, i) in before {
        let j = after.get(event).and_then(Value::as_array).and_then(|a| a.iter().position(|e| e == entry));
        if let Some(j) = j.filter(|j| j != i) {
            out.push(format!("{} (moves from {i} to {j})", shape.line(event, entry)));
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn hooks(
    doc: &mut Doc,
    h: &HookEntries,
    recorded: Option<&Map<String, Value>>,
    base_exists: bool,
    roots: &[Roots],
    existing: &[String],
    ctx: &DocCtx,
    name: &str,
) -> (Vec<Step>, HookClaim, Map<String, Value>) {
    let shape = Shape::of(h, roots);
    let subject = format!("{name}#{}", h.pointer);
    let live: Map<String, Value> = doc.get(&h.pointer).and_then(|v| v.as_object().cloned()).unwrap_or_default();

    if ctx.mode == Mode::Withdraw {
        let mut removal_roots: Vec<Roots> = roots.to_vec();
        if !base_exists {
            removal_roots.extend(guessed_roots(&live, h, &shape, roots, &ctx.current));
        }
        let mut removal = Map::new();
        let mut add = |m: Map<String, Value>| {
            for (event, entries) in m {
                let slot = removal.entry(event).or_insert_with(|| Value::Array(Vec::new()));
                let arr = slot.as_array_mut().expect("an array");
                for e in both_forms(entries.as_array().map_or(&[][..], |a| a), &shape) {
                    if !arr.contains(&e) {
                        arr.push(e);
                    }
                }
            }
        };
        for r in &removal_roots {
            add(render_events(&h.events, &shape, r));
            if let Some(src) = &h.source {
                if let Some(own) = read_source(&r.app.join(&src.path), &src.pointer) {
                    add(render_table(&own, &shape, r));
                }
            }
        }
        add(h.earlier.iter().map(|ev| (ev.event.clone(), Value::Array(ev.entries.clone()))).collect());
        let users = user_positions(&live, |ev, e| !removal.get(ev).and_then(Value::as_array).is_some_and(|a| a.contains(e)));
        let changed = strip_hooks(doc, &h.pointer, &removal, &shape, false, existing);
        let after: Map<String, Value> = doc.get(&h.pointer).and_then(|v| v.as_object().cloned()).unwrap_or_default();
        let mut step = Step::new("hook-entries", subject.clone(), if changed { State::Remove } else { State::Keep }, if changed { "remove agent-ways' entries" } else { "holds no entry of agent-ways'" });
        // A user entry the removal moves changes nothing of ours, and the
        // harness reviews it again: a step of its own, awaiting review.
        let mut review = None;
        if let Some(place) = ctx.review {
            let moved = moved_lines(&users, &after, &shape);
            if !moved.is_empty() {
                let mut s = Step::new("hook-entries", subject, State::AwaitingReview, format!("entries of the user's whose index changes await review in {place}"));
                s.review = moved;
                review = Some(s);
            }
        }
        let survivors: Vec<String> = after
            .iter()
            .flat_map(|(ev, es)| es.as_array().into_iter().flatten().filter(|e| shape.is_ours(e)).map(|e| shape.line(ev, e)).collect::<Vec<_>>())
            .collect();
        if !survivors.is_empty() {
            step.notes.push(format!("left in place, ours by shape but not shipped by this version: {}", survivors.join(", ")));
        }
        return (std::iter::once(step).chain(review).collect(), HookClaim { pointer: h.pointer.clone(), entries: removal, shape }, Map::new());
    }

    let ours = render_events(&h.events, &shape, &ctx.current);
    let ours_quoted: Map<String, Value> =
        ours.iter().map(|(e, v)| (e.clone(), Value::Array(v.as_array().map(|a| a.iter().map(|x| shape.quoted(x)).collect()).unwrap_or_default()))).collect();
    let seeded;
    let base_entries: &Map<String, Value> = match (recorded, base_exists) {
        (Some(r), _) => r,
        (None, true) => {
            seeded = Map::new();
            &seeded
        }
        (None, false) => {
            // The first apply: what the predicate claims, and what equals a
            // shipped entry rendered for a root the live entries name.
            let guessed = guessed_roots(&live, h, &shape, &[], &ctx.current);
            let mut seed = Map::new();
            for (event, entries) in &live {
                let mut exact: Vec<Value> = Vec::new();
                for r in &guessed {
                    let rendered = render_events(&h.events, &shape, r);
                    let forms = both_forms(rendered.get(event).and_then(Value::as_array).map_or(&[][..], |a| a), &shape);
                    exact.extend(entries.as_array().into_iter().flatten().filter(|e| forms.contains(e)).cloned());
                }
                let mine: Vec<Value> = entries.as_array().into_iter().flatten().filter(|e| shape.is_ours(e) || exact.contains(e)).cloned().collect();
                if !mine.is_empty() {
                    seed.insert(event.clone(), Value::Array(mine));
                }
            }
            seeded = seed;
            &seeded
        }
    };
    let claimed = |event: &str, e: &Value| {
        let has = |m: &Map<String, Value>| m.get(event).and_then(Value::as_array).is_some_and(|a| a.contains(e));
        has(base_entries) || has(&ours) || has(&ours_quoted) || shape.is_ours(e)
    };
    let mut events: Vec<String> = live.keys().cloned().collect();
    events.extend(ours.keys().filter(|k| !live.contains_key(*k)).cloned());
    let mut table = Map::new();
    let mut had_ours = false;
    for event in &events {
        let theirs = live.get(event).and_then(Value::as_array).cloned().unwrap_or_default();
        had_ours |= theirs.iter().any(|e| claimed(event, e));
        let mut merged: Vec<Value> = theirs.into_iter().filter(|e| !claimed(event, e)).collect();
        merged.extend(ours_quoted.get(event).and_then(Value::as_array).cloned().unwrap_or_default());
        if !merged.is_empty() {
            table.insert(event.clone(), Value::Array(merged));
        }
    }
    let state = if table == live {
        State::Keep
    } else if had_ours {
        State::Refresh
    } else {
        State::Add
    };
    if state != State::Keep {
        if table.is_empty() {
            drop_emptied(doc, &h.pointer, existing, Value::Object(Map::new()));
        } else {
            doc.set(&h.pointer, Value::Object(table.clone()));
        }
    }
    let detail = match state {
        State::Keep => "agent-ways' entries are in place",
        State::Add => "add agent-ways' entries",
        _ => "refresh agent-ways' entries",
    };
    let mut step = Step::new("hook-entries", subject, state, detail);
    if ctx.review.is_some() {
        for (event, entries) in &ours_quoted {
            for e in entries.as_array().into_iter().flatten() {
                let present = live.get(event).and_then(Value::as_array).is_some_and(|a| a.contains(e));
                if !present {
                    step.review.push(shape.line(event, e));
                }
            }
        }
        let users = user_positions(&live, |ev, e| !claimed(ev, e));
        step.review.extend(moved_lines(&users, &table, &shape));
    }
    let mut claim_entries = base_entries.clone();
    for (event, entries) in ours.iter().chain(ours_quoted.iter()) {
        let slot = claim_entries.entry(event.clone()).or_insert_with(|| Value::Array(Vec::new()));
        let arr = slot.as_array_mut().expect("an array");
        for e in entries.as_array().into_iter().flatten() {
            if !arr.contains(e) {
                arr.push(e.clone());
            }
        }
    }
    (vec![step], HookClaim { pointer: h.pointer.clone(), entries: claim_entries, shape }, ours_quoted)
}

/// The table at `ptr` in the document at `path`, read as JSON or TOML by
/// its extension.
fn read_source(path: &Path, ptr: &str) -> Option<Map<String, Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let format = if path.extension().is_some_and(|e| e == "toml") { Format::Toml } else { Format::Json };
    Doc::parse(format, &text, path).ok()?.get(ptr)?.as_object().cloned()
}

fn render_table(table: &Map<String, Value>, shape: &Shape, roots: &Roots) -> Map<String, Value> {
    table
        .iter()
        .map(|(event, entries)| (event.clone(), Value::Array(entries.as_array().into_iter().flatten().map(|e| shape.rendered(e, roots)).collect())))
        .collect()
}

fn strings(doc: &mut Doc, ptr: &str, wanted: &[String], recorded: Option<&Vec<String>>, mode: Mode, existing: &[String], name: &str) -> (Step, Vec<String>) {
    let subject = format!("{name}#{ptr}");
    let recorded: &[String] = recorded.map_or(&[], |v| v);
    let theirs: Vec<Value> = doc.get(ptr).and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let theirs_strs: Vec<String> = theirs.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
    let deprecated: Vec<&String> = recorded.iter().filter(|r| !wanted.contains(r)).collect();
    let mut out: Vec<Value> = theirs.iter().filter(|v| v.as_str().is_none_or(|s| !deprecated.iter().any(|d| *d == s))).cloned().collect();
    for w in wanted {
        if !out.iter().any(|v| v.as_str() == Some(w.as_str())) {
            out.push(Value::String(w.clone()));
        }
    }
    let kept: Vec<String> = wanted.iter().filter(|w| recorded.contains(w) || !theirs_strs.contains(w)).cloned().collect();
    let changed = out != theirs;
    if changed {
        // An opt-out can remove the last owned string during convergence.
        // Once the base drops this slice, withdrawal cannot prune it later.
        if out.is_empty() && !existing.iter().any(|e| e == ptr) {
            doc.remove(ptr);
            prune_empty_parents(doc, ptr, existing);
        } else {
            doc.set(ptr, Value::Array(out));
        }
    }
    let state = match (changed, mode) {
        (false, _) => State::Keep,
        (true, Mode::Withdraw) => State::Remove,
        (true, Mode::Converge) if recorded.is_empty() && !theirs_strs.iter().any(|s| wanted.contains(s)) => State::Add,
        (true, Mode::Converge) => State::Refresh,
    };
    let detail = match state {
        State::Keep => "agent-ways' strings are as wanted".to_string(),
        State::Remove => format!("remove {} string(s) agent-ways added", deprecated.len()),
        _ => format!("{} string(s) of agent-ways'", wanted.len()),
    };
    (Step::new("string-set", subject, state, detail), kept)
}

/// After a withdrawal emptied the value at `ptr`, remove each parent object
/// it leaves empty, up to the first that was the user's.
fn prune_empty_parents(doc: &mut Doc, ptr: &str, existing: &[String]) {
    let mut segs = pointer::segments(ptr);
    while segs.len() > 1 {
        segs.pop();
        let parent: String = segs.iter().map(|s| pointer::child("", s)).collect();
        if existing.contains(&parent) {
            break;
        }
        match doc.get(&parent) {
            Some(Value::Object(m)) if m.is_empty() => doc.remove(&parent),
            _ => break,
        }
    }
}

/// `want` is the value to hold, `None` to give the key back.
fn scalar(doc: &mut Doc, ptr: &str, want: Option<&Value>, ours: &Value, only_ours: bool, recorded: Option<&ScalarBase>, name: &str) -> (Step, Option<ScalarBase>) {
    let subject = format!("{name}#{ptr}");
    let live = doc.get(ptr);
    let changed_since = recorded.is_some_and(|r| live.as_ref().is_some_and(|l| *l != r.value));
    match (want, recorded) {
        (Some(w), None) => {
            let prior = live.clone().filter(|l| l != w);
            let state = if live.as_ref() == Some(w) { State::Keep } else { State::Add };
            doc.set(ptr, w.clone());
            (Step::new("scalar", subject, state, "set the value, keeping the user's to give back"), Some(ScalarBase { value: w.clone(), prior }))
        }
        (Some(w), Some(r)) if !changed_since => {
            let state = if live.as_ref() == Some(w) { State::Keep } else { State::Refresh };
            doc.set(ptr, w.clone());
            (Step::new("scalar", subject, state, "agent-ways' value"), Some(ScalarBase { value: w.clone(), prior: r.prior.clone() }))
        }
        (Some(_), Some(r)) => (Step::new("scalar", subject, State::KeptForUser, "the user set another value after agent-ways' and keeps it"), Some(r.clone())),
        (None, Some(r)) if !changed_since => {
            match r.prior.clone().filter(|p| p != ours) {
                Some(p) => doc.set(ptr, p),
                None => doc.remove(ptr),
            }
            let state = if doc.get(ptr) == live { State::Keep } else { State::Remove };
            (Step::new("scalar", subject, state, "give the user's value back"), None)
        }
        (None, None) if only_ours && live.as_ref() == Some(ours) => {
            doc.remove(ptr);
            (Step::new("scalar", subject, State::Remove, "remove a value only agent-ways writes"), None)
        }
        (None, _) => (Step::new("scalar", subject, State::Keep, "holds no value of agent-ways'"), None),
    }
}

/// The step for a named entry: `want` is `None` when withdrawing.
pub(crate) fn named_decision(entry: &NamedEntry, current: Option<&Value>, want: Option<&Value>, recorded: Option<&Value>) -> (State, String) {
    let ours = |v: &Value| {
        recorded == Some(v)
            || entry.ours.as_ref().is_some_and(|o| {
                pointer::get(v, &o.pointer).and_then(Value::as_str).is_some_and(|p| Path::new(p).file_stem().and_then(|s| s.to_str()) == Some(o.stem.as_str()))
            })
    };
    let name = &entry.name;
    match (want, current) {
        (Some(_), None) => (State::Add, format!("add {name}")),
        (Some(w), Some(c)) if c == w => (State::Keep, format!("{name} is registered as wanted")),
        (Some(_), Some(c)) if ours(c) => (State::Replace, format!("replace agent-ways' {name}, which runs something else")),
        (Some(_), Some(_)) => (State::KeptForUser, format!("an entry named {name} that agent-ways did not add is left as it is")),
        (None, None) => (State::Keep, format!("{name} is not registered")),
        (None, Some(c)) if ours(c) => (State::Remove, format!("remove {name}")),
        (None, Some(_)) => (State::KeptForUser, format!("an entry named {name} that agent-ways did not add is left as it is")),
    }
}

/// The user's view of a document: `view` with every claimed slice taken
/// out. Two documents with equal user views differ only in what agent-ways
/// co-owns.
pub(crate) fn user_view(view: &Value, claims: &Claims) -> Value {
    let mut v = view.clone();
    for c in &claims.hooks {
        let Some(Value::Object(table)) = pointer::get(&v, &c.pointer).cloned() else { continue };
        let mut out = Map::new();
        for (event, entries) in &table {
            let gone = c.entries.get(event).and_then(Value::as_array).cloned().unwrap_or_default();
            let kept: Vec<Value> = entries.as_array().into_iter().flatten().filter(|e| !gone.contains(e) && !c.shape.is_ours(e)).cloned().collect();
            if !kept.is_empty() {
                out.insert(event.clone(), Value::Array(kept));
            }
        }
        if out.is_empty() {
            pointer::remove(&mut v, &c.pointer);
        } else {
            pointer::set(&mut v, &c.pointer, Value::Object(out));
        }
    }
    for (ptr, owned) in &claims.strings {
        let Some(Value::Array(a)) = pointer::get(&v, ptr).cloned() else { continue };
        let kept: Vec<Value> = a.into_iter().filter(|x| x.as_str().is_none_or(|s| !owned.iter().any(|o| o == s))).collect();
        if kept.is_empty() {
            pointer::remove(&mut v, ptr);
        } else {
            pointer::set(&mut v, ptr, Value::Array(kept));
        }
    }
    for ptr in &claims.pointers {
        pointer::remove(&mut v, ptr);
    }
    prune_empty(&mut v);
    v
}

/// Empty objects left by stripping, removed, so a container agent-ways
/// emptied and one it removed read the same.
fn prune_empty(v: &mut Value) {
    if let Value::Object(m) = v {
        for x in m.values_mut() {
            prune_empty(x);
        }
        m.retain(|_, x| !matches!(x, Value::Object(o) if o.is_empty()));
    }
}
