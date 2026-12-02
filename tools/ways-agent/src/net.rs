// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Provider HTTP calls: the zero-cost key check and the model list (ADR-502 §6).
//!
//! Requests go over ureq with rustls. Error text returned here comes from the
//! provider's error body or the transport, never from the request, so a key
//! cannot leak through it.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::Value;

use crate::cost::Usage;
use crate::model_caps::{accepts_effort, accepts_forced_tool, accepts_output_format, accepts_sampling};
use crate::profile::{Effort, Profile, Provider};

const ANTHROPIC: &str = "https://api.anthropic.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";
const OPENROUTER: &str = "https://openrouter.ai/api/v1";

/// The providers the agent calls over HTTP. `claude-code` judges inside
/// Claude Code (ADR-708), so the agent has no request to send for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Api {
    Anthropic,
    Openrouter,
}

impl Api {
    fn of(provider: Provider) -> Option<Api> {
        match provider {
            Provider::Anthropic => Some(Api::Anthropic),
            Provider::Openrouter => Some(Api::Openrouter),
            Provider::ClaudeCode => None,
        }
    }
}

/// Why the agent made no call for a provider it does not reach.
pub const NOT_CALLED: &str = "claude-code judges inside Claude Code; the ways agent sends it no request";

/// An HTTP agent that reports 4xx and 5xx as responses, so callers can name
/// the status. Clones share one connection pool.
pub fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(concat!("ways-agent/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// What a key check found.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// The key works and the model is served.
    Valid,
    Invalid(String),
    NoCredit,
    RateLimited,
    /// The key works; the provider does not serve this model to it.
    ModelUnavailable(String),
    /// The provider could not be reached.
    Unreachable(String),
    /// Any other status, with the provider's message.
    Failed(u16, String),
}

impl Check {
    pub fn is_valid(&self) -> bool {
        matches!(self, Check::Valid)
    }

    /// The provider accepted the key, whatever else it said about the model
    /// or the balance.
    pub fn key_authenticated(&self) -> bool {
        matches!(self, Check::Valid | Check::NoCredit | Check::ModelUnavailable(_))
    }

    /// The word a check record stores.
    pub fn record_word(&self) -> &'static str {
        match self {
            Check::Valid => "valid",
            Check::Invalid(_) => "invalid",
            Check::NoCredit => "no_credit",
            Check::RateLimited => "rate_limited",
            Check::ModelUnavailable(_) => "model_unavailable",
            Check::Unreachable(_) => "unreachable",
            Check::Failed(..) => "failed",
        }
    }
}

impl std::fmt::Display for Check {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Check::Valid => write!(f, "valid"),
            Check::Invalid(m) => write!(f, "invalid: {m}"),
            Check::NoCredit => write!(f, "no credit left on this key"),
            Check::RateLimited => write!(f, "rate-limited; try again shortly"),
            Check::ModelUnavailable(m) if m.contains(' ') => write!(f, "key valid, but {m}"),
            Check::ModelUnavailable(m) => write!(f, "key valid, but the provider does not offer model {m}"),
            Check::Unreachable(m) => write!(f, "provider unreachable: {m}"),
            Check::Failed(code, m) => write!(f, "provider answered {code}: {m}"),
        }
    }
}

/// Checks the key and the model with calls that cost nothing: a model lookup
/// on Anthropic; the key-info and model-endpoints lookups on OpenRouter.
pub fn check(provider: Provider, key: &str, model: &str) -> Check {
    let Some(api) = Api::of(provider) else { return Check::Failed(0, NOT_CALLED.to_string()) };
    match lookup(api, key, model) {
        Check::Valid => model_fit(api, model),
        other => other,
    }
}

/// A served model is still unusable if it takes neither of the judge's
/// request shapes: structured output on Anthropic, or a forced tool call.
/// OpenRouter is always sent the forced tool call.
fn model_fit(api: Api, model: &str) -> Check {
    if (api == Api::Anthropic && accepts_output_format(model)) || accepts_forced_tool(model) {
        Check::Valid
    } else {
        Check::ModelUnavailable(format!("{model} rejects a forced tool call, which the judge needs"))
    }
}

fn lookup(api: Api, key: &str, model: &str) -> Check {
    let http = agent(Duration::from_secs(15));
    match api {
        Api::Anthropic => {
            let url = format!("{ANTHROPIC}/v1/models/{model}");
            match get(&http, &url, Some(api), key) {
                Err(e) => Check::Unreachable(e),
                Ok((200, _)) => Check::Valid,
                Ok((404, _)) => Check::ModelUnavailable(model.to_string()),
                Ok((status, body)) => status_check(status, &body),
            }
        }
        Api::Openrouter => {
            let info = match get(&http, &format!("{OPENROUTER}/key"), Some(api), key) {
                Err(e) => return Check::Unreachable(e),
                Ok((200, body)) => body,
                Ok((status, body)) => return status_check(status, &body),
            };
            let remaining = info.pointer("/data/limit_remaining").and_then(Value::as_f64);
            if remaining.is_some_and(|r| r <= 0.0) {
                return Check::NoCredit;
            }
            match get(&http, &format!("{OPENROUTER}/models/{model}/endpoints"), None, "") {
                Err(e) => Check::Unreachable(e),
                Ok((200, _)) => Check::Valid,
                Ok((404, _)) => Check::ModelUnavailable(model.to_string()),
                Ok((status, body)) => status_check(status, &body),
            }
        }
    }
}

fn status_check(status: u16, body: &Value) -> Check {
    let message = error_message(body);
    match status {
        401 | 403 => Check::Invalid(message),
        402 => Check::NoCredit,
        429 => Check::RateLimited,
        _ => Check::Failed(status, message),
    }
}

/// The provider's own error message, from either provider's error shape.
pub(crate) fn error_message(body: &Value) -> String {
    body.pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("no message")
        .chars()
        .take(300)
        .collect()
}

pub use crate::models::ModelInfo;

/// The provider's model list. Anthropic's needs the key and carries no prices;
/// OpenRouter's is public and priced.
pub fn models(provider: Provider, key: Option<&str>) -> Result<Vec<ModelInfo>> {
    let Some(api) = Api::of(provider) else {
        bail!("{provider} has no model list to fetch: Claude Code resolves its model")
    };
    let http = agent(Duration::from_secs(20));
    let (url, auth) = match api {
        Api::Anthropic => {
            let Some(key) = key else { bail!("listing Anthropic's models needs a key; run `ways agent key add --provider anthropic`") };
            (format!("{ANTHROPIC}/v1/models?limit=1000"), Some((api, key)))
        }
        Api::Openrouter => (format!("{OPENROUTER}/models"), None),
    };
    let (status, body) = match auth {
        Some((p, k)) => get(&http, &url, Some(p), k),
        None => get(&http, &url, None, ""),
    }
    .map_err(anyhow::Error::msg)
    .context("listing models")?;
    if status != 200 {
        bail!("listing models: provider answered {status}: {}", error_message(&body));
    }
    let per_mtok = |v: Option<&Value>| {
        v.and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()).map(|p| p * 1e6)
    };
    let list = body.get("data").and_then(Value::as_array).context("model list has no data array")?;
    Ok(list
        .iter()
        .filter_map(|m| {
            let id = m.get("id")?.as_str()?.to_string();
            let name = m
                .get("display_name")
                .or_else(|| m.get("name"))
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_string();
            Some(ModelInfo {
                id,
                name,
                input_per_mtok: per_mtok(m.pointer("/pricing/prompt")),
                output_per_mtok: per_mtok(m.pointer("/pricing/completion")),
            })
        })
        .collect())
}

/// A judge call that gave no verdicts. `reason` is the fallback reason:
/// `deadline`, `provider_<status>: …`, `transport: …` or `answer: …`.
/// `usage` is set when the provider answered with one, so the call is priced
/// even though its answer was unusable, and at zero when it refused the call
/// with a 4xx.
#[derive(Debug, Clone, PartialEq)]
pub struct JudgeFailure {
    pub reason: String,
    pub usage: Option<Usage>,
}

impl JudgeFailure {
    fn bare(reason: String) -> JudgeFailure {
        JudgeFailure { reason, usage: None }
    }
}

/// How the judge asks a model for its verdicts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `output_config.format` with [`crate::judge::output_schema`], no
    /// tools, and the reply's text parsed by [`crate::judge::parse_reply`].
    ///
    /// References:
    /// - ADR-713 §3: the key engine's request.
    Structured,
    /// A forced `record_judgements` tool call, without `strict`, for a
    /// model [`accepts_output_format`] does not list, and always on
    /// OpenRouter.
    ForcedTool,
}

impl Shape {
    fn of(api: Api, model: &str) -> Shape {
        if api == Api::Anthropic && accepts_output_format(model) {
            Shape::Structured
        } else {
            Shape::ForcedTool
        }
    }
}

/// The URL, body and shape of a judge request for `n` candidates.
fn judge_request(api: Api, model: &str, effort: Option<Effort>, prompt: &str, n: usize) -> (String, Value, Shape) {
    use crate::judge;
    use serde_json::json;
    let max_tokens = judge::max_tokens(n);
    let shape = Shape::of(api, model);
    let (url, mut body) = match api {
        Api::Anthropic => {
            let mut body = json!({
                "model": model,
                "max_tokens": max_tokens,
                "messages": [{"role": "user", "content": prompt}],
            });
            match shape {
                Shape::Structured => {
                    body["system"] = json!(judge::STRUCTURED_SYSTEM);
                    body["output_config"] = json!({"format": {"type": "json_schema", "schema": judge::output_schema()}});
                }
                Shape::ForcedTool => {
                    body["system"] = json!(judge::SYSTEM);
                    body["tools"] = json!([{
                        "name": judge::TOOL_NAME,
                        "description": judge::TOOL_DESCRIPTION,
                        "input_schema": judge::tool_schema(n),
                    }]);
                    body["tool_choice"] = json!({"type": "tool", "name": judge::TOOL_NAME});
                }
            }
            // The effort sits beside the format in `output_config`.
            if let Some(e) = effort.filter(|_| accepts_effort(model)) {
                body["output_config"]["effort"] = json!(e.as_str());
            }
            (format!("{ANTHROPIC}/v1/messages"), body)
        }
        Api::Openrouter => (
            format!("{OPENROUTER}/chat/completions"),
            json!({
                "model": model,
                "max_tokens": max_tokens,
                "messages": [
                    {"role": "system", "content": judge::SYSTEM},
                    {"role": "user", "content": prompt},
                ],
                "tools": [{"type": "function", "function": {
                    "name": judge::TOOL_NAME,
                    "description": judge::TOOL_DESCRIPTION,
                    "parameters": judge::tool_schema(n),
                }}],
                "tool_choice": {"type": "function", "function": {"name": judge::TOOL_NAME}},
            }),
        ),
    };
    // Newer models answer HTTP 400 to any non-default sampling parameter.
    if accepts_sampling(model) {
        body["temperature"] = json!(0);
    }
    (url, body, shape)
}

/// The request [`judge`] sends for `profile`: its provider's API, its
/// model and its effort. `None` for a provider the agent does not call.
fn profile_request(profile: &Profile, prompt: &str, n: usize) -> Option<(Api, String, Value, Shape)> {
    let api = Api::of(profile.provider)?;
    let (url, body, shape) = judge_request(api, &profile.model, profile.effort, prompt, n);
    Some((api, url, body, shape))
}

/// Asks the profile's engine one batched question: P(yes) per candidate,
/// in order, with the usage the provider reported.
pub fn judge(
    http: &ureq::Agent,
    profile: &Profile,
    key: &str,
    prompt: &str,
    n: usize,
    timeout: Duration,
) -> std::result::Result<(Vec<f64>, Option<Usage>), JudgeFailure> {
    let Some((api, url, body, shape)) = profile_request(profile, prompt, n) else {
        return Err(JudgeFailure::bare(NOT_CALLED.to_string()));
    };
    let (reply, usage) = post(http, api, key, &url, &body, timeout)?;
    let failed = |reason: String| JudgeFailure { reason, usage: usage.clone() };
    let p_yes = read_verdicts(api, shape, &reply, n).map_err(failed)?;
    Ok((p_yes, usage))
}

/// P(yes) per candidate from a 200 reply, or the failure reason: the
/// reply's text under structured output, thinking blocks left out, or the
/// forced tool call's input.
fn read_verdicts(api: Api, shape: Shape, reply: &Value, n: usize) -> std::result::Result<Vec<f64>, String> {
    use crate::judge;
    let stop = || reply.get("stop_reason").or_else(|| reply.pointer("/choices/0/finish_reason")).cloned().unwrap_or(Value::Null);
    let input = match (api, shape) {
        (Api::Anthropic, Shape::Structured) => {
            let text = reply_text(api, reply).ok_or_else(|| format!("answer: no text (stop_reason {})", stop()))?;
            return judge::parse_reply(&text, n).map_err(|e| e.reason());
        }
        (Api::Anthropic, Shape::ForcedTool) => reply
            .get("content")
            .and_then(Value::as_array)
            .and_then(|blocks| blocks.iter().find(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")))
            .and_then(|b| b.get("input"))
            .cloned()
            .ok_or_else(|| format!("answer: no tool_use block (stop_reason {})", stop()))?,
        (Api::Openrouter, _) => {
            let args = reply
                .pointer("/choices/0/message/tool_calls/0/function/arguments")
                .and_then(Value::as_str)
                .ok_or_else(|| "answer: no tool call".to_string())?;
            decode_arguments(args).map_err(|e| format!("answer: arguments are not JSON: {e}"))?
        }
    };
    judge::parse_judgements(&input, n).map_err(|e| format!("answer: {e}"))
}

/// POSTs a model request with the provider's auth headers, held to
/// `timeout`, and returns the 200 reply with the usage it reported. Any
/// other status is a `provider_<status>` failure; a transport failure is
/// `deadline` or `transport: …`.
fn post(http: &ureq::Agent, api: Api, key: &str, url: &str, body: &Value, timeout: Duration) -> std::result::Result<(Value, Option<Usage>), JudgeFailure> {
    let mut req = http.post(url).config().timeout_global(Some(timeout)).build();
    req = match api {
        Api::Anthropic => req.header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION),
        Api::Openrouter => req.header("Authorization", &format!("Bearer {key}")).header("X-Title", "agent-ways"),
    };
    let mut resp = req.send_json(body).map_err(|e| JudgeFailure::bare(transport_reason(e)))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| JudgeFailure::bare(transport_reason(e)))?;
    // Status first: an HTML error page from a proxy is still a provider error.
    let reply: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status != 200 {
        // A provider that refuses a request (4xx) does not bill it. A
        // timeout or a 5xx, from the provider or a proxy, may come after the
        // model ran, so its cost is unknown.
        let refused = (400..500).contains(&status) && status != 408;
        let usage = refused.then(|| Usage { provider_cost_usd: Some(0.0), ..Default::default() });
        return Err(JudgeFailure { reason: format!("provider_{status}: {}", error_message(&reply)), usage });
    }
    let usage = usage(api, &reply);
    Ok((reply, usage))
}

/// The URL and body of a completion with no tools: `system` and one user
/// turn, `prompt`.
fn complete_request(api: Api, model: &str, system: &str, prompt: &str, max_tokens: u64) -> (String, Value) {
    let (url, mut body) = match api {
        Api::Anthropic => (
            format!("{ANTHROPIC}/v1/messages"),
            serde_json::json!({
                "model": model,
                "max_tokens": max_tokens,
                "system": system,
                "messages": [{"role": "user", "content": prompt}],
            }),
        ),
        Api::Openrouter => (
            format!("{OPENROUTER}/chat/completions"),
            serde_json::json!({
                "model": model,
                "max_tokens": max_tokens,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": prompt},
                ],
            }),
        ),
    };
    if accepts_sampling(model) {
        body["temperature"] = serde_json::json!(0);
    }
    (url, body)
}

/// One text completion with no tools: the continuance judge's call.
/// Returns the reply's text, its text blocks joined, with the
/// usage the provider reported. A failure carries the usage as
/// [`judge`]'s does.
#[allow(clippy::too_many_arguments)]
pub fn complete(
    http: &ureq::Agent,
    provider: Provider,
    key: &str,
    model: &str,
    system: &str,
    prompt: &str,
    max_tokens: u64,
    timeout: Duration,
) -> std::result::Result<(String, Option<Usage>), JudgeFailure> {
    let Some(api) = Api::of(provider) else { return Err(JudgeFailure::bare(NOT_CALLED.to_string())) };
    let (url, body) = complete_request(api, model, system, prompt, max_tokens);
    let (reply, usage) = post(http, api, key, &url, &body, timeout)?;
    reply_text(api, &reply).map(|t| (t, usage.clone())).ok_or_else(|| JudgeFailure {
        reason: format!("answer: no text (stop_reason {})", reply.get("stop_reason").or_else(|| reply.pointer("/choices/0/finish_reason")).unwrap_or(&Value::Null)),
        usage,
    })
}

/// The text of a 200 reply: Anthropic's text blocks joined, thinking left
/// out, or OpenRouter's message content. `None` when it holds no text.
fn reply_text(api: Api, reply: &Value) -> Option<String> {
    let text = match api {
        Api::Anthropic => reply
            .get("content")?
            .as_array()?
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<String>(),
        Api::Openrouter => reply.pointer("/choices/0/message/content")?.as_str()?.to_string(),
    };
    (!text.trim().is_empty()).then_some(text)
}

/// The JSON of an OpenRouter tool call's `arguments`. Some upstream providers
/// encode the object twice, so a value that parses to a string is parsed once more.
fn decode_arguments(args: &str) -> std::result::Result<Value, serde_json::Error> {
    match serde_json::from_str::<Value>(args)? {
        Value::String(inner) => serde_json::from_str(&inner),
        v => Ok(v),
    }
}

/// The usage block of a 200 reply, in either provider's shape. `None` when
/// the reply carries no token counts.
fn usage(api: Api, reply: &Value) -> Option<Usage> {
    let u = reply.get("usage")?;
    let n = |ptr: &str| u.pointer(ptr).and_then(Value::as_u64);
    match api {
        Api::Anthropic => Some(Usage {
            input_tokens: n("/input_tokens")?,
            output_tokens: n("/output_tokens")?,
            cache_read_tokens: n("/cache_read_input_tokens").unwrap_or(0),
            cache_write_tokens: n("/cache_creation_input_tokens").unwrap_or(0),
            provider_cost_usd: None,
        }),
        // OpenRouter's prompt_tokens counts cache reads and writes too.
        Api::Openrouter => {
            let cached = n("/prompt_tokens_details/cached_tokens").unwrap_or(0);
            let written = n("/prompt_tokens_details/cache_write_tokens").unwrap_or(0);
            Some(Usage {
                input_tokens: n("/prompt_tokens")?.saturating_sub(cached + written),
                output_tokens: n("/completion_tokens")?,
                cache_read_tokens: cached,
                cache_write_tokens: written,
                provider_cost_usd: u.get("cost").and_then(Value::as_f64),
            })
        }
    }
}

fn transport_reason(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "deadline".to_string(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => "deadline".to_string(),
        other => format!("transport: {other}"),
    }
}

/// GET with the provider's auth headers. Returns the status and the parsed
/// body (Null when it is not JSON), or the transport error's text.
fn get(http: &ureq::Agent, url: &str, auth: Option<Api>, key: &str) -> std::result::Result<(u16, Value), String> {
    let mut req = http.get(url);
    match auth {
        Some(Api::Anthropic) => {
            req = req.header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION);
        }
        Some(Api::Openrouter) => {
            req = req.header("Authorization", &format!("Bearer {key}"));
        }
        None => {}
    }
    let mut resp = req.call().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn statuses_map_to_checks() {
        let body = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
        assert_eq!(status_check(401, &body), Check::Invalid("invalid x-api-key".into()));
        assert_eq!(status_check(402, &json!({})), Check::NoCredit);
        assert_eq!(status_check(429, &Value::Null), Check::RateLimited);
        assert_eq!(status_check(500, &Value::Null), Check::Failed(500, "no message".into()));
    }

    #[test]
    fn a_model_that_rejects_a_forced_tool_call_is_unavailable_where_it_is_sent_one() {
        assert_eq!(model_fit(Api::Anthropic, "claude-haiku-5-5"), Check::Valid);
        // Anthropic sends it structured output instead.
        assert_eq!(model_fit(Api::Anthropic, "claude-sonnet-5-5"), Check::Valid);
        let c = model_fit(Api::Openrouter, "claude-sonnet-5-5");
        assert_eq!(c, Check::ModelUnavailable("claude-sonnet-5-5 rejects a forced tool call, which the judge needs".into()));
        assert!(c.to_string().contains("rejects a forced tool call"));
        assert!(!c.to_string().contains("does not offer"));
    }

    #[test]
    fn usage_reads_both_provider_shapes() {
        let anthropic = json!({"usage": {"input_tokens": 900, "output_tokens": 40, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}});
        assert_eq!(
            usage(Api::Anthropic, &anthropic),
            Some(Usage { input_tokens: 900, output_tokens: 40, ..Default::default() })
        );
        let openrouter = json!({"usage": {"prompt_tokens": 1000, "completion_tokens": 40, "cost": 0.0012, "prompt_tokens_details": {"cached_tokens": 100, "cache_write_tokens": 50}}});
        assert_eq!(
            usage(Api::Openrouter, &openrouter),
            Some(Usage { input_tokens: 850, output_tokens: 40, cache_read_tokens: 100, cache_write_tokens: 50, provider_cost_usd: Some(0.0012) })
        );
        assert_eq!(usage(Api::Anthropic, &json!({"content": []})), None);
    }

    #[test]
    fn claude_code_has_no_http_path() {
        assert_eq!(Api::of(Provider::ClaudeCode), None);
        // The control: each keyed provider has one.
        assert!(Provider::ALL.iter().all(|p| Api::of(*p).is_some()));
        // Each entry point refuses before any request: the URLs below are
        // never built, so nothing reaches the network.
        let http = agent(Duration::from_millis(1));
        let f = judge(&http, &crate::profile::shipped()["claude-code"], "", "p", 1, Duration::from_millis(1)).unwrap_err();
        assert_eq!(f, JudgeFailure { reason: NOT_CALLED.to_string(), usage: None });
        assert_eq!(check(Provider::ClaudeCode, "", "claude-haiku-4-5"), Check::Failed(0, NOT_CALLED.to_string()));
        assert!(models(Provider::ClaudeCode, None).is_err());
    }

    #[test]
    fn a_completion_sends_no_tools_and_reads_only_the_text() {
        for api in [Api::Anthropic, Api::Openrouter] {
            let (_, body) = complete_request(api, "claude-haiku-5-5", "sys", "the brief", 4096);
            assert!(body.get("tools").is_none() && body.get("tool_choice").is_none(), "{api:?}: {body}");
            assert_eq!(body["max_tokens"], 4096);
            assert!(body.get("temperature").is_none(), "Haiku 5.5 takes no sampling parameter");
            assert!(body.to_string().contains("the brief"));
        }
        let (_, legacy) = complete_request(Api::Anthropic, "claude-haiku-4-5", "s", "p", 10);
        assert_eq!(legacy["temperature"], 0);
        let anthropic = json!({"content": [{"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": "{\"a\":"}, {"type": "text", "text": "1}"}]});
        assert_eq!(reply_text(Api::Anthropic, &anthropic).as_deref(), Some("{\"a\":1}"));
        assert_eq!(reply_text(Api::Anthropic, &json!({"content": [{"type": "thinking", "thinking": "x"}]})), None);
        let openrouter = json!({"choices": [{"message": {"content": "{}"}}]});
        assert_eq!(reply_text(Api::Openrouter, &openrouter).as_deref(), Some("{}"));
        let http = agent(Duration::from_millis(1));
        let f = complete(&http, Provider::ClaudeCode, "", "m", "s", "p", 10, Duration::from_millis(1)).unwrap_err();
        assert_eq!(f.reason, NOT_CALLED);
    }

    #[test]
    fn haiku_5_5_gets_structured_output_and_effort_and_no_tools() {
        let (url, body, shape) = judge_request(Api::Anthropic, "claude-haiku-5-5", Some(Effort::Low), "the question", 3);
        assert_eq!((url.as_str(), shape), ("https://api.anthropic.com/v1/messages", Shape::Structured));
        assert!(body.get("tools").is_none() && body.get("tool_choice").is_none(), "{body}");
        assert!(body.get("temperature").is_none(), "Haiku 5.5 takes no sampling parameter");
        assert_eq!(body["system"], crate::judge::STRUCTURED_SYSTEM);
        assert_eq!(
            body["output_config"],
            json!({"effort": "low", "format": {"type": "json_schema", "schema": crate::judge::output_schema()}})
        );
        assert_eq!(body["max_tokens"], 1024);
        assert_eq!(body["messages"], json!([{"role": "user", "content": "the question"}]));
        // One schema whatever the count: its grammar compiles once.
        let (_, other, _) = judge_request(Api::Anthropic, "claude-haiku-5-5", Some(Effort::Low), "q", 9);
        assert_eq!(other["output_config"]["format"], body["output_config"]["format"]);
        // No effort set: none sent.
        let (_, bare, _) = judge_request(Api::Anthropic, "claude-haiku-5-5", None, "q", 1);
        assert!(bare["output_config"].get("effort").is_none(), "{bare}");
    }

    #[test]
    fn the_shipped_profiles_send_their_model_and_effort() {
        let shipped = crate::profile::shipped();
        let (api, _, body, shape) = profile_request(&shipped["anthropic"], "q", 2).unwrap();
        assert_eq!((api, shape), (Api::Anthropic, Shape::Structured));
        assert_eq!((&body["model"], &body["output_config"]["effort"]), (&json!("claude-haiku-5-5"), &json!("low")));
        // A patched effort reaches the request as patched.
        let mut p = shipped["anthropic"].clone();
        p.effort = Some(Effort::High);
        assert_eq!(profile_request(&p, "q", 2).unwrap().2["output_config"]["effort"], "high");
        p.effort = None;
        assert!(profile_request(&p, "q", 2).unwrap().2["output_config"].get("effort").is_none());
        let (api, _, or, _) = profile_request(&shipped["openrouter"], "q", 2).unwrap();
        assert_eq!((api, &or["model"]), (Api::Openrouter, &json!("anthropic/claude-haiku-4.5")));
        assert!(profile_request(&shipped["claude-code"], "q", 2).is_none());
    }

    #[test]
    fn haiku_4_5_gets_structured_output_at_temperature_0_and_no_effort() {
        let (_, body, shape) = judge_request(Api::Anthropic, "claude-haiku-4-5", Some(Effort::Low), "q", 2);
        assert_eq!(shape, Shape::Structured);
        assert_eq!(body["temperature"], 0);
        assert!(body["output_config"].get("effort").is_none(), "Haiku 4.5 rejects an effort: {body}");
        assert!(body["output_config"].get("format").is_some());
    }

    #[test]
    fn a_model_without_output_format_gets_the_forced_tool_without_strict() {
        let (_, body, shape) = judge_request(Api::Anthropic, "claude-sonnet-4-20250514", Some(Effort::Low), "q", 2);
        assert_eq!(shape, Shape::ForcedTool);
        assert_eq!(body["system"], crate::judge::SYSTEM);
        assert_eq!(body["tool_choice"], json!({"type": "tool", "name": "record_judgements"}));
        assert!(body["tools"][0].get("strict").is_none(), "{body}");
        assert!(body.get("output_config").is_none(), "{body}");
        // OpenRouter keeps its forced tool, and is sent no effort.
        let (_, or, shape) = judge_request(Api::Openrouter, "anthropic/claude-haiku-4.5", Some(Effort::Low), "q", 2);
        assert_eq!(shape, Shape::ForcedTool);
        assert!(or.get("output_config").is_none() && or.get("reasoning").is_none(), "{or}");
        assert_eq!(or["tool_choice"]["function"]["name"], "record_judgements");
        assert_eq!(or["temperature"], 0);
    }

    #[test]
    fn a_structured_reply_is_read_from_its_text_past_any_thinking() {
        let text = r#"{"judgements":[{"id":"g2","relevant":false,"confidence":0.9},{"id":"g1","relevant":true,"confidence":0.8}]}"#;
        let reply = json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": text}]});
        let p = read_verdicts(Api::Anthropic, Shape::Structured, &reply, 2).unwrap();
        assert!((p[0] - 0.8).abs() < 1e-9 && (p[1] - 0.1).abs() < 1e-9);
        // The parser checks the ids against the candidates.
        let wrong = json!({"content": [{"type": "text", "text": text.replace("g2", "g7")}]});
        let e = read_verdicts(Api::Anthropic, Shape::Structured, &wrong, 2).unwrap_err();
        assert!(e.starts_with("invalid_reply: "), "{e}");
        // A reply cut off while thinking has no text.
        let cut = json!({"stop_reason": "max_tokens", "content": [{"type": "thinking", "thinking": ""}]});
        assert_eq!(read_verdicts(Api::Anthropic, Shape::Structured, &cut, 2).unwrap_err(), "answer: no text (stop_reason \"max_tokens\")");
        // The forced tool's input still reads as before.
        let tool = json!({"content": [{"type": "tool_use", "input": serde_json::from_str::<Value>(text).unwrap()}]});
        assert_eq!(read_verdicts(Api::Anthropic, Shape::ForcedTool, &tool, 2).unwrap().len(), 2);
    }

    #[test]
    fn a_double_encoded_answer_recovers() {
        let obj = json!({"judgements": [{"id": "g1", "relevant": true, "confidence": 0.9}]});
        let once = obj.to_string();
        let twice = serde_json::to_string(&once).unwrap();
        for args in [&once, &twice] {
            let p = crate::judge::parse_judgements(&decode_arguments(args).unwrap(), 1).unwrap();
            assert!((p[0] - 0.9).abs() < 1e-9, "{args}");
        }
        assert!(decode_arguments("\"not json\"").is_err());
    }

    #[test]
    fn a_judgement_that_is_a_string_judges_nothing() {
        let args = json!({"judgements": ["{\"id\":\"g1\",\"relevant\":true,\"confidence\":0.9}"]}).to_string();
        let err = crate::judge::parse_judgements(&decode_arguments(&args).unwrap(), 2).unwrap_err();
        assert_eq!(err.to_string(), "the answer judged 0 of 2 candidates");
    }

    #[test]
    fn error_message_reads_both_provider_shapes() {
        assert_eq!(error_message(&json!({"error": {"message": "No auth", "code": 401}})), "No auth");
        assert_eq!(error_message(&json!({"type": "error", "error": {"message": "bad"}})), "bad");
    }
}
