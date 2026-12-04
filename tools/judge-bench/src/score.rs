// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The arithmetic behind the bench's numbers, kept apart from the file
//! reading and the printing so each piece has its own tests: verdicts per
//! trial with the gate's fallback for a reply that fails to parse, the
//! majority over trials, the pass/block tally of two arms, and
//! nearest-rank percentiles.

use std::collections::HashMap;

use crate::report::Call;
use crate::select::{Request, THRESHOLD};

/// One trial's P(yes) per candidate for one arm and request. A reply that
/// failed to parse carries the gate's fallback verdicts, 1 for pass and 0
/// for block, and is marked `fallback`.
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    pub trial: u32,
    pub p: Vec<f64>,
    pub fallback: bool,
}

/// The trials of each arm and scan id, in trial order.
pub type Trials = HashMap<(String, String), Vec<Trial>>;

/// What the live gate does with a candidate when the judge's reply does not
/// parse. On the prompt and state lanes it fails open: the matcher's
/// decision stands, and the matcher proposed the candidate. On a tool lane
/// in enforce mode it keeps out a candidate only the embedding matcher
/// picked (a `semantic:*` channel), unless it is a check, and shows every
/// other one as the matcher decided (`gate.rs`, `settle_unjudged`).
pub fn fallback_pass(lane: &str, way: &str, channel: &str) -> bool {
    if matches!(lane, "prompt" | "state") {
        return true;
    }
    !(channel.starts_with("semantic") && !way.starts_with("check:"))
}

/// The gate's fallback verdict on every candidate of `r`, or `None` when
/// the request does not carry its candidates' channels.
pub fn fallback_verdicts(r: &Request) -> Option<Vec<f64>> {
    (r.channels.len() == r.n).then(|| r.ways.iter().zip(&r.channels).map(|(w, c)| if fallback_pass(&r.lane, w, c) { 1.0 } else { 0.0 }).collect())
}

/// The trials of `calls`. A reply that failed to parse counts as the gate's
/// fallback verdict, so every arm is scored on the same items and a lost
/// trial cannot turn a 1-1 split into a block. It is left out only when its
/// request has no channels to tell the fallback.
pub fn trials<'a>(calls: impl IntoIterator<Item = &'a Call>, requests: &HashMap<String, Request>) -> Trials {
    let mut t: Trials = HashMap::new();
    for c in calls {
        let trial = match &c.parsed {
            Ok(p) => Trial { trial: c.trial, p: p.clone(), fallback: false },
            Err(_) => match requests.get(&c.id).and_then(fallback_verdicts) {
                Some(p) => Trial { trial: c.trial, p, fallback: true },
                None => continue,
            },
        };
        t.entry((c.arm.clone(), c.id.clone())).or_default().push(trial);
    }
    for list in t.values_mut() {
        list.sort_by_key(|t| t.trial);
    }
    t
}

/// How many of candidate `i`'s trials pass, and how many trials there are.
pub fn passes(list: &[Trial], i: usize) -> (usize, usize) {
    (list.iter().filter(|t| t.p[i] >= THRESHOLD).count(), list.len())
}

/// The majority verdict over the trials: pass when more than half pass, so
/// a tie blocks.
pub fn majority(list: &[Trial], i: usize) -> bool {
    let (k, n) = passes(list, i);
    2 * k > n
}

/// Adds each candidate's pair of verdicts at [`THRESHOLD`] to `cells`:
/// both pass, `x` only, `y` only, both block.
pub fn tally(cells: &mut [usize; 4], x: &[f64], y: &[f64]) {
    for (a, b) in x.iter().zip(y) {
        cells[match (*a >= THRESHOLD, *b >= THRESHOLD) {
            (true, true) => 0,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => 3,
        }] += 1;
    }
}

/// The nearest-rank `p` percentile of `sorted`, 0 for an empty list.
pub fn pct(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = ((p * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// `k` of `n` as a percentage with one decimal, `–` when `n` is 0.
pub fn share(k: usize, n: usize) -> String {
    if n == 0 {
        "–".into()
    } else {
        format!("{:.1}%", 100.0 * k as f64 / n as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(ps: &[f64]) -> Vec<Trial> {
        ps.iter().enumerate().map(|(i, p)| Trial { trial: i as u32 + 1, p: vec![*p], fallback: false }).collect()
    }

    fn requests(lane: &str, ways: &[&str], channels: &[&str]) -> HashMap<String, Request> {
        let r = Request {
            lane: lane.into(),
            ways: ways.iter().map(|w| w.to_string()).collect(),
            channels: channels.iter().map(|c| c.to_string()).collect(),
            ..Request::sample(ways.len())
        };
        HashMap::from([(r.id.clone(), r)])
    }

    #[test]
    fn the_fallback_follows_the_gate() {
        assert!(fallback_pass("prompt", "a/b", "semantic:embedding:en"));
        assert!(fallback_pass("state", "a/b", "state"));
        assert!(!fallback_pass("command", "a/b", "semantic:bash:en"));
        assert!(!fallback_pass("task", "a/b", "semantic:embedding:multi"));
        assert!(fallback_pass("command", "check:a/b", "semantic:bash:en"));
        assert!(fallback_pass("command", "a/b", "bash"));
        assert!(fallback_pass("file", "a/b", "file"));
        assert!(fallback_pass("command", "a/b", "keyword"));
    }

    #[test]
    fn a_reply_that_fails_to_parse_is_scored_as_the_fallback() {
        let reqs = requests("command", &["a/sem", "a/decl"], &["semantic:bash:en", "bash"]);
        let calls = [Call::sample("X", "s", 1, Ok(vec![0.9, 0.1])), Call::sample("X", "s", 2, Err("invalid_reply".into())), Call::sample("X", "s", 3, Ok(vec![0.1, 0.9]))];
        let t = trials(&calls, &reqs);
        let list = &t[&("X".to_string(), "s".to_string())];
        assert_eq!(list.len(), 3, "the failed trial is kept");
        assert_eq!(list[1], Trial { trial: 2, p: vec![0.0, 1.0], fallback: true });
        // The semantic candidate: pass, fallback block, block: a 1-2 block,
        // where dropping the failed trial would have left a 1-1 tie.
        assert_eq!(passes(list, 0), (1, 3));
        // The declared candidate: block, fallback pass, pass: a 2-1 pass.
        assert!(majority(list, 1));
    }

    #[test]
    fn a_failed_reply_without_channels_is_left_out() {
        let reqs = requests("command", &["a/sem"], &[]);
        let t = trials(&[Call::sample("X", "s", 1, Err("invalid_reply".into()))], &reqs);
        assert!(t.is_empty());
    }

    #[test]
    fn a_two_one_majority_passes_and_a_tie_blocks() {
        assert!(majority(&list(&[0.9, 0.8, 0.1]), 0));
        assert!(!majority(&list(&[0.9, 0.1, 0.1]), 0));
        assert!(!majority(&list(&[0.9, 0.1]), 0));
        assert_eq!(passes(&list(&[0.9, 0.1, 0.5]), 0), (2, 3));
    }

    #[test]
    fn the_threshold_itself_passes() {
        assert!(majority(&list(&[THRESHOLD]), 0));
        assert!(!majority(&list(&[THRESHOLD - 0.001]), 0));
    }

    #[test]
    fn percentiles_are_nearest_rank() {
        let v: Vec<u64> = (1..=20).collect();
        assert_eq!(pct(&v, 0.5), 10);
        assert_eq!(pct(&v, 0.95), 19);
        assert_eq!(pct(&v, 1.0), 20);
        assert_eq!(pct(&[7], 0.95), 7);
        assert_eq!(pct(&[], 0.5), 0);
    }

    #[test]
    fn the_tally_puts_each_pair_in_its_cell() {
        let mut cells = [0usize; 4];
        tally(&mut cells, &[0.9, 0.9, 0.1, 0.1], &[0.9, 0.1, 0.9, 0.1]);
        assert_eq!(cells, [1, 1, 1, 1]);
    }
}
