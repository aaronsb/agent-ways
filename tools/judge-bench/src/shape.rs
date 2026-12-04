// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The reply-shape table (`judge-bench shape`): whether each arm's replies
//! thought first, came fenced or opened with something other than `{`, and
//! their warm latency and output tokens.

use std::path::Path;

use anyhow::Result;

use crate::results::{load, requests, Call};
use crate::score::{self, pct, share};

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
pub fn run(dir: &Path, arms: &str) -> Result<()> {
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
