// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The engine half of the suite: one set of scenarios every adapter runs,
//! and a stub adapter that answers unknown to everything.
//!
//! A [`Scenario`] is a small corpus, the project's options and a list of
//! [`Act`]s. After each act it says what the agent is shown, and for what an
//! adapter may show less, the reported fact that explains it ([`When`]). So
//! two adapters differ only where they report different facts. The runner is
//! `ways-cli/tests/engine_conformance.rs`, which has the `ways` binary and
//! both adapters.
//!
//! The stub ([`stub_host`], [`STUB`]) stands for the next harness. A session
//! belongs to a registered [`HarnessKind`], and the stub has no row of its
//! own, so its calls travel under Codex's: [`UNANSWERED`] lists the features
//! the engine asks that row for, and a test holds that it reports none of
//! them as supported. Everything else the engine learns of the stub comes in
//! the call.
//!
//! References:
//! - ADR-521 item 6: the same options and events give the same decisions,
//!   apart from differences a reported fact explains, and the stub is part
//!   of the suite.

use harness_api::{Descriptor, Facility, HarnessKind, HookEvent, HookEventKind, HookOutput, Limit, StartSource, Support, TextLimit, Thread, TurnUsage, Usage};
use hook_host::Host;
use std::time::Duration;

/// One thing that happens in a session.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    Start(StartSource),
    Prompt(&'static str),
    /// A shell command about to run.
    Shell(&'static str),
    /// A file about to be written, by its path in the project.
    Write(&'static str),
    /// The agent has read a way with `ways_read`.
    Read(&'static str),
    /// The subagent of this id is about to run this shell command.
    Subagent(&'static str, &'static str),
    /// The context is this full, in percent, from here on. No hook runs.
    Fill(u64),
    /// The harness compacts the context and runs no hook that says so.
    SilentCompaction,
}

/// The fact that decides whether an adapter shows a way.
#[derive(Clone, Copy, Debug)]
pub enum When {
    /// Every adapter shows it.
    Always,
    /// Shown where the harness reports this feature.
    Reports(Facility),
    /// Shown where a text of this many bytes, all ASCII, fits one hook.
    Fits(usize),
    /// Shown by none: the way is switched off, and the log says it would
    /// have fired.
    Discarded,
}

impl When {
    /// Whether the adapter that reports `support` and `text` shows the way.
    pub fn holds(self, support: fn(Facility) -> Support, text: Limit<TextLimit>) -> bool {
        match self {
            When::Always => true,
            When::Discarded => false,
            When::Reports(f) => support(f) == Support::Supported,
            When::Fits(bytes) => bytes <= text.known().map_or(hook_host::QUIET_BYTES, |t| t.max),
        }
    }
}

/// The name the core posture goes by in a scenario's steps.
pub const CORE: &str = "core";

/// The core posture of every scenario.
pub const CORE_BODY: &str = "Conformance core posture.";

/// An act, and the ways it shows.
pub type Step = (Act, &'static [(&'static str, When)]);

pub struct Scenario {
    pub name: &'static str,
    /// The project's `.agents/ways.yaml`.
    pub options: &'static str,
    /// Each way's id, its trigger lines and the size of its body in bytes.
    pub ways: &'static [(&'static str, &'static str, usize)],
    pub steps: &'static [Step],
}

const START: Act = Act::Start(StartSource::Startup);
const COMPACT: Act = Act::Start(StartSource::Compact);
const RESUME: Act = Act::Start(StartSource::Resume);
const POSTURE: &[(&str, When)] = &[(CORE, When::Always)];
const NOTHING: &[(&str, When)] = &[];
const OFF_WORD: &[(&str, When)] = &[("c/word", When::Discarded)];

/// The scenarios every adapter runs.
pub const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "each trigger shows its way once",
        options: "",
        ways: &[
            ("c/state", "trigger: session-start", 40),
            ("c/word", "pattern: \\bprobe\\b", 40),
            ("c/shell", "commands: ^printenv\\b", 40),
            ("c/file", "files: \\.txt$", 40),
        ],
        steps: &[
            (START, &[(CORE, When::Always), ("c/state", When::Always)]),
            (Act::Prompt("run the probe"), &[("c/word", When::Always)]),
            (Act::Prompt("run the probe again"), NOTHING),
            (Act::Shell("printenv HOME"), &[("c/shell", When::Always)]),
            (Act::Shell("printenv PATH"), NOTHING),
            (Act::Write("notes.txt"), &[("c/file", When::Always)]),
            (Act::Write("more.txt"), NOTHING),
            (Act::Prompt("nothing to match"), NOTHING),
        ],
    },
    Scenario {
        name: "a compaction brings back the posture, and only a way that was read",
        options: "",
        ways: &[("c/read", "pattern: \\bprobe\\b", 40), ("c/unread", "pattern: \\bprobe\\b", 40)],
        steps: &[
            (START, POSTURE),
            (Act::Prompt("run the probe"), &[("c/read", When::Always), ("c/unread", When::Always)]),
            (COMPACT, POSTURE),
            (Act::Prompt("run the probe"), NOTHING),
            (Act::Read("c/read"), NOTHING),
            (COMPACT, POSTURE),
            (Act::Prompt("run the probe"), NOTHING),
            (COMPACT, POSTURE),
            (Act::Prompt("run the probe"), &[("c/read", When::Always)]),
        ],
    },
    Scenario {
        name: "a compaction no hook reports brings nothing back",
        options: "",
        ways: &[("c/read", "pattern: \\bprobe\\b", 40)],
        steps: &[
            (START, POSTURE),
            (Act::Prompt("run the probe"), &[("c/read", When::Always)]),
            (Act::SilentCompaction, NOTHING),
            (Act::Read("c/read"), NOTHING),
            (Act::SilentCompaction, NOTHING),
            (Act::SilentCompaction, NOTHING),
            (Act::Prompt("run the probe"), NOTHING),
        ],
    },
    Scenario {
        name: "a resume shows what its window lacks, and nothing again",
        options: "",
        ways: &[("c/state", "trigger: session-start", 40)],
        steps: &[(RESUME, &[(CORE, When::Always), ("c/state", When::Always)]), (RESUME, NOTHING), (Act::Prompt("carry on"), NOTHING)],
    },
    Scenario {
        name: "each subagent is shown a way of its own",
        options: "",
        ways: &[("c/shell", "commands: ^printenv\\b", 40)],
        steps: &[
            (START, POSTURE),
            (Act::Fill(40), NOTHING),
            (Act::Shell("printenv HOME"), &[("c/shell", When::Always)]),
            (Act::Subagent("a1", "printenv HOME"), &[("c/shell", When::Always)]),
            (Act::Subagent("a1", "printenv PATH"), NOTHING),
            (Act::Subagent("a2", "printenv HOME"), &[("c/shell", When::Always)]),
            (Act::Shell("printenv PATH"), NOTHING),
        ],
    },
    Scenario {
        name: "subagents switched off are shown nothing",
        options: "subagents: false\n",
        ways: &[("c/shell", "commands: ^printenv\\b", 40)],
        steps: &[
            (START, POSTURE),
            (Act::Subagent("a1", "printenv HOME"), NOTHING),
            (Act::Shell("printenv HOME"), &[("c/shell", When::Always)]),
        ],
    },
    Scenario {
        name: "a full context shows its way where the harness says how full it is",
        options: "",
        ways: &[("c/full", "trigger: context-threshold\nthreshold: 80", 40)],
        steps: &[
            (START, POSTURE),
            (Act::Fill(79), NOTHING),
            (Act::Prompt("carry on"), NOTHING),
            (Act::Fill(80), NOTHING),
            (Act::Prompt("carry on"), &[("c/full", When::Reports(Facility::TokenPosition))]),
            (Act::Prompt("carry on"), NOTHING),
        ],
    },
    Scenario {
        name: "a way is shown where one hook has room for it",
        options: "",
        ways: &[
            ("c/small", "pattern: \\bsmall\\b", 1_500),
            ("c/middle", "pattern: \\bmiddle\\b", 5_000),
            ("c/large", "pattern: \\blarge\\b", 9_000),
        ],
        steps: &[
            (START, POSTURE),
            (Act::Prompt("a small one"), &[("c/small", When::Always)]),
            (Act::Prompt("a middle one"), &[("c/middle", When::Fits(5_000))]),
            (Act::Prompt("a large one"), &[("c/large", When::Fits(9_000))]),
        ],
    },
    Scenario {
        name: "a project that is switched off shows nothing",
        options: "enabled: false\n",
        ways: &[
            ("c/word", "pattern: \\bprobe\\b", 40),
            ("c/full", "trigger: context-threshold\nthreshold: 80", 40),
            ("c/shell", "commands: ^printenv\\b", 40),
            ("c/file", "files: \\.txt$", 40),
        ],
        steps: &[(START, NOTHING), (Act::Fill(95), NOTHING), (Act::Prompt("run the probe"), OFF_WORD), (Act::Shell("printenv"), &[("c/shell", When::Discarded)]), (Act::Write("notes.txt"), &[("c/file", When::Discarded)]), (Act::Prompt("run the probe"), NOTHING)],
    },
    Scenario {
        name: "a way switched off by name stays off",
        options: "ways:\n  c/word: false\n",
        ways: &[("c/word", "pattern: \\bprobe\\b", 40), ("c/other", "pattern: \\bprobe\\b", 40)],
        steps: &[(START, POSTURE), (Act::Prompt("run the probe"), &[("c/other", When::Always), ("c/word", When::Discarded)])],
    },
];

fn unknown(_: Facility) -> Support {
    Support::Unknown
}

/// The stub harness's row: every feature unknown.
pub const STUB: Descriptor = {
    let mut row = harness_api::REGISTRY[1];
    row.name = "Stub";
    row.facilities = unknown;
    row
};

/// The kind the stub's calls travel under.
pub const STUB_KIND: HarnessKind = STUB.harness;

/// The features the engine asks a session's registry row for. The scan in
/// `tests/literals.rs` holds the list to the sources.
pub const UNANSWERED: &[Facility] = &[Facility::Transcript, Facility::TokenPosition];

/// The stub's hook host. Its native payload is the neutral event itself, and
/// it knows neither what a hook may add nor how long one may take.
pub fn stub_host() -> Host<serde_json::Error, String> {
    Host {
        name: "stub",
        max_input_bytes: 1 << 20,
        deadline: Limit::Unknown,
        decode: |raw| serde_json::from_slice::<HookEvent>(raw),
        budget_bytes: |_: &HookEventKind| Limit::Unknown,
        render: |_: &HookEventKind, out: &HookOutput| Ok(serde_json::to_value(out).ok()),
    }
}

/// What an adapter reports of its limits, for [`check_limits`].
pub struct Reported<'a> {
    pub text: Limit<TextLimit>,
    pub time: Limit<Duration>,
    /// The adapter's usage reader, `None` for an adapter that has none.
    pub usage: Option<&'a dyn Usage>,
}

/// No limit is reported as 0, and nothing is reported of a session the
/// harness has no record of. `session` is an id no harness has seen.
pub fn check_limits(reported: &Reported<'_>, session: &str) -> Result<(), String> {
    if reported.text.known().is_some_and(|t| t.max == 0) {
        return Err("a text limit of 0 stands for unknown".into());
    }
    if reported.time == Limit::Known(Duration::ZERO) {
        return Err("a hook time of 0 stands for unknown".into());
    }
    let Some(usage) = reported.usage else { return Ok(()) };
    let thread = Thread { session_id: session, ..Thread::default() };
    let seen = usage.usage(&thread, harness_api::Owner::Own);
    if seen.is_known() {
        return Err(format!("a session with no record reports {seen:?}"));
    }
    check_usage(&usage.read(std::path::Path::new("/nonexistent/record"), harness_api::Owner::Own))
}

/// A reported window is never 0.
pub fn check_usage(usage: &Limit<TurnUsage>) -> Result<(), String> {
    match usage {
        Limit::Known(u) if u.window.known().is_some_and(|w| w.tokens == 0) => Err("a window of 0 stands for unknown".into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::{ContextWindow, CountSource, Over, Owner, TextUnit, WindowSource};
    use std::path::{Path, PathBuf};

    /// The stub answers unknown to everything, under a row that answers no
    /// feature the engine asks it for.
    #[test]
    fn the_stub_answers_unknown_to_everything() {
        assert!(Facility::ALL.iter().all(|f| STUB.support(*f) == Support::Unknown && STUB.require(*f).is_ok()));
        let host = stub_host();
        assert_eq!((host.deadline, (host.budget_bytes)(&HookEventKind::PreCompact)), (Limit::Unknown, Limit::Unknown));
        for f in UNANSWERED {
            assert_ne!(STUB_KIND.registered().support(*f), Support::Supported, "{f}: the stub would borrow an answer");
        }
        assert_eq!(check_limits(&Reported { text: Limit::Unknown, time: Limit::Unknown, usage: None }, "s"), Ok(()));
    }

    /// An adapter that sends 0 for what it does not know.
    struct Zero;

    impl Usage for Zero {
        fn record(&self, _: &Thread<'_>) -> Option<PathBuf> {
            Some("/x".into())
        }

        fn read(&self, _: &Path, _: Owner) -> Limit<TurnUsage> {
            let window = Limit::Known(ContextWindow { tokens: 0, source: WindowSource::Default });
            Limit::Known(TurnUsage { context_tokens: 0, model: None, source: CountSource::Reported, window })
        }
    }

    #[test]
    fn an_adapter_that_reports_0_for_unknown_fails() {
        let text = |max| Limit::Known(TextLimit { max, unit: TextUnit::Bytes, over: Over::Dropped });
        let one = Limit::Known(Duration::from_secs(1));
        let fails = |text, time, usage: Option<&dyn Usage>| check_limits(&Reported { text, time, usage }, "s").is_err();
        assert!(!fails(text(1), one, None));
        assert!(fails(text(0), one, None));
        assert!(fails(text(1), Limit::Known(Duration::ZERO), None));
        assert!(fails(text(1), one, Some(&Zero)));
        assert!(check_usage(&Zero.read(Path::new("/x"), Owner::Own)).is_err());
    }

    /// Every way a step names is in the scenario's corpus, so a misspelt id
    /// cannot pass as a way no adapter shows.
    #[test]
    fn each_scenario_names_only_its_own_ways() {
        for s in SCENARIOS {
            for (way, _) in s.steps.iter().flat_map(|(_, shown)| *shown) {
                assert!(*way == CORE || s.ways.iter().any(|(id, ..)| id == way), "{}: {way}", s.name);
            }
        }
    }
}
