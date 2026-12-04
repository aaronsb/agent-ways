// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A run directory's results, read back: the requests, and every result
//! line as a [`Call`]. A reply parses as the live engine would read it: a
//! claude-code or structured-output text with [`judge::parse_reply`], a
//! tool input with [`judge::parse_judgements`].

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::Value;
use ways_agent_core::cost::Usage;
use ways_agent_core::judge;

use crate::request::Request;

/// One call's result, parsed.
pub struct Call {
    pub arm: String,
    pub id: String,
    /// 1 for the first run; a `t<n>-` file prefix marks trial n.
    pub trial: u32,
    pub lane: String,
    /// The `run` process that sent a key-arm call; empty for a claude-code
    /// call and for a key-arm line written before it was recorded.
    pub run: String,
    pub chunk: u64,
    pub seq: u64,
    pub ms: u64,
    /// Input tokens, cached or not.
    pub input: u64,
    pub output: u64,
    /// The usage block as reported, for the cost.
    pub usage: Usage,
    pub stop: Option<String>,
    pub error: Option<String>,
    /// The type of the reply's first content block (key arms only).
    pub first_block: Option<String>,
    /// The reply's text or tool input, as the line holds it.
    pub answer: Option<String>,
    pub parsed: Result<Vec<f64>, String>,
}

#[cfg(test)]
impl Call {
    /// A call of `arm` on scan `id` in `trial`, with its parsed reply or a
    /// parse failure, for tests.
    pub fn sample(arm: &str, id: &str, trial: u32, parsed: Result<Vec<f64>, String>) -> Call {
        Call {
            arm: arm.into(),
            id: id.into(),
            trial,
            lane: "command".into(),
            run: String::new(),
            chunk: 0,
            seq: 0,
            ms: 0,
            input: 0,
            output: 0,
            usage: Usage::default(),
            stop: None,
            error: None,
            first_block: None,
            answer: None,
            parsed,
        }
    }
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(Value::as_u64).unwrap_or(0)
}

fn parse(v: &Value, n: usize) -> Result<Vec<f64>, String> {
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        return Err(e.to_string());
    }
    let answer = v.get("answer").and_then(Value::as_str).ok_or("no answer")?;
    match v.get("answer_kind").and_then(Value::as_str) {
        Some("tool_input") => {
            let input: Value = serde_json::from_str(answer).map_err(|e| e.to_string())?;
            judge::parse_judgements(&input, n).map_err(|e| format!("answer: {e}"))
        }
        _ => judge::parse_reply(answer, n).map_err(|e| e.reason()),
    }
}

/// Every result line in `dir` whose request is in `requests`. A file named
/// `t<n>-…` holds trial n, any other trial 1. The same arm, scan and trial
/// in two files is refused: arm-set file names differ, so `run --arms D2`
/// followed by a full run writes D2's trial 1 twice.
pub fn load(dir: &Path, requests: &HashMap<String, Request>) -> Result<Vec<Call>> {
    let mut calls = Vec::new();
    let mut seen: HashMap<(String, String, u32), String> = HashMap::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".chunk")).collect();
    files.sort();
    for path in files {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let trial = name.strip_prefix('t').and_then(|r| r.split_once('-')).and_then(|(n, _)| n.parse().ok()).unwrap_or(1);
        for line in std::fs::read_to_string(&path)?.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line)?;
            let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            let id = s("id").unwrap_or_default();
            let Some(r) = requests.get(&id) else { continue };
            let arm = s("arm").unwrap_or_default();
            if let Some(other) = seen.insert((arm.clone(), id.clone(), trial), name.clone()).filter(|o| *o != name) {
                anyhow::bail!("{arm} on {id}, trial {trial}, is in both {other} and {name}; delete one, or rename it with a t<n>- prefix to make it another trial");
            }
            calls.push(Call {
                arm,
                trial,
                lane: r.lane.clone(),
                run: s("run").unwrap_or_default(),
                chunk: num(&v, "chunk"),
                seq: num(&v, "seq"),
                ms: num(&v, "ms"),
                input: num(&v, "input_tokens") + num(&v, "cache_read") + num(&v, "cache_write"),
                output: num(&v, "output_tokens"),
                usage: Usage { input_tokens: num(&v, "input_tokens"), output_tokens: num(&v, "output_tokens"), cache_read_tokens: num(&v, "cache_read"), cache_write_tokens: num(&v, "cache_write"), provider_cost_usd: None },
                stop: s("stop_reason"),
                error: s("error"),
                first_block: v.pointer("/blocks/0").and_then(Value::as_str).map(str::to_string),
                answer: s("answer"),
                parsed: parse(&v, r.n),
                id,
            });
        }
    }
    Ok(calls)
}

/// The requests in `dir`, in file order.
pub fn request_list(dir: &Path) -> Result<Vec<Request>> {
    std::fs::read_to_string(dir.join("requests.jsonl"))?.lines().map(|l| serde_json::from_str(l).context("a request line")).collect()
}

/// Writes `requests` to `dir/requests.jsonl` beside the old file and
/// renames it over, so a failed write leaves the old requests whole.
pub fn write_requests(dir: &Path, requests: &[Request]) -> Result<()> {
    let mut text = String::new();
    for r in requests {
        text.push_str(&serde_json::to_string(r)?);
        text.push('\n');
    }
    let tmp = dir.join("requests.jsonl.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, dir.join("requests.jsonl"))?;
    Ok(())
}

/// The requests in `dir`, by scan id. A run selected before the requests
/// kept their candidates' channels and live mode has them filled from the
/// decision log once ([`crate::select::backfill`]) and written back, so a
/// later report does not scan the log again.
pub fn requests(dir: &Path) -> Result<HashMap<String, Request>> {
    let mut list = request_list(dir)?;
    let filled = crate::select::backfill(&mut list);
    if filled > 0 {
        write_requests(dir, &list)?;
        eprintln!("filled the channels and live mode of {filled} requests from the decision log, and wrote them to requests.jsonl");
    }
    let missing = list.iter().filter(|r| r.channels.len() != r.n).count();
    if missing > 0 {
        eprintln!("warning: {missing} requests have no candidate channels in requests.jsonl or the decision log; a reply of theirs that fails or comes late is left out of scoring");
    }
    Ok(list.into_iter().map(|r| (r.id.clone(), r)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir_with(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("judge-bench-load-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        dir
    }

    const D2: &str = r#"{"arm":"D2","id":"s","chunk":0,"seq":0,"ms":500,"answer":"{\"judgements\":[]}","answer_kind":"text"}"#;

    #[test]
    fn a_file_prefix_names_the_trial() {
        let reqs = HashMap::from([("s".to_string(), Request::sample(1))]);
        let dir = dir_with("prefix", &[("key-D2.chunk00.jsonl", D2), ("t2-key-D2.chunk00.jsonl", D2), ("t3-cc-A.chunk00.jsonl", "")]);
        let mut trials: Vec<u32> = load(&dir, &reqs).unwrap().iter().map(|c| c.trial).collect();
        trials.sort();
        assert_eq!(trials, vec![1, 2]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn written_requests_read_back_in_order_and_leave_no_temp_file() {
        let dir = dir_with("write", &[]);
        let list = vec![Request { id: "b".into(), live_mode: "shadow".into(), ..Request::sample(2) }, Request { id: "a".into(), ..Request::sample(1) }];
        write_requests(&dir, &list).unwrap();
        let back = request_list(&dir).unwrap();
        assert_eq!(back.iter().map(|r| (r.id.as_str(), r.live_mode.as_str(), r.channels.len())).collect::<Vec<_>>(), vec![("b", "shadow", 2), ("a", "enforce", 1)]);
        assert!(!dir.join("requests.jsonl.tmp").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_same_trial_in_two_files_is_refused() {
        let reqs = HashMap::from([("s".to_string(), Request::sample(1))]);
        let dir = dir_with("dup", &[("key-D2.chunk00.jsonl", D2), ("key-A-key-D2.chunk00.jsonl", D2), ("x", "")]);
        let err = load(&dir, &reqs).err().expect("a duplicate trial loads").to_string();
        assert!(err.contains("key-D2.chunk00.jsonl") && err.contains("key-A-key-D2.chunk00.jsonl"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
