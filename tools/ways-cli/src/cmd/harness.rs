// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The adapters this binary links, and `ways harness capabilities`: every
//! harness's facility table, as `harness-api` declares it.
//! `docs/scripts/features check` holds `docs/reference/features.yaml` to the
//! JSON form.
//!
//! The engine asks here for what a harness reports and never names one
//! itself. A harness whose adapter is not linked answers unknown.
//!
//! References:
//! - ADR-520 item 7: the capability declaration and its check.
//! - ADR-521 item 2: an adapter reports limits, and unknown is an answer.

use anyhow::Result;
use harness_api::{Facility, HarnessKind, Limit, TextLimit, Usage, REGISTRY};
use std::time::Duration;

/// The harness this process serves: a hook's own, else the default.
fn here() -> HarnessKind {
    crate::session::hook_harness().unwrap_or(crate::config::DEFAULT_HARNESS)
}

/// The reader of `harness`'s usage figures; `None` where they are unknown.
pub(crate) fn usage(harness: HarnessKind) -> Option<Box<dyn Usage>> {
    match harness {
        HarnessKind::ClaudeCode => Some(Box::new(harness_claude::ClaudeUsage::user())),
        _ => None,
    }
}

/// [`usage`] of the harness this process serves.
pub(crate) fn own_usage() -> Option<Box<dyn Usage>> {
    usage(here())
}

/// The most text one hook of the harness this process serves may add. A
/// harness served through `ways hook inject` has its limit in the call.
pub(crate) fn hook_text() -> Limit<TextLimit> {
    match here() {
        HarnessKind::ClaudeCode => Limit::Known(harness_claude::limits::HOOK_TEXT),
        _ => Limit::Unknown,
    }
}

/// The limit `ways author lint` holds a way's body to, which every way has
/// to fit on its own.
pub(crate) const LINT_TEXT: TextLimit = harness_claude::limits::HOOK_TEXT;

/// How long `ways hook <verb>` may take for the harness this process serves.
/// A harness served through `ways hook inject` has its limit in the call.
pub(crate) fn hook_time(verb: &str) -> Limit<Duration> {
    match here() {
        HarnessKind::ClaudeCode => Limit::Known(harness_claude::limits::hook_time(verb)),
        _ => Limit::Unknown,
    }
}

/// The window assumed for a session with no turn on record, whose harness
/// reports positions.
pub(crate) const ASSUMED_WINDOW: u64 = harness_claude::context_window::DEFAULT_WINDOW;

/// The adapter whose settings the engine may consult. A neutral hook
/// identifies its own harness. A standalone ways command uses the default.
pub(crate) fn settings() -> Option<&'static dyn ways_core::agents::AgentConfig> {
    match here() {
        HarnessKind::ClaudeCode => Some(&harness_claude::settings::ClaudeSettings),
        _ => None,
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
