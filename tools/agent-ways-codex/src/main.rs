// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `agent-ways-codex`: Codex's hook host, for the attend and the ways hook
//! events alike.
//!
//! Codex runs this binary for each hook event it is registered on, with
//! the event's payload on stdin. The binary is a composition root and
//! nothing more: the Codex adapter decodes the payload and renders the
//! output, hook-host does the I/O, the deadline and the budget, and the
//! shared operations in [`OPERATIONS`] decide what the output says. The
//! binary holds no logic of its own.
//!
//! References:
//! - ADR-420 item 1: one thin Codex host serves both the ways and the
//!   attend hook events, and only a binary's entry point chooses adapters.

use harness_api::{HookEvent, HookOutput};
use hook_host::{Deadline, HostError, Operation, Part};

/// The shared operations, in the order they run on every event. Each one
/// matches on the event's kind and returns an empty output for a kind it
/// does not handle. hook-host joins their outputs into one response under
/// Codex's budget, giving each operation only the bytes still free.
///
/// The shared operations are the ones every harness's host calls: the ways
/// engine's injection (#1477), then attend's turn-boundary drain (#1474,
/// #1481). Until the drain arrives, a placeholder holds its place.
///
/// References:
/// - ADR-420 item 1: several hooks on one event run in a fixed order and
///   return one bounded response.
static OPERATIONS: [Operation; 2] = [ways_guidance, attend_not_yet];

/// The ways engine's injection, on the event as Codex's tool mapping turns
/// it into the tools the engine reads.
fn ways_guidance(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    ways_hooks::inject(harness_api::HarnessKind::Codex, &harness_codex::map_tools(event), deadline, budget)
}

/// Stands in for attend's drain: it returns an empty output, so a Stop
/// writes `{}`.
fn attend_not_yet(_: &HookEvent, _: &Deadline, budget: usize) -> Part {
    Part::new(HookOutput::new(budget))
}

fn main() {
    // The release profile aborts on a panic; the hook exits first, with
    // the code the adapter gives a failed operation.
    hook_host::exit_on_panic(harness_codex::HOST_NAME, harness_codex::exit_code(&Err(HostError::OperationFailed)));
    let result = harness_codex::host().run(std::io::stdin().lock(), std::io::stdout().lock(), &OPERATIONS);
    if let Err(e) = &result {
        hook_host::log(harness_codex::HOST_NAME, e);
    }
    std::process::exit(harness_codex::exit_code(&result));
}
