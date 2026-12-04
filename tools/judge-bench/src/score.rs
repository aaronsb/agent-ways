// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The arithmetic behind the bench's numbers, kept apart from the file
//! reading and the printing so each piece has its own tests: verdicts per
//! trial, the majority over trials, the pass/block tally of two arms, and
//! nearest-rank percentiles.

use std::collections::HashMap;

use crate::report::Call;
use crate::select::THRESHOLD;

/// One trial's P(yes) per candidate for one arm and request.
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    pub trial: u32,
    pub p: Vec<f64>,
}

/// The trials of each arm and scan id, in trial order.
pub type Trials = HashMap<(String, String), Vec<Trial>>;

/// The trials of `calls`, for the replies that parsed.
pub fn trials<'a>(calls: impl IntoIterator<Item = &'a Call>) -> Trials {
    let mut t: Trials = HashMap::new();
    for c in calls {
        if let Ok(p) = &c.parsed {
            t.entry((c.arm.clone(), c.id.clone())).or_default().push(Trial { trial: c.trial, p: p.clone() });
        }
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
        ps.iter().enumerate().map(|(i, p)| Trial { trial: i as u32 + 1, p: vec![*p] }).collect()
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
