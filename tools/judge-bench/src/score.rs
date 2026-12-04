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
        (self.tp + self.fp > 0.0).then(|| self.tp / (self.tp + self.fp))
    }
    /// Passes labelled n, per 100 candidates.
    pub fn misfires(&self) -> Option<f64> {
        (self.pos + self.neg > 0.0).then(|| 100.0 * self.fp / (self.pos + self.neg))
    }
    /// The share of n items blocked.
    pub fn tnr(&self) -> Option<f64> {
        (self.neg > 0.0).then(|| (self.neg - self.fp) / self.neg)
    }
    /// The share of y items passed.
    pub fn recall(&self) -> Option<f64> {
        (self.pos > 0.0).then(|| self.tp / self.pos)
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
    fn the_split_keeps_each_way_in_one_half() {
        let items: Vec<(usize, String)> = (1..=60).map(|i| (i, format!("way/{}", i % 13))).collect();
        let refs: Vec<(usize, &str)> = items.iter().map(|(i, w)| (*i, w.as_str())).collect();
        let half = split_by_way(&refs);
        assert_eq!(half.len(), 60);
        let mut of_way: HashMap<&str, &str> = HashMap::new();
        for (i, w) in &refs {
            assert_eq!(*of_way.entry(w).or_insert(half[i]), half[i], "way {w} is in both halves");
        }
        let dev = half.values().filter(|h| **h == "dev").count();
        assert!((dev as i64 - 30).abs() <= 5, "dev {dev} of 60");
        assert_eq!(split_by_way(&refs), half, "the split is the same on every run");
    }

    fn call(arm: &str, run: &str, chunk: u64, seq: u64, ms: u64) -> Call {
        let mut c = Call::sample(arm, "s", 1, Ok(vec![]));
        (c.run, c.chunk, c.seq, c.ms) = (run.into(), chunk, seq, ms);
        c
    }

    #[test]
    fn each_claude_code_chunk_and_each_key_process_has_a_cold_first_call() {
        let calls = [
            call("A", "", 0, 0, 9000),
            call("A", "", 0, 1, 900),
            call("A", "", 1, 2, 8000),
            call("A", "", 1, 3, 800),
            call("D2", "p1", 0, 0, 1500),
            call("D2", "p1", 1, 1, 500),
            call("D2", "p2", 2, 2, 1400),
            call("D2", "p2", 3, 3, 400),
        ];
        let refs: Vec<&Call> = calls.iter().collect();
        let ms: Vec<u64> = warm(&refs).iter().map(|c| c.ms).collect();
        assert_eq!(ms, vec![900, 800, 500, 400]);
        // Key lines with no run id: one process per trial.
        let old = [call("D2", "", 0, 0, 1500), call("D2", "", 1, 1, 500)];
        assert_eq!(warm(&old.iter().collect::<Vec<_>>()).len(), 1);
    }

    /// An item in its own cluster, as single-item resampling treats it.
    fn item(truth: bool, pass: bool, weight: f64, group: &str) -> Item {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        Item { truth, pass, weight, group: group.into(), cluster: format!("c{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) }
    }

    #[test]
    fn whole_ways_resampled_give_a_wider_interval_than_single_items() {
        // Twelve ways of eight items each, all passed. In four ways every
        // item is labelled n, in the rest every item y: the items of a way
        // move together, as a way's verdicts do.
        let clustered: Vec<Item> = (0..96)
            .map(|i| {
                let way = i / 8;
                Item { truth: way % 3 != 0, pass: true, weight: 1.0, group: "g".into(), cluster: format!("way{way}") }
            })
            .collect();
        // The same items, each its own cluster: the old, single-item method.
        let single: Vec<Item> = clustered.iter().enumerate().map(|(i, it)| Item { cluster: format!("item{i}"), ..it.clone() }).collect();
        let width = |set: &[Item]| {
            let (lo, hi) = bootstrap(set, 2000, 3)[0].unwrap();
            assert!(lo <= 8.0 / 12.0 && 8.0 / 12.0 <= hi, "{lo} {hi}");
            hi - lo
        };
        let (wide, narrow) = (width(&clustered), width(&single));
        assert!(wide > 1.5 * narrow, "clustered {wide}, single items {narrow}");
    }

    #[test]
    fn the_rates_weigh_each_item() {
        // Two y items passed (weights 1 and 3), one n item passed (2), one
        // n item blocked (4), one y item blocked (2).
        let items = [item(true, true, 1.0, "a"), item(true, true, 3.0, "b"), item(false, true, 2.0, "a"), item(false, false, 4.0, "b"), item(true, false, 2.0, "a")];
        let r = rates(&items);
        assert_eq!(r, Rates { tp: 4.0, fp: 2.0, pos: 6.0, neg: 6.0 });
        assert_eq!(r.precision(), Some(4.0 / 6.0));
        assert_eq!(r.misfires(), Some(100.0 * 2.0 / 12.0));
        assert_eq!(r.tnr(), Some(4.0 / 6.0));
        assert_eq!(r.recall(), Some(4.0 / 6.0));
        assert_eq!(rates(&[item(false, false, 1.0, "a")]).precision(), None, "no passes, no precision");
    }

    #[test]
    fn a_request_stratum_weighs_its_pool_over_its_take() {
        let w = request_weights("lane\tstratum\tpool\ttaken\ncommand\tpass\t180\t18\ncommand\tblocked\t40\t18\nfile\tpass\t0\t0\n");
        assert_eq!(w[&("command".to_string(), "pass".to_string())], 10.0);
        assert!((w[&("command".to_string(), "blocked".to_string())] - 40.0 / 18.0).abs() < 1e-12);
        assert!(!w.contains_key(&("file".to_string(), "pass".to_string())));
    }

    #[test]
    fn the_bootstrap_brackets_the_rate_and_narrows_with_more_items() {
        let set = |n: usize| -> Vec<Item> { (0..n).map(|i| item(i % 4 != 0, true, 1.0, if i % 2 == 0 { "a" } else { "b" })).collect() };
        let small = bootstrap(&set(20), 400, 7)[0].unwrap();
        let large = bootstrap(&set(400), 400, 7)[0].unwrap();
        assert!(small.0 <= 0.75 && 0.75 <= small.1, "{small:?}");
        assert!(large.0 <= 0.75 && 0.75 <= large.1, "{large:?}");
        assert!(large.1 - large.0 < small.1 - small.0, "{small:?} {large:?}");
        assert_eq!(bootstrap(&set(20), 400, 7), bootstrap(&set(20), 400, 7), "the same seed gives the same interval");
        // A set where every item agrees has a zero-width interval.
        assert_eq!(bootstrap(&vec![item(true, true, 1.0, "a"); 5], 50, 1)[0], Some((1.0, 1.0)));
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
