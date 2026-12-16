// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The continuance judge on a session's engine: which continuance
//! judgement the session runs, and how a call is priced. The question and
//! its closed verdict are `judge_core::continuance`, re-exported here.
//!
//! References:
//! - ADR-418 §10: the continuance judgement of the session's engine profile.
//! - ADR-708 §10: account calls carry tokens and no price.

use std::collections::BTreeMap;
use std::path::Path;

pub use judge_core::continuance::*;

use crate::cost::{CostSource, JudgeCall, Usage};
use crate::engine::{self, Continuance, Resolution};
use crate::profile::{self, Profile, Provider, UserLayer};

/// The continuance judgement for a session: the engine it holds (`held`),
/// else what it resolves to now, as [`engine::continuance_now`] resolves it.
/// A held engine is read against the layer at `path`, so a change to the
/// engine's continuance model applies; a held engine the layer no longer has
/// a profile for is a [`engine::CONFIG`] reason.
pub fn for_session(path: &Path, held: Option<&Resolution>, has_key: impl Fn(Provider) -> bool, host: bool) -> Result<Continuance, String> {
    let Some(held) = held.filter(|r| r.engine.is_some()) else {
        return engine::continuance_now(path, has_key, host);
    };
    let profiles = layer_profiles(path)?;
    Continuance::of(held, &profiles).ok_or_else(|| format!("{}: {}", engine::CONFIG, profile::names_no_profile(held.engine.as_deref().unwrap_or_default())))
}

/// The profiles under the layer at `path`. A file that cannot be read or
/// does not parse is a [`engine::CONFIG`] reason.
pub fn layer_profiles(path: &Path) -> Result<BTreeMap<String, Profile>, String> {
    let (user, findings) = UserLayer::load_with_findings(path).map_err(|e| format!("{}: {e:#}", engine::CONFIG))?;
    if let Some(f) = findings.iter().find(|f| f.is_parse_failure()) {
        return Err(format!("{}: {f}", engine::CONFIG));
    }
    Ok(profile::profiles(&user))
}

/// A continuance call on a key engine, priced for the continuance model.
/// The profile's own prices are for its disclosure model, so they do not
/// apply: the call takes the model's list price, else its cost is unknown.
pub fn priced_call(c: &Continuance, base: &Profile, usage: Option<Usage>) -> JudgeCall {
    let p = Profile { model: c.model.clone(), price_in_per_mtok: None, price_out_per_mtok: None, ..base.clone() };
    JudgeCall::priced(&c.engine, &p, 0, usage)
}

/// A continuance call on the Claude Code account: tokens and no price. A
/// call with no usage, or a usage of zeros (an aborted call), is of unknown
/// cost.
///
/// References:
/// - ADR-708 §10: account calls carry tokens and no price.
pub fn account_call(engine: &str, provider: Provider, model: &str, usage: Option<Usage>) -> JudgeCall {
    let spent = usage.as_ref().is_some_and(|u| u.input_tokens + u.output_tokens + u.cache_read_tokens + u.cache_write_tokens > 0);
    JudgeCall {
        engine: engine.to_string(),
        provider,
        model: model.to_string(),
        candidates: 0,
        usage,
        cost_usd: None,
        cost_source: if spent { CostSource::Account } else { CostSource::Unknown },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_engine_judges_continuance_over_what_the_layer_now_names() {
        let dir = std::env::temp_dir().join(format!("ways-continuance-held-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.yaml");
        std::fs::write(&path, "engine: claude-code\nprofiles:\n  anthropic:\n    judgements:\n      continuance:\n        max_tokens: 2048\n").unwrap();
        let held = Resolution { engine: Some("anthropic".into()), reason: engine::NO_HOST.into() };
        let c = for_session(&path, Some(&held), |_| false, false).unwrap();
        assert_eq!((c.engine.as_str(), c.provider, c.model.as_str(), c.max_tokens), ("anthropic", Provider::Anthropic, "claude-haiku-5-5", 2048));
        // Nothing held: resolved now, with the host.
        let c = for_session(&path, None, |_| false, true).unwrap();
        assert_eq!((c.engine.as_str(), c.provider), ("claude-code", Provider::ClaudeCode));
        // Held, and the layer has no profile for it.
        let gone = Resolution { engine: Some("mine".into()), reason: engine::EXPLICIT.into() };
        assert_eq!(for_session(&path, Some(&gone), |_| true, true).unwrap_err(), "config: engine 'mine' names no profile");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_key_engine_call_is_priced_for_the_continuance_model() {
        let base = crate::profile::shipped()["anthropic"].clone();
        let c = Continuance { engine: "anthropic".into(), provider: Provider::Anthropic, model: "claude-haiku-5-5".into(), timeout_ms: 30_000, max_tokens: 4096 };
        let u = Usage { input_tokens: 1_000_000, output_tokens: 100_000, ..Default::default() };
        let call = priced_call(&c, &base, Some(u.clone()));
        assert_eq!((call.model.as_str(), call.cost_source), ("claude-haiku-5-5", CostSource::PriceTable));
        assert!((call.cost_usd.unwrap() - 0.15).abs() < 1e-9);
        // The profile's prices are its disclosure model's, and are not used.
        let priced = Profile { price_in_per_mtok: Some(9.0), price_out_per_mtok: Some(9.0), ..base };
        assert!((priced_call(&c, &priced, Some(u.clone())).cost_usd.unwrap() - 0.15).abs() < 1e-9);
        let a = account_call("claude-code", Provider::ClaudeCode, "claude-haiku-5-5", Some(u));
        assert_eq!((a.cost_source, a.cost_usd), (CostSource::Account, None));
        assert_eq!(account_call("claude-code", Provider::ClaudeCode, "m", Some(Usage::default())).cost_source, CostSource::Unknown);
    }
}
