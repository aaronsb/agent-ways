// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The arms, and the run that sends every request through each.
//!
//! | Arm | Engine | Model | Request |
//! |---|---|---|---|
//! | A | claude-code | claude-haiku-4-5 | JSON-in-prompt, as shipped |
//! | A-key | key | claude-haiku-4-5 | forced strict tool, `tool_schema(n)`: the key engine's request before it moved to structured output, kept as the baseline |
//! | B-low | claude-code | claude-haiku-5-5 | JSON-in-prompt, effort low |
//! | B-med | claude-code | claude-haiku-5-5 | JSON-in-prompt, default effort |
//! | C | key | claude-haiku-5-5 | forced strict tool, [`fixed_schema`] |
//! | D | key | claude-haiku-5-5 | `output_config.format` [`fixed_schema`], effort low, no tools |
//! | E | key | claude-sonnet-5-5 | as D |
//! | D2 | key | claude-haiku-5-5 | as D, with [`STRUCTURED_SYSTEM`] and the key engine's text |
//! | E2 | key | claude-sonnet-5-5 | as D2 |
//! | I1–I4 | key | claude-haiku-5-5 | as D2, with the input rearranged ([`crate::variants`]) |
//! | D-free | key | claude-haiku-5-5 | effort low, no tools, no format: the JSON asked for in the prompt (`json_prompt`), as B-low sends it |
//! | B-low-nd | claude-code | claude-haiku-5-5 | as B-low, with [`NO_DELIBERATION`] after the prompt |
//! | D-free-nd | key | claude-haiku-5-5 | as D-free, with [`NO_DELIBERATION`] after the prompt |
//!
//! The claude-code arms run in the bench mod (`tools/judge-bench/mod`)
//! under `claude -p`, the key arms here. Requests go in chunks; per chunk
//! the mod runs its arms request by request, then this process runs the
//! key arms request by request, so the two engines alternate through the
//! run. Calls are sequential with a gap. Every call is held to
//! [`CALL_TIMEOUT_MS`], well past the lanes' deadlines, so the tail is seen.
//!
//! Where thinking can run (B, D, E) the reply cap is [`THINKING_MAX_TOKENS`],
//! since thinking counts toward it; elsewhere it is `judge::max_tokens(n)`.
//! D and E send the claude-code engine's text (`json_prompt`) under the
//! judge's own system text, both of which speak of the `record_judgements`
//! tool. D2 and E2 send the key engine's text (`prompt`, which names no
//! tool) under [`STRUCTURED_SYSTEM`]: the request a structured-output
//! engine would send. A-key and C send `prompt` under the judge's system.

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use ways_agent_core::judge;

use crate::select::Request;

pub const CALL_TIMEOUT_MS: u64 = 15_000;
pub const THINKING_MAX_TOKENS: usize = 2048;
pub const ANTHROPIC: &str = "https://api.anthropic.com/v1/messages";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

pub const CC_ARMS: &[&str] = &["A", "B-low", "B-med", "B-low-nd"];
pub const KEY_ARMS: &[&str] = &["A-key", "C", "D", "E", "D2", "E2", "D-free", "D-free-nd", "I1", "I2", "I3", "I4", "I5", "I6", "I7"];

/// `judge::SYSTEM` for an engine whose reply format the schema enforces:
/// the sentence that names the tool becomes one about the answer's entries.
/// Everything else is the judge's wording.
pub const STRUCTURED_SYSTEM: &str = "You are a relevance gate for a coding assistant's guidance system. You are given \
several pieces of guidance and the most recent turns of a conversation. Judge each piece of guidance on its own. \
Give exactly one judgement per piece of guidance, under its id. `relevant` is your yes/no \
answer; `confidence` is your probability, from 0 to 1, that this answer is correct.";

/// The instruction the `-nd` arms add after the JSON-only text, to see
/// whether a prompt alone keeps Haiku 5.5 from thinking before it answers.
pub const NO_DELIBERATION: &str =
    "Answer immediately with the JSON object. This is a quick relevance check: do not deliberate or reason step by step before answering.";

/// What the `-nd` arms append to `json_prompt`: a blank line, as
/// `render_json_prompt` puts before the JSON-only text, then [`NO_DELIBERATION`].
pub fn nd_suffix() -> String {
    format!("\n\n{NO_DELIBERATION}")
}

/// The judge's tool input schema with the ids as plain strings, so one
/// schema serves every candidate count and its grammar compiles once.
pub fn fixed_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["judgements"],
        "properties": {
            "judgements": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "relevant", "confidence"],
                    "properties": {
                        "id": {"type": "string"},
                        "relevant": {"type": "boolean"},
                        "confidence": {"type": "number"}
                    }
                }
            }
        }
    })
}

fn forced_tool(model: &str, schema: Value, r: &Request) -> Value {
    let mut body = json!({
        "model": model,
        "max_tokens": r.max_tokens,
        "system": r.system,
        "tools": [{
            "name": judge::TOOL_NAME,
            "description": judge::TOOL_DESCRIPTION,
            "strict": true,
            "input_schema": schema,
        }],
        "tool_choice": {"type": "tool", "name": judge::TOOL_NAME},
        "messages": [{"role": "user", "content": r.prompt}],
    });
    if ways_agent_core::profile::accepts_sampling(model) {
        body["temperature"] = json!(0);
    }
    body
}

fn structured(model: &str, system: &str, prompt: &str) -> Value {
    json!({
        "model": model,
        "max_tokens": THINKING_MAX_TOKENS,
        "system": system,
        "messages": [{"role": "user", "content": prompt}],
        "output_config": {"effort": "low", "format": {"type": "json_schema", "schema": fixed_schema()}},
    })
}

/// The Messages API body of key arm `arm` for `r`.
pub fn key_body(arm: &str, r: &Request) -> Value {
    match arm {
        "A-key" => forced_tool("claude-haiku-4-5", judge::tool_schema(r.n), r),
        "C" => forced_tool("claude-haiku-5-5", fixed_schema(), r),
        "D" => structured("claude-haiku-5-5", &r.system, &r.json_prompt),
        "E" => structured("claude-sonnet-5-5", &r.system, &r.json_prompt),
        "D2" => structured("claude-haiku-5-5", STRUCTURED_SYSTEM, &r.prompt),
        "E2" => structured("claude-sonnet-5-5", STRUCTURED_SYSTEM, &r.prompt),
        "I1" | "I2" | "I3" | "I4" | "I5" | "I6" | "I7" => {
            let (system, prompt) = crate::variants::question(arm, r);
            structured("claude-haiku-5-5", system, &prompt)
        }
        "D-free" | "D-free-nd" => {
            let prompt = if arm == "D-free-nd" { format!("{}{}", r.json_prompt, nd_suffix()) } else { r.json_prompt.clone() };
            json!({
                "model": "claude-haiku-5-5",
                "max_tokens": THINKING_MAX_TOKENS,
                "system": r.system,
                "messages": [{"role": "user", "content": prompt}],
                "output_config": {"effort": "low"},
            })
        }
        other => unreachable!("no key arm {other}"),
    }
}

pub fn key() -> Result<String> {
    let (key, _) = ways_agent_core::keys::read(ways_agent_core::profile::Provider::Anthropic)?.context("no anthropic key file")?;
    Ok(key)
}

fn http() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(CALL_TIMEOUT_MS)))
        .user_agent("judge-bench")
        .build()
        .into()
}

/// One POST, timed on the client from before the send to the body read.
fn post(http: &ureq::Agent, key: &str, body: &Value) -> (u64, std::result::Result<(u16, Value), String>) {
    let begun = Instant::now();
    let sent = http.post(ANTHROPIC).header("x-api-key", key).header("anthropic-version", ANTHROPIC_VERSION).send_json(body);
    let res = sent.map_err(|e| e.to_string()).and_then(|mut resp| {
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    });
    (begun.elapsed().as_millis() as u64, res)
}

/// The result line of one key-arm call. The answer is the tool's input as
/// JSON text, or the reply's text blocks joined; an error keeps the
/// provider's error type and message, never the request.
fn key_line(arm: &str, r: &Request, chunk: usize, seq: usize, ms: u64, res: std::result::Result<(u16, Value), String>) -> Value {
    let mut line = json!({"arm": arm, "id": r.id, "lane": r.lane, "n": r.n, "chunk": chunk, "seq": seq, "ms": ms});
    match res {
        Err(e) => line["error"] = json!(format!("transport: {e}")),
        Ok((status, reply)) => {
            line["status"] = json!(status);
            if let Some(u) = reply.get("usage") {
                for (k, src) in [("input_tokens", "input_tokens"), ("output_tokens", "output_tokens"), ("cache_read", "cache_read_input_tokens"), ("cache_write", "cache_creation_input_tokens")] {
                    line[k] = u.get(src).cloned().unwrap_or(json!(0));
                }
            }
            line["stop_reason"] = reply.get("stop_reason").cloned().unwrap_or(Value::Null);
            if status != 200 {
                line["error"] = json!(format!("provider_{status}: {}", reply.pointer("/error/message").and_then(Value::as_str).unwrap_or("")));
                line["error_type"] = reply.pointer("/error/type").cloned().unwrap_or(Value::Null);
                return line;
            }
            let blocks = reply.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
            line["blocks"] = json!(blocks.iter().filter_map(|b| b.get("type").cloned()).collect::<Vec<_>>());
            if let Some(input) = blocks.iter().find(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")).and_then(|b| b.get("input")) {
                line["answer"] = json!(input.to_string());
                line["answer_kind"] = json!("tool_input");
            } else {
                let text: Vec<&str> = blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect();
                line["answer"] = json!(text.join(""));
                line["answer_kind"] = json!("text");
            }
        }
    }
    line
}

/// One small call per key-arm model; prints the status and stop reason only.
pub fn ping() -> Result<()> {
    let key = key()?;
    let http = http();
    for model in ["claude-haiku-4-5", "claude-haiku-5-5", "claude-sonnet-5-5"] {
        let body = json!({"model": model, "max_tokens": 256, "messages": [{"role": "user", "content": "Reply with the word ok."}]});
        let (ms, res) = post(&http, &key, &body);
        match res {
            Ok((status, reply)) => println!(
                "{model}: {status} in {ms} ms, stop_reason {}, {}",
                reply.get("stop_reason").unwrap_or(&Value::Null),
                reply.pointer("/error/type").and_then(Value::as_str).unwrap_or("no error")
            ),
            Err(e) => println!("{model}: transport error in {ms} ms: {e}"),
        }
    }
    Ok(())
}

/// What `count_tokens` (which bills nothing) gives the claude-code arm's
/// request on Haiku 4.5: the rebuild check. `$.model.complete` reports the
/// same count for the same system and prompt (checked on this sample: every
/// difference from the live call's input tokens was zero or came from a
/// rebuild that read the wrong record).
pub struct Counter {
    http: ureq::Agent,
    key: String,
}

impl Counter {
    pub fn new() -> Result<Counter> {
        Ok(Counter { http: http(), key: key()? })
    }

    pub fn count(&self, r: &Request) -> Option<u64> {
        let body = json!({"model": "claude-haiku-4-5", "system": r.system, "messages": [{"role": "user", "content": r.json_prompt}]});
        let mut resp = self
            .http
            .post("https://api.anthropic.com/v1/messages/count_tokens")
            .header("x-api-key", &self.key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .send_json(&body)
            .ok()?;
        let v: Value = serde_json::from_str(&resp.body_mut().read_to_string().ok()?).ok()?;
        v.get("input_tokens")?.as_u64()
    }
}

fn read_requests(dir: &Path) -> Result<Vec<Request>> {
    let text = std::fs::read_to_string(dir.join("requests.jsonl")).context("reading requests.jsonl")?;
    text.lines().map(|l| serde_json::from_str(l).context("a request line")).collect()
}

/// Every request through every selected arm, chunk by chunk. A chunk whose
/// result file exists is skipped, so a stopped run picks up where it was.
/// Trial 1 writes `cc-…`/`key-…` files; a later trial writes them with a
/// `t<n>-` prefix, which [`crate::report::load`] reads as its trial.
pub fn run(dir: &Path, mod_dir: &Path, chunk: usize, gap_ms: u64, only: Option<&str>, trial: u32) -> Result<()> {
    let prefix = if trial > 1 { format!("t{trial}-") } else { String::new() };
    let requests = read_requests(dir)?;
    let chosen = |arm: &str| only.is_none_or(|o| o.split(',').any(|a| a == arm));
    let cc: Vec<&str> = CC_ARMS.iter().copied().filter(|a| chosen(a)).collect();
    let keyed: Vec<&str> = KEY_ARMS.iter().copied().filter(|a| chosen(a)).collect();
    let key = if keyed.is_empty() { String::new() } else { key()? };
    let http = http();
    let gap = Duration::from_millis(gap_ms);
    let mod_dir = std::fs::canonicalize(mod_dir).context("the mod folder")?;
    let dir = std::fs::canonicalize(dir)?;
    std::fs::create_dir_all(dir.join("jobs"))?;
    let mut seq = std::collections::HashMap::<&str, usize>::new();
    for (k, part) in requests.chunks(chunk.max(1)).enumerate() {
        if !cc.is_empty() {
            let out = dir.join(format!("{prefix}cc-{}.chunk{k:02}.jsonl", cc.join("-")));
            if out.exists() {
                eprintln!("chunk {k}: claude-code arms already run");
            } else {
                run_mod(&dir, &mod_dir, &format!("{prefix}chunk{k:02}"), k, part, &cc, gap_ms, &out)?;
            }
        }
        if keyed.is_empty() {
            continue;
        }
        let out = dir.join(format!("{prefix}key-{}.chunk{k:02}.jsonl", keyed.join("-")));
        if out.exists() {
            eprintln!("chunk {k}: key arms already run");
            continue;
        }
        let mut lines = Vec::new();
        for r in part {
            for arm in &keyed {
                let s = seq.entry(arm).or_default();
                let (ms, res) = post(&http, &key, &key_body(arm, r));
                lines.push(key_line(arm, r, k, *s, ms, res));
                *s += 1;
                std::thread::sleep(gap);
            }
        }
        let mut f = std::fs::File::create(&out)?;
        for l in &lines {
            writeln!(f, "{l}")?;
        }
        eprintln!("chunk {k}: key arms {} calls", lines.len());
    }
    Ok(())
}

/// The claude-code arms of one chunk: a job file, then `claude -p` with the
/// bench mod, whose `/judge-bench <job>` writes `out`.
#[allow(clippy::too_many_arguments)]
fn run_mod(dir: &Path, mod_dir: &Path, name: &str, k: usize, part: &[Request], arms: &[&str], gap_ms: u64, out: &Path) -> Result<()> {
    let job = json!({
        "out": out,
        "chunk": k,
        "gap_ms": gap_ms,
        "timeout_ms": CALL_TIMEOUT_MS,
        "thinking_max_tokens": THINKING_MAX_TOKENS,
        "nd_suffix": nd_suffix(),
        "arms": arms,
        "requests": part.iter().map(|r| json!({"id": r.id, "lane": r.lane, "n": r.n, "system": r.system, "prompt": r.json_prompt, "max_tokens": r.max_tokens})).collect::<Vec<_>>(),
    });
    let job_path = dir.join("jobs").join(format!("{name}.json"));
    std::fs::write(&job_path, serde_json::to_string(&job)?)?;
    let begun = Instant::now();
    let output = std::process::Command::new("claude")
        .arg("-p")
        .arg("--plugin-dir")
        .arg(mod_dir)
        .arg(format!("/judge-bench {}", job_path.display()))
        .current_dir(dir)
        .output()
        .context("running claude -p")?;
    std::fs::write(dir.join("jobs").join(format!("{name}.log")), [&output.stdout[..], b"\n--- stderr\n", &output.stderr[..]].concat())?;
    if !out.exists() {
        bail!("chunk {k}: the mod wrote no results (exit {:?}); see jobs/{name}.log", output.status.code());
    }
    eprintln!("chunk {k}: claude-code arms done in {} s", begun.elapsed().as_secs());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(n: usize) -> Request {
        Request {
            id: "s".into(),
            lane: "command".into(),
            stratum: "pass".into(),
            ts: String::new(),
            session: String::new(),
            agent: "main".into(),
            project: String::new(),
            ways: vec![],
            n,
            deadline_ms: 3000,
            recorded_p_yes: vec![],
            recorded_judge_ms: 0,
            recorded_input_tokens: 0,
            recorded_output_tokens: 0,
            system: judge::SYSTEM.into(),
            prompt: "tool prompt".into(),
            json_prompt: "json prompt".into(),
            max_tokens: judge::max_tokens(n),
            parts: Default::default(),
        }
    }

    #[test]
    fn a_key_is_the_strict_tool_baseline() {
        let b = key_body("A-key", &request(3));
        assert_eq!(b["tools"][0]["input_schema"], judge::tool_schema(3));
        assert_eq!(b["tool_choice"]["name"], judge::TOOL_NAME);
        assert_eq!(b["max_tokens"], judge::max_tokens(3));
        assert_eq!(b["temperature"], 0);
        assert_eq!(b["messages"][0]["content"], "tool prompt");
    }

    #[test]
    fn the_fixed_schema_is_the_same_for_every_count() {
        assert_eq!(key_body("C", &request(1))["tools"][0]["input_schema"], key_body("C", &request(9))["tools"][0]["input_schema"]);
        assert!(key_body("C", &request(1)).get("temperature").is_none());
    }

    #[test]
    fn structured_arms_send_no_tool_and_the_json_prompt() {
        for arm in ["D", "E"] {
            let b = key_body(arm, &request(2));
            assert!(b.get("tools").is_none());
            assert_eq!(b["output_config"]["effort"], "low");
            assert_eq!(b["output_config"]["format"]["schema"], fixed_schema());
            assert_eq!(b["messages"][0]["content"], "json prompt");
        }
        for arm in ["D2", "E2"] {
            let b = key_body(arm, &request(2));
            assert_eq!(b["system"], STRUCTURED_SYSTEM);
            assert_eq!(b["messages"][0]["content"], "tool prompt");
            assert_eq!(b["output_config"]["format"]["schema"], fixed_schema());
        }
        let free = key_body("D-free", &request(2));
        assert!(free.get("tools").is_none() && free["output_config"].get("format").is_none());
        assert_eq!(free["messages"][0]["content"], "json prompt");
        assert!(!STRUCTURED_SYSTEM.contains(judge::TOOL_NAME) && !STRUCTURED_SYSTEM.contains("tool"));
        // D-free-nd is D-free with the instruction after the prompt, nothing else.
        let mut nd = key_body("D-free-nd", &request(2));
        assert_eq!(nd["messages"][0]["content"], format!("json prompt\n\n{NO_DELIBERATION}"));
        nd["messages"][0]["content"] = free["messages"][0]["content"].clone();
        assert_eq!(nd, free);
        // Only the sentence naming the tool differs from the judge's system.
        let tool_sentence = "Call the record_judgements tool exactly once, with one entry per piece of guidance.";
        let judge_rest = judge::SYSTEM.replace(tool_sentence, "");
        let ours_rest = STRUCTURED_SYSTEM.replace("Give exactly one judgement per piece of guidance, under its id.", "");
        assert_eq!(judge_rest, ours_rest);
    }
}
