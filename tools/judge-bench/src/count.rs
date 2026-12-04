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
///
/// A skip reason reads `<kind>; <detail>`, and `select` counts skips by the
/// kind. When a shape could not be counted and none matched, the kind is
/// `count_tokens failed: <the provider's message>`: a shape the API refused
/// says nothing about the rebuild, so the skip is not a mismatch.
pub fn match_shape(r: &Request, count: impl Fn(&Value) -> Result<u64, String>) -> Result<(String, u64), String> {
    let bodies = live_bodies(r);
    if bodies.is_empty() {
        return Err(format!("provider not rebuilt: {} (engine {})", r.provider, r.engine));
    }
    let mut tried = Vec::new();
    let mut failed: Option<String> = None;
    for (shape, body) in bodies {
        match count(&body) {
            Ok(c) if c == r.recorded_input_tokens => return Ok((shape.to_string(), c)),
            Ok(c) => tried.push(format!("{shape} {c}")),
            Err(e) => {
                tried.push(format!("{shape} not counted ({e})"));
                failed.get_or_insert(e);
            }
        }
    }
    let kind = match failed {
        Some(e) => format!("count_tokens failed: {e}"),
        None => "token mismatch".into(),
    };
    Err(format!("{kind}; recorded {} on {}, rebuilt {}", r.recorded_input_tokens, r.model, tried.join(", ")))
}

/// The token count in a `count_tokens` reply, or the HTTP status and the
/// provider's `error.message`.
fn read_count(status: u16, body: &str) -> Result<u64, String> {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if status != 200 {
        let message = v.pointer("/error/message").and_then(Value::as_str).unwrap_or("no message");
        return Err(format!("HTTP {status}: {message}"));
    }
    v.get("input_tokens").and_then(Value::as_u64).ok_or_else(|| "HTTP 200 without input_tokens".into())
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

    pub fn count(&self, body: &Value) -> Result<u64, String> {
        let mut resp = self
            .http
            .post("https://api.anthropic.com/v1/messages/count_tokens")
            .header("x-api-key", &self.key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .send_json(body)
            .map_err(|e| format!("transport: {e}"))?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| format!("reading the reply: {e}"))?;
        read_count(status, &text)
    }

    /// One count of a small structured-output body, so a `count_tokens` that
    /// refuses `output_config` shows before the first scan, not as skips.
    pub fn probe(&self) -> Result<u64, String> {
        self.count(&json!({
            "model": "claude-haiku-5-5",
            "system": judge::STRUCTURED_SYSTEM,
            "messages": [{"role": "user", "content": "probe"}],
            "output_config": {"format": {"type": "json_schema", "schema": judge::output_schema()}},
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(n: usize) -> Request {
        Request::sample(n)
    }

    /// A counter that knows each shape's count by its system text and tools.
    /// `None` stands for the API refusing that shape.
    fn counter(structured: Option<u64>, tool: Option<u64>, cc: Option<u64>) -> impl Fn(&Value) -> Result<u64, String> {
        move |body: &Value| {
            let c = if body.get("tools").is_some() {
                tool
            } else if body["system"] == judge::STRUCTURED_SYSTEM {
                structured
            } else {
                cc
            };
            c.ok_or_else(|| "HTTP 400: output_config: Extra inputs are not permitted".to_string())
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
        assert!(err.starts_with("token mismatch;"), "{err}");
        assert!(err.contains("structured 501") && err.contains("forced-tool 499"), "{err}");
    }

    #[test]
    fn a_refused_shape_is_a_count_failure_with_the_providers_message() {
        let mut r = request(2);
        r.recorded_input_tokens = 500;
        // The structured shape is refused and the forced tool misses: the
        // skip names the refusal, not a mismatch.
        let err = match_shape(&r, counter(None, Some(499), None)).unwrap_err();
        assert!(err.starts_with("count_tokens failed: HTTP 400: output_config: Extra inputs are not permitted;"), "{err}");
        assert!(err.contains("forced-tool 499"), "{err}");
        // A refused shape does not hide a match on the other one.
        assert_eq!(match_shape(&r, counter(None, Some(500), None)), Ok(("forced-tool".into(), 500)));
    }

    #[test]
    fn a_count_reply_gives_its_tokens_or_its_status_and_message() {
        assert_eq!(read_count(200, r#"{"input_tokens": 412}"#), Ok(412));
        assert_eq!(read_count(400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"output_config: Extra inputs are not permitted"}}"#), Err("HTTP 400: output_config: Extra inputs are not permitted".into()));
        assert_eq!(read_count(529, "overloaded"), Err("HTTP 529: no message".into()));
        assert!(read_count(200, "{}").is_err());
    }

    #[test]
    fn a_claude_code_record_counts_the_json_prompt_on_its_own_model() {
        let mut r = request(2);
        (r.engine, r.provider, r.model, r.recorded_input_tokens) = ("claude-code".into(), "claude-code".into(), "claude-haiku-5-5".into(), 300);
        let bodies = live_bodies(&r);
        assert_eq!(bodies.len(), 1);
        assert_eq!((bodies[0].1["model"].as_str(), bodies[0].1["messages"][0]["content"].as_str()), (Some("claude-haiku-5-5"), Some("json prompt")));
        assert_eq!(match_shape(&r, counter(Some(300), Some(300), Some(300))), Ok(("claude-code".into(), 300)));
        assert_eq!(match_shape(&r, counter(Some(300), Some(300), Some(299))).map(|_| ()).unwrap_err().split(';').next(), Some("token mismatch"));
    }

    #[test]
    fn another_provider_is_not_rebuilt() {
        let mut r = request(2);
        r.provider = "openrouter".into();
        assert!(match_shape(&r, |_| Ok(0)).unwrap_err().starts_with("provider not rebuilt"));
    }
}
