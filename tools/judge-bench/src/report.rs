// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The run's tables: per arm, per arm and lane, verdict agreement with arm
//! A, and the rebuild check (the rebuilt request's input tokens against the
//! recorded call's).
//!
//! A reply parses as the live engine would read it: a claude-code or
//! structured-output text with [`judge::parse_reply`], a tool input with
//! [`judge::parse_judgements`]. Latencies are client wall-clock. "First"
//! is the arm's first call of the run. A warm call is any but the first of
//! its process for that arm ([`score::warm`]). Percentiles are
//! nearest-rank. Cost prices cache reads and writes as input.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use serde_json::Value;
use ways_agent_core::judge;

use crate::score::{self, majority, passes, pct, share, tally, trials, Trials};
use crate::select::{Request, THRESHOLD};

pub const ORDER: &[&str] = &["A", "A-key", "B-low", "B-low-nd", "B-med", "C", "D", "E", "D2", "E2", "D-free", "D-free-nd", "I1", "I2", "I3", "I4", "I5", "I6", "I7"];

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
    /// 1 for the first run; a `t<n>-` file prefix marks trial n.
    pub trial: u32,
    lane: String,
    /// The `run` process that sent a key-arm call; empty for a claude-code
    /// call and for a key-arm line written before it was recorded.
    pub run: String,
    pub chunk: u64,
    pub seq: u64,
    pub ms: u64,
    input: u64,
    output: u64,
    stop: Option<String>,
    error: Option<String>,
    /// The type of the reply's first content block (key arms only).
    first_block: Option<String>,
    /// The reply's text or tool input, as the line holds it.
    answer: Option<String>,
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

/// The arms the repeat trials ran (#1420).
pub const TRIAL_ARMS: &[&str] = &["A", "B-low", "B-low-nd", "D-free", "D-free-nd", "D2", "I3", "I5", "I6", "I7"];

/// The trials section: per arm, the flip rate, mean and majority passes,
/// and how many candidates pass in 0..n trials (all, and the live passes);
/// then each pair of arms compared on majority verdicts.
fn trials_section(out: &mut String, requests: &HashMap<String, Request>, t: &Trials) -> Result<()> {
    let mut ids: Vec<&String> = requests.keys().collect();
    ids.sort();
    let mut flip: HashMap<&str, f64> = HashMap::new();
    writeln!(out, "\n## Repeat trials (verdicts at {THRESHOLD})\n")?;
    writeln!(out, "| Arm | trials | candidates | flip rate | mean passes | majority passes | passing in 0 / 1 / 2 / 3 trials | live passes: passing in 0 / 1 / 2 / 3 trials |")?;
    writeln!(out, "|---|---|---|---|---|---|---|---|")?;
    for arm in TRIAL_ARMS {
        let (mut cands, mut flips, mut maj) = (0usize, 0usize, 0usize);
        let mut sum_pass = 0usize;
        let mut ntrials = 0usize;
        let (mut hist, mut live) = ([0usize; 4], [0usize; 4]);
        for id in &ids {
            let Some(list) = t.get(&(arm.to_string(), (*id).clone())) else { continue };
            ntrials = ntrials.max(list.len());
            for (i, live_p) in requests[*id].recorded_p_yes.iter().enumerate() {
                let (k, n) = passes(list, i);
                cands += 1;
                sum_pass += k;
                flips += usize::from(k != 0 && k != n);
                maj += usize::from(majority(list, i));
                hist[k.min(3)] += 1;
                if *live_p >= THRESHOLD {
                    live[k.min(3)] += 1;
                }
            }
        }
        if cands == 0 {
            continue;
        }
        let rate = flips as f64 / cands as f64;
        flip.insert(arm, rate);
        let h = |a: [usize; 4]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" / ");
        writeln!(
            out,
            "| {arm} | {ntrials} | {cands} | {:.1}% | {:.1} | {maj} | {} | {} |",
            100.0 * rate,
            sum_pass as f64 / ntrials.max(1) as f64,
            h(hist),
            h(live)
        )?;
    }
    writeln!(out, "\nFlip rate: the share of candidates whose verdict is not the same in every trial. A pair's majority verdicts differ beyond noise when their disagreement exceeds the two arms' flip rates added together.\n")?;
    writeln!(out, "| X | Y | majority disagree | X only / Y only | flip X + flip Y | beyond noise |")?;
    writeln!(out, "|---|---|---|---|---|---|")?;
    for (a, x) in TRIAL_ARMS.iter().enumerate() {
        for y in &TRIAL_ARMS[a + 1..] {
            let (mut n, mut xo, mut yo) = (0usize, 0usize, 0usize);
            for id in &ids {
                let (Some(lx), Some(ly)) = (t.get(&(x.to_string(), (*id).clone())), t.get(&(y.to_string(), (*id).clone()))) else { continue };
                for i in 0..requests[*id].n {
                    n += 1;
                    match (majority(lx, i), majority(ly, i)) {
                        (true, false) => xo += 1,
                        (false, true) => yo += 1,
                        _ => {}
                    }
                }
            }
            if n == 0 {
                continue;
            }
            let d = (xo + yo) as f64 / n as f64;
            let noise = flip.get(x).copied().unwrap_or(0.0) + flip.get(y).copied().unwrap_or(0.0);
            writeln!(out, "| {x} | {y} | {:.1}% | {xo} / {yo} | {:.1}% | {} |", 100.0 * d, 100.0 * noise, if d > noise { "yes" } else { "no" })?;
        }
    }
    Ok(())
}

/// The requests in `dir`, by scan id, with their candidates' channels
/// filled from the decision log where the run predates them.
pub fn requests(dir: &Path) -> Result<HashMap<String, Request>> {
    let mut requests: HashMap<String, Request> = std::fs::read_to_string(dir.join("requests.jsonl"))?
        .lines()
        .map(|l| serde_json::from_str::<Request>(l).map(|r| (r.id.clone(), r)))
        .collect::<Result<_, _>>()?;
    let missing = crate::select::backfill_channels(&mut requests);
    if missing > 0 {
        eprintln!("warning: {missing} requests have no candidate channels in requests.jsonl or the decision log; a reply of theirs that fails to parse is left out of scoring");
    }
    Ok(requests)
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
    // Every section but the trials reads trial 1 alone.
    let (calls, later): (Vec<Call>, Vec<Call>) = load(dir, &requests)?.into_iter().partition(|c| c.trial == 1);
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
        let warm = score::warm(&all);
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
    writeln!(out, "\nn, parse ok and the latency columns count warm calls: a claude-code arm's calls after its first in each chunk, since each chunk is a new `claude -p` process, and a key arm's after its first in each `run` process. Mean tokens and cost count every call.\n")?;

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
        let mut lanes: BTreeMap<&str, Vec<&Call>> = BTreeMap::new();
        for c in score::warm(&by_arm(arm)) {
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
    for (x, y) in [("A", "D2"), ("A", "E2"), ("D", "D2"), ("E", "E2"), ("D2", "E2"), ("C", "D2"), ("A", "D-free"), ("D2", "D-free"), ("D", "D-free"), ("B-low", "D-free"), ("B-low", "B-low-nd"), ("D-free", "D-free-nd"), ("B-low-nd", "D-free-nd"), ("D2", "I1"), ("D2", "I2"), ("D2", "I3"), ("A", "I1"), ("A", "I2"), ("A", "I3"), ("I1", "I2"), ("I2", "I3"), ("D2", "I4"), ("I3", "I4"), ("A", "I4"), ("A", "I5"), ("D2", "I5"), ("I3", "I5"), ("I4", "I5"), ("A", "I6"), ("I5", "I6"), ("A", "I7"), ("I6", "I7")] {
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

    trials_section(&mut out, &requests, &trials(calls.iter().chain(&later), &requests))?;

    rebuild_section(&mut out, &requests, &a_of)?;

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

/// The rebuild check: per lane and matched shape, the rebuilt request's
/// token count against the live call's. `select` stores the count of the
/// shape it matched. A run selected before the shape was stored has no
/// count, and arm A's input tokens stand in for it, which checks only the
/// claude-code engine on Haiku 4.5.
fn rebuild_section(out: &mut String, requests: &HashMap<String, Request>, a_of: &HashMap<&str, &Call>) -> Result<()> {
    writeln!(out, "\n## Rebuild check: the rebuilt request's input tokens against the recorded call's\n")?;
    let mut rows: BTreeMap<(&str, &str), (usize, usize, Vec<i64>)> = BTreeMap::new();
    for r in requests.values() {
        let (shape, tokens) = match r.rebuilt_input_tokens {
            Some(t) => (r.live_shape.as_str(), Some(t)),
            None => ("arm A (not stored)", a_of.get(r.id.as_str()).map(|a| a.input)),
        };
        let Some(tokens) = tokens else { continue };
        let e = rows.entry((r.lane.as_str(), shape)).or_default();
        e.0 += 1;
        let d = tokens as i64 - r.recorded_input_tokens as i64;
        e.1 += usize::from(d == 0);
        e.2.push(d);
    }
    writeln!(out, "| Lane | shape | n | exact | deltas (rebuilt − recorded), sorted |")?;
    writeln!(out, "|---|---|---|---|---|")?;
    for ((lane, shape), (n, exact, mut d)) in rows {
        d.sort_unstable();
        let shown: Vec<String> = d.iter().filter(|x| **x != 0).map(|x| x.to_string()).collect();
        writeln!(out, "| {lane} | {shape} | {n} | {exact} | {} |", if shown.is_empty() { "–".into() } else { shown.join(" ") })?;
    }
    Ok(())
}

/// Each candidate's verdict under `arms`, beside the live one: with one
/// trial its P(yes), with several the majority and how many trials passed.
pub fn verdicts(dir: &Path, arms: &str) -> Result<()> {
    let requests = requests(dir)?;
    let all = load(dir, &requests)?;
    let t = trials(&all, &requests);
    let arms: Vec<&str> = arms.split(',').collect();
    let mut ids: Vec<&Request> = requests.values().collect();
    ids.sort_by(|a, b| a.ts.cmp(&b.ts));
    println!("| scan | way | live | {} |", arms.join(" | "));
    println!("|---|---|---|{}", "---|".repeat(arms.len()));
    for r in ids {
        for (i, way) in r.ways.iter().enumerate() {
            let verdict = |pass: bool| if pass { "pass" } else { "block" };
            let cols: Vec<String> = arms
                .iter()
                .map(|a| match t.get(&(a.to_string(), r.id.clone())) {
                    Some(list) if list.len() == 1 && list[0].fallback => format!("fallback {}", verdict(list[0].p[i] >= THRESHOLD)),
                    Some(list) if list.len() == 1 => format!("{:.2} {}", list[0].p[i], verdict(list[0].p[i] >= THRESHOLD)),
                    Some(list) => {
                        let (k, n) = passes(list, i);
                        format!("{} {k}/{n}", verdict(majority(list, i)))
                    }
                    None => "–".into(),
                })
                .collect();
            let live = r.recorded_p_yes[i];
            println!("| {} | {way} | {live:.2} {} | {} |", r.id, verdict(live >= THRESHOLD), cols.join(" | "));
        }
    }
    Ok(())
}

/// Output tokens of a bare JSON answer judging `n` candidates on Haiku 5.5:
/// every reply in this run without a thinking block counts 11 + 23n.
fn bare_answer_tokens(n: usize) -> u64 {
    11 + 23 * n as u64
}

/// How far past [`bare_answer_tokens`] a reply goes before it counts as one
/// that thought. A thinking reply in this run goes past by 100 or more.
pub const THOUGHT_MARGIN: u64 = 40;

/// The reply shapes of `arms`, per trial and over all trials: whether the
/// model thought first, whether the text was fenced or opened with
/// something other than `{`, and latency and output tokens over warm calls.
///
/// "Thinking block" reads the key arms' first content block. The
/// claude-code engine returns the text alone, so "thought (tokens)" infers
/// it for every arm from output tokens past [`bare_answer_tokens`] by more
/// than [`THOUGHT_MARGIN`]; the key arms show both, so the inference can be
/// checked. Warm calls are as [`score::warm`] has them.
pub fn shape(dir: &Path, arms: &str) -> Result<()> {
    let requests = requests(dir)?;
    let all = load(dir, &requests)?;
    println!("| Arm | trial | n warm | thinking block | thought (tokens) | parse ok | fenced | not opening with {{ | p50 ms | p95 ms | max ms | past deadline | mean out |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for arm in arms.split(',') {
        let mine: Vec<&Call> = all.iter().filter(|c| c.arm == arm).collect();
        let mut trials: Vec<u32> = mine.iter().map(|c| c.trial).collect();
        trials.sort_unstable();
        trials.dedup();
        let warm_of = |t: u32| -> Vec<&Call> { score::warm(&mine.iter().copied().filter(|c| c.trial == t).collect::<Vec<_>>()) };
        let mut rows: Vec<(String, Vec<&Call>)> = trials.iter().map(|t| (t.to_string(), warm_of(*t))).collect();
        if trials.len() > 1 {
            rows.push(("all".into(), trials.iter().flat_map(|t| warm_of(*t)).collect()));
        }
        for (label, calls) in rows {
            let n = calls.len();
            let answered: Vec<&Call> = calls.iter().copied().filter(|c| c.error.is_none()).collect();
            let blocks = answered.iter().filter(|c| c.first_block.is_some()).count();
            let thinking = answered.iter().filter(|c| c.first_block.as_deref() == Some("thinking")).count();
            let thought = answered.iter().filter(|c| c.output > bare_answer_tokens(requests[&c.id].n) + THOUGHT_MARGIN).count();
            let text = |c: &&Call| c.answer.as_deref().unwrap_or("").trim().to_string();
            let fenced = answered.iter().filter(|c| text(c).contains("```")).count();
            let open = answered.iter().filter(|c| !text(c).starts_with('{')).count();
            let mut ms: Vec<u64> = calls.iter().map(|c| c.ms).collect();
            ms.sort_unstable();
            let late = calls.iter().filter(|c| c.ms > requests[&c.id].deadline_ms).count();
            let ok = calls.iter().filter(|c| c.parsed.is_ok()).count();
            let out = answered.iter().map(|c| c.output).sum::<u64>() as f64 / answered.len().max(1) as f64;
            println!(
                "| {arm} | {label} | {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {out:.0} |",
                if blocks == 0 { "–".into() } else { share(thinking, blocks) },
                share(thought, answered.len()),
                share(ok, n),
                share(fenced, answered.len()),
                share(open, answered.len()),
                pct(&ms, 0.5),
                pct(&ms, 0.95),
                ms.last().copied().unwrap_or(0),
                share(late, n)
            );
        }
    }
    Ok(())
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
    fn the_same_trial_in_two_files_is_refused() {
        let reqs = HashMap::from([("s".to_string(), Request::sample(1))]);
        let dir = dir_with("dup", &[("key-D2.chunk00.jsonl", D2), ("key-A-key-D2.chunk00.jsonl", D2), ("x", "")]);
        let err = load(&dir, &reqs).err().expect("a duplicate trial loads").to_string();
        assert!(err.contains("key-D2.chunk00.jsonl") && err.contains("key-A-key-D2.chunk00.jsonl"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
