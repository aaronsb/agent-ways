// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways harness capabilities`: every harness's facility table, as
//! `harness-api` declares it. `docs/scripts/features check` holds
//! `docs/reference/features.yaml` to the JSON form.
//!
//! References:
//! - ADR-520 item 7: the capability declaration and its check.

use anyhow::Result;
use harness_api::{Facility, REGISTRY};

/// The adapter whose settings the engine may consult. A neutral hook
/// identifies its own harness. A standalone ways command uses the default.
pub(crate) fn settings() -> Option<&'static dyn ways_core::agents::AgentConfig> {
    match crate::session::hook_harness().unwrap_or(crate::config::DEFAULT_HARNESS) {
        harness_api::HarnessKind::ClaudeCode => Some(&harness_claude::settings::ClaudeSettings),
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
