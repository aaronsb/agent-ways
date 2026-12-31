// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The arithmetic behind the bench's numbers, kept apart from the file
//! reading and the printing so each piece has its own tests: verdicts per
//! trial with the gate's fallback for a reply that fails to parse, the
//! majority over trials, the pass/block tally of two arms, nearest-rank
//! percentiles, the dev/test split, and the weighted rates against the
//! operator's labels with their bootstrap intervals.
//!
//! ## Weights
//!
//! A labelled item stands for every candidate that could have been in its
//! place. Two samples put it there: `select` took `taken` of a stratum's
//! `pool` requests, and `labels` took `labelled` of a label stratum's `size`
//! candidates. Its weight is the inverse of the chance of being picked,
//! `pool / taken × size / labelled`, so the rates estimate the window's
//! traffic, not the quotas or the label strata.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::results::Call;
use crate::request::Request;
use crate::select::{fnv1a, THRESHOLD};

/// One trial's P(yes) per candidate for one arm and request. A reply that
/// failed to parse, or came after the lane's deadline, carries the gate's
/// fallback verdicts, 1 for pass and 0 for block, and is marked `fallback`.
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    pub trial: u32,
    pub p: Vec<f64>,
    pub fallback: bool,
}

/// The trials of each arm and scan id, in trial order.
pub type Trials = HashMap<(String, String), Vec<Trial>>;

/// What the live gate does with a candidate when the judge gives no usable
/// verdict. On the prompt and state lanes it fails open: the matcher's
/// decision stands, and the matcher proposed the candidate. On a tool lane
/// in enforce mode it keeps out a candidate only the embedding matcher
/// picked (a `semantic:*` channel), unless it is a check, and shows every
/// other one as the matcher decided (`gate.rs`, `settle_unjudged`).
///
/// This is the enforce-mode fallback, applied to every scan. In shadow mode
/// the gate blocks nothing, verdict or fallback, so scoring shadow mode as
/// it acts would give every arm the same score. The bench measures the
/// judge as an enforcing gate would use it; `score` counts the items whose
/// live scan ran in shadow mode or in an unknown mode
/// ([`crate::select::infer_mode`]).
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
/// trial cannot turn a 1-1 split into a block. So does a reply that took
/// longer than the lane's deadline, since the live gate would have fallen
/// back before it came; the bench's time is the client's, from send to
/// reply, and leaves out the gate's handoff, so it errs toward the arm. A
/// trial is left out only when its request has no channels to tell the
/// fallback.
pub fn trials<'a>(calls: impl IntoIterator<Item = &'a Call>, requests: &HashMap<String, Request>) -> Trials {
    let mut t: Trials = HashMap::new();
    for c in calls {
        let late = requests.get(&c.id).is_some_and(|r| c.ms > r.deadline_ms);
        let trial = match &c.parsed {
            Ok(p) if !late => Trial { trial: c.trial, p: p.clone(), fallback: false },
            _ => match requests.get(&c.id).and_then(fallback_verdicts) {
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

/// Each labelling item's half, `dev` or `test`, split by way: every item
/// of one way lands in the same half, in every stratum, so tuning a way on
/// dev cannot carry into its test items. Ways go in ascending FNV-1a-64 of
/// `split:<way>`, each to the half that holds fewer items so far (dev on a
/// tie), which keeps the halves near equal in size. `items` is
/// `(item, way)`.
pub fn split_by_way(items: &[(usize, &str)]) -> HashMap<usize, &'static str> {
    let mut by_way: HashMap<&str, Vec<usize>> = HashMap::new();
    for (item, way) in items {
        by_way.entry(way).or_default().push(*item);
    }
    let mut ways: Vec<(&str, Vec<usize>)> = by_way.into_iter().collect();
    ways.sort_by_key(|(w, _)| (fnv1a(&format!("split:{w}")), w.to_string()));
    let (mut dev, mut test) = (0usize, 0usize);
    let mut half = HashMap::new();
    for (_, list) in ways {
        let h = if dev <= test { "dev" } else { "test" };
        if h == "dev" { dev += list.len() } else { test += list.len() }
        half.extend(list.into_iter().map(|i| (i, h)));
    }
    half
}

/// The warm calls among `calls`: every call but the first, by chunk and
/// sequence, of each process for its arm and trial. A claude-code arm's
/// process is its chunk, since each chunk starts a new `claude -p`. A key
/// arm's process is the `run` that sent it, whose first call opens a new
/// connection; key lines written before the run was recorded count as one
/// process per trial.
pub fn warm<'a>(calls: &[&'a Call]) -> Vec<&'a Call> {
    let process = |c: &Call| if crate::arms::CC_ARMS.contains(&c.arm.as_str()) { format!("chunk {}", c.chunk) } else { format!("run {}", c.run) };
    let mut first: HashMap<(String, u32, String), (u64, u64)> = HashMap::new();
    for c in calls {
        let e = first.entry((c.arm.clone(), c.trial, process(c))).or_insert((c.chunk, c.seq));
        *e = (*e).min((c.chunk, c.seq));
    }
    let mut seen: HashSet<(String, u32, String)> = HashSet::new();
    calls
        .iter()
        .copied()
        .filter(|c| {
            let k = (c.arm.clone(), c.trial, process(c));
            !(first[&k] == (c.chunk, c.seq) && seen.insert(k))
        })
        .collect()
}

/// Each request stratum's weight, `pool / taken`, from `strata.tsv`
/// (`lane`, `stratum`, `pool`, `taken`); a stratum that took nothing has
/// no weight.
pub fn request_weights(strata_tsv: &str) -> HashMap<(String, String), f64> {
    strata_tsv
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let (pool, taken): (f64, f64) = (f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?);
            (taken > 0.0).then(|| ((f[0].to_string(), f[1].to_string()), pool / taken))
        })
        .collect()
}

/// One labelled item as an arm scored it: the operator's label, the arm's
/// verdict, the item's weight, its label stratum, within which the
/// bootstrap resamples, and its cluster, the way, which the bootstrap
/// draws whole.
#[derive(Debug, Clone)]
pub struct Item {
    pub truth: bool,
    pub pass: bool,
    pub weight: f64,
    pub group: String,
    pub cluster: String,
}

/// Weighted counts: true and false passes, and the weight labelled y and n.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rates {
    pub tp: f64,
    pub fp: f64,
    pub pos: f64,
    pub neg: f64,
}

impl Rates {
    /// The share of passes labelled y.
    pub fn precision(&self) -> Option<f64> {
        (self.tp + self.fp > 0.0).then_some(self.tp / (self.tp + self.fp))
    }
    /// Passes labelled n, per 100 candidates.
    pub fn misfires(&self) -> Option<f64> {
        (self.pos + self.neg > 0.0).then_some(100.0 * self.fp / (self.pos + self.neg))
    }
    /// The share of n items blocked.
    pub fn tnr(&self) -> Option<f64> {
        (self.neg > 0.0).then_some((self.neg - self.fp) / self.neg)
    }
    /// The share of y items passed.
    pub fn recall(&self) -> Option<f64> {
        (self.pos > 0.0).then_some(self.tp / self.pos)
    }
    /// Precision, misfires per 100, TNR and recall, in that order.
    pub fn all(&self) -> [Option<f64>; 4] {
        [self.precision(), self.misfires(), self.tnr(), self.recall()]
    }
}

/// The weighted counts over `items`.
pub fn rates(items: &[Item]) -> Rates {
    items.iter().fold(Rates::default(), |mut r, i| {
        match (i.truth, i.pass) {
            (true, true) => {
                r.tp += i.weight;
                r.pos += i.weight;
            }
            (true, false) => r.pos += i.weight,
            (false, true) => {
                r.fp += i.weight;
                r.neg += i.weight;
            }
            (false, false) => r.neg += i.weight,
        }
        r
    })
}

/// SplitMix64, so the bootstrap gives the same interval on every run
/// without a random-number crate.
struct SplitMix(u64);

impl SplitMix {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

/// The 95% percentile interval of each of [`Rates::all`] over `reps`
/// bootstrap resamples. A resample draws whole clusters: within each label
/// stratum, as many ways as the stratum has, with replacement, each with
/// all of its items. A way's items are correlated (the same guidance,
/// judged the same way), and the dev and test halves are samples of whole
/// ways, so resampling single items would give intervals that are too
/// narrow. Scans are not resampled as a second stage: a scan holds several
/// ways and a way appears in many scans, so the two are crossed, not
/// nested, and have no clean two-stage resample. The intervals leave out
/// the variance of the request draw. A rate a resample cannot compute is
/// left out of that rate's interval.
pub fn bootstrap(items: &[Item], reps: usize, seed: u64) -> [Option<(f64, f64)>; 4] {
    let mut groups: BTreeMap<&str, BTreeMap<&str, Vec<&Item>>> = BTreeMap::new();
    for i in items {
        groups.entry(i.group.as_str()).or_default().entry(i.cluster.as_str()).or_default().push(i);
    }
    let groups: Vec<Vec<Vec<&Item>>> = groups.into_values().map(|clusters| clusters.into_values().collect()).collect();
    let mut rng = SplitMix(seed);
    let mut draws: [Vec<f64>; 4] = Default::default();
    let mut sample: Vec<Item> = Vec::with_capacity(items.len());
    for _ in 0..reps {
        sample.clear();
        for clusters in &groups {
            for _ in 0..clusters.len() {
                sample.extend(clusters[rng.below(clusters.len())].iter().map(|i| (*i).clone()));
            }
        }
        for (k, v) in rates(&sample).all().into_iter().enumerate() {
            draws[k].extend(v);
        }
    }
    draws.map(|mut d| {
        if d.is_empty() {
            return None;
        }
        d.sort_by(f64::total_cmp);
        let at = |p: f64| d[((p * d.len() as f64).ceil() as usize).clamp(1, d.len()) - 1];
        Some((at(0.025), at(0.975)))
    })
}

#[cfg(test)]
mod tests;
