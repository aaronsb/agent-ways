// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Display ways, checks, and core guidance — session-aware, idempotent.
//!
//! Replaces: show-way.sh, show-check.sh, show-core.sh

mod helpers;
mod metrics;
pub mod pull;
mod recall;

use anyhow::Result;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use crate::{frontmatter, session};
use crate::cmd::harness;
use harness_api::{Over, TextLimit, TextUnit};
use crate::session::deferred;
use crate::session::shown::{self, Standing};
use helpers::{extract_attend_signals, check_sections_text, run_macro, MacroRun};
pub(crate) use recall::recall_line;
pub(crate) use helpers::{is_executable, is_project_trusted, session_dir_var};
use crate::frontmatter::body_text;
use metrics::{compute_tree_metrics, count_siblings, update_status_text};

// ── ways show way ───────────────────────────────────────────────

pub fn way(id: &str, session_id: &str, trigger: &str) -> Result<String> {
    way_scored(id, session_id, trigger, None, None, None, None).map(|s| s.body)
}

/// What [`way_scored`] did with a way, for the scan's decision record
/// (ADR-701 §2). The events it logs are unchanged; this names the same
/// decision once more for the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowOutcome {
    /// Shown to this agent thread for the first time.
    Fired,
    /// Shown again, once the wait after the agent's last read ended.
    Redisclosed,
    /// Held back: the thread was shown it, and it may not return yet.
    HeldRefire,
    /// Held back by the hook's context budget.
    HeldContextCap,
    /// Held back because the hook's deadline is too close to show it; no
    /// fire is recorded for text that would not reach the agent.
    HeldDeadline,
    /// Not shown: disabled, out of scope, or no way file.
    NotFireable,
    /// `way_scored` failed. Never returned by it; a caller that absorbs its
    /// error records this.
    Error,
}

impl ShowOutcome {
    /// The outcome's name in a decision record.
    pub fn as_str(self) -> &'static str {
        match self {
            ShowOutcome::Fired => "fired",
            ShowOutcome::Redisclosed => "redisclosed",
            ShowOutcome::HeldRefire => "held_refire",
            ShowOutcome::HeldContextCap => "held_context_cap",
            ShowOutcome::HeldDeadline => "held_deadline",
            ShowOutcome::NotFireable => "not_fireable",
            ShowOutcome::Error => "error",
        }
    }
}

/// A way's delivered text and what became of it. `body` is empty unless the
/// way was shown.
pub struct Shown {
    pub body: String,
    pub outcome: ShowOutcome,
}

impl Shown {
    fn held(outcome: ShowOutcome) -> Self {
        Shown { body: String::new(), outcome }
    }
}

// ── Hook context budget ─────────────────────────────────────────

/// The most characters `ways author lint` lets a way's body have
/// ([`harness::LINT_TEXT`]), in the units [`context_chars`] counts.
pub const HOOK_CONTEXT_CAP: usize = harness::LINT_TEXT.max;

/// Length as [`HOOK_CONTEXT_CAP`] counts it.
pub fn context_chars(s: &str) -> usize {
    harness::LINT_TEXT.measure(s)
}

/// The static text `way_scored` injects for a way: the body after the
/// frontmatter. Macro output is added at fire time and is not part of it.
/// `ways author lint` measures this against [`HOOK_CONTEXT_CAP`], so the show path and
/// the size rule read one definition of a way's delivered body.
pub fn static_way_body(content: &str) -> String {
    body_text(content)
}

/// Room left in one hook invocation's `additionalContext`.
///
/// A scan lane hands one budget to every way and check it shows, in the
/// admission order `scan/order.rs` sets. A unit that fits is admitted whole. A
/// unit that does not fit is skipped: it is withheld and logged, and admission
/// continues with the later candidates, so a smaller way further down can
/// still use the room left. A withheld way is not recorded as shown, since the
/// model never saw it, and it is free to fire on its next match. Bodies are never split.
///
/// A check and the parent way it pulls in are one unit: the check reserves
/// room for its sections while the parent is admitted, and the pair goes out
/// together or not at all.
///
/// Where the harness previews a text over its limit ([`Over::Preview`]), the
/// first unit is always admitted, even when it alone is over. Dropping it
/// would withhold that way on every match for good; admitting it gets the
/// harness's file-plus-preview handling, the result before the budget. Where
/// an output over the limit is dropped whole ([`Over::Dropped`]), no unit over
/// it is admitted, the first included.
#[derive(Debug)]
pub struct ContextBudget {
    used: usize,
    limit: TextLimit,
    /// Room held back for text that must follow the next admitted body.
    reserved: usize,
    /// Units refused in this invocation. Callers read it to tell a withhold
    /// for the cap apart from a way that returned nothing for another reason.
    refusals: usize,
}

impl ContextBudget {
    /// A budget of `cap` units that previews what goes over it.
    #[cfg(test)]
    pub fn new(cap: usize) -> Self {
        Self::of(TextLimit { max: cap, ..harness::LINT_TEXT })
    }

    fn of(limit: TextLimit) -> Self {
        Self { used: 0, limit, reserved: 0, refusals: 0 }
    }

    /// A budget sized to the hook's limit: the byte cap a [`with_byte_cap`]
    /// run set, else what the harness's adapter reports. Where it reports
    /// unknown, the budget is the quiet one ([`ways_hooks::QUIET_BYTES`]).
    pub fn hook() -> Self {
        let bytes = |max| TextLimit { max, unit: TextUnit::Bytes, over: Over::Dropped };
        Self::of(match HOOK_BYTE_CAP.load(Ordering::SeqCst) {
            0 => harness::hook_text().known().unwrap_or(bytes(ways_hooks::QUIET_BYTES)),
            cap => bytes(cap),
        })
    }

    /// The size of `text` in this budget's units.
    pub fn measure(&self, text: &str) -> usize {
        self.limit.measure(text)
    }

    fn fits_chars(&self, n: usize) -> bool {
        (self.used == 0 && self.limit.over == Over::Preview) || self.used + n + self.reserved <= self.limit.max
    }

    /// Whether `text` would be admitted now. Charges nothing.
    pub fn fits(&self, text: &str) -> bool {
        self.fits_chars(self.measure(text))
    }

    /// Admit `text` whole if it fits, and charge it. A refusal is counted and
    /// leaves the budget open for later, smaller units.
    pub fn admit(&mut self, text: &str) -> bool {
        let n = self.measure(text);
        if self.fits_chars(n) {
            self.used += n;
            true
        } else {
            self.refusals += 1;
            false
        }
    }

    /// The core posture in the room left: `index`, the ways its macro lists,
    /// then `posture`, its own text, and the line that follows a compaction.
    /// `line` gives that line within the units it is offered, or `None`.
    ///
    /// Where index and posture fit, they are whole and the line gets what is
    /// left. Where they do not, the index gives way first, then the line down
    /// to the room beside a whole posture. A posture that does not fit alone
    /// is cut, and the line has its room before that cut, up to half of it.
    /// A cut is at a line break and ends in [`CUT_NOTE`]. The agent can search
    /// for a way it was not told of, and not for a rule. Charges nothing.
    ///
    /// References:
    /// - ADR-715 item 3: the line after a compaction.
    pub fn fit_core(&self, index: &str, posture: &str, line: impl FnOnce(usize) -> Option<String>) -> (String, Option<String>) {
        const GAP: usize = 2;
        let room = self.room();
        let whole = format!("{index}{posture}");
        let (size, own) = (self.measure(&whole), self.measure(posture));
        if size <= room {
            let line = if size > 0 { line(room.saturating_sub(size + GAP)) } else { None };
            return (whole, line);
        }
        let beside = if own <= room { room - own } else { room / 2 };
        if own > room && self.cut(posture, room - beside).is_empty() {
            return (String::new(), None);
        }
        let line = line(beside.saturating_sub(GAP));
        let left = room - line.as_deref().map_or(0, |l| self.measure(l) + GAP);
        let Some(rest) = left.checked_sub(own) else { return (self.cut(posture, left), line) };
        let index = self.cut(index, rest.saturating_sub(GAP));
        let gap = if index.is_empty() { "" } else { "\n\n" };
        (format!("{}{gap}{posture}", index.trim_start()), line)
    }

    /// The units left in this invocation.
    fn room(&self) -> usize {
        self.limit.max.saturating_sub(self.used + self.reserved)
    }

    /// The head of `text` up to the last line break that leaves room for
    /// [`CUT_NOTE`] in `room` units, followed by the note, or nothing when not
    /// even the note fits.
    fn cut(&self, text: &str, room: usize) -> String {
        let Some(keep) = room.checked_sub(self.measure(CUT_NOTE)) else { return String::new() };
        let mut end = 0;
        let mut taken = 0;
        for (at, c) in text.char_indices() {
            taken += self.measure(c.encode_utf8(&mut [0; 4]));
            if taken > keep {
                break;
            }
            end = at + c.len_utf8();
        }
        let head = &text[..end];
        let head = head.rfind('\n').map_or(head, |i| &head[..i]);
        format!("{}{CUT_NOTE}", head.trim_end())
    }

    /// Count a refusal the caller decided without calling `admit` (a static
    /// body that cannot fit is refused before its macro runs).
    pub fn refuse(&mut self) {
        self.refusals += 1;
    }

    /// Units refused so far in this invocation.
    pub fn refusals(&self) -> usize {
        self.refusals
    }

    /// Charge text the caller adds between admitted bodies (separators).
    pub fn charge(&mut self, text: &str) {
        self.used += self.measure(text);
    }

    /// Hold back room for `text`, which must follow the next admitted body.
    pub fn reserve(&mut self, text: &str) {
        self.reserved = self.measure(text);
    }

    /// Spend the reservation: the body it was held for was admitted.
    pub fn commit_reservation(&mut self) {
        self.used += self.reserved;
        self.reserved = 0;
    }

    /// Drop the reservation unspent.
    pub fn cancel_reservation(&mut self) {
        self.reserved = 0;
    }
}

/// What ends a text [`ContextBudget::fit_core`] cut short.
pub const CUT_NOTE: &str = "\n\n[Cut to fit this hook's size limit.]";

/// The byte cap the hook budgets of a [`with_byte_cap`] run take; 0 outside
/// one.
static HOOK_BYTE_CAP: AtomicUsize = AtomicUsize::new(0);

/// Runs `f` with every hook budget it opens ([`ContextBudget::hook`]) capped
/// at `cap` bytes, for a harness whose hook output is limited in bytes and
/// whose limit its adapter supplies.
///
/// References:
/// - ADR-420 item 6: each harness's hook output carries its own size limit,
///   read from the adapter.
pub(crate) fn with_byte_cap<R>(cap: usize, f: impl FnOnce() -> R) -> R {
    HOOK_BYTE_CAP.store(cap.max(1), Ordering::SeqCst);
    let out = f();
    HOOK_BYTE_CAP.store(0, Ordering::SeqCst);
    out
}

/// Why a matched way or check was not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Suppression {
    /// The thread was shown the way and has not read it since.
    Shown,
    /// The thread read the way after its showing, and this many more
    /// compactions must pass before it may return.
    Waiting(u64),
    /// The hook's context budget had no room for it.
    ContextCap,
    /// The hook was too near its deadline to show it.
    Deadline,
}

impl Suppression {
    /// Why a way in `standing` is held, `None` for one that may fire.
    fn of(standing: Standing) -> Option<Self> {
        match standing {
            Standing::Unshown | Standing::Open => None,
            Standing::Shown => Some(Self::Shown),
            Standing::Waiting(left) => Some(Self::Waiting(left)),
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Shown => "shown",
            Self::Waiting(_) => "waiting",
            Self::ContextCap => "context_cap",
            Self::Deadline => "deadline",
        }
    }
}

/// Record a way or check that matched but was not shown, so the work of the
/// thread's record, the context cap and the hook's deadline is countable in the
/// event log. Cheap by design: no transcript read.
///
/// `kind` is `way` or `check`. The caller limits `shown` and `waiting` rows
/// to one per way, thread and context window; context-cap and deadline rows
/// are rare and log as they happen. A way's row carries its
/// [`RecordFields`]; a check, which decays on its own count, carries none.
///
/// References:
/// - ADR-715 item 5: the reasons `shown` and `waiting`, and the compactions
///   left.
#[allow(clippy::too_many_arguments)]
fn log_way_suppressed(
    kind: &str,
    id: &str,
    domain: &str,
    trigger: &str,
    why: Suppression,
    scope: &str,
    project_dir: &str,
    session_id: &str,
    record: Option<&RecordFields>,
) {
    let agent_id = session::current_agent();
    let mut fields: Vec<(&str, String)> = vec![
        ("event", "way_suppressed".into()),
        ("kind", kind.into()),
        ("way", id.into()),
        ("domain", domain.into()),
        ("trigger", trigger.into()),
        ("reason", why.reason().into()),
        ("scope", scope.into()),
        ("project", project_dir.into()),
        ("session", session_id.into()),
        ("agent_id", agent_id),
    ];
    if let Some(r) = record {
        fields.extend(r.fields());
    }
    let refs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    session::log_event(&refs);
}

/// Where a way stands in its agent thread, as its `way_fired`,
/// `way_redisclosed` and `way_suppressed` rows record it.
struct RecordFields {
    /// The thread's token position at the call, `None` when unknown. It
    /// dates the row and decides nothing.
    tick: Option<u64>,
    /// How many times the agent has read the way since its showing.
    reads: u64,
    /// The compactions before the way may return: on a fire row counted
    /// from the fire, on a suppressed row from now. `None` for a way that
    /// was never read since its showing, which no compaction brings back.
    left: Option<u64>,
    /// The session's compaction epoch, so a measurement can split a
    /// thread's rows by context window.
    epoch: u64,
}

impl RecordFields {
    /// The fields of a fire row, for a showing `thread` does not hold yet.
    fn fired(thread: &shown::Thread, id: &str, tick: Option<u64>) -> Self {
        let reads = thread.showing(id).map_or(0, |s| s.reads);
        RecordFields { tick, reads, left: shown::return_after(reads), epoch: thread.epoch() }
    }

    /// The fields of a suppressed row, for way `id` as `thread` records it.
    fn of(thread: &shown::Thread, id: &str, tick: Option<u64>) -> Self {
        let left = thread.standing(id).compactions_left().filter(|left| *left > 0);
        RecordFields { tick, reads: thread.showing(id).map_or(0, |s| s.reads), left, epoch: thread.epoch() }
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut out: Vec<(&'static str, String)> = self.tick.map(|t| ("token_position", t.to_string())).into_iter().collect();
        out.extend([("reads", self.reads.to_string()), ("compaction_epoch", self.epoch.to_string())]);
        if let Some(left) = self.left {
            out.push(("compactions_left", left.to_string()));
        }
        out
    }
}

/// The transcript the invoking hook named (`transcript_path` in its payload),
/// handed in as `--transcript` by the scan lanes. One `ways` process serves one
/// hook invocation, so this is process state rather than a parameter threaded
/// through every scan lane and into [`way_scored`]. Unset when the hook
/// predates the flag or the caller is a dry run; the firing path then falls
/// back to the session-id lookup exactly as before.
static FIRING_TRANSCRIPT: OnceLock<String> = OnceLock::new();

/// Normalise a `--transcript` value: an empty string is no path (a hook may
/// pass `--transcript=` with nothing behind it). Pure, so it is what the tests
/// pin; [`set_firing_transcript`] only stores its answer.
fn accept_transcript(path: Option<&str>) -> Option<String> {
    path.filter(|p| !p.is_empty()).map(str::to_string)
}

/// Record the transcript this process is firing ways for. A second call is a
/// no-op.
pub fn set_firing_transcript(path: Option<&str>) {
    if let Some(p) = accept_transcript(path) {
        let _ = FIRING_TRANSCRIPT.set(p);
    }
}

pub(crate) fn firing_transcript() -> Option<&'static str> {
    FIRING_TRANSCRIPT.get().map(String::as_str)
}

/// The model id a fire in this process is stamped with, `unknown` when none
/// was resolved: the one the invoking agent is running, read from its own
/// transcript ([`session::current_transcript`]). Only that transcript may
/// supply it. Subagent hooks report the parent's session id, so a lookup by
/// session or project could stamp a fire with a model it did not run under,
/// and a wrong model is worse than an absent one.
///
/// Resolved once per process. One `ways` invocation serves one hook call, and
/// every way it fires shares the transcript, so the parse is not repeated per
/// way.
pub(crate) fn firing_model(session_id: &str) -> &'static str {
    static MODEL: OnceLock<String> = OnceLock::new();
    MODEL.get_or_init(|| model_of(session::current_transcript(session_id).as_deref()))
}

/// The model the transcript names, `unknown` for none or for a transcript
/// with no assistant turn yet.
fn model_of(transcript: Option<&Path>) -> String {
    transcript
        .and_then(|t| crate::cmd::context::get_context_for_transcript(&t.to_string_lossy()).ok())
        .map_or_else(|| crate::cmd::context::UNKNOWN_MODEL.to_string(), |ctx| ctx.model)
}

/// Bound a matched surface to a single readable line for the `surface` telemetry
/// field: collapse all whitespace to single spaces and truncate to ~200 chars on
/// a char boundary (appending `…`). The snippet is a human read-side aid — a
/// judgeable record of *what* the semantic channel matched on — so it favours
/// legibility over fidelity.
const SURFACE_SNIPPET_CHARS: usize = 200;
fn surface_snippet(surface: &str) -> String {
    let collapsed = surface.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= SURFACE_SNIPPET_CHARS {
        return collapsed;
    }
    let head: String = collapsed.chars().take(SURFACE_SNIPPET_CHARS).collect();
    format!("{head}…")
}

/// What the show path resolves before it decides whether a way may fire.
struct Fireable {
    project_dir: String,
    domain: String,
    scope: String,
    way_file: std::path::PathBuf,
    is_project_local: bool,
    content: String,
}

/// Resolves a way for firing: the disable switches, its file, its scope and
/// its `refire:` field, which every firing way declares. `None` when it is
/// disabled, missing or out of scope, and an error without the field.
///
/// References:
/// - ADR-126: the `refire:` field.
/// - ADR-715: the field no longer decides when a way returns.
fn fireable(id: &str, session_id: &str) -> Result<Option<Fireable>> {
    fireable_in_scope(id, session_id, true)
}

/// [`fireable`], with the way's `scope:` check optional. A pull (ADR-701 §5)
/// skips it: the agent named the way, so the scope that decides what injection
/// may deliver does not decide what it may read. The disable switches still apply.
fn fireable_in_scope(id: &str, session_id: &str, enforce_scope: bool) -> Result<Option<Fireable>> {
    let project_dir = crate::util::project_dir();

    // Disable checks: domain (user scope) and per-way (project scope, ADR-131)
    let domain = id.split('/').next().unwrap_or(id).to_string();
    if session::domain_disabled(&domain) || session::way_disabled(id) {
        return Ok(None);
    }

    // Scope check
    let scope = session::detect_scope(session_id);
    let Some((way_file, is_project_local)) = session::resolve_way_file(id, &project_dir) else {
        return Ok(None);
    };

    // Read frontmatter for scope field
    let content = std::fs::read_to_string(&way_file)?;
    let scope_field = crate::frontmatter::field_in(&content, "scope").unwrap_or_default();
    if enforce_scope && !session::scope_matches(&scope_field, &scope) {
        return Ok(None);
    }

    if frontmatter::parse(&way_file)?.refire.is_none() {
        anyhow::bail!("way {id} is missing the `refire:` field that a way needs to fire");
    }
    Ok(Some(Fireable { project_dir, domain, scope, way_file, is_project_local, content }))
}

/// A way's delivered text: its static `body` with the `macro:` output prepended
/// or appended. A project-local macro runs only for a trusted project.
fn render_way(
    body: &str,
    content: &str,
    way_file: &Path,
    is_project_local: bool,
    run: &MacroRun,
) -> String {
    let macro_pos = crate::frontmatter::field_in(content, "macro");
    let way_dir = way_file.parent().unwrap_or(Path::new("."));
    let macro_file = way_dir.join("macro.sh");
    let macro_out = if macro_pos.is_some() && macro_file.is_file() {
        if is_project_local && !is_project_trusted(run.project_dir) {
            Some(format!(
                "**Note**: Project-local macro skipped (add {} to ~/.claude/trusted-project-macros to enable)",
                run.project_dir
            ))
        } else {
            run_macro(&macro_file, run)
        }
    } else {
        None
    };

    let mut output = String::new();

    if macro_pos.as_deref() == Some("prepend") {
        if let Some(ref out) = macro_out {
            output.push_str(out);
            output.push_str("\n\n");
        }
    }

    output.push_str(body);

    if macro_pos.as_deref() == Some("append") {
        if let Some(ref out) = macro_out {
            output.push('\n');
            output.push_str(out);
        }
    }
    output
}

/// A way as a subagent receives it at SubagentStart (`ways hook
/// subagent-start`): disable-checked, resolved across the project, user and
/// core roots, and rendered as [`way_scored`] renders it, but with no scope
/// check and no look at the record. The matching `ways scan task` already chose the way
/// for the subagent's scope (`subagent` or `teammate`, exported to its macro
/// as `WAYS_SCOPE`), and the subagent starts with fresh context whatever the
/// parent session has already been shown. The showing is recorded in the
/// subagent's own record (see [`record_injected`]). Empty when disabled or
/// missing.
pub fn subagent_way(id: &str, session_id: &str, scope: &str) -> Result<String> {
    let project_dir = crate::util::project_dir();
    let discarded = crate::cmd::scan::discard::reason(id);
    let Some((way_file, is_project_local)) = session::resolve_way_file(id, &project_dir) else {
        return Ok(String::new());
    };
    // Injection here is not held by the record, so neither is its discard.
    if let Some(why) = discarded {
        let at = crate::cmd::scan::discard::LaneLog { lane: "subagent", scope, session: session_id, project: &project_dir };
        crate::cmd::scan::discard::log_one(&crate::cmd::scan::discard::Hit { way: id, trigger: "subagent-start", span: None, scores: None }, &why, &at);
        return Ok(String::new());
    }
    let content = std::fs::read_to_string(&way_file)?;
    let body = static_way_body(&content);
    let run = MacroRun { session_id, project_dir: &project_dir, scope };
    let output = render_way(&body, &content, &way_file, is_project_local, &run);
    if !output.is_empty() {
        record_injected(id, session_id, &way_file);
    }
    Ok(output)
}

/// Record a way injected at SubagentStart as shown to the subagent: its
/// record, marker, token position and epoch, as [`way_scored`] records a
/// fire. Without it the subagent's first match would deliver the way again.
/// The tick is the subagent's token position ([`session::token_position`]).
/// Skipped when the payload named no agent: the showing is not main's.
///
/// References:
/// - ADR-711 item 4: a SubagentStart injection is the subagent's first fire.
fn record_injected(id: &str, session_id: &str, way_file: &Path) {
    if session::current_agent() == session::MAIN_AGENT {
        return;
    }
    if !frontmatter::parse(way_file).is_ok_and(|fm| fm.refire.is_some()) {
        return;
    }
    let mut thread = shown::lock_thread(session_id);
    thread.show(id, thread.epoch());
    drop(thread);
    stamp_disclosure(id, session_id, session::token_position(session_id));
}

/// Stamp that a way was disclosed to the session at `tick`: its marker, token
/// position and epoch. Returns the epoch stamped. Injection and a pull
/// (ADR-701 §5) both end here, so a pulled way reads as shown to every reader
/// of these stamps.
fn stamp_disclosure(id: &str, session_id: &str, tick: Option<u64>) -> u64 {
    session::stamp_way_marker(id, session_id, tick);
    session::stamp_way_tokens(id, session_id, tick);
    let epoch = session::get_epoch(session_id);
    session::stamp_way_epoch(id, session_id, epoch);
    epoch
}

/// Records a deferred run's disclosure (`ways hook commit`), as the show
/// path records it when it shows a way, a check or the core posture.
///
/// Applying a commit is idempotent. The commit's first write names its run,
/// and a run already applied records nothing again. A way's showing is
/// recorded under the thread's lock, in the compaction epoch it was shown in:
/// when the record already holds a showing or a read of that epoch or a later
/// one (two hooks of parallel tool calls that both showed the way), this one
/// records nothing. A check's count is re-checked under the same lock,
/// against the count its run decided on. A write for a session id that is
/// not plain is skipped.
pub(crate) fn apply_disclosure(writes: &[deferred::Disclosure]) {
    use deferred::Disclosure;
    for write in writes {
        if !session::is_plain_session_id(write.session()) {
            continue;
        }
        match write {
            Disclosure::Commit { session: session_id, id, .. } => {
                if !session::claim_commit(session_id, id) {
                    return;
                }
            }
            Disclosure::Way { id, session: session_id, tick, epoch } => {
                let mut thread = shown::lock_thread(session_id);
                let recorded = thread.show(id, epoch.unwrap_or_else(|| thread.epoch()));
                drop(thread);
                if recorded {
                    stamp_disclosure(id, session_id, *tick);
                }
            }
            Disclosure::Check { id, session: session_id, seen } => {
                // Under the thread's lock: another run that showed the check
                // on the same count recorded it already.
                let _thread = shown::lock_thread(session_id);
                if session::get_check_fires(id, session_id) == *seen {
                    session::bump_check_fires(id, session_id);
                }
            }
            Disclosure::Core { session: session_id, listed } => {
                session::stamp_core(session_id);
                session::stamp_listed(session_id, listed);
            }
        }
    }
}

/// The least time before the hook's deadline in which a way is still shown:
/// what writing its record and the envelope take.
const SHOW_MARGIN: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether [`way_scored`] would show this way now, budget aside: not disabled,
/// in scope, and free to fire by the thread's record. Read-only. The relevance
/// gate asks it so it judges only ways that would reach the agent.
///
/// References:
/// - ADR-196 §1: the gate judges only what would be shown.
pub(crate) fn would_fire(id: &str, session_id: &str) -> bool {
    matches!(fireable(id, session_id), Ok(Some(_))) && shown::thread(session_id).standing(id).may_fire()
}

/// Like [`way`], but records the embedding score that caused a semantic fire
/// onto the `way_fired` event (ADR-134 task D telemetry). `fire_score` is
/// `Some` only for embedding-channel fires from the in-process scan path;
/// keyword/state/CLI fires pass `None` and log no score (they have none). The
/// firing model is already implicit in `trigger` (`semantic:embedding:en|multi`).
///
/// `surface` is the noise-stripped surface the matcher scored (the `reduce_for_embed`
/// output common to both the late-interaction and single-vector paths). It is logged
/// — bounded by [`surface_snippet`] — only alongside a `fire_score`, i.e. on semantic
/// fires, giving the read-side precision instrument a judgeable record of what fired
/// each way without re-embedding history. Keyword fires already carry `matched_span`.
///
/// Returns the delivered text with what became of the way (fired, re-disclosed,
/// or held and why), which the prompt and task lanes write to their decision
/// record (ADR-701 §2).
pub fn way_scored(
    id: &str,
    session_id: &str,
    trigger: &str,
    fire_score: Option<f64>,
    matched_span: Option<&str>,
    surface: Option<&str>,
    mut budget: Option<&mut ContextBudget>,
) -> Result<Shown> {
    let Some(Fireable { project_dir, domain, scope, way_file, is_project_local, content }) = fireable(id, session_id)? else {
        return Ok(Shown::held(ShowOutcome::NotFireable));
    };
    // Shown earlier in this deferred run: held, as a recorded fire would be.
    if deferred::way_pending(id, session_id) {
        return Ok(Shown::held(ShowOutcome::HeldRefire));
    }
    // One transcript read per fire: the same tick dates the row and the
    // stamps below.
    let token_pos = session::token_position(session_id);
    // A way held by the thread's record logs once per context window; a
    // context-cap or deadline withhold logs every time (it is rare, and each
    // one is a missed delivery).
    let suppress = |why: Suppression, thread: &shown::Thread| {
        let held = RecordFields::of(thread, id, token_pos);
        log_way_suppressed("way", id, &domain, trigger, why, &scope, &project_dir, session_id, Some(&held));
    };
    let hold = |why: Suppression, thread: shown::Thread| {
        // Released first: marking the hold takes the thread's lock again.
        let thread = thread.unlocked();
        if shown::first_hold_in_window(session_id, id) {
            suppress(why, &thread);
        }
        Ok(Shown::held(ShowOutcome::HeldRefire))
    };

    // Fast path, unlocked: most suppressed ways stop here without the lock.
    let thread = shown::thread(session_id);
    if let Some(why) = Suppression::of(thread.standing(id)) {
        return hold(why, thread);
    }
    // A static body that cannot fit is withheld before its macro runs: the
    // macro only adds to it. Later, smaller candidates may still fit.
    let body = static_way_body(&content);
    if let Some(b) = budget.as_deref_mut() {
        if !b.fits(&body) {
            b.refuse();
            suppress(Suppression::ContextCap, &thread);
            return Ok(Shown::held(ShowOutcome::HeldContextCap));
        }
    }

    // The macro runs outside the thread's lock: a macro may call git or gh,
    // and holding the lock across it would serialize parallel hooks.
    let run = MacroRun { session_id, project_dir: &project_dir, scope: &scope };
    let output = render_way(&body, &content, &way_file, is_project_local, &run);

    // Critical section: re-check, admit, record. Parallel tool calls run
    // concurrent hooks, and another process may have fired this way while the
    // macro ran; the re-check under the lock sees its record, so the way is
    // delivered once. The showing is recorded only once the body is admitted:
    // a way the budget withholds was not shown, and must stay free to fire.
    // A hook past its deadline is killed with its output, so a fire recorded
    // now would stand for text the agent never sees. The hold is logged, so
    // a session with the gate off still shows it.
    if crate::hook_deadline::nearly_passed(SHOW_MARGIN) {
        suppress(Suppression::Deadline, &thread);
        return Ok(Shown::held(ShowOutcome::HeldDeadline));
    }
    let mut thread = shown::lock_thread(session_id);
    let standing = thread.standing(id);
    if let Some(why) = Suppression::of(standing) {
        return hold(why, thread);
    }
    if let Some(b) = budget {
        if !b.admit(&output) {
            suppress(Suppression::ContextCap, &thread.unlocked());
            return Ok(Shown::held(ShowOutcome::HeldContextCap));
        }
    }
    // The row says what the record holds once the showing is written.
    let shown_in = thread.epoch();
    let recorded = RecordFields::fired(&thread, id, token_pos);
    // A deferred run queues the showing for its commit, in the epoch it was
    // decided in.
    let deferring = deferred::defer(deferred::Disclosure::Way {
        id: id.to_string(),
        session: session_id.to_string(),
        tick: token_pos,
        epoch: Some(shown_in),
    });
    if !deferring {
        thread.show(id, shown_in);
    }
    let thread = thread.unlocked();
    let is_redisclosure = standing == Standing::Open;

    let epoch = if deferring { session::get_epoch(session_id) } else { stamp_disclosure(id, session_id, token_pos) };

    // Tree disclosure tracking
    let (tree_depth, parent_id, parent_epoch, epoch_from_parent) =
        compute_tree_metrics(id, session_id, &thread);

    let (sibling_total, sibling_fired) = count_siblings(id, &project_dir, session_id, &thread);

    // Metrics JSONL
    let agent_id = session::current_agent();

    session::append_metric(
        session_id,
        &json!({
            "way": id,
            "parent": parent_id.as_deref().unwrap_or("none"),
            "depth": tree_depth,
            "epoch": epoch,
            "parent_epoch": parent_epoch,
            "epoch_distance": epoch_from_parent,
            "sibling_total": sibling_total,
            "sibling_fired": sibling_fired,
            "trigger": trigger,
            "agent_id": agent_id,
        }),
    );

    // Event logging
    let mut log_fields: Vec<(&str, String)> = vec![
        ("event", if is_redisclosure { "way_redisclosed" } else { "way_fired" }.to_string()),
        ("way", id.to_string()),
        ("domain", domain.to_string()),
        ("trigger", trigger.to_string()),
        ("scope", scope),
        ("project", project_dir),
        ("session", session_id.to_string()),
        // The model id the invoking agent was running at fire time, read from
        // the transcript the hook named. Written on every fire so `ways tune stats`
        // can split fires and re-disclosures by model. The literal `unknown`
        // records that no model was resolved: no `--transcript` given (dry run,
        // task lane, hook predating the flag), the path not readable, or no
        // assistant turn yet (the launch race). Rows that lack the field
        // predate it. Identification only: nothing reads this field to decide
        // whether a way fires.
        ("model", firing_model(session_id).to_string()),
        // Which agent the fire was delivered to. Subagent hooks report the
        // parent's session id, so without this a parallel fan-out reads as one
        // session on the read side; `ways tune stats` keys hook invocations on it.
        ("agent_id", agent_id),
    ];
    // The tick, the reads, the compactions before the way may return, and the
    // session's compaction epoch.
    log_fields.extend(recorded.fields());
    // ADR-134 task D: the calibrated probability that fired this way, feeding the
    // fire-score telemetry that calibration (ADR-156) is fit from. Logged on every
    // semantic fire — first-fire *and* redisclosure — so precision is measurable
    // across the whole fire population, not just the first-fire slice. The score is
    // worth writing at fire time because it is not cheaply recoverable later (that
    // would mean re-embedding the historical surface against the corpus).
    // Calibration still isolates the *placement* population cleanly by filtering on
    // the event kind (`way_fired`, per tune_precision.rs), so widening the score to
    // redisclosures does not bias the derivation — it just makes the redisclosure
    // score available as a cadence signal. Keyword/state/CLI fires pass None and log
    // no score (they have none).
    if let Some(score) = fire_score {
        log_fields.push(("fire_score", format!("{score:.4}")));
        // The surface rides with the score (semantic fires only): together they make
        // a fire judgeable on the read side — "this score, on this text" — without
        // re-embedding the historical surface. A redisclosure carries its own surface,
        // so this is not gated on first-fire (unlike `matched_span`).
        if let Some(s) = surface.filter(|s| !s.is_empty()) {
            log_fields.push(("surface", surface_snippet(s)));
        }
    }
    // ADR-153 §3: the deterministic-channel match text, so introspection can show
    // *what* fired the way without transcript replay. First-fire only (a
    // redisclosure's re-trigger is a different match); semantic never carries one.
    if let (false, Some(span)) = (is_redisclosure, matched_span) {
        // A zero-width author pattern (e.g. `^`) fires but matches an empty string;
        // recording an empty span is pure telemetry noise, so skip it (the fire
        // decision was already made upstream — this only gates what's logged).
        if !span.is_empty() {
            log_fields.push(("matched_span", span.to_string()));
        }
    }
    if let Some(ref p) = parent_id {
        log_fields.push(("parent", p.clone()));
        log_fields.push(("tree_depth", tree_depth.to_string()));
        if let Some(dist) = epoch_from_parent {
            log_fields.push(("epoch_distance", dist.to_string()));
        }
    }
    let team = session::detect_team(session_id);
    if let Some(t) = team {
        log_fields.push(("team", t));
    }
    let refs: Vec<(&str, &str)> = log_fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
    session::log_event(&refs);

    let outcome = if is_redisclosure { ShowOutcome::Redisclosed } else { ShowOutcome::Fired };
    Ok(Shown { body: output, outcome })
}

// ── ways show check ─────────────────────────────────────────────

pub fn check(id: &str, session_id: &str, trigger: &str, match_score: f64) -> Result<String> {
    check_within(id, session_id, trigger, match_score, None)
}

/// [`check`] charged against a hook's [`ContextBudget`] when one is given.
pub fn check_within(
    id: &str,
    session_id: &str,
    trigger: &str,
    match_score: f64,
    mut budget: Option<&mut ContextBudget>,
) -> Result<String> {
    let project_dir = crate::util::project_dir();

    // A domain disable or a project toggle (ADR-131) refuses the check once its
    // score is known: one that would have fired is logged as a discarded
    // check fire, decaying on its own count.
    let domain = id.split('/').next().unwrap_or(id);
    let discarded = crate::cmd::scan::discard::reason(id);

    // One output carries a check once: a deferred run that already queued
    // it (a second path of one patch) holds it.
    if deferred::check_fires_pending(id, session_id) > 0 {
        return Ok(String::new());
    }

    // Scope check
    let scope = session::detect_scope(session_id);

    let (check_file, _is_project_local) = match session::resolve_check_file(id, &project_dir) {
        Some(r) => r,
        None => return Ok(String::new()),
    };

    let check_content = std::fs::read_to_string(&check_file)?;
    let scope_field = crate::frontmatter::field_in(&check_content, "scope").unwrap_or_default();
    if !scope_field.is_empty() && !session::scope_matches(&scope_field, &scope) {
        return Ok(String::new());
    }

    // Epoch distance: from the parent way, where this window showed it. A
    // parent the thread was shown in an earlier window is held and leaves no
    // stamp here, so the window's first check stands at the full distance,
    // with the anchor, and each next one is measured from the check before
    // it. Without that every check would stand at the full distance.
    //
    // References:
    // - ADR-715 item 2: a compaction does not show the parent again.
    const FULL_DISTANCE: u64 = 30;
    let epoch = session::get_epoch(session_id);
    let way_has_fired = session::way_is_shown(id, session_id);
    let epoch_distance = if way_has_fired {
        session::epoch_distance(id, session_id)
    } else if shown::thread(session_id).showing(id).is_some() {
        session::epochs_since_check(id, session_id, discarded.is_some()).unwrap_or(FULL_DISTANCE)
    } else {
        FULL_DISTANCE
    }
    .min(FULL_DISTANCE);

    // Fire count
    let fire_count = match discarded {
        Some(_) => session::get_discarded_check_fires(id, session_id),
        None => session::get_check_fires(id, session_id),
    };

    // Scoring curve
    let distance_factor = ((epoch_distance as f64) + 1.0).ln() + 1.0;
    let decay_factor = 1.0 / (fire_count as f64 + 1.0);
    let effective_score = match_score * distance_factor * decay_factor;

    // Threshold
    let threshold: f64 = crate::frontmatter::field_in(&check_content, "threshold")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2.0);

    if effective_score < threshold {
        return Ok(String::new());
    }
    if let Some(why) = discarded {
        let fire_count = session::bump_discarded_check_fires(id, session_id);
        session::log_event_with(
            &[
                ("event", "check_fired"),
                ("check", id),
                ("domain", domain),
                ("trigger", trigger),
                ("epoch", &epoch.to_string()),
                ("distance", &epoch_distance.to_string()),
                ("fire_count", &fire_count.to_string()),
                ("match_score", &format!("{match_score:.2}")),
                ("effective_score", &format!("{effective_score:.2}")),
                ("scope", &scope),
                ("project", &project_dir),
                ("session", session_id),
                ("agent_id", &session::current_agent()),
                ("lane", "check"),
            ],
            &[("discarded", crate::cmd::scan::discard::object(&why))],
        );
        return Ok(String::new());
    }

    // Include anchor section when epoch distance >= 5
    let include_anchor = epoch_distance >= 5;
    let sections = check_sections_text(&check_content, include_anchor);

    // A check and the parent way it pulls in are one budget unit: the pair
    // goes out together or not at all. A withheld check is logged and its fire
    // count is not bumped.
    let withhold = || {
        log_way_suppressed("check", id, domain, trigger, Suppression::ContextCap, &scope, &project_dir, session_id, None);
        Ok(String::new())
    };
    let mut output = String::new();
    let mut parent_shown = false;

    // If parent way hasn't fired, pull it in alongside the check, holding back
    // room for the check's sections (and the newline between them) meanwhile.
    let refusals_before = budget.as_deref().map_or(0, ContextBudget::refusals);
    if !way_has_fired {
        if let Some(b) = budget.as_deref_mut() {
            b.reserve(&format!("\n{sections}"));
        }
        let parent_out =
            way_scored(id, session_id, "check-pull", None, None, None, budget.as_deref_mut())?.body;
        if let Some(b) = budget.as_deref_mut() {
            if parent_out.is_empty() {
                b.cancel_reservation();
            } else {
                b.commit_reservation();
            }
        }
        if !parent_out.is_empty() {
            output.push_str(&parent_out);
            output.push('\n');
            parent_shown = true;
        }
    }

    // Parent shown: its reservation already paid for the sections. Otherwise
    // the check stands alone, and is withheld when the parent was withheld for
    // the cap (the pair is one unit) or the sections do not fit.
    if !parent_shown {
        if let Some(b) = budget {
            if b.refusals() > refusals_before || !b.admit(&sections) {
                return withhold();
            }
        }
    }

    output.push_str(&sections);

    // Bump fire count, or queue it in a deferred run.
    // A queued check is held above, so `fire_count` is the recorded count.
    if !deferred::defer(deferred::Disclosure::Check { id: id.to_string(), session: session_id.to_string(), seen: fire_count }) {
        session::bump_check_fires(id, session_id);
    }

    // Log
    let anchored = if include_anchor { "true" } else { "false" };
    let counted = (fire_count + 1).to_string();
    let (epoch, distance) = (epoch.to_string(), epoch_distance.to_string());
    let (match_score, effective_score) = (format!("{match_score:.2}"), format!("{effective_score:.2}"));
    // Whose fire count this is: check state is kept per agent.
    let agent_id = session::current_agent();
    // The parent's epoch, where this window showed it.
    let way_epoch = session::way_is_shown(id, session_id).then(|| session::get_way_epoch(id, session_id).to_string());
    let mut fields = vec![
        ("event", "check_fired"),
        ("check", id),
        ("domain", domain),
        ("trigger", trigger),
        ("epoch", &epoch),
        ("distance", &distance),
        ("fire_count", &counted),
        ("match_score", &match_score),
        ("effective_score", &effective_score),
        ("anchored", anchored),
        ("scope", &scope),
        ("project", &project_dir),
        ("session", session_id),
        ("agent_id", &agent_id),
    ];
    if let Some(way_epoch) = &way_epoch {
        fields.push(("way_epoch", way_epoch));
    }
    session::log_event(&fields);

    Ok(output)
}

// ── ways show core ──────────────────────────────────────────────

/// The footer of the session preamble: the version the running binary
/// carries, as `ways --version` prints it. It reads no file and runs no
/// command.
///
/// References:
/// - ADR-416 item 7: the footer shows the binary's version and nothing else.
fn version_footer() -> String {
    format!("\n---\n_Ways version: {}_", crate::LONG_VERSION)
}

/// The session preamble whole, as `ways show core` prints it.
pub fn core(session_id: &str) -> Result<String> {
    let (index, posture) = core_parts(session_id)?;
    Ok(index + &posture)
}

/// The session preamble in two parts: what the core macro prints, which lists
/// the ways, and the posture's own text with its footer.
pub(crate) fn core_parts(session_id: &str) -> Result<(String, String)> {
    let ways_dir = crate::paths::shipped_ways_root();
    let mut index = String::new();
    let mut output = String::new();

    // Run the macro for the dynamic ways table
    let macro_file = ways_dir.join("macro.sh");
    if macro_file.is_file() {
        let project_dir = crate::util::project_dir();
        let run = MacroRun { session_id, project_dir: &project_dir, scope: "agent" };
        if let Some(out) = run_macro(&macro_file, &run) {
            index.push_str(&out);
            index.push('\n');
        }
    }

    // Output core.md body with language substitution
    let core_file = ways_dir.join("core.md");
    if core_file.is_file() {
        let content = std::fs::read_to_string(&core_file)?;
        let mut body = body_text(&content);

        // Replace hardcoded English directive with configured language
        let lang = crate::cmd::language::resolve_language();
        if lang != "en" {
            body = body.replace(
                "All file output (commit messages, comments, documentation, PR descriptions) must be in English regardless of interface language setting.",
                &format!("All file output (commit messages, comments, documentation, PR descriptions) must be in {lang}. Code identifiers (variable names, function names) should remain in English."),
            );
        }

        output.push_str(&body);
    }

    // Version info
    output.push_str(&version_footer());

    // Update status from cache
    output.push_str(&update_status_text());

    // Stamp core marker, or queue it in a deferred run.
    if !deferred::defer(deferred::Disclosure::Core { session: session_id.to_string(), listed: Vec::new() }) {
        session::stamp_core(session_id);
    }

    Ok((index, output))
}

// ── ways show attend/<signal> ──────────────────────────────────

/// The first eligible way that handles `signal`, for the agent that ran
/// `ways show attend`. The agent asked for it, so it is a read, as
/// `ways_read` is: the text is always printed, and the thread's record counts
/// it as one. A switched-off handler, one scoped to another kind of agent and
/// one whose `when:` block fails are passed over.
///
/// References:
/// - ADR-715 item 3: a read delivers the text, whatever was shown before.
pub fn attend(signal: &str, session_id: &str) -> Result<String> {
    // Every root the engine reads, project first: the first eligible way wins.
    let project_dir = crate::util::project_dir();
    let dirs = crate::paths::ways_roots(Some(std::path::Path::new(&project_dir)));

    let matched_ids = attend_ids(signal, &dirs);

    if matched_ids.is_empty() {
        return Ok(format!("No way handles attend signal '{signal}'.\n"));
    }

    let scope = session::detect_scope(session_id);
    for id in &matched_ids {
        // A signal names a way by id, past the scan lanes that check `when:`.
        if !when_holds(id, &project_dir) {
            continue;
        }
        let read = match pull::read(id, Some(session_id)) {
            Err(e) if pull::reason_of(&e) == "disabled" => continue,
            read => read?,
        };
        if !session::scope_matches(&read.scope, &scope) {
            continue;
        }
        let trigger = format!("attend:{signal}");
        pull::stamp_as(id, session_id, Some(&trigger))?;
        // `ways session ways` names a row's trigger from the metrics.
        session::append_metric(session_id, &json!({"way": id, "trigger": trigger, "agent_id": session::current_agent()}));
        return Ok(read.body);
    }

    Ok(String::new())
}

/// Whether way `id`'s `when:` block holds in `project_dir`. The scan lanes
/// check it as they match; a caller that reaches a way by id asks here.
pub(crate) fn when_holds(id: &str, project_dir: &str) -> bool {
    session::resolve_way_file(id, project_dir)
        .and_then(|(file, _)| std::fs::read_to_string(file).ok())
        .is_none_or(|content| crate::cmd::scan::candidates::when_holds(&content, project_dir))
}

/// The ids of the ways that handle attend `signal`, in root order. A way
/// counts only when its own file declares the signal and is the copy that
/// resolves: a project way that drops the trigger opts out, and a shadowed
/// copy never speaks for the way.
fn attend_ids(signal: &str, dirs: &[std::path::PathBuf]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for dir in dirs {
        for path in crate::scanner::md_files(dir, crate::scanner::MdKind::Ways) {
            let Ok(content) = std::fs::read_to_string(&path) else { continue };
            if !extract_attend_signals(&content).iter().any(|s| s == signal) {
                continue;
            }
            let Ok(rel) = path.strip_prefix(dir) else { continue };
            // "attend/context-pressure/context-pressure" → "attend/context-pressure"
            let id = normalize_way_id(&rel.with_extension("").to_string_lossy().replace('\\', "/"));
            let resolved = dirs.iter().find_map(|d| session::find_way_in_dir(&d.join(&id)));
            if resolved.as_deref() == Some(path.as_path()) && !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

/// Normalize a way ID: if the last segment matches its parent dir name, collapse.
/// e.g., "attend/context-pressure/context-pressure" → "attend/context-pressure"
fn normalize_way_id(id: &str) -> String {
    let parts: Vec<&str> = id.split('/').collect();
    if parts.len() >= 2 && parts[parts.len() - 1] == parts[parts.len() - 2] {
        parts[..parts.len() - 1].join("/")
    } else {
        id.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The footer names the version the binary was built with, exactly as
    /// `ways --version` prints it, and never `unknown`.
    #[test]
    fn the_footer_carries_the_binary_version() {
        let footer = version_footer();
        assert_eq!(footer, format!("\n---\n_Ways version: {}_", crate::LONG_VERSION));
        assert!(footer.contains(env!("CARGO_PKG_VERSION")));
        assert!(!footer.contains("Ways version: unknown"));
    }

    /// Every file under `dir`, for finding the state a fire leaves.
    fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        entries.flatten().flat_map(|e| if e.path().is_dir() { files_under(&e.path()) } else { vec![e.path()] }).collect()
    }

    /// A hook too near its deadline to show a way holds it: no fire is
    /// recorded, the way stays unshown, and the hold is logged as a suppression with reason
    /// `deadline`, so a gate-off session still shows it. The deadline is set
    /// once per process, so the test reruns itself in a child with homes of
    /// its own, and the child calls the same function a hook does.
    #[test]
    fn a_way_held_at_the_deadline_records_no_fire_and_logs_the_hold() {
        const CHILD: &str = "WAYS_TEST_HELD_DEADLINE";
        let name = "cmd::show::tests::a_way_held_at_the_deadline_records_no_fire_and_logs_the_hold";
        if let Some(base) = std::env::var_os(CHILD).map(std::path::PathBuf::from) {
            crate::hook_deadline::start(std::time::Duration::ZERO);
            let shown = way_scored("tdl/held", "held-deadline", "keyword", None, None, None, None).unwrap();
            assert!(matches!(shown.outcome, ShowOutcome::HeldDeadline), "{}", shown.outcome.as_str());
            let events = std::fs::read_to_string(base.join("state/agent-ways/events.jsonl")).unwrap_or_default();
            let held: Vec<serde_json::Value> = events
                .lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .filter(|v| v["event"] == "way_suppressed" && v["way"] == "tdl/held")
                .collect();
            assert_eq!(held.len(), 1, "{events}");
            assert_eq!(held[0]["reason"], "deadline");
            assert!(!events.contains("\"way_fired\""), "{events}");
            let state = files_under(&base.join("run"));
            assert!(!state.iter().any(|p| p.to_string_lossy().contains(".marker.")), "no fire recorded: {state:?}");
            assert_eq!(shown::thread_of("held-deadline", "main").showing("tdl/held"), None, "the hold was recorded as a showing");
            return;
        }
        let base = std::env::temp_dir().join(format!("ways-held-deadline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let way = base.join("proj/.agents/ways/tdl/held");
        std::fs::create_dir_all(&way).unwrap();
        std::fs::write(way.join("held.md"), "---\ndescription: a way the deadline holds\nrefire: 0.15\n---\nbody\n").unwrap();
        for d in ["run", "state", "config", "data", "cache", "home"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads", "1"])
            .env(CHILD, &base)
            .env("XDG_RUNTIME_DIR", base.join("run"))
            .env("XDG_STATE_HOME", base.join("state"))
            .env("XDG_CONFIG_HOME", base.join("config"))
            .env("XDG_DATA_HOME", base.join("data"))
            .env("XDG_CACHE_HOME", base.join("cache"))
            .env("HOME", base.join("home"))
            .env("CLAUDE_PROJECT_DIR", base.join("proj"))
            .env_remove("CLAUDE_AGENT_ID")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&base);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
        assert!(stdout.contains("1 passed"), "the child ran the test: {stdout}");
    }

    fn attend_way(root: &std::path::Path, id: &str, trigger: bool) {
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let fm = if trigger { "trigger:\n  type: attend\n  signals:\n    - sig\n" } else { "description: opted out\n" };
        std::fs::write(dir.join(format!("{}.md", id.rsplit('/').next().unwrap())), format!("---\n{fm}---\nbody\n")).unwrap();
    }

    #[test]
    fn attend_reads_the_resolving_copy_only() {
        let base = std::env::temp_dir().join(format!("ways-attend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (proj, ship) = (base.join("proj"), base.join("ship"));
        // The project overrides `a/dropped` without the trigger: it opts out.
        attend_way(&proj, "a/dropped", false);
        attend_way(&ship, "a/dropped", true);
        // Both roots carry `a/both`: it is listed once.
        attend_way(&proj, "a/both", true);
        attend_way(&ship, "a/both", true);
        attend_way(&ship, "a/shipped", true);
        let ids = super::attend_ids("sig", &[proj, ship]);
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert!(ids.contains(&"a/both".to_string()) && ids.contains(&"a/shipped".to_string()), "{ids:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The model comes from the agent's own transcript and nowhere else: a
    /// session or project lookup could land on the parent's or a sibling's. A
    /// transcript with no assistant turn yet (the launch race) names none.
    #[test]
    fn a_fire_names_no_model_its_own_transcript_does_not() {
        assert_eq!(model_of(None), crate::cmd::context::UNKNOWN_MODEL);
        let dir = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-fire-model-{}", std::process::id())));
        std::fs::create_dir_all(&*dir).unwrap();
        let early = dir.join("early.jsonl");
        std::fs::write(&early, "{\"type\":\"user\"}\n").unwrap();
        assert_eq!(model_of(Some(&early)), crate::cmd::context::UNKNOWN_MODEL);
        assert_eq!(model_of(Some(&dir.join("absent.jsonl"))), crate::cmd::context::UNKNOWN_MODEL);
    }

    #[test]
    fn accept_transcript_rejects_empty_and_keeps_paths() {
        // A hook may pass `--transcript=` with nothing behind it; an empty
        // value must not claim the slot.
        assert_eq!(accept_transcript(Some("")), None);
        assert_eq!(accept_transcript(None), None);
        assert_eq!(accept_transcript(Some("/t/s.jsonl")), Some("/t/s.jsonl".to_string()));
    }

    #[test]
    fn surface_snippet_collapses_whitespace() {
        assert_eq!(
            surface_snippet("write   an\nADR\tand   open a PR"),
            "write an ADR and open a PR"
        );
    }

    #[test]
    fn surface_snippet_bounds_long_input_on_char_boundary() {
        let long = "é".repeat(500); // multi-byte; truncation must not split a char
        let out = surface_snippet(&long);
        assert_eq!(out.chars().count(), SURFACE_SNIPPET_CHARS + 1, "200 chars + ellipsis");
        assert!(out.ends_with('…'));
    }

    #[test]
    fn surface_snippet_leaves_short_input_untruncated() {
        let s = "short surface";
        assert_eq!(surface_snippet(s), s);
    }

    #[test]
    fn normalize_collapses_duplicate_leaf() {
        assert_eq!(
            normalize_way_id("meta/attend/context-pressure/context-pressure"),
            "meta/attend/context-pressure"
        );
    }

    #[test]
    fn normalize_preserves_distinct_leaf() {
        assert_eq!(
            normalize_way_id("softwaredev/code/testing"),
            "softwaredev/code/testing"
        );
    }

    #[test]
    fn normalize_single_segment() {
        assert_eq!(normalize_way_id("testing"), "testing");
    }

    // ── ContextBudget (#528) ────────────────────────────────────

    #[test]
    fn budget_skips_a_body_that_does_not_fit_and_admits_later_ones() {
        let mut b = ContextBudget::new(10);
        assert!(b.admit("abcd"));
        b.charge("\n\n");
        assert!(b.admit("ab"), "6 + 2 = 8 fits under 10");
        assert!(!b.admit("abc"), "8 + 3 = 11 is over the cap");
        assert_eq!(b.refusals(), 1);
        assert!(b.admit("xy"), "a refusal does not stop admission: 8 + 2 = 10 fits");
        assert!(!b.admit("z"));
        assert!(b.admit(""), "an empty body always fits");
    }

    #[test]
    fn budget_admits_an_oversized_first_body() {
        let mut b = ContextBudget::new(10);
        assert!(b.admit(&"x".repeat(25)), "the first body is never dropped");
        assert!(!b.admit("y"));
        assert_eq!(b.refusals(), 1);
    }

    #[test]
    fn budget_counts_utf16_units_like_claude_code() {
        // One astral-plane char is two UTF-16 units, as a JS string counts it.
        assert_eq!(context_chars("😀"), 2);
        assert_eq!(context_chars("é"), 1);
        let mut b = ContextBudget::new(3);
        assert!(b.admit("😀"));
        assert!(!b.admit("😀"), "2 + 2 = 4 is over a cap of 3");
    }

    #[test]
    fn check_and_parent_are_one_unit() {
        // Room for the parent alone but not the parent plus the check's
        // reserved sections: the parent is refused, and the refusal count tells
        // the check to withhold itself too.
        let mut b = ContextBudget::new(20);
        assert!(b.admit("0123456789"));
        let before = b.refusals();
        b.reserve("abcde");
        assert!(!b.admit("012345"), "10 + 6 + 5 reserved = 21 is over");
        b.cancel_reservation();
        assert!(b.refusals() > before, "the pair's refusal is visible to the check");
        assert!(b.admit("0123"), "later, smaller units are still admitted");

        // The pair fits: the parent is admitted and the reservation is spent.
        let mut b = ContextBudget::new(20);
        assert!(b.admit("0123456789"));
        b.reserve("abcd");
        assert!(b.admit("0123"));
        b.commit_reservation();
        assert!(!b.admit("xyz"), "18 + 3 is over");
    }

    #[test]
    fn hook_budget_is_the_documented_cap() {
        assert_eq!(HOOK_CONTEXT_CAP, 10_000);
        let mut b = ContextBudget::hook();
        assert!(b.admit(&"x".repeat(6_000)));
        assert!(b.admit(&"x".repeat(4_000)), "exactly at the cap fits");
        assert!(!b.admit("x"));
    }

    /// The hook names the parent's transcript, but a subagent's model comes
    /// from its own file, the one its token position is read from.
    #[test]
    fn a_subagent_fires_under_its_own_model() {
        let root = std::env::temp_dir().join(format!("ways-firing-sub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claude = claude_sessions::ClaudeDir::at(root.join(".claude"));
        let turn = |model: &str| {
            format!(r#"{{"type":"assistant","message":{{"model":"{model}","usage":{{"input_tokens":5000,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#)
                + "\n"
        };
        let dir = root.join(".claude/projects/-srv-p");
        std::fs::create_dir_all(dir.join("sess/subagents")).unwrap();
        let parent = dir.join("sess.jsonl");
        std::fs::write(&parent, turn("claude-opus-4-8")).unwrap();
        std::fs::write(dir.join("sess/subagents/agent-asub.jsonl"), turn("claude-haiku-4-5")).unwrap();

        let own = session::transcript_in(&claude, parent.to_str(), "/srv/p", "sess", "asub");
        assert_eq!(own.as_deref(), Some(dir.join("sess/subagents/agent-asub.jsonl").as_path()));
        assert_eq!(model_of(own.as_deref()), "claude-haiku-4-5");
        // The main agent, given the same hook transcript, reads the parent's.
        let main = session::transcript_in(&claude, parent.to_str(), "/srv/p", "sess", session::MAIN_AGENT);
        assert_eq!(model_of(main.as_deref()), "claude-opus-4-8");
        std::fs::remove_dir_all(&root).ok();
    }
}
