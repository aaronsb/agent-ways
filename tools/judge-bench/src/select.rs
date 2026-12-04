// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The sample, and each request rebuilt.
//!
//! ## Selection rule
//!
//! 1. Scans in the decision log stamped in `[FROM, TO)`, the days after the
//!    v1.59.0 release whose prompt builder this crate links, with
//!    `judge.status` `judged` on the lanes and hook events in [`QUOTA`]. The
//!    prompt lane's PostToolUse scans (queued prompts) are left out.
//! 2. Each scan's judged candidates are its outcomes that carry a `p_yes`,
//!    in rank order. A scan whose `judge_call` event cannot be found (same
//!    session, agent and lane, same engine and model as the scan's
//!    `judge` block, same candidate count, within 3 s) is left out: that
//!    event's input tokens are the check on the rebuild.
//! 3. Strata: lane × outcome, `pass` when any candidate's recorded p_yes is
//!    at or over 0.3, else `blocked`. Each lane's quota is split in half.
//! 4. Within a stratum, scans in ascending FNV-1a-64 of `scan_id`; the
//!    first that rebuild are taken. A stratum short of its half passes the
//!    rest to the other half of its lane. Every scan tried and not taken is
//!    listed in `skipped.tsv` with the reason. `strata.tsv` gives each
//!    stratum's pool (its scans in the window) and how many were taken;
//!    `score` weights a request by pool over taken, so its rates estimate
//!    the window's traffic rather than the quotas.
//! 5. A rebuild counts as one only when the request the live engine sent,
//!    rebuilt and counted on the recorded model, has exactly the input
//!    tokens the live call reported. The claude-code engine has one shape;
//!    the key engine has two, structured output and the forced tool, and
//!    the one that matches is kept with the request ([`crate::arms::match_shape`]).
//!    `select` prints the skips by reason.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ways_agent_core::judge::{self, Turn};

use crate::rebuild::{self, Line};
use crate::{corpus, effect, time};

pub const FROM: &str = "2026-11-28T00:00:00Z";
pub const TO: &str = "2026-12-01T00:00:00Z";
pub const THRESHOLD: f64 = 0.3;

/// Requests per lane, with the hook event the lane's scans carry.
pub const QUOTA: &[(&str, &str, usize)] = &[
    ("command", "PreToolUse", 36),
    ("file", "PreToolUse", 18),
    ("prompt", "UserPromptSubmit", 16),
    ("state", "UserPromptSubmit", 14),
    ("post_tool", "PostToolUse", 12),
    ("tool", "PreToolUse", 12),
    ("task", "PreToolUse", 12),
];

/// One rebuilt request: what every arm sends, and what the live gate
/// recorded for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub lane: String,
    pub stratum: String,
    pub ts: String,
    pub session: String,
    pub agent: String,
    /// The engine, provider and model the live call ran on, from the
    /// decision record and its `judge_call` event.
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    /// The live request's shape that the rebuild matched (`claude-code`,
    /// `structured` or `forced-tool`), and its token count, which equals
    /// `recorded_input_tokens`. Empty in a run selected before the shape
    /// was recorded, when only the claude-code text on Haiku 4.5 was counted.
    #[serde(default)]
    pub live_shape: String,
    #[serde(default)]
    pub rebuilt_input_tokens: Option<u64>,
    /// The project the scan ran in, whose `.claude/ways/` comes first.
    #[serde(default)]
    pub project: String,
    pub ways: Vec<String>,
    /// Each candidate's channel in the decision record, which tells the
    /// gate's fallback verdict ([`crate::score::fallback_pass`]). Empty in a
    /// run selected before it was kept; [`backfill_channels`] fills it.
    #[serde(default)]
    pub channels: Vec<String>,
    pub n: usize,
    /// The lane's deadline: the profile's `timeout_ms` on the prompt and
    /// state lanes, `tool_timeout_ms` on the others.
    pub deadline_ms: u64,
    pub recorded_p_yes: Vec<f64>,
    pub recorded_judge_ms: u64,
    pub recorded_input_tokens: u64,
    pub recorded_output_tokens: u64,
    pub system: String,
    /// The key engine's user message ([`judge::render_prompt`]).
    pub prompt: String,
    /// The claude-code engine's ([`judge::render_json_prompt`]).
    pub json_prompt: String,
    pub max_tokens: usize,
    /// What the input variants (I1–I3) read beyond the live turns.
    #[serde(default)]
    pub parts: Parts,
}

#[cfg(test)]
impl Request {
    /// A key-engine request on Haiku 5.5 judging `n` candidates, for tests.
    pub fn sample(n: usize) -> Request {
        Request {
            id: "s".into(),
            lane: "command".into(),
            stratum: "pass".into(),
            ts: String::new(),
            session: String::new(),
            agent: "main".into(),
            engine: "anthropic".into(),
            provider: "anthropic".into(),
            model: "claude-haiku-5-5".into(),
            live_shape: String::new(),
            rebuilt_input_tokens: None,
            project: String::new(),
            ways: (1..=n).map(|i| format!("w/{i}")).collect(),
            channels: vec!["semantic:embedding:en".into(); n],
            n,
            deadline_ms: 3000,
            recorded_p_yes: vec![0.5; n],
            recorded_judge_ms: 0,
            recorded_input_tokens: 0,
            recorded_output_tokens: 0,
            system: judge::SYSTEM.into(),
            prompt: "tool prompt".into(),
            json_prompt: "json prompt".into(),
            max_tokens: judge::max_tokens(n),
            parts: Parts::default(),
        }
    }
}

/// The pieces of a request the input variants rearrange, from the same
/// transcript cut as the live turns. None of it was in the live request
/// beyond what the turns already hold.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Parts {
    /// Human turns, newest first, up to two: on a tool lane the agent's
    /// requests (a subagent's brief when it had none), on the prompt and
    /// state lanes the prompt as the lane read it, then the turn before.
    pub requests: Vec<String>,
    /// A tool lane's call as the live turns carry it.
    pub call: Option<String>,
    /// Variant I2's effect line for the call.
    pub effect: Option<String>,
    /// The prompt and state lanes: the assistant's reply before the prompt.
    pub reply: Option<String>,
    /// Variant I4's digest of each candidate's way, in candidate order
    /// ([`corpus::digest`]).
    #[serde(default)]
    pub digests: Vec<String>,
    /// Variant I6: what a post-tool call did, from its input: the path and
    /// whether it was created or edited, the start of what was written, or
    /// the call's main argument.
    #[serde(default)]
    pub detail: Option<String>,
    /// The call's command, path and tool, and a Write's line count, which
    /// the trigger reasons name.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub written_lines: Option<usize>,
    /// Variant I7: why each candidate was proposed, for a deterministic
    /// trigger, in candidate order; empty for a semantic or keyword match.
    #[serde(default)]
    pub reasons: Vec<String>,
    /// Variant I5's model-written summary of each candidate's way, in
    /// candidate order, filled by `summarize` ([`crate::summarize`]).
    #[serde(default)]
    pub summaries: Vec<String>,
}

/// A judged scan from the decision log.
struct Scan {
    id: String,
    ts: String,
    secs: i64,
    session: String,
    agent: String,
    project: String,
    lane: String,
    ways: Vec<String>,
    p_yes: Vec<f64>,
    /// Each judged candidate's channel and whether it carries a matcher
    /// score, which tell its trigger apart ([`crate::triggers`]).
    channels: Vec<(String, bool)>,
    command: Option<String>,
    judge_ms: u64,
    /// The engine and model of the scan's `judge` block.
    engine: String,
    model: String,
}

impl Scan {
    fn of(v: &Value) -> Option<Scan> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let mut judged: Vec<(u64, String, f64, (String, bool))> = v
            .get("outcomes")?
            .as_array()?
            .iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let p = o.get("p_yes")?.as_f64()?;
                let rank = o.get("rank").and_then(Value::as_u64).unwrap_or(1000 + i as u64);
                let channel = (o.get("channel").and_then(Value::as_str).unwrap_or_default().to_string(), o.get("p").is_some());
                Some((rank, o.get("way")?.as_str()?.to_string(), p, channel))
            })
            .collect();
        judged.sort_by_key(|(rank, _, _, _)| *rank);
        let ts = s("ts")?;
        Some(Scan {
            id: s("scan_id")?,
            secs: time::secs(&ts)?,
            ts,
            session: s("session")?,
            agent: s("agent").unwrap_or_else(|| "main".into()),
            project: s("project")?,
            lane: s("surface")?,
            ways: judged.iter().map(|(_, w, _, _)| w.clone()).collect(),
            p_yes: judged.iter().map(|(_, _, p, _)| *p).collect(),
            channels: judged.iter().map(|(_, _, _, c)| c.clone()).collect(),
            command: v.pointer("/outcomes/0/command").and_then(Value::as_str).map(str::to_string),
            judge_ms: v.pointer("/judge/judge_ms").and_then(Value::as_u64).unwrap_or(0),
            engine: v.pointer("/judge/engine")?.as_str()?.to_string(),
            model: v.pointer("/judge/model")?.as_str()?.to_string(),
        })
    }

    fn stratum(&self) -> &'static str {
        if self.p_yes.iter().any(|p| *p >= THRESHOLD) {
            "pass"
        } else {
            "blocked"
        }
    }
}

/// A `judge_call` event: when, on which engine, provider and model, how
/// many candidates, the tokens it reported.
struct Call {
    secs: i64,
    engine: String,
    provider: String,
    model: String,
    n: usize,
    input: u64,
    output: u64,
}

pub fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Fills the channels of requests selected before they were kept, from
/// the decision log and its archives, by scan id. Returns how many
/// requests still have none.
pub fn backfill_channels(requests: &mut HashMap<String, Request>) -> usize {
    let missing = |r: &Request| r.channels.len() != r.n;
    if requests.values().any(missing) {
        for path in ways_core::paths::decisions_log_sources() {
            let Some(text) = ways_core::event_archive::read_source(&path) else { continue };
            for v in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                let Some(r) = v.get("scan_id").and_then(Value::as_str).and_then(|id| requests.get_mut(id)) else { continue };
                if let Some(scan) = Scan::of(&v).filter(|s| s.ways == r.ways) {
                    r.channels = scan.channels.into_iter().map(|(c, _)| c).collect();
                }
            }
        }
    }
    requests.values().filter(|r| missing(r)).count()
}

fn jsonl(path: &Path, mut each: impl FnMut(Value)) -> Result<()> {
    let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    for line in std::io::BufReader::new(f).lines() {
        if let Ok(v) = serde_json::from_str::<Value>(&line?) {
            each(v);
        }
    }
    Ok(())
}

/// The sample by the rule above, or with `ids` the scans a file lists, one
/// id per line, from any time, rebuilt and checked the same way.
pub fn run(out: &Path, ids: Option<&Path>) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let wanted: Option<Vec<String>> = match ids {
        Some(p) => Some(std::fs::read_to_string(p)?.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect()),
        None => None,
    };
    let (from, to) = (time::secs(FROM).unwrap(), time::secs(TO).unwrap());
    let in_window = |v: &Value| wanted.is_some() || v.get("ts").and_then(Value::as_str).and_then(time::secs).is_some_and(|s| (from..to).contains(&s));

    // The judge_call events, by session, agent and lane.
    let mut calls: HashMap<(String, String, String), Vec<Call>> = HashMap::new();
    jsonl(&ways_core::paths::events_log(), |v| {
        if v.get("event").and_then(Value::as_str) != Some("judge_call") || v.get("outcome").and_then(Value::as_str) != Some("judged") || !in_window(&v) {
            return;
        }
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let num = |k: &str| s(k).parse::<u64>().ok();
        let (Some(secs), Some(n), Some(input), Some(output)) = (time::secs(&s("ts")), num("candidates"), num("input_tokens"), num("output_tokens")) else {
            return;
        };
        let agent = Some(s("agent_id")).filter(|a| !a.is_empty()).unwrap_or_else(|| "main".into());
        calls.entry((s("session"), agent, s("lane"))).or_default().push(Call { secs, engine: s("engine"), provider: s("provider"), model: s("model"), n: n as usize, input, output });
    })?;

    // The judged scans, by stratum.
    let mut strata: HashMap<(String, &'static str), Vec<Scan>> = HashMap::new();
    jsonl(&ways_core::paths::decisions_log(), |v| {
        if v.get("kind").and_then(Value::as_str) != Some("scan") || v.pointer("/judge/status").and_then(Value::as_str) != Some("judged") || !in_window(&v) {
            return;
        }
        let (Some(lane), Some(event)) = (v.get("surface").and_then(Value::as_str), v.get("hook_event").and_then(Value::as_str)) else { return };
        if !QUOTA.iter().any(|(l, e, _)| *l == lane && *e == event) {
            return;
        }
        if wanted.as_ref().is_some_and(|w| !w.iter().any(|id| Some(id.as_str()) == v.get("scan_id").and_then(Value::as_str))) {
            return;
        }
        if let Some(scan) = Scan::of(&v).filter(|s| !s.ways.is_empty()) {
            strata.entry((scan.lane.clone(), scan.stratum())).or_default().push(scan);
        }
    })?;
    for list in strata.values_mut() {
        list.sort_by_key(|s| fnv1a(&s.id));
    }

    let profiles = ways_agent_core::continuance::layer_profiles(&ways_agent_core::profile::user_layer_path()).map_err(anyhow::Error::msg)?;

    let mut requests = Vec::new();
    let mut skipped = String::from("scan_id\tlane\tstratum\treason\n");
    let mut transcripts: HashMap<std::path::PathBuf, Vec<Line>> = HashMap::new();
    let counter = crate::arms::Counter::new()?;
    let check = |mut r: Request| {
        let (shape, tokens) = crate::arms::match_shape(&r, |body| counter.count(body))?;
        r.live_shape = shape;
        r.rebuilt_input_tokens = Some(tokens);
        Ok(r)
    };
    if let Some(wanted) = &wanted {
        let mut scans: Vec<Scan> = strata.into_values().flatten().collect();
        scans.sort_by_key(|s| wanted.iter().position(|id| *id == s.id));
        for id in wanted.iter().filter(|id| !scans.iter().any(|s| s.id == **id)) {
            skipped.push_str(&format!("{id}\t-\t-\tnot a judged scan in the decision log\n"));
        }
        for scan in scans {
            match build(&scan, &calls, &profiles, &mut transcripts).and_then(check) {
                Ok(r) => requests.push(r),
                Err(why) => skipped.push_str(&format!("{}\t{}\t{}\t{why}\n", scan.id, scan.lane, scan.stratum())),
            }
        }
        return write(out, &requests, &skipped, None);
    }
    let mut strata_tsv = String::from("lane\tstratum\tpool\ttaken\n");
    for (lane, _, quota) in QUOTA {
        let mut want = quota / 2;
        for stratum in ["pass", "blocked"] {
            let mut taken = 0;
            let pool = strata.remove(&(lane.to_string(), stratum)).unwrap_or_default();
            let size = pool.len();
            for scan in pool {
                if taken == want {
                    break;
                }
                match build(&scan, &calls, &profiles, &mut transcripts).and_then(check) {
                    Ok(r) => {
                        requests.push(r);
                        taken += 1;
                    }
                    Err(why) => skipped.push_str(&format!("{}\t{lane}\t{stratum}\t{why}\n", scan.id)),
                }
            }
            strata_tsv.push_str(&format!("{lane}\t{stratum}\t{size}\t{taken}\n"));
            // A short first half passes its remainder to the second.
            want = quota - taken;
        }
        transcripts.clear();
    }
    write(out, &requests, &skipped, Some(&strata_tsv))
}

/// The skips in `skipped.tsv` by reason, the text before the first `:`.
fn skip_counts(skipped: &str) -> Vec<(String, usize)> {
    let mut by: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for line in skipped.lines().skip(1) {
        let reason = line.splitn(4, '\t').nth(3).unwrap_or("");
        *by.entry(reason.split(':').next().unwrap_or(reason).to_string()).or_default() += 1;
    }
    let mut v: Vec<(String, usize)> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

fn write(out: &Path, requests: &[Request], skipped: &str, strata: Option<&str>) -> Result<()> {
    if let Some(strata) = strata {
        std::fs::write(out.join("strata.tsv"), strata)?;
    }
    let mut f = std::fs::File::create(out.join("requests.jsonl"))?;
    let mut sel = String::from("scan_id\tlane\tstratum\tn\tts\tfnv1a\n");
    for r in requests {
        writeln!(f, "{}", serde_json::to_string(r)?)?;
        sel.push_str(&format!("{}\t{}\t{}\t{}\t{}\t{:016x}\n", r.id, r.lane, r.stratum, r.n, r.ts, fnv1a(&r.id)));
    }
    std::fs::write(out.join("selection.tsv"), sel)?;
    std::fs::write(out.join("skipped.tsv"), skipped)?;
    eprintln!("{} requests in {}", requests.len(), out.display());
    for (reason, k) in skip_counts(skipped) {
        eprintln!("skipped {k}: {reason}");
    }
    Ok(())
}

/// The request `scan` sent, rebuilt, or why it cannot be.
fn build(
    scan: &Scan,
    calls: &HashMap<(String, String, String), Vec<Call>>,
    profiles: &std::collections::BTreeMap<String, ways_agent_core::profile::Profile>,
    transcripts: &mut HashMap<std::path::PathBuf, Vec<Line>>,
) -> Result<Request, String> {
    let n = scan.ways.len();
    let call = calls
        .get(&(scan.session.clone(), scan.agent.clone(), scan.lane.clone()))
        .and_then(|list| {
            list.iter().filter(|c| c.n == n && c.engine == scan.engine && c.model == scan.model && (c.secs - scan.secs).abs() <= 3).min_by_key(|c| (c.secs - scan.secs).abs())
        })
        .ok_or("no judge_call event")?;
    let profile = profiles.get(&scan.engine).ok_or_else(|| format!("no profile for engine {}", scan.engine))?;
    let path = rebuild::transcript_path(&scan.session, &scan.agent).ok_or("no transcript")?;
    if !transcripts.contains_key(&path) {
        let lines = rebuild::load(&path).map_err(|e| format!("transcript: {e}"))?;
        transcripts.insert(path.clone(), lines);
    }
    let lines = &transcripts[&path];
    let (turns, mut parts) = turns(scan, lines)?;
    parts.digests = scan.ways.iter().map(|w| corpus::digest(&scan.project, w).unwrap_or_default()).collect();
    parts.reasons = crate::triggers::reasons(&scan.project, &scan.ways, &scan.channels, &parts);
    let candidates = corpus::candidates(&scan.project, &scan.ways)?;
    // A tool lane's request and call are both its input; the prompt lane
    // reads the profile's window (gate::judge_batch).
    //
    // References:
    // - ADR-712 §4: the window each lane reads.
    let min_turns = (scan.lane != "prompt").then_some(turns.len());
    let rendered = judge::render_turns(&turns, judge::window(profile.turns, min_turns), profile.max_turn_chars);
    let prompt = judge::render_prompt(&rendered, &candidates);
    let tool_lane = !matches!(scan.lane.as_str(), "prompt" | "state");
    Ok(Request {
        id: scan.id.clone(),
        lane: scan.lane.clone(),
        stratum: scan.stratum().to_string(),
        ts: scan.ts.clone(),
        session: scan.session.clone(),
        project: scan.project.clone(),
        agent: scan.agent.clone(),
        engine: scan.engine.clone(),
        provider: call.provider.clone(),
        model: scan.model.clone(),
        live_shape: String::new(),
        rebuilt_input_tokens: None,
        ways: scan.ways.clone(),
        channels: scan.channels.iter().map(|(c, _)| c.clone()).collect(),
        n,
        deadline_ms: if tool_lane { profile.tool_timeout_ms } else { profile.timeout_ms },
        recorded_p_yes: scan.p_yes.clone(),
        recorded_judge_ms: scan.judge_ms,
        recorded_input_tokens: call.input,
        recorded_output_tokens: call.output,
        system: judge::SYSTEM.to_string(),
        json_prompt: judge::render_json_prompt(&prompt),
        prompt,
        max_tokens: judge::max_tokens(n),
        parts,
    })
}

/// The tools each lane's settings.json matcher sends it.
const FILE_TOOLS: &[&str] = &["Edit", "Write"];
const TOOL_TOOLS: &[&str] = &["EnterPlanMode", "ExitPlanMode", "Workflow", "WebFetch"];
const POST_TOOLS: &[&str] = &["Edit", "Write", "Bash", "Agent", "Task"];
const TASK_TOOLS: &[&str] = &["Agent", "Task"];

/// The first `max` characters of `text`, `…` after when cut.
fn head(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Variant I6's account of what a post-tool call did, from its input.
fn post_detail(name: &str, input: &Value, kind: Option<&str>) -> Option<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str);
    match name {
        "Write" => {
            let how = if kind == Some("update") { "Overwrote" } else { "Created" };
            Some(format!("{how} {}. Content begins: {}", s("file_path")?, head(s("content").unwrap_or(""), 400)))
        }
        "Edit" => Some(format!("Edited {}. New text begins: {}", s("file_path")?, head(s("new_string").unwrap_or(""), 400))),
        "Bash" => Some(format!("Ran: {}", head(s("command")?, 300))),
        "Agent" | "Task" => Some(format!("Started a subagent: {}", head(s("description").or(s("prompt"))?, 300))),
        _ => None,
    }
}

/// The turns `scan`'s lane sent, from the transcript cut at its second,
/// and the parts the input variants read.
fn turns(scan: &Scan, lines: &[Line]) -> Result<(Vec<Turn>, Parts), String> {
    use rebuild::{assistant, user};
    let end = rebuild::cut(lines, scan.secs);
    let requests = rebuild::requests(lines, end, 2);
    // `tool_turns`: the request, if any, then the call.
    let with_call = |call: String, effect: String| {
        let mut t: Vec<Turn> = requests.first().cloned().map(user).into_iter().collect();
        t.push(assistant(call.clone()));
        (t, Parts { requests: requests.clone(), call: Some(call), effect: Some(effect), ..Parts::default() })
    };
    let input_str = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    match scan.lane.as_str() {
        "command" => {
            let recorded = scan.command.as_deref().ok_or("no recorded command")?;
            let head = recorded.split('…').next().unwrap_or(recorded);
            let (_, input) = rebuild::tool_use(lines, end, |name, input| {
                name == "Bash" && input.get("command").and_then(Value::as_str).is_some_and(|c| c.starts_with(head))
            })
            .ok_or("no matching Bash call")?;
            let command = input_str(&input, "command").unwrap_or_default();
            let description = input_str(&input, "description").map(|d| d.to_lowercase());
            let (turns, mut parts) = with_call(rebuild::bash_call(&command, description.as_deref()), effect::bash(&command));
            parts.command = Some(command);
            parts.tool = Some("Bash".into());
            Ok((turns, parts))
        }
        "file" => {
            let (name, input) = rebuild::tool_use(lines, end, |name, input| FILE_TOOLS.contains(&name) && input.get("file_path").is_some()).ok_or("no Edit or Write call")?;
            let path = input_str(&input, "file_path").unwrap_or_default();
            let (turns, mut parts) = with_call(format!("About to edit: {path}"), effect::tool(&name));
            parts.path = Some(path);
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "tool" => {
            let patterns: Vec<regex::Regex> =
                scan.ways.iter().filter_map(|w| corpus::field(&scan.project, w, "tool_name")).filter_map(|p| regex::Regex::new(&format!("^(?:{p})$")).ok()).collect();
            let (name, _) = rebuild::tool_use(lines, end, |name, _| TOOL_TOOLS.contains(&name) && (patterns.is_empty() || patterns.iter().any(|r| r.is_match(name))))
                .ok_or("no tool-lane call")?;
            let (turns, mut parts) = with_call(format!("About to use the {name} tool."), effect::tool(&name));
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "post_tool" => {
            let (name, input, kind) = rebuild::last_result(lines, end, |name| POST_TOOLS.contains(&name)).ok_or("no post-tool call")?;
            let effect = match input_str(&input, "command") {
                Some(command) if name == "Bash" => effect::bash(&command),
                _ => effect::tool(&name),
            };
            let (turns, mut parts) = with_call(format!("Used the {name} tool."), effect);
            parts.detail = post_detail(&name, &input, kind.as_deref());
            parts.path = input_str(&input, "file_path");
            parts.command = input_str(&input, "command");
            parts.written_lines = (name == "Write").then(|| input_str(&input, "content").map(|c| c.matches('\n').count())).flatten();
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "task" => {
            // The live lane sends the brief alone. The variants put the
            // dispatching agent's requests in <request> and the dispatch,
            // with its brief, in <action>.
            let (name, input) = rebuild::tool_use(lines, end, |name, input| TASK_TOOLS.contains(&name) && input.get("prompt").is_some()).ok_or("no Agent call")?;
            let brief = input_str(&input, "prompt").unwrap_or_default().to_lowercase();
            let parts = Parts { requests, call: Some(format!("About to start a subagent with this brief: {brief}")), effect: Some(effect::tool(&name)), ..Parts::default() };
            Ok((vec![user(brief)], parts))
        }
        "state" | "prompt" => {
            let at = rebuild::prompt_at(lines, scan.secs, scan.lane == "prompt");
            let (turn, before) = match (scan.lane.as_str(), at) {
                ("prompt", None) => return Err("no prompt near the scan".into()),
                ("prompt", Some((i, p))) => (Some(p.to_lowercase()), i),
                (_, Some((i, p))) if !rebuild::is_system_envelope(&p) => (Some(p), i),
                (_, at) => (requests.first().cloned(), at.map_or(end, |(i, _)| i)),
            };
            let mut asked: Vec<String> = turn.clone().into_iter().collect();
            asked.extend(rebuild::requests(lines, before, 1).into_iter().filter(|e| Some(e) != turn.as_ref()));
            let parts = Parts { requests: asked, reply: rebuild::reply_before(lines, before), ..Parts::default() };
            Ok((turn.map(user).into_iter().collect(), parts))
        }
        other => Err(format!("lane {other} not rebuilt")),
    }
}
