// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Tests of the scoring arithmetic.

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
fn a_reply_past_the_deadline_is_scored_as_the_fallback() {
    let reqs = requests("command", &["a/sem"], &["semantic:bash:en"]);
    let deadline = reqs["s"].deadline_ms;
    let mut on_time = Call::sample("X", "s", 1, Ok(vec![0.9]));
    on_time.ms = deadline;
    let mut late = Call::sample("X", "s", 2, Ok(vec![0.9]));
    late.ms = deadline + 1;
    let t = trials(&[on_time, late], &reqs);
    let list = &t[&("X".to_string(), "s".to_string())];
    assert_eq!(list[0], Trial { trial: 1, p: vec![0.9], fallback: false }, "a reply at the deadline counts");
    assert_eq!(list[1], Trial { trial: 2, p: vec![0.0], fallback: true }, "a late pass becomes the fallback's block");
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
