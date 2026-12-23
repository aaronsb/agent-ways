// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Resolving the calling process to a session.

use crate::{HarnessKind, Resolution};

/// One harness's answer to "which session is this process". An adapter
/// implements it from its own evidence, such as Claude Code's session
/// records; the generic resolver implements it from the
/// [`crate::Descriptor`]s and attend's mapping.
///
/// Listing a harness's sessions, the other half of Discover, joins this
/// trait with the roster that reads it.
///
/// References:
/// - ADR-420 item 2, Discover: the four answers.
pub trait Discover {
    /// What this harness's evidence says about process `pid`.
    /// [`Resolution::NoHarness`] when it finds no sign of the harness.
    fn resolve(&self, pid: u32) -> Resolution;
}

/// Ask `resolvers` about `pid` in order, and give the first answer that
/// found a harness; [`Resolution::NoHarness`] when none did. A resolver
/// after the one that answers is not asked, so a harness found first wins
/// over evidence of another, as Claude Code's session record wins over a
/// `CODEX_THREAD_ID` that a Claude Code session started from a Codex shell
/// inherits.
pub fn resolve_first(resolvers: &[&dyn Discover], pid: u32) -> Resolution {
    resolvers.iter().map(|r| r.resolve(pid)).find(|r| *r != Resolution::NoHarness).unwrap_or(Resolution::NoHarness)
}

/// `said`, what a process's variables and attend's registry say of it, held
/// to `nearest`, the harness whose process comes first above it. That harness
/// owns the process, so evidence of another harness, such as a variable
/// inherited from an outer session, binds nothing: the process is unbound in
/// `nearest`. With no harness process seen, `said` stands.
///
/// References:
/// - ADR-420 item 2, Discover: the nearest harness process owns the caller,
///   and conflicting evidence selects no session.
pub fn hold_to_nearest(nearest: Option<HarnessKind>, said: Resolution) -> Resolution {
    let Some(harness) = nearest.filter(|h| said.harness() != Some(*h)) else { return said };
    let why = match said.harness() {
        Some(other) => format!("its shell names a {other} session"),
        None => format!("{} is unset", harness.registered().session_var),
    };
    Resolution::Unbound { harness, reason: format!("this process runs under {harness}, and nothing binds it to one of its sessions: {why}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Fixed(Resolution, Cell<u32>);

    impl Discover for Fixed {
        fn resolve(&self, _pid: u32) -> Resolution {
            self.1.set(self.1.get() + 1);
            self.0.clone()
        }
    }

    fn fixed(r: Resolution) -> Fixed {
        Fixed(r, Cell::new(0))
    }

    #[test]
    fn the_first_resolver_that_finds_a_harness_answers() {
        let none = fixed(Resolution::NoHarness);
        let unbound = fixed(Resolution::Unbound { harness: HarnessKind::Codex, reason: "r".into() });
        let later = fixed(Resolution::Stale { harness: HarnessKind::Codex, reason: "s".into() });
        assert_eq!(resolve_first(&[&none, &unbound, &later], 1), unbound.0);
        assert_eq!(later.1.get(), 0, "a resolver after the answer is not asked");
        assert_eq!(resolve_first(&[&none, &none], 1), Resolution::NoHarness);
        assert_eq!(resolve_first(&[], 1), Resolution::NoHarness);
    }

    #[test]
    fn evidence_of_another_harness_than_the_nearest_binds_nothing() {
        use HarnessKind::{ClaudeCode, Codex};
        let codex = Resolution::Stale { harness: Codex, reason: "ended".into() };
        assert_eq!(hold_to_nearest(Some(Codex), codex.clone()), codex, "its own evidence stands");
        assert_eq!(hold_to_nearest(None, codex.clone()), codex, "no harness process seen");
        assert_eq!(hold_to_nearest(None, Resolution::NoHarness), Resolution::NoHarness);
        let reason = |r: Resolution, h| match r {
            Resolution::Unbound { harness, reason } if harness == h => reason,
            other => panic!("{other:?}"),
        };
        assert!(reason(hold_to_nearest(Some(ClaudeCode), codex), ClaudeCode).ends_with("its shell names a codex session"));
        assert!(reason(hold_to_nearest(Some(Codex), Resolution::NoHarness), Codex).ends_with("CODEX_THREAD_ID is unset"));
    }
}
