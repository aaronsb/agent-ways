// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The rebuild check's token counts: the request bodies the live engine
//! could have sent, `count_tokens` on each, and the shape whose count
//! equals the live call's.

use anyhow::Result;
use serde_json::{json, Value};
use ways_agent_core::judge;

use crate::arms::{http, key, ANTHROPIC_VERSION};
use crate::request::Request;

/// The request bodies the live engine could have sent for `r`, by shape,
/// for `count_tokens`. The claude-code engine sends the judge's system
/// text and the JSON-only prompt. The key engine on Anthropic sends
/// structured output or, for a model that takes no output format, the
/// forced tool; before v1.60.0 it sent the forced tool to every model, so
/// the model id alone cannot pick the shape and both are tried. Sampling
/// and effort settings add no input tokens and are left out. Any other
/// provider has no rebuild.
pub fn live_bodies(r: &Request) -> Vec<(&'static str, Value)> {
    let messages = |text: &str| json!([{"role": "user", "content": text}]);
    match r.provider.as_str() {
        "claude-code" => vec![("claude-code", json!({"model": r.model, "system": judge::SYSTEM, "messages": messages(&r.json_prompt)}))],
        "anthropic" => vec![
            (
                "structured",
                json!({
                    "model": r.model,
                    "system": judge::STRUCTURED_SYSTEM,
                    "messages": messages(&r.prompt),
                    "output_config": {"format": {"type": "json_schema", "schema": judge::output_schema()}},
                }),
            ),
            (
                "forced-tool",
                json!({
                    "model": r.model,
                    "system": judge::SYSTEM,
                    "messages": messages(&r.prompt),
                    "tools": [{"name": judge::TOOL_NAME, "description": judge::TOOL_DESCRIPTION, "input_schema": judge::tool_schema(r.n)}],
                    "tool_choice": {"type": "tool", "name": judge::TOOL_NAME},
                }),
            ),
        ],
        _ => vec![],
    }
}

/// The live shape whose body `count` gives exactly the recorded input
/// tokens, and that count; or why none does. Equality is exact, so trying
/// each shape cannot pick a wrong one by closeness.
pub fn match_shape(r: &Request, count: impl Fn(&Value) -> Option<u64>) -> Result<(String, u64), String> {
    let bodies = live_bodies(r);
    if bodies.is_empty() {
        return Err(format!("provider not rebuilt: {} (engine {})", r.provider, r.engine));
    }
    let mut tried = Vec::new();
    for (shape, body) in bodies {
        match count(&body) {
            Some(c) if c == r.recorded_input_tokens => return Ok((shape.to_string(), c)),
            Some(c) => tried.push(format!("{shape} {c}")),
            None => tried.push(format!("{shape} not counted")),
        }
    }
    let kind = if tried.iter().all(|t| t.ends_with("not counted")) { "count_tokens failed" } else { "token mismatch" };
    Err(format!("{kind}: recorded {} on {}, rebuilt {}", r.recorded_input_tokens, r.model, tried.join(", ")))
}

/// `count_tokens`, which bills nothing, on a request body. For the
/// claude-code shape, `$.model.complete` reports the same count for the
/// same system and prompt (checked on the first sample: every difference
/// from the live call's input tokens was zero or came from a rebuild that
/// read the wrong record).
pub struct Counter {
    http: ureq::Agent,
    key: String,
}

impl Counter {
    pub fn new() -> Result<Counter> {
        Ok(Counter { http: http(), key: key()? })
    }

    pub fn count(&self, body: &Value) -> Option<u64> {
        let mut resp = self
            .http
            .post("https://api.anthropic.com/v1/messages/count_tokens")
            .header("x-api-key", &self.key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .send_json(body)
            .ok()?;
        let v: Value = serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()?;
        v.get("input_tokens")?.as_u64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(n: usize) -> Request {
        Request::sample(n)
    }

    /// A counter that knows each shape's count by its system text and tools.
    fn counter(structured: Option<u64>, tool: Option<u64>, cc: Option<u64>) -> impl Fn(&Value) -> Option<u64> {
        move |body: &Value| {
            if body.get("tools").is_some() {
                tool
            } else if body["system"] == judge::STRUCTURED_SYSTEM {
                structured
            } else {
                cc
            }
        }
    }

    #[test]
    fn a_key_engine_record_keeps_whichever_shape_counts_exactly() {
        let mut r = request(3);
        r.recorded_input_tokens = 500;
        assert_eq!(match_shape(&r, counter(Some(500), Some(640), None)), Ok(("structured".into(), 500)));
        assert_eq!(match_shape(&r, counter(Some(480), Some(500), None)), Ok(("forced-tool".into(), 500)));
        // The tool shape counts the per-count schema of this request.
        let tool = live_bodies(&r).into_iter().find(|(s, _)| *s == "forced-tool").unwrap().1;
        assert_eq!(tool["tools"][0]["input_schema"], judge::tool_schema(3));
        assert_eq!(tool["model"], "claude-haiku-5-5");
    }

    #[test]
    fn a_near_count_is_still_a_mismatch() {
        let mut r = request(2);
        r.recorded_input_tokens = 500;
        let err = match_shape(&r, counter(Some(501), Some(499), None)).unwrap_err();
        assert!(err.starts_with("token mismatch:"), "{err}");
        assert!(err.contains("structured 501") && err.contains("forced-tool 499"), "{err}");
        assert!(match_shape(&r, counter(None, None, None)).unwrap_err().starts_with("count_tokens failed:"));
    }

    #[test]
    fn a_claude_code_record_counts_the_json_prompt_on_its_own_model() {
        let mut r = request(2);
        (r.engine, r.provider, r.model, r.recorded_input_tokens) = ("claude-code".into(), "claude-code".into(), "claude-haiku-5-5".into(), 300);
        let bodies = live_bodies(&r);
        assert_eq!(bodies.len(), 1);
        assert_eq!((bodies[0].1["model"].as_str(), bodies[0].1["messages"][0]["content"].as_str()), (Some("claude-haiku-5-5"), Some("json prompt")));
        assert_eq!(match_shape(&r, counter(Some(300), Some(300), Some(300))), Ok(("claude-code".into(), 300)));
        assert_eq!(match_shape(&r, counter(Some(300), Some(300), Some(299))).map(|_| ()).unwrap_err().split(':').next(), Some("token mismatch"));
    }

    #[test]
    fn another_provider_is_not_rebuilt() {
        let mut r = request(2);
        r.provider = "openrouter".into();
        assert!(match_shape(&r, |_| Some(0)).unwrap_err().starts_with("provider not rebuilt"));
    }
}
