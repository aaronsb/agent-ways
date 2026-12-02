// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What each model accepts in a request: sampling parameters, an effort, a
//! structured-output format, a forced tool call. These follow the API's
//! model tables and change when those do, apart from the profile schema
//! that [`crate::profile`] holds and re-exports them from. Every
//! predicate reads a model id through [`claude_version`], so the dashed
//! Anthropic form, the dotted OpenRouter form, a dated snapshot and a
//! `:variant` suffix all read alike.

/// Whether a request to `model` may carry `temperature: 0`.
///
/// True only for ids known to accept it: Claude 3.x, 4.0 and 4.1 through 4.6
/// (including dated snapshots and the OpenRouter `anthropic/` forms). Opus 4.7
/// and later, and every Claude 5.x model, return HTTP 400 to any non-default
/// sampling parameter, so those, and any Claude id this function does not
/// recognise, get none. A non-Anthropic model reached through OpenRouter keeps
/// `temperature: 0`: those providers accept it, and the judge wants
/// deterministic verdicts from them.
pub fn accepts_sampling(model: &str) -> bool {
    let id = model.split(':').next().unwrap_or(model);
    if id.split_once('/').is_some_and(|(vendor, _)| vendor != "anthropic") {
        return true;
    }
    match claude_version(model) {
        Some((_, 3, _)) => true,
        Some((_, 4, minor)) => minor <= 6,
        _ => false,
    }
}

/// A Claude model id's family and version: `claude-haiku-4-5`,
/// `claude-haiku-4-5-20251001` and `anthropic/claude-haiku-4.5:batch` are
/// `("haiku", 4, 5)`; `claude-sonnet-5` is `("sonnet", 5, 0)`. The older
/// form, version before family (`claude-3-5-haiku-latest`), gives its
/// version and an empty family. `None` for an id that is not Claude's.
fn claude_version(model: &str) -> Option<(&str, u8, u8)> {
    let id = model.split(':').next().unwrap_or(model);
    let id = match id.split_once('/') {
        Some(("anthropic", rest)) => rest,
        Some(_) => return None,
        None => id,
    };
    let rest = id.strip_prefix("claude-")?;
    let family = rest.split('-').next().filter(|f| f.bytes().all(|b| b.is_ascii_alphabetic())).unwrap_or("");
    // Version numbers are the short all-digit segments; the dotted
    // OpenRouter form (`4.5`) splits on '.' as well. An 8-digit date is not
    // a minor.
    let mut nums = rest
        .split(['-', '.'])
        .filter(|seg| !seg.is_empty() && seg.len() <= 2 && seg.bytes().all(|b| b.is_ascii_digit()))
        .map(|seg| seg.parse::<u8>().ok());
    let major = nums.next()??;
    let minor = nums.next().flatten().unwrap_or(0);
    Some((family, major, minor))
}

/// Whether a request to `model` may carry `output_config.effort`.
///
/// True for every Claude 5 model, Opus 4.5 and later, and Sonnet 4.6 and
/// later. Haiku 4.5, Sonnet 4.5 and older models return HTTP 400 to it, so
/// they, and any id this function does not recognise, get none: the
/// request then runs at the model's own default. A profile's effort is
/// sent as set; a level a model does not offer (`xhigh` on Opus 4.6) is
/// the provider's error, which the gate logs and fails open on.
pub fn accepts_effort(model: &str) -> bool {
    match claude_version(model) {
        Some((_, major, _)) if major >= 5 => true,
        Some(("opus", 4, minor)) => minor >= 5,
        Some(("sonnet", 4, minor)) => minor >= 6,
        _ => false,
    }
}

/// Whether `model` takes `output_config.format`, the structured output the
/// key engine asks for its verdicts with.
///
/// True for every Claude 5 model, and of Claude 4 for Haiku 4.5 and Opus
/// 4.1, 4.5 and 4.8, the models the API documents it for. Any other id
/// gets the forced tool call instead. Every model that rejects a forced
/// tool call is a Claude 5 model, so none of them falls back to one.
///
/// References:
/// - ADR-713 §3: a model without the format keeps the forced tool call.
pub fn accepts_output_format(model: &str) -> bool {
    match claude_version(model) {
        Some((_, major, _)) if major >= 5 => true,
        Some(("haiku", 4, 5)) => true,
        Some(("opus", 4, minor)) => [1, 5, 8].contains(&minor),
        _ => false,
    }
}

/// Whether `model` accepts the forced `tool_choice` the judge sends.
///
/// Opus 5.5, Sonnet 5.5, Fable 5.1 and 5.2 and Mythos 5.1 and 5.2 return
/// HTTP 400 to a forced tool call; every other model accepts it. Matches
/// both the dashed and the dotted id forms, with or without a date or
/// `:variant` suffix.
pub fn accepts_forced_tool(model: &str) -> bool {
    let id = model.split(':').next().unwrap_or(model).replace('.', "-");
    let rejecting = ["opus-5-5", "sonnet-5-5", "fable-5-1", "mythos-5-1", "fable-5-2", "mythos-5-2"];
    !rejecting.iter().any(|needle| {
        id.match_indices(needle).any(|(i, _)| {
            let before = id[..i].chars().next_back();
            let after = id[i + needle.len()..].chars().next();
            before.is_none_or(|c| c == '-' || c == '/') && after.is_none_or(|c| c == '-')
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_legacy_models_accept_sampling() {
        for yes in [
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-3-5-haiku-latest",
            "claude-3-haiku-20240307",
            "claude-sonnet-4-20250514",
            "anthropic/claude-haiku-4.5",
            "anthropic/claude-3.5-haiku",
            "anthropic/claude-haiku-4.5:batch",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-opus-4-1-20250805",
            "anthropic/claude-sonnet-4.6",
            "openai/gpt-5",
            "google/gemini-2.5-flash",
        ] {
            assert!(accepts_sampling(yes), "{yes}");
        }
        for no in [
            "claude-haiku-5-5",
            "claude-haiku-5-5-20260101",
            "claude-sonnet-5-5",
            "claude-opus-4-7",
            "claude-opus-4-8-20260301",
            "anthropic/claude-opus-4.7",
            "anthropic/claude-opus-4.8:batch",
            "anthropic/claude-haiku-5.5",
            "anthropic/claude-haiku-5.5:batch",
            "some-new-model",
            "claude-future",
        ] {
            assert!(!accepts_sampling(no), "{no}");
        }
    }

    #[test]
    fn effort_goes_only_to_models_that_take_it() {
        for yes in [
            "claude-haiku-5-5",
            "claude-haiku-5-5-20260101",
            "claude-sonnet-5-5",
            "claude-sonnet-5",
            "claude-opus-5-5",
            "claude-fable-5-2",
            "claude-opus-4-8",
            "claude-opus-4-5-20251101",
            "claude-sonnet-4-6",
            "anthropic/claude-haiku-5.5",
        ] {
            assert!(accepts_effort(yes), "{yes}");
        }
        for no in [
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-5",
            "claude-sonnet-4-20250514",
            "claude-opus-4-1",
            "claude-3-5-haiku-latest",
            "anthropic/claude-haiku-4.5",
            "openai/gpt-5",
            "claude-future",
        ] {
            assert!(!accepts_effort(no), "{no}");
        }
    }

    #[test]
    fn output_format_goes_only_to_models_documented_to_take_it() {
        for yes in [
            "claude-haiku-5-5",
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-5-5",
            "claude-opus-5-5",
            "claude-fable-5-2",
            "claude-mythos-5-1",
            "claude-opus-4-8",
            "claude-opus-4-1-20250805",
            "anthropic/claude-haiku-4.5",
        ] {
            assert!(accepts_output_format(yes), "{yes}");
        }
        for no in ["claude-3-5-haiku-latest", "claude-sonnet-4-20250514", "claude-opus-4-7", "openai/gpt-5", "claude-future"] {
            assert!(!accepts_output_format(no), "{no}");
        }
        // A model that rejects a forced tool call always takes the format,
        // so the key engine has a request for it.
        for m in ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-1", "claude-mythos-5-2"] {
            assert!(!accepts_forced_tool(m) && accepts_output_format(m), "{m}");
        }
    }

    #[test]
    fn forced_tool_is_rejected_only_by_six_models() {
        for no in [
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5-20260101",
            "claude-fable-5-1",
            "claude-mythos-5-1",
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "anthropic/claude-opus-5.5",
            "anthropic/claude-sonnet-5.5:batch",
            "anthropic/claude-fable-5.1",
            "anthropic/claude-mythos-5.1",
        ] {
            assert!(!accepts_forced_tool(no), "{no}");
        }
        for yes in [
            "claude-haiku-5-5",
            "anthropic/claude-haiku-5.5",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-fable-5",
            "claude-opus-4-7",
            "claude-sonnet-4-20250514",
            "claude-haiku-4-5",
            "openai/gpt-5",
        ] {
            assert!(accepts_forced_tool(yes), "{yes}");
        }
    }
}
