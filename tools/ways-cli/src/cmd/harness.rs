// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The adapters this binary links, and `ways harness capabilities`: every
//! harness's facility table, as `harness-api` declares it.
//! `docs/scripts/features check` holds `docs/reference/features.yaml` to the
//! JSON form.
//!
//! What the engine asks of a harness's usage, limits and settings it asks
//! here, so an adapter is chosen by harness in this one file. Other parts of
//! `ways` still call Claude Code's adapter directly: its hook host, its
//! activation, and the readers of a transcript's prose and history. A
//! harness whose adapter is not linked answers unknown.
//!
//! References:
//! - ADR-520 item 7: the capability declaration and its check.
//! - ADR-521 item 2: an adapter reports limits, and unknown is an answer.

use anyhow::Result;
use harness_api::{Facility, HarnessKind, Limit, TextLimit, Usage, REGISTRY};
use harness_claude::gauge::UsageEntry;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The harness this process serves: a hook's own, else the default.
pub(crate) fn here() -> HarnessKind {
    crate::session::hook_harness().unwrap_or(crate::config::DEFAULT_HARNESS)
}

/// The reader of `harness`'s usage figures; `None` where they are unknown.
pub(crate) fn usage(harness: HarnessKind) -> Option<Box<dyn Usage>> {
    #[cfg(test)]
    if let Some(reader) = STAND_IN.get().filter(|(h, _)| *h == harness).map(|(_, r)| r) {
        return Some(reader());
    }
    match harness {
        HarnessKind::ClaudeCode => Some(Box::new(harness_claude::ClaudeUsage::user())),
        HarnessKind::Codex => None,
    }
}

#[cfg(test)]
type Reader = fn() -> Box<dyn Usage>;

#[cfg(test)]
thread_local! {
    static STAND_IN: std::cell::Cell<Option<(HarnessKind, Reader)>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with `reader` as `harness`'s usage reader, on this thread.
#[cfg(test)]
pub(crate) fn with_usage(harness: HarnessKind, reader: Reader, f: impl FnOnce()) {
    STAND_IN.set(Some((harness, reader)));
    f();
    STAND_IN.set(None);
}

/// The record of the newest session in `project_dir`, or in the caller's
/// project, for a harness whose records agent-ways can list.
pub(crate) fn newest_record(harness: HarnessKind, project_dir: Option<&str>) -> Result<PathBuf> {
    match harness {
        HarnessKind::ClaudeCode => harness_claude::gauge::locate(project_dir),
        HarnessKind::Codex => anyhow::bail!("agent-ways cannot tell the newest {} session of a project; name one with --session", harness.registered().name),
    }
}

/// The last turns' usage in the record at `path`; empty for a harness that
/// keeps none agent-ways can read.
pub(crate) fn usage_tail(harness: HarnessKind, path: &Path) -> Vec<UsageEntry> {
    match harness {
        HarnessKind::ClaudeCode => harness_claude::gauge::usage_tail(path),
        HarnessKind::Codex => Vec::new(),
    }
}

/// The window `harness` is assumed to run a session in before its first turn
/// is on record.
pub(crate) fn assumed_window(harness: HarnessKind) -> Limit<u64> {
    match harness {
        HarnessKind::ClaudeCode => Limit::Known(harness_claude::context_window::DEFAULT_WINDOW),
        HarnessKind::Codex => Limit::Unknown,
    }
}

/// The most text one hook of the harness this process serves may add. Codex
/// is served through `ways hook inject`, whose call has its limit.
pub(crate) fn hook_text() -> Limit<TextLimit> {
    match here() {
        HarnessKind::ClaudeCode => Limit::Known(harness_claude::limits::HOOK_TEXT),
        HarnessKind::Codex => Limit::Unknown,
    }
}

/// The limit `ways author lint` holds a way's body to, which every way has
/// to fit on its own.
pub(crate) const LINT_TEXT: TextLimit = harness_claude::limits::HOOK_TEXT;

/// How long `ways hook <verb>` may take for the harness this process serves.
/// Codex is served through `ways hook inject`, whose call has its limit.
pub(crate) fn hook_time(verb: &str) -> Limit<Duration> {
    match here() {
        HarnessKind::ClaudeCode => Limit::Known(harness_claude::limits::hook_time(verb)),
        HarnessKind::Codex => Limit::Unknown,
    }
}

/// The adapter whose settings the engine may consult. A neutral hook
/// identifies its own harness. A standalone ways command uses the default.
pub(crate) fn settings() -> Option<&'static dyn ways_core::agents::AgentConfig> {
    match here() {
        HarnessKind::ClaudeCode => Some(&harness_claude::settings::ClaudeSettings),
        HarnessKind::Codex => None,
    }
}

pub fn capabilities(json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(&harness_api::capabilities_json())?);
        return Ok(());
    }
    for d in REGISTRY {
        println!("{}", d.name);
        for f in Facility::ALL {
            let s = d.support(f);
            match s.reason() {
                Some(r) => println!("  {:<20} {:<12} {r}", f.as_str(), s.word()),
                None => println!("  {:<20} {}", f.as_str(), s.word()),
            }
        }
    }
    Ok(())
}
