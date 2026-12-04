// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The operator's labelling set and its scorer (#1420, correctness phase).
//!
//! The unit is one candidate of one request. Each is put in a stratum by
//! the verdicts of the [`PANEL`] arms at [`THRESHOLD`]: `disagree` when
//! they differ, else `agree-pass` or `agree-block`. Every `disagree` pair
//! is labelled, and [`AGREE_SAMPLE`] agreeing pairs, half from each agree
//! stratum, taken in ascending FNV-1a-64 of `<scan_id>#<candidate>` (a
//! short stratum gives its remainder to the other). Items are numbered in
//! the order of FNV-1a-64 of `order:<scan_id>#<candidate>`, which hides
//! the strata. The scorer weights each labelled item by the inverse of its
//! chance of being labelled, across both samples, and prints each rate with
//! a bootstrap interval ([`crate::score`]).
//!
//! Files, in the run directory: `labels.md` (the items, as the judge saw
//! them), `labels.answers.txt` (one `<item> ` line each, to fill with `y`,
//! `n` or `?`), `labels.key.jsonl`, `labels.strata.json` and
//! `labels.split.tsv`. The answers and the split are keyed by item number,
//! so `labels` refuses to rewrite a key or strata file that would change
//! ([`unchanged`]): item numbers would move under answers already given.
//!
//! The split puts each item in `dev` or `test` by its way, so that every
//! item of one way is in the same half ([`score::split_by_way`]). `score
//! --misses` lists errors by way, and the input variants change what a
//! way's block says, so a fix tuned on a way's dev items would otherwise
//! carry into its test items. Tune on dev; score test once.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::report::ORDER;
use crate::results;
use crate::score::{self, Trials};
use crate::request::Request;
use crate::select::{fnv1a, THRESHOLD};

pub const PANEL: &[&str] = &["A", "C", "D2", "E2"];
pub const AGREE_SAMPLE: usize = 40;
/// Bootstrap resamples behind each interval `score` prints.
const BOOTSTRAP_REPS: usize = 2000;

#[derive(Serialize, Deserialize)]
struct Key {
    item: usize,
    scan_id: String,
    /// The candidate's place in the request, 1-based: the judge's `g<n>`.
    candidate: usize,
    way: String,
    lane: String,
    stratum: String,
}

/// P(yes) per candidate, by arm and scan id, one list per trial.
fn verdicts(dir: &Path, requests: &HashMap<String, Request>) -> Result<Trials> {
    Ok(score::trials(&results::load(dir, requests)?, requests))
}

/// The text between `open` and `close` in `text`.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    Some(&text[start..start + text[start..].find(close)?])
}

pub fn build(dir: &Path) -> Result<()> {
    let requests = results::requests(dir)?;
    let verdicts = verdicts(dir, &requests)?;
    let mut ids: Vec<&String> = requests.keys().collect();
    ids.sort();
    let mut strata: BTreeMap<&str, Vec<(String, usize)>> = BTreeMap::new();
    for id in ids {
        for i in 0..requests[id].n {
            let votes = PANEL
                .iter()
                // The set was drawn from trial 1; later trials leave it as it is.
                .map(|arm| {
                    verdicts
                        .get(&(arm.to_string(), id.clone()))
                        .and_then(|l| l.first().filter(|t| t.trial == 1))
                        .map(|t| t.p[i] >= THRESHOLD)
                        .with_context(|| format!("arm {arm} has no trial-1 verdict for {id}"))
                })
                .collect::<Result<Vec<bool>>>()?;
            let stratum = match (votes.iter().all(|v| *v), votes.iter().any(|v| *v)) {
                (true, _) => "agree-pass",
                (false, false) => "agree-block",
                _ => "disagree",
            };
            strata.entry(stratum).or_default().push((id.clone(), i));
        }
    }
    let sizes: BTreeMap<&str, usize> = strata.iter().map(|(s, v)| (*s, v.len())).collect();
    let pair_key = |(id, i): &(String, usize)| fnv1a(&format!("{id}#{}", i + 1));
    let mut chosen: Vec<((String, usize), &str)> = strata.get("disagree").into_iter().flatten().map(|p| (p.clone(), "disagree")).collect();
    let mut want = AGREE_SAMPLE / 2;
    for s in ["agree-pass", "agree-block"] {
        let mut pool = strata.get(s).cloned().unwrap_or_default();
        pool.sort_by_key(pair_key);
        let take = pool.len().min(want);
        chosen.extend(pool.into_iter().take(take).map(|p| (p, s)));
        want = AGREE_SAMPLE - take;
    }
    chosen.sort_by_key(|((id, i), _)| fnv1a(&format!("order:{id}#{}", i + 1)));

    let mut md = String::from("# Relevance labels (#1420)\n\n");
    // The judge's instruction is the prompt's first paragraph.
    let instruction = requests.values().next().and_then(|r| r.prompt.split("\n\n").next()).unwrap_or_default();
    writeln!(md, "For each item, decide the judge's question: {instruction}")?;
    writeln!(md, "Answer in `labels.answers.txt`, one line per item: `<item> y`, `<item> n`, or `<item> ?` when you cannot tell.\n")?;
    let mut key = String::new();
    let mut answers = String::new();
    for (n, ((id, i), stratum)) in chosen.iter().enumerate() {
        let item = n + 1;
        let r = &requests[id];
        let mut guidance = between(&r.prompt, &format!("<guidance id=\"g{}\">\n", i + 1), "\n</guidance>").context("guidance block")?.to_string();
        // What the judge is told about a deterministic trigger (I7), so the
        // labeller knows it too.
        if let Some(why) = r.parts.reasons.get(*i).filter(|w| !w.is_empty()) {
            guidance.push_str(&format!("\nProposed because: {}", why.replace('<', "‹")));
        }
        let conversation = between(&r.prompt, "<conversation>\n", "\n</conversation>").context("conversation block")?;
        writeln!(md, "## {item}\n\nlane `{}` · way `{}`\n\nGuidance:\n~~~~text\n{guidance}\n~~~~\nConversation:\n~~~~text\n{conversation}\n~~~~\n", r.lane, r.ways[*i])?;
        let k = Key { item, scan_id: id.clone(), candidate: i + 1, way: r.ways[*i].clone(), lane: r.lane.clone(), stratum: stratum.to_string() };
        writeln!(key, "{}", serde_json::to_string(&k)?)?;
        writeln!(answers, "{item} ")?;
    }
    let strata = serde_json::to_string_pretty(&sizes)?;
    for (name, text) in [("labels.key.jsonl", &key), ("labels.strata.json", &strata)] {
        unchanged(&dir.join(name), text)?;
    }
    std::fs::write(dir.join("labels.md"), md)?;
    std::fs::write(dir.join("labels.key.jsonl"), key)?;
    std::fs::write(dir.join("labels.strata.json"), strata)?;
    let answers_path = dir.join("labels.answers.txt");
    if answers_path.exists() {
        eprintln!("{} exists; left as it is", answers_path.display());
    } else {
        std::fs::write(answers_path, answers)?;
    }
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, s) in &chosen {
        *by.entry(s).or_default() += 1;
    }
    println!("{} items: {by:?}; strata in all {} pairs: {sizes:?}", chosen.len(), sizes.values().sum::<usize>());
    Ok(())
}

const SPLIT_HEADER: &str = "item\tstratum\tway\tsplit";

/// Refuses when `path` exists and holds other text than `text`. The
/// answers file and the split are keyed by item number, so a key built
/// from a different set (after a trial-1 chunk was run again, say) would
/// move items under the answers already given.
fn unchanged(path: &Path, text: &str) -> Result<()> {
    match std::fs::read_to_string(path) {
        Ok(old) if old != text => bail!(
            "{} exists and the labelling set has changed since it was written; the answers and the split are keyed by its item numbers. Move labels.key.jsonl, labels.strata.json, labels.answers.txt and labels.split.tsv aside to start a new set",
            path.display()
        ),
        _ => Ok(()),
    }
}

/// Each item's half, `dev` or `test`, from `labels.split.tsv`, written
/// first when it is missing. A file in the older format, split by item
/// rather than by way, is refused: dev tuning against it has seen test
/// items of the same ways.
fn split(dir: &Path, keys: &HashMap<usize, Key>) -> Result<HashMap<usize, String>> {
    let path = dir.join("labels.split.tsv");
    if !path.exists() {
        let items: Vec<(usize, &str)> = keys.values().map(|k| (k.item, k.way.as_str())).collect();
        let half = score::split_by_way(&items);
        let mut rows: Vec<&Key> = keys.values().collect();
        rows.sort_by_key(|k| k.item);
        let mut text = format!("{SPLIT_HEADER}\n");
        let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for k in rows {
            text.push_str(&format!("{}\t{}\t{}\t{}\n", k.item, k.stratum, k.way, half[&k.item]));
            *counts.entry((k.stratum.as_str(), half[&k.item])).or_default() += 1;
        }
        std::fs::write(&path, text)?;
        eprintln!("wrote {}, split by way: {counts:?}", path.display());
    }
    let text = std::fs::read_to_string(&path)?;
    if text.lines().next() != Some(SPLIT_HEADER) {
        bail!("{} splits items one by one, so a way's items sit in both halves; move it aside and score again to split by way (tuning done on the old dev half has seen test items of the same ways)", path.display());
    }
    text.lines()
        .skip(1)
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Ok((f[0].parse()?, f.get(3).context("a split row without its split")?.to_string()))
        })
        .collect()
}

/// Each arm's precision, misfires, TNR and recall from the operator's
/// labels, weighted by stratum, and with `misses` one arm's errors by way.
pub fn score(dir: &Path, labels: &Path, half: &str, misses: Option<&str>, per_trial: bool) -> Result<()> {
    anyhow::ensure!(matches!(half, "dev" | "test" | "all"), "--split is dev, test or all");
    let requests = results::requests(dir)?;
    let verdicts = verdicts(dir, &requests)?;
    let keys: HashMap<usize, Key> = std::fs::read_to_string(dir.join("labels.key.jsonl"))?
        .lines()
        .map(|l| serde_json::from_str::<Key>(l).map(|k| (k.item, k)))
        .collect::<Result<_, _>>()?;
    let sizes: BTreeMap<String, usize> = serde_json::from_str(&std::fs::read_to_string(dir.join("labels.strata.json"))?)?;
    let mut label: BTreeMap<usize, bool> = BTreeMap::new();
    let (mut unsure, mut blank) = (0, 0);
    for (no, line) in std::fs::read_to_string(labels)?.lines().enumerate() {
        let mut parts = line.split_whitespace();
        let Some(item) = parts.next() else { continue };
        if item.starts_with('#') {
            continue;
        }
        let item: usize = item.parse().with_context(|| format!("line {}: not an item number", no + 1))?;
        if !keys.contains_key(&item) {
            bail!("line {}: no item {item}", no + 1);
        }
        match parts.next().map(str::to_ascii_lowercase).as_deref() {
            Some("y") => drop(label.insert(item, true)),
            Some("n") => drop(label.insert(item, false)),
            Some("?") => unsure += 1,
            None => blank += 1,
            Some(other) => bail!("line {}: {other} is not y, n or ?", no + 1),
        }
    }
    if half != "all" {
        let halves = split(dir, &keys)?;
        label.retain(|item, _| halves.get(item).map(String::as_str) == Some(half));
    }
    // A labelled item stands for its label stratum and its request stratum
    // (`score`'s module documentation has the weights).
    let mut labelled: BTreeMap<&str, usize> = BTreeMap::new();
    for item in label.keys() {
        *labelled.entry(keys[item].stratum.as_str()).or_default() += 1;
    }
    let label_weight = |s: &str| labelled.get(s).map_or(0.0, |l| sizes.get(s).copied().unwrap_or(0) as f64 / *l as f64);
    let request_weights = match std::fs::read_to_string(dir.join("strata.tsv")) {
        Ok(text) => Some(score::request_weights(&text)),
        Err(_) => None,
    };
    let request_weight = |id: &str| -> Result<f64> {
        let Some(w) = &request_weights else { return Ok(1.0) };
        let r = &requests[id];
        w.get(&(r.lane.clone(), r.stratum.clone())).copied().with_context(|| format!("strata.tsv has no weight for {} {}", r.lane, r.stratum))
    };
    let weights: HashMap<usize, f64> = label.keys().map(|i| Ok((*i, request_weight(&keys[i].scan_id)? * label_weight(&keys[i].stratum)))).collect::<Result<_>>()?;
    println!("split {half}: labelled y/n: {} ({:?}); `?`: {unsure}; blank: {blank}; stratum sizes: {sizes:?}", label.len(), labelled);
    match &request_weights {
        Some(_) => println!("requests weighted by their stratum's pool over its take (strata.tsv), so the rates estimate the window's traffic"),
        None => println!("no strata.tsv: requests are unweighted, so the rates describe the sampled requests, not live traffic"),
    }
    for s in sizes.keys().filter(|s| !labelled.contains_key(s.as_str())) {
        println!("warning: no labelled item in stratum {s}; it is left out of the rates");
    }
    let mut modes: BTreeMap<&str, usize> = BTreeMap::new();
    for item in label.keys() {
        *modes.entry(requests[&keys[item].scan_id].live_mode.as_str()).or_default() += 1;
    }
    let off_enforce: usize = modes.iter().filter(|(m, _)| **m != "enforce").map(|(_, k)| k).sum();
    if off_enforce > 0 {
        println!("live gate mode of the labelled items' scans: {modes:?}. Every arm is scored as an enforcing gate; in shadow mode the live gate blocked nothing, and a scan where every candidate passed shows no mode");
    }
    let yes: f64 = label.iter().filter(|(_, y)| **y).map(|(i, _)| weights[i]).sum();
    let no: f64 = label.iter().filter(|(_, y)| !**y).map(|(i, _)| weights[i]).sum();
    println!("weighted relevant share: {:.1}%\n", 100.0 * yes / (yes + no).max(f64::MIN_POSITIVE));
    // Precision first (#1420): a misfire costs every reader
    // context; a random miss gets another chance on a later turn, a
    // systematic one does not, so recall is a floor check.
    println!("Precision: the share of an arm's passes labelled y. Misfires: the arm's passes labelled n, per 100 candidates. TNR: the share of n items it blocks. Recall: the share of y items it passes, a floor check. In brackets, the 95% bootstrap interval over {BOOTSTRAP_REPS} resamples that draw whole ways within each label stratum; it leaves out the variance of the request draw.\n");
    println!("Split: labelled items whose trials did not all agree (2–1 over three), the near-threshold ones. Fallback: the share of the scored trials whose reply failed to parse or came after the lane's deadline, scored as the live gate's enforce-mode fallback verdict.\n");
    println!("| Arm | precision | misfires per 100 | TNR | recall (floor) | items scored | split | fallback |");
    println!("|---|---|---|---|---|---|---|---|");
    // An arm's verdict is the majority over its trials; `which` picks one
    // trial instead.
    let scored = |arm: &str, which: Option<u32>| {
        let (mut items, mut split, mut fallback, mut ran) = (Vec::new(), 0usize, 0usize, 0usize);
        for (item, truth) in &label {
            let k = &keys[item];
            let Some(list) = verdicts.get(&(arm.to_string(), k.scan_id.clone())) else { continue };
            let i = k.candidate - 1;
            let trials: Vec<&score::Trial> = match which {
                Some(t) => list.iter().filter(|x| x.trial == t).collect(),
                None => list.iter().collect(),
            };
            let Some(first) = trials.first() else { continue };
            let pass = if which.is_some() { first.p[i] >= THRESHOLD } else { score::majority(list, i) };
            let (passed, n) = score::passes(list, i);
            split += usize::from(n > 1 && passed != 0 && passed != n);
            fallback += trials.iter().filter(|x| x.fallback).count();
            ran += trials.len();
            items.push(score::Item { truth: *truth, pass, weight: weights[item], group: k.stratum.clone(), cluster: k.way.clone() });
        }
        (items, split, score::share(fallback, ran))
    };
    let row = |name: String, (items, split, fallback): (Vec<score::Item>, usize, String)| {
        let r = score::rates(&items);
        let ci = score::bootstrap(&items, BOOTSTRAP_REPS, 0x1420);
        let cell = |k: usize, pct: bool| match (r.all()[k], ci[k]) {
            (Some(v), Some((lo, hi))) if pct => format!("{:.1}% [{:.1}–{:.1}]", 100.0 * v, 100.0 * lo, 100.0 * hi),
            (Some(v), Some((lo, hi))) => format!("{v:.1} [{lo:.1}–{hi:.1}]"),
            _ => "–".into(),
        };
        println!("| {name} | {} | {} | {} | {} | {} | {split} | {fallback} |", cell(0, true), cell(1, false), cell(2, true), cell(3, true), items.len());
    };
    for arm in ORDER {
        let r = scored(arm, None);
        if r.0.is_empty() {
            continue;
        }
        let ntrials = label.keys().filter_map(|i| verdicts.get(&(arm.to_string(), keys[i].scan_id.clone()))).map(Vec::len).max().unwrap_or(0);
        row(if ntrials > 1 { format!("{arm} (majority of {ntrials})") } else { arm.to_string() }, r);
        if per_trial && ntrials > 1 {
            for t in 1..=ntrials as u32 {
                row(format!("{arm} trial {t}"), scored(arm, Some(t)));
            }
        }
    }
    if let Some(arm) = misses {
        println!("\n## {arm}: misses and misfires, by way and lane (split {half}, unweighted item counts)\n");
        let mut groups: BTreeMap<(&str, &str, &str), Vec<usize>> = BTreeMap::new();
        for (item, truth) in &label {
            let k = &keys[item];
            let Some(list) = verdicts.get(&(arm.to_string(), k.scan_id.clone())) else { continue };
            let pass = score::majority(list, k.candidate - 1);
            let kind = match (*truth, pass) {
                (true, false) => "miss",
                (false, true) => "misfire",
                _ => continue,
            };
            groups.entry((kind, k.way.as_str(), k.lane.as_str())).or_default().push(*item);
        }
        println!("| kind | way | lane | count | items | |");
        println!("|---|---|---|---|---|---|");
        let mut rows: Vec<_> = groups.into_iter().collect();
        rows.sort_by(|a, b| a.0 .0.cmp(b.0 .0).then(b.1.len().cmp(&a.1.len())).then(a.0.cmp(&b.0)));
        for ((kind, way, lane), items) in rows {
            let mark = if items.len() >= 2 { "possibly systematic" } else { "" };
            let list = items.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(", ");
            println!("| {kind} | {way} | {lane} | {} | {list} | {mark} |", items.len());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_key_is_refused_and_the_same_key_is_not() {
        let dir = std::env::temp_dir().join(format!("judge-bench-labels-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("labels.key.jsonl");
        assert!(unchanged(&path, "a").is_ok(), "no file yet");
        std::fs::write(&path, "a").unwrap();
        assert!(unchanged(&path, "a").is_ok(), "the same key");
        assert!(unchanged(&path, "b").unwrap_err().to_string().contains("has changed"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
