// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Variant I5's summaries: what each way tells a coding agent to do,
//! written by a model from the way's whole body (#1420).
//!
//! `summarize` collects every way the requests in its directories judge,
//! resolves each to the file the scan read (the project's `.claude/ways/`
//! first), and asks [`MODEL`] at effort `medium` for [`INSTRUCTION`] over
//! the body with its frontmatter removed. Each summary is one line of
//! `summaries.jsonl` in the first directory, keyed by the way file's path,
//! with the way id, the commit of the repository holding the file and the
//! call's usage. A file already summarized there is not sent again. Then
//! each request's `parts.summaries` is filled, in candidate order, in every
//! directory given.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::corpus;
use crate::request::Request;

pub const MODEL: &str = "claude-opus-5-5";

pub const INSTRUCTION: &str = "Write what this guidance tells a coding agent to do, for a reader deciding whether it \
applies to the agent's next step. Two sentences at most, about 250 characters. First sentence: what it tells the agent \
to do. Second sentence: when it applies, or what it does not cover, whichever separates it better from similar \
guidance. Plain words, no project names, no example lists, no quotes from the text.";

#[derive(Serialize, Deserialize)]
struct Summary {
    path: String,
    way: String,
    summary: String,
    /// The commit of the repository that holds the way file, `+dirty` when
    /// the file differs from it.
    commit: String,
    stop_reason: String,
    input_tokens: u64,
    output_tokens: u64,
}

fn requests(dir: &Path) -> Result<Vec<Request>> {
    std::fs::read_to_string(dir.join("requests.jsonl"))?.lines().map(|l| serde_json::from_str(l).context("a request line")).collect()
}

/// `git rev-parse --short HEAD` of the repository holding `file`, with
/// `+dirty` when the file has uncommitted changes.
fn commit_of(file: &Path) -> String {
    let dir = file.parent().unwrap_or(Path::new("."));
    let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(dir).args(args).output().ok().filter(|o| o.status.success());
    let head = git(&["rev-parse", "--short", "HEAD"]).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|| "none".into());
    let dirty = git(&["status", "--porcelain", "--", &file.to_string_lossy()]).is_some_and(|o| !o.stdout.is_empty());
    if dirty {
        format!("{head}+dirty")
    } else {
        head
    }
}

pub fn run(dirs: &[PathBuf]) -> Result<()> {
    let first = dirs.first().context("no directory")?;
    let out = first.join("summaries.jsonl");
    let mut done: HashMap<String, Summary> = HashMap::new();
    if out.exists() {
        for l in std::fs::read_to_string(&out)?.lines() {
            let s: Summary = serde_json::from_str(l)?;
            done.insert(s.path.clone(), s);
        }
    }
    // Every way file the requests judge, with an id it is judged under.
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for dir in dirs {
        for r in requests(dir)? {
            for w in &r.ways {
                let path = corpus::file(&r.project, w).with_context(|| format!("no way file for {w} in {}", r.project))?;
                files.entry(path.to_string_lossy().into_owned()).or_insert_with(|| w.clone());
            }
        }
    }
    let key = crate::arms::key()?;
    let http: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent("judge-bench")
        .build()
        .into();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&out)?;
    for (path, way) in &files {
        if done.contains_key(path) {
            continue;
        }
        let content = std::fs::read_to_string(path)?;
        let body = ways_core::frontmatter::split(&content).map_or(content.as_str(), |(_, b)| b).trim();
        let request = json!({
            "model": MODEL,
            "max_tokens": 8000,
            "output_config": {"effort": "medium"},
            "messages": [{"role": "user", "content": format!("{INSTRUCTION}\n\n<guidance>\n{body}\n</guidance>")}],
        });
        let mut resp = http
            .post(crate::arms::ANTHROPIC)
            .header("x-api-key", &key)
            .header("anthropic-version", crate::arms::ANTHROPIC_VERSION)
            .send_json(&request)
            .with_context(|| format!("summarizing {way}"))?;
        let status = resp.status().as_u16();
        let reply: Value = serde_json::from_str(&resp.body_mut().read_to_string()?).unwrap_or(Value::Null);
        if status != 200 {
            anyhow::bail!("summarizing {way}: provider_{status}: {}", reply.pointer("/error/message").and_then(Value::as_str).unwrap_or(""));
        }
        let text: String = reply["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let s = Summary {
            path: path.clone(),
            way: way.clone(),
            summary: text,
            commit: commit_of(Path::new(path)),
            stop_reason: reply["stop_reason"].as_str().unwrap_or("").to_string(),
            input_tokens: reply.pointer("/usage/input_tokens").and_then(Value::as_u64).unwrap_or(0),
            output_tokens: reply.pointer("/usage/output_tokens").and_then(Value::as_u64).unwrap_or(0),
        };
        writeln!(f, "{}", serde_json::to_string(&s)?)?;
        eprintln!("{way}: {} chars ({})", s.summary.chars().count(), s.stop_reason);
        done.insert(path.clone(), s);
    }
    // Fill each request's summaries, in candidate order.
    for dir in dirs {
        let mut lines = Vec::new();
        for mut r in requests(dir)? {
            r.parts.summaries = r
                .ways
                .iter()
                .map(|w| corpus::file(&r.project, w).and_then(|p| done.get(p.to_string_lossy().as_ref())).map(|s| s.summary.clone()).unwrap_or_default())
                .collect();
            lines.push(serde_json::to_string(&r)?);
        }
        // Written beside it and renamed over it, so a failed write leaves
        // the old requests whole.
        let tmp = dir.join("requests.jsonl.tmp");
        std::fs::write(&tmp, lines.join("\n") + "\n")?;
        std::fs::rename(&tmp, dir.join("requests.jsonl"))?;
    }
    let (input, output): (u64, u64) = done.values().fold((0, 0), |(i, o), s| (i + s.input_tokens, o + s.output_tokens));
    println!("{} summaries in {}; {input} input and {output} output tokens", done.len(), out.display());
    Ok(())
}
