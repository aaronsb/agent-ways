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

use harness_api::HookEvent;
use hook_host::{Deadline, HostError, Operation, Part};

/// The shared operations, in the order they run on every event. Each one
/// matches on the event's kind and returns an empty output for a kind it
/// does not handle. hook-host joins their outputs into one response under
/// Codex's budget, giving each operation only the bytes still free.
///
/// The shared operations are the ones every harness's host calls: the ways
/// engine's injection (#1477), and attend’s turn-boundary drain (#1474,
/// #1481).
///
/// References:
/// - ADR-420 item 1: several hooks on one event run in a fixed order and
///   return one bounded response.
static OPERATIONS: [Operation; 2] = [attend, ways_guidance];

/// The ways engine's injection, on the event as Codex's tool mapping turns
/// it into the tools the engine reads.
fn ways_guidance(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    ways_hooks::inject(harness_api::HarnessKind::Codex, &harness_codex::map_tools(event), deadline, budget)
}

fn attend(event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    attend_hooks::operation(harness_api::HarnessKind::Codex, event, deadline, budget)
}

fn print_spec() -> Result<(), String> {
    use std::path::PathBuf;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let protocol = harness_api::PROTOCOL_VERSION.to_string();
    if args != ["activation", "spec", "--protocol", &protocol] {
        return Err(format!("expected activation spec --protocol {protocol}"));
    }
    let user = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from).ok_or("missing user home")?;
    let target = harness_api::HarnessKind::Codex.registered().home_dir(&user, |k| std::env::var(k).ok()).ok_or("missing target")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = std::env::var_os("WAYS_ACTIVATION_APP").map(PathBuf::from)
        .or_else(|| exe.parent()?.parent().map(PathBuf::from)).ok_or("missing app")?;
    if !target.is_absolute() || !app.is_absolute() || !user.is_absolute() {
        return Err("activation requires absolute paths".into());
    }
    let spec = harness_codex::activation::spec(&app, &target, &user);
    println!("{}", serde_json::to_string(&spec).map_err(|e| e.to_string())?);
    Ok(())
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("approvals")) {
        let args: Vec<_> = std::env::args().skip(2).collect();
        let review = match args.as_slice() {
            [op] if op == "list" => false,
            [op] if op == "review" => true,
            _ => { eprintln!("expected approvals list or review"); std::process::exit(2); }
        };
        if let Err(e) = harness_codex::approvals::run(review) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("statusline")) {
        let script = std::env::args_os().nth(2).map(std::path::PathBuf::from);
        let Some(script) = script.filter(|p| p.is_absolute()) else {
            eprintln!("Expected an absolute status line executable path");
            std::process::exit(2);
        };
        if let Err(e) = harness_codex::statusline::serve(&script) {
            eprintln!("statusline: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("candidates")) {
        if let Err(e) = harness_codex::wake::candidates() {
            eprintln!("candidates: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("discover")) {
        if let Err(e) = harness_codex::wake::discover() {
            eprintln!("discover: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("wake")) {
        if let Err(e) = harness_codex::wake::serve() {
            eprintln!("wake: {e}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args_os().len() > 1 {
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--version")) {
            println!("agent-ways-codex {}", env!("CARGO_PKG_VERSION"));
        } else if let Err(e) = print_spec() {
            eprintln!("{e}");
            std::process::exit(2);
        }
        return;
    }
    // The release profile aborts on a panic; the hook exits first, with
    // the code the adapter gives a failed operation.
    hook_host::exit_on_panic(harness_codex::HOST_NAME, harness_codex::exit_code(&Err(HostError::OperationFailed)));
    let result = harness_codex::host().run(std::io::stdin().lock(), std::io::stdout().lock(), &OPERATIONS);
    if let Err(e) = &result {
        hook_host::log(harness_codex::HOST_NAME, e);
    }
    std::process::exit(harness_codex::exit_code(&result));
}
