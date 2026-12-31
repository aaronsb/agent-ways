// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A way pulled on request: `ways_read` (ADR-701 §5).
//!
//! Serving and stamping are two steps, because only the second needs to know
//! which agent asked. [`read`] returns the body as injection renders it and
//! changes nothing: the MCP server is shared by a session's subagents and
//! cannot tell them from main. [`stamp`] runs from the hook that follows a
//! finished `ways_read` (ways-hooks' read lane, in every harness), whose
//! payload names the calling agent, and records the disclosure for that agent
//! as injection does, so the next scan does not repeat the way. Every pull the hook sees, stamped or refused, also
//! writes a decision record that joins its turn's scan (ADR-701 §2).
//!
//! A pull needs no match, no judge and no scope, and the thread's record of
//! shown ways does not hold it back. It is what lets a shown way return: the
//! agent says by reading it that the text was lost and is needed. The disable switches still apply, and an
//! id is validated and its file confined to the ways roots before anything is
//! read or written.
//!
//! References:
//! - ADR-715 item 3: a read opens a shown way to return.

use anyhow::Result;
use serde_json::json;
use std::path::{Path, PathBuf};

use super::{fireable_in_scope, render_way, stamp_disclosure, static_way_body, MacroRun};
use crate::session::{self, shown, shown::Standing};

/// What a read serves.
#[derive(Debug)]
pub struct Read {
    pub body: String,
    /// The way's `scope:` field, `agent` when it names none.
    pub scope: String,
    /// Set when the way's scope does not match the session's.
    pub note: Option<String>,
}

/// A pull refused before it touched anything. `reason` is a short fixed phrase
/// the event log can carry; `message` is for the caller and may quote the id.
#[derive(Debug)]
pub(crate) struct Refused {
    pub reason: &'static str,
    message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Refused {}

fn refuse(reason: &'static str, message: String) -> anyhow::Error {
    Refused { reason, message }.into()
}

/// The reason a pull error carries, `error` for anything unplanned.
pub(crate) fn reason_of(e: &anyhow::Error) -> &'static str {
    e.downcast_ref::<Refused>().map_or("error", |r| r.reason)
}

/// Longest id written to the event log. The id comes from the model.
const LOGGED_ID_CHARS: usize = 64;

/// Log a pull the hook declined to stamp, with the reason.
pub fn log_refused(id: &str, session_id: &str, reason: &str) {
    let shown: String = id.chars().take(LOGGED_ID_CHARS).collect();
    let project_dir = crate::util::project_dir();
    let scope = session::detect_scope(session_id);
    log_pulled(&Pulled {
        id: &shown,
        trigger: None,
        domain: "",
        session_id,
        project_dir: &project_dir,
        scope: &scope,
        tick: None,
        window: "none",
        out_of_band: false,
        epoch_distance: None,
        record: None,
        stamped: false,
        reason: Some(reason),
    });
}

/// An id is a way path: `/`-separated parts of `[A-Za-z0-9._-]`, none empty,
/// `.` or `..`. That rules out absolute paths, `\`, and any climb out of a root.
pub(crate) fn check_id(id: &str) -> Result<()> {
    let plain = |part: &str| {
        !part.is_empty() && part != "." && part != ".." && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if id.split('/').all(plain) {
        Ok(())
    } else {
        Err(refuse("invalid id", format!("`{id}` is not a way id: expected `/`-separated parts of letters, digits, `.`, `_` and `-`")))
    }
}

/// The way's file and whether it is project-local, for an id that passed
/// [`check_id`], is on, and resolves to a file inside a ways root.
fn resolve(id: &str, project_dir: &str) -> Result<(PathBuf, bool)> {
    check_id(id)?;
    if let Some(why) = disabled_reason(id) {
        return Err(refuse("disabled", format!("way {id} is disabled: {why}")));
    }
    let Some((file, local)) = session::resolve_way_file(id, project_dir) else {
        return Err(refuse("not found", format!("no way named {id} in the project, user or core roots")));
    };
    if !inside_a_root(&file, project_dir) {
        return Err(refuse("outside roots", format!("way {id} resolves outside the ways roots")));
    }
    Ok((file, local))
}

/// Whether [`read`] would serve `id`: it is on and resolves.
pub(super) fn serves(id: &str, project_dir: &str) -> bool {
    resolve(id, project_dir).is_ok()
}

/// Whether `file`, links resolved, sits under one of the ways roots, links resolved.
fn inside_a_root(file: &Path, project_dir: &str) -> bool {
    let Ok(file) = std::fs::canonicalize(file) else { return false };
    ways_core::paths::ways_roots(Some(Path::new(project_dir)))
        .iter()
        .filter_map(|r| std::fs::canonicalize(r).ok())
        .any(|root| file.starts_with(root))
}

/// Serve `id`'s body as injection renders it, changing no state. `session_id`,
/// when known, is the session whose scope a mismatch is reported against.
pub fn read(id: &str, session_id: Option<&str>) -> Result<Read> {
    let project_dir = crate::util::project_dir();
    let (way_file, is_project_local) = resolve(id, &project_dir).inspect_err(|e| log_discarded(id, session_id, &project_dir, e))?;
    let content = std::fs::read_to_string(&way_file)?;
    let session_scope = session_id.map_or_else(|| "agent".to_string(), session::detect_scope);
    let field = crate::frontmatter::field_in(&content, "scope").unwrap_or_default();
    let note = (!session::scope_matches(&field, &session_scope)).then(|| {
        format!("this way is scoped to `{field}` and this session is `{session_scope}`, so injection would not deliver it here")
    });
    let run = MacroRun { session_id: session_id.unwrap_or(""), project_dir: &project_dir, scope: &session_scope };
    let body = render_way(&static_way_body(&content), &content, &way_file, is_project_local, &run);
    Ok(Read { body, scope: if field.is_empty() { "agent".into() } else { field }, note })
}

/// Record a pull of `id` as a disclosure to the agent this process serves
/// (`CLAUDE_AGENT_ID`, as every hook sets it) in `session_id`, and log it.
pub fn stamp(id: &str, session_id: &str) -> Result<()> {
    stamp_as(id, session_id, None)
}

/// [`stamp`], for a way the agent asked for by `trigger`, an attend signal,
/// and not by its id.
pub(super) fn stamp_as(id: &str, session_id: &str, trigger: Option<&str>) -> Result<()> {
    let project_dir = crate::util::project_dir();
    resolve(id, &project_dir)?;
    let domain = id.split('/').next().unwrap_or(id).to_string();
    let scope = session::detect_scope(session_id);

    let Ok(Some(fireable)) = fireable_in_scope(id, session_id, false) else {
        // A way with no `refire:` field is never injected, so there is no
        // repeat to prevent. The pull is still logged.
        log_pulled(&Pulled { id, trigger, domain: &domain, session_id, project_dir: &project_dir, scope: &scope, tick: None, window: "none", out_of_band: false, epoch_distance: None, record: None, stamped: false, reason: Some("no refire curve") });
        return Ok(());
    };

    let mut thread = shown::lock_thread(session_id);
    let standing = thread.standing(id);
    thread.read(id);
    let record = Some((thread.showing(id).map_or(0, |s| s.reads), thread.epoch()));
    drop(thread);

    let out_of_band = !standing.may_fire();
    let epoch_distance = out_of_band.then(|| session::get_epoch(session_id).saturating_sub(session::get_way_epoch(id, session_id)));
    let window = match standing {
        Standing::Unshown => "first_fire",
        Standing::Open => "refire",
        Standing::Shown | Standing::Waiting(_) => "suppressed",
    };
    let tick = session::get_token_position(session_id);
    stamp_disclosure(id, session_id, tick);

    log_pulled(&Pulled {
        id,
        trigger,
        domain: &fireable.domain,
        session_id,
        project_dir: &fireable.project_dir,
        scope: &fireable.scope,
        tick: Some(tick),
        window,
        out_of_band,
        epoch_distance,
        record,
        stamped: true,
        reason: None,
    });
    Ok(())
}

/// A read refused because the way is switched off would have disclosed it:
/// log it as a discarded fire. The read is the disclosure attempt; the hook's
/// stamp never runs for a read that failed. A pull is never held, so neither
/// is its discard. A read with no session belongs to no session's
/// fires and logs nothing.
fn log_discarded(id: &str, session_id: Option<&str>, project_dir: &str, e: &anyhow::Error) {
    let Some(session) = session_id.filter(|s| !s.is_empty()) else { return };
    if reason_of(e) != "disabled" || session::resolve_way_file(id, project_dir).is_none() {
        return;
    }
    let Some(why) = crate::cmd::scan::discard::reason(id) else { return };
    let scope = session::detect_scope(session);
    let at = crate::cmd::scan::discard::LaneLog { lane: "pull", scope: &scope, session, project: project_dir };
    crate::cmd::scan::discard::log_one(&crate::cmd::scan::discard::Hit { way: id, trigger: "pull", span: None, scores: None }, &why, &at);
}

/// The switch that turns `id` off, named for the operator, or `None` when the
/// way is on. A domain in the user's `disabled_domains` wins over a project toggle.
fn disabled_reason(id: &str) -> Option<String> {
    let domain = id.split('/').next().unwrap_or(id);
    if session::domain_disabled(domain) {
        return Some(format!("its domain `{domain}` is listed in `disabled_domains` in the user config"));
    }
    let key = crate::config::global().disabling_toggle(id)?;
    Some(format!("the project toggle `{key}: false` in `.agents/ways.yaml`"))
}

struct Pulled<'a> {
    id: &'a str,
    /// The attend signal the agent asked by; `None` for a `ways_read`.
    trigger: Option<&'a str>,
    domain: &'a str,
    session_id: &'a str,
    project_dir: &'a str,
    scope: &'a str,
    tick: Option<u64>,
    /// What a match would have done just before the pull: `first_fire`,
    /// `refire` or `suppressed`; `none` when the record was not read.
    window: &'a str,
    out_of_band: bool,
    epoch_distance: Option<u64>,
    /// The reads the thread's record holds once this one is in, and the
    /// compaction epoch it was made in; `None` when nothing was recorded.
    record: Option<(u64, u64)>,
    stamped: bool,
    /// Why nothing was stamped, when nothing was.
    reason: Option<&'a str>,
}

/// Log a pull twice: the `way_pulled` event, the debugging trail, and a
/// `kind: pull` decision record that joins the record of the turn the pull
/// happened in. A pull by an attend signal writes the event alone: the
/// decision record measures what the scans missed, and no scan looks for a
/// signal's handler.
///
/// References:
/// - ADR-701 §2: the pull record joins its turn's scan.
fn log_pulled(p: &Pulled) {
    let agent_id = session::current_agent();
    if p.trigger.is_none() {
        session::log_decision(&pull_record(p, &agent_id, &agent_fmt::when::now_utc_iso()));
    }
    let tick = p.tick.map(|t| t.to_string());
    let record = p.record.map(|(reads, epoch)| (reads.to_string(), epoch.to_string()));
    let mut fields = vec![
        ("event", "way_pulled"),
        ("way", p.id),
        ("domain", p.domain),
        ("window", p.window),
        ("scope", p.scope),
        ("project", p.project_dir),
        ("session", p.session_id),
        ("agent_id", agent_id.as_str()),
    ];
    if let Some(t) = p.trigger {
        fields.push(("trigger", t));
    }
    if let Some(t) = tick.as_deref() {
        fields.push(("token_position", t));
    }
    if let Some((reads, epoch)) = &record {
        fields.extend([("reads", reads.as_str()), ("compaction_epoch", epoch.as_str())]);
    }
    if let Some(r) = p.reason {
        fields.push(("reason", r));
    }
    let mut extra = vec![("out_of_band", json!(p.out_of_band)), ("stamped", json!(p.stamped))];
    // Whether the line after a compaction named the way in this window, where
    // the window had one: a read that followed a line.
    if let Some(listed) = session::was_listed(p.session_id, p.id) {
        extra.push(("listed", json!(listed)));
    }
    if let Some(d) = p.epoch_distance {
        extra.push(("epoch_distance", json!(d)));
    }
    session::log_event_with(&fields, &extra);
}

/// The pull's decision record, a follow-up to its turn's scan record rather
/// than an update to it. `scan_id` is the one the calling agent's last-scan
/// marker names, null when it has none. The epoch is recorded as the pull saw
/// it: the command and file lanes bump it on every tool call, so it orders the
/// pull against the agent's other stamps but does not name its turn.
fn pull_record(p: &Pulled, agent: &str, ts: &str) -> serde_json::Value {
    let mut r = json!({
        "ts": ts,
        "kind": "pull",
        "session": p.session_id,
        "agent": agent,
        "epoch": session::get_epoch(p.session_id),
        // A stamped pull records the position its stamp used. A refused one
        // reads it here, null when the agent has no readable transcript.
        "token_position": p.tick.or_else(|| session::read_token_position(p.session_id)),
        "way": p.id,
        "window": p.window,
        "out_of_band": p.out_of_band,
        "stamped": p.stamped,
        "scan_id": session::read_last_scan(p.session_id),
    });
    if let Some(reason) = p.reason {
        r["reason"] = reason.into();
    }
    r
}

#[cfg(test)]
mod tests {
    use super::check_id;

    #[test]
    fn plain_way_paths_pass() {
        for id in ["a", "softwaredev/code/quality", "d/with-dash_and.dot", "d/v1.2"] {
            assert!(check_id(id).is_ok(), "{id}");
        }
    }

    #[test]
    fn anything_that_could_leave_a_root_or_name_nothing_fails() {
        for id in ["", "/", "/etc/passwd", "..", "../x", "a/../b", "a/./b", "./a", "a//b", "a/", "a\\b", "C:\\x", "a b", "a/\u{0}"] {
            assert!(check_id(id).is_err(), "{id:?}");
        }
    }
}
