// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The run's tables: per arm, per arm and lane, verdict agreement with arm
//! A, and the rebuild check (arm A's input tokens against the recorded
//! call's).
//!
//! A reply parses as the live engine would read it: a claude-code or
//! structured-output text with [`judge::parse_reply`], a tool input with
//! [`judge::parse_judgements`]. Latencies are client wall-clock. "First"
//! is the arm's first call of the run; every other call is warm. Percentiles
//! are nearest-rank. Cost prices cache reads and writes as input.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;
use ways_agent_core::judge;

use crate::select::{Request, THRESHOLD};

pub const ORDER: &[&str] = &["A", "A-key", "B-low", "B-med", "C", "D", "E", "D2", "E2", "D-free", "I1", "I2", "I3", "I4", "I5", "I6", "I7"];

/// Dollars per million input and output tokens.
fn price(arm: &str) -> (f64, f64) {
    match arm {
        "A" | "A-key" => (1.0, 5.0),
        "E" | "E2" => (2.0, 10.0),
        _ => (0.10, 0.50),
    }
}

/// One call's result, parsed.
pub struct Call {
    pub arm: String,
    pub id: String,
    lane: String,
    chunk: u64,
    seq: u64,
    ms: u64,
    input: u64,
    output: u64,
    stop: Option<String>,
    error: Option<String>,
    pub parsed: Result<Vec<f64>, String>,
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

pub fn load(dir: &Path, requests: &HashMap<String, Request>) -> Result<Vec<Call>> {
    let mut calls = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)?.flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".chunk")).collect();
    files.sort();
    for path in files {
        for line in std::fs::read_to_string(&path)?.lines().filter(|l| !l.trim().is_empty()) {
            let v: Value = serde_json::from_str(line)?;
            let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
            let id = s("id").unwrap_or_default();
            let Some(r) = requests.get(&id) else { continue };
            calls.push(Call {
                arm: s("arm").unwrap_or_default(),
                lane: r.lane.clone(),
                chunk: num(&v, "chunk"),
                seq: num(&v, "seq"),
                ms: num(&v, "ms"),
                input: num(&v, "input_tokens") + num(&v, "cache_read") + num(&v, "cache_write"),
                output: num(&v, "output_tokens"),
                stop: s("stop_reason"),
                error: s("error"),
                parsed: parse(&v, r.n),
                id,
            });
        }
    }
    Ok(calls)
}

/// The requests in `dir`, by scan id.
pub fn requests(dir: &Path) -> Result<HashMap<String, Request>> {
    Ok(std::fs::read_to_string(dir.join("requests.jsonl"))?
        .lines()
        .map(|l| serde_json::from_str::<Request>(l).map(|r| (r.id.clone(), r)))
        .collect::<Result<_, _>>()?)
}

/// Adds each candidate's pair of verdicts at [`THRESHOLD`] to `cells`:
/// both pass, `x` only, `y` only, both block.
fn tally(cells: &mut [usize; 4], x: &[f64], y: &[f64]) {
    for (a, b) in x.iter().zip(y) {
        cells[match (*a >= THRESHOLD, *b >= THRESHOLD) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        }] += 1;
    }
}

fn pct(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

fn share(k: usize, n: usize) -> String {
    if n == 0 {
        "–".into()
    } else {
        format!("{:.1}%", 100.0 * k as f64 / n as f64)
    }
}

/// The latency columns over `calls`: n, parse-ok, p50, p95, max, past deadline.
fn latency_row(calls: &[&Call], requests: &HashMap<String, Request>) -> String {
    let mut ms: Vec<u64> = calls.iter().map(|c| c.ms).collect();
    ms.sort_unstable();
    let ok = calls.iter().filter(|c| c.parsed.is_ok()).count();
    let late = calls.iter().filter(|c| c.ms > requests[&c.id].deadline_ms).count();
    format!("{} | {} | {} | {} | {} | {}", calls.len(), share(ok, calls.len()), pct(&ms, 0.5), pct(&ms, 0.95), ms.last().copied().unwrap_or(0), share(late, calls.len()))
}

pub fn run(dir: &Path) -> Result<()> {
    let requests = requests(dir)?;
    let calls = load(dir, &requests)?;
    let by_arm = |arm: &str| calls.iter().filter(|c| c.arm == arm).collect::<Vec<_>>();
    let first = |arm: &str| by_arm(arm).into_iter().min_by_key(|c| (c.chunk, c.seq));
    let a_of: HashMap<&str, &Call> = calls.iter().filter(|c| c.arm == "A").map(|c| (c.id.as_str(), c)).collect();
    let mut out = String::new();

    writeln!(out, "## Per arm ({} requests)\n", requests.len())?;
    writeln!(out, "| Arm | n | parse ok | p50 ms | p95 ms | max ms | past deadline | first-call ms | mean in | mean out | $/1000 calls | passes | vs A: both pass / A only / arm only / both block |")?;
    writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|---|---|")?;
    for arm in ORDER {
        let all = by_arm(arm);
        if all.is_empty() {
            continue;
        }
        let f = first(arm);
        let warm: Vec<&Call> = all.iter().copied().filter(|c| f.is_none_or(|f| !std::ptr::eq(*c, f))).collect();
        let n = all.len() as f64;
        let (mean_in, mean_out) = (all.iter().map(|c| c.input).sum::<u64>() as f64 / n, all.iter().map(|c| c.output).sum::<u64>() as f64 / n);
        let (pin, pout) = price(arm);
        let cost = (mean_in * pin + mean_out * pout) / 1e6 * 1000.0;
        let mut cells = [0usize; 4];
        for c in &all {
            let (Ok(p), Some(Ok(pa))) = (&c.parsed, a_of.get(c.id.as_str()).map(|a| &a.parsed)) else { continue };
            tally(&mut cells, pa, p);
        }
        writeln!(
            out,
            "| {arm} | {} | {} | {:.0} | {:.0} | ${cost:.3} | {} | {} / {} / {} / {} |",
            latency_row(&warm, &requests),
            f.map_or("–".into(), |f| f.ms.to_string()),
            mean_in,
            mean_out,
            all.iter().filter_map(|c| c.parsed.as_ref().ok()).flatten().filter(|p| **p >= THRESHOLD).count(),
            cells[0],
            cells[1],
            cells[2],
            cells[3]
        )?;
    }
    writeln!(out, "\nn, parse ok and the latency columns count warm calls (all but the arm's first). Mean tokens and cost count every call.\n")?;

    // Cold calls. A claude-code chunk is a fresh `claude -p` process. A
    // strict schema compiles on its first use: A-key's schema changes with
    // the candidate count, so each count has a first call of its own.
    writeln!(out, "## Cold calls\n")?;
    writeln!(out, "| Arm | first call of each chunk: median ms (n) | first call of each candidate count: median ms (n) | every other call: median ms |")?;
    writeln!(out, "|---|---|---|---|")?;
    for arm in ORDER {
        let all = by_arm(arm);
        if all.is_empty() {
            continue;
        }
        let mut chunk_first: BTreeMap<u64, &Call> = BTreeMap::new();
        let mut n_first: BTreeMap<usize, &Call> = BTreeMap::new();
        for c in &all {
            let e = chunk_first.entry(c.chunk).or_insert(c);
            if c.seq < e.seq {
                *e = c;
            }
            let n = requests[&c.id].n;
            let e = n_first.entry(n).or_insert(c);
            if (c.chunk, c.seq) < (e.chunk, e.seq) {
                *e = c;
            }
        }
        let median = |mut v: Vec<u64>| {
            v.sort_unstable();
            pct(&v, 0.5)
        };
        let cold: Vec<*const Call> = chunk_first.values().chain(n_first.values()).map(|c| *c as *const Call).collect();
        let rest: Vec<u64> = all.iter().filter(|c| !cold.contains(&(**c as *const Call))).map(|c| c.ms).collect();
        writeln!(
            out,
            "| {arm} | {} ({}) | {} ({}) | {} |",
            median(chunk_first.values().map(|c| c.ms).collect()),
            chunk_first.len(),
            median(n_first.values().map(|c| c.ms).collect()),
            n_first.len(),
            median(rest)
        )?;
    }
    writeln!(out)?;

    writeln!(out, "## Per arm and lane (warm calls)\n")?;
    writeln!(out, "| Arm | Lane | n | parse ok | p50 ms | p95 ms | max ms | past deadline |")?;
    writeln!(out, "|---|---|---|---|---|---|---|---|")?;
    for arm in ORDER {
        let f = first(arm);
        let mut lanes: BTreeMap<&str, Vec<&Call>> = BTreeMap::new();
        for c in by_arm(arm).into_iter().filter(|c| f.is_none_or(|f| !std::ptr::eq(*c, f))) {
            lanes.entry(c.lane.as_str()).or_default().push(c);
        }
        for (lane, list) in lanes {
            writeln!(out, "| {arm} | {lane} | {} |", latency_row(&list, &requests))?;
        }
    }

    writeln!(out, "\n## Failures\n")?;
    let mut fails: BTreeMap<(String, String), usize> = BTreeMap::new();
    for c in calls.iter().filter(|c| c.parsed.is_err()) {
        let why = c.parsed.as_ref().err().cloned().unwrap_or_default();
        let why: String = why.chars().take(140).collect();
        *fails.entry((c.arm.clone(), format!("{why} [stop {}]", c.stop.as_deref().unwrap_or("–")))).or_default() += 1;
    }
    for ((arm, why), k) in &fails {
        writeln!(out, "- {arm}: {k} × {why}")?;
    }
    let stops: BTreeMap<(String, String), usize> = calls.iter().filter(|c| c.error.is_none()).fold(BTreeMap::new(), |mut m, c| {
        *m.entry((c.arm.clone(), c.stop.clone().unwrap_or_else(|| "–".into()))).or_default() += 1;
        m
    });
    writeln!(out, "\nStop reasons (key arms report one): {}", stops.iter().map(|((a, s), k)| format!("{a} {s} {k}")).collect::<Vec<_>>().join(", "))?;

    writeln!(out, "\n## Pairwise agreement at {THRESHOLD}\n")?;
    writeln!(out, "| X | Y | both pass | X only | Y only | both block | agree |")?;
    writeln!(out, "|---|---|---|---|---|---|---|")?;
    let parsed: HashMap<(&str, &str), &Vec<f64>> = calls.iter().filter_map(|c| Some(((c.arm.as_str(), c.id.as_str()), c.parsed.as_ref().ok()?))).collect();
    for (x, y) in [("A", "D2"), ("A", "E2"), ("D", "D2"), ("E", "E2"), ("D2", "E2"), ("C", "D2"), ("A", "D-free"), ("D2", "D-free"), ("D", "D-free"), ("B-low", "D-free"), ("D2", "I1"), ("D2", "I2"), ("D2", "I3"), ("A", "I1"), ("A", "I2"), ("A", "I3"), ("I1", "I2"), ("I2", "I3"), ("D2", "I4"), ("I3", "I4"), ("A", "I4"), ("A", "I5"), ("D2", "I5"), ("I3", "I5"), ("I4", "I5"), ("A", "I6"), ("I5", "I6"), ("A", "I7"), ("I6", "I7")] {
        let mut cells = [0usize; 4];
        for id in requests.keys() {
            if let (Some(a), Some(b)) = (parsed.get(&(x, id.as_str())), parsed.get(&(y, id.as_str()))) {
                tally(&mut cells, a, b);
            }
        }
        let total: usize = cells.iter().sum();
        if total > 0 {
            writeln!(out, "| {x} | {y} | {} | {} | {} | {} | {} |", cells[0], cells[1], cells[2], cells[3], share(cells[0] + cells[3], total))?;
        }
    }

    writeln!(out, "\n## Rebuild check: arm A's input tokens against the recorded call's\n")?;
    let mut lanes: BTreeMap<&str, (usize, usize, Vec<i64>)> = BTreeMap::new();
    for (id, a) in &a_of {
        let r = &requests[*id];
        let e = lanes.entry(r.lane.as_str()).or_default();
        e.0 += 1;
        let d = a.input as i64 - r.recorded_input_tokens as i64;
        if d == 0 {
            e.1 += 1;
        }
        e.2.push(d);
    }
    writeln!(out, "| Lane | n | exact | deltas (A − recorded), sorted |")?;
    writeln!(out, "|---|---|---|---|")?;
    for (lane, (n, exact, mut d)) in lanes {
        d.sort_unstable();
        let shown: Vec<String> = d.iter().filter(|x| **x != 0).map(|x| x.to_string()).collect();
        writeln!(out, "| {lane} | {n} | {exact} | {} |", if shown.is_empty() { "–".into() } else { shown.join(" ") })?;
    }

    writeln!(out, "\n## Arm A against the recorded verdicts (repeat of the same request)\n")?;
    let mut cells = [0usize; 4];
    for (id, a) in &a_of {
        let Ok(p) = &a.parsed else { continue };
        tally(&mut cells, &requests[*id].recorded_p_yes, p);
    }
    writeln!(out, "both pass {} / recorded only {} / A only {} / both block {}", cells[0], cells[1], cells[2], cells[3])?;
    let recorded: Vec<u64> = {
        let mut v: Vec<u64> = requests.values().map(|r| r.recorded_judge_ms).collect();
        v.sort_unstable();
        v
    };
    writeln!(out, "Recorded live judge_ms over the sample (gate-side, job file to answer): p50 {} p95 {} max {}", pct(&recorded, 0.5), pct(&recorded, 0.95), recorded.last().unwrap_or(&0))?;

    print!("{out}");
    std::fs::write(dir.join("report.md"), out)?;
    Ok(())
}

/// Each candidate's P(yes) under `arms`, beside the live verdict.
pub fn verdicts(dir: &Path, arms: &str) -> Result<()> {
    let requests = requests(dir)?;
    let calls = load(dir, &requests)?;
    let arms: Vec<&str> = arms.split(',').collect();
    let got: HashMap<(&str, &str), &Result<Vec<f64>, String>> = calls.iter().map(|c| ((c.arm.as_str(), c.id.as_str()), &c.parsed)).collect();
    let mut ids: Vec<&Request> = requests.values().collect();
    ids.sort_by(|a, b| a.ts.cmp(&b.ts));
    println!("| scan | way | live | {} |", arms.join(" | "));
    println!("|---|---|---|{}", "---|".repeat(arms.len()));
    for r in ids {
        for (i, way) in r.ways.iter().enumerate() {
            let cell = |p: f64| format!("{p:.2} {}", if p >= THRESHOLD { "pass" } else { "block" });
            let cols: Vec<String> = arms
                .iter()
                .map(|a| match got.get(&(*a, r.id.as_str())) {
                    Some(Ok(p)) => cell(p[i]),
                    Some(Err(e)) => format!("error: {}", e.chars().take(40).collect::<String>()),
                    None => "–".into(),
                })
                .collect();
            println!("| {} | {way} | {} | {} |", r.id, cell(r.recorded_p_yes[i]), cols.join(" | "));
        }
    }
    Ok(())
}
