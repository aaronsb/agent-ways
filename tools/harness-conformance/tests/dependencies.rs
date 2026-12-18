// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The separation between harnesses, checked on each binary's resolved
//! dependency tree.
//!
//! Every core crate is listed once, in [`CORE`], and reaches no harness's
//! adapter; each host reaches only its own harness's adapter. The test reads
//! the workspace's crates and their path dependencies from `cargo metadata
//! --no-deps`, which needs no registry, and follows them transitively.
//! Every crate it forbids is a workspace crate, and a registry crate cannot
//! depend on one, so the path graph is the whole story. Dev-dependencies
//! are skipped: a binary does not link them.
//!
//! The attend core crates reach `claude-sessions` today through
//! `attend-presence`, whose Claude Code readers are to move into the Claude
//! Code adapter. Each such edge is listed in [`EXCEPTIONS`]
//! with its reason and issue; the list may only shrink, and an exception
//! that no longer holds fails until it is removed.
//!
//! The transcript readers are modules of harness-claude, not crates of
//! their own, so the test cannot name them; forbidding harness-claude and
//! claude-sessions keeps them out. The ways engine core, ways-core, must
//! reach neither, so the Codex host can link it for ways guidance (#1477)
//! without linking Claude Code's transcripts (#1482). The judge's question
//! and its verdicts, judge-core, must reach no harness adapter at all.
//!
//! References:
//! - ADR-420 item 1: dependency tests hold the separation in both
//!   directions, on each binary's resolved tree, and the Claude Code parts
//!   of attend-presence move into the Claude Code adapter.
//! - ADR-420 item 8, increment 7: transcripts and usage live only in
//!   harness-claude.
//! - ADR-520 item 8: one crate lists the core crates once, and adding an
//!   adapter adds a row.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// The crates every harness shares, which reach no adapter.
const CORE: &[&str] = &[
    "harness-api",
    "activation-core",
    "host-process",
    "hook-host",
    "ways-core",
    "ways-hooks",
    "judge-core",
    "agent-settings",
    "attend-presence",
    "attend-state",
    "attend-groups",
    "attend-membership",
    "attend-instances",
    "attend-config",
];

/// Each harness's adapter crates. Adding a harness adds a row.
const ADAPTERS: &[(&str, &[&str])] = &[("claude-code", &["harness-claude", "claude-sessions"]), ("codex", &["harness-codex"])];

/// Each host binary and the harness it serves.
const HOSTS: &[(&str, &str)] = &[("ways", "claude-code"), ("attend", "claude-code"), ("agent-ways-codex", "codex")];

/// A core crate that reaches an adapter today: the crate, the adapter, the
/// reason, and the issue that removes the edge.
const EXCEPTIONS: &[(&str, &str, &str, &str)] = &[
    ("attend-presence", "claude-sessions", "the session record walk, is_claude and the enrollment line read Claude Code's session records (ADR-420 item 1)", "#1479"),
    ("attend-state", "claude-sessions", "through attend-presence", "#1479"),
    ("attend-groups", "claude-sessions", "through attend-presence", "#1479"),
    ("attend-membership", "claude-sessions", "through attend-presence", "#1479"),
    ("attend-instances", "claude-sessions", "through attend-presence", "#1479"),
    ("attend-config", "claude-sessions", "it reads the home directory through claude-sessions, which belongs in host-neutral code", "#1479"),
];

/// Each workspace package's name and the names of the workspace packages
/// it depends on by path, dev-dependencies left out.
fn path_graph() -> BTreeMap<String, Vec<String>> {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../Cargo.toml");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let out = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1", "--manifest-path", manifest])
        .output()
        .expect("cargo metadata runs");
    assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
    let meta: Value = serde_json::from_slice(&out.stdout).expect("cargo metadata prints JSON");
    let packages = meta["packages"].as_array().expect("packages");
    // A path dependency names its directory; map directories to package names.
    let dir_of = |p: &Value| p["manifest_path"].as_str().unwrap().trim_end_matches("/Cargo.toml").to_string();
    let names: BTreeMap<String, String> = packages.iter().map(|p| (dir_of(p), p["name"].as_str().unwrap().to_string())).collect();
    packages
        .iter()
        .map(|p| {
            let deps = p["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d["kind"].as_str() != Some("dev"))
                .filter_map(|d| d["path"].as_str())
                .filter_map(|path| names.get(path).cloned())
                .collect();
            (p["name"].as_str().unwrap().to_string(), deps)
        })
        .collect()
}

/// `root` and every workspace package it reaches.
fn reach(graph: &BTreeMap<String, Vec<String>>, root: &str) -> BTreeSet<String> {
    assert!(graph.contains_key(root), "no workspace package {root}");
    let mut seen = BTreeSet::new();
    let mut todo = vec![root.to_string()];
    while let Some(name) = todo.pop() {
        if seen.insert(name.clone()) {
            todo.extend(graph.get(&name).into_iter().flatten().cloned());
        }
    }
    seen
}

fn assert_links_none(graph: &BTreeMap<String, Vec<String>>, binary: &str, forbidden: &[&str]) {
    let linked = reach(graph, binary);
    let found: Vec<&&str> = forbidden.iter().filter(|f| linked.contains(**f)).collect();
    assert!(found.is_empty(), "{binary} links {found:?}; its tree: {linked:?}");
}

fn all_adapters() -> Vec<&'static str> {
    ADAPTERS.iter().flat_map(|(_, crates)| crates.iter().copied()).collect()
}

/// Every core crate reaches no adapter, apart from the listed exceptions,
/// and every exception still holds.
#[test]
fn no_core_crate_reaches_an_adapter() {
    let graph = path_graph();
    let mut found = Vec::new();
    for core in CORE {
        let linked = reach(&graph, core);
        for adapter in all_adapters() {
            if linked.contains(adapter) && !EXCEPTIONS.iter().any(|(c, a, ..)| c == core && *a == adapter) {
                found.push(format!("{core} reaches {adapter}"));
            }
        }
    }
    assert!(found.is_empty(), "core crates reach adapters: {found:?}");
    for (core, adapter, _, issue) in EXCEPTIONS {
        assert!(CORE.contains(core), "the exception names {core}, which is not a core crate");
        assert!(reach(&graph, core).contains(*adapter), "{core} no longer reaches {adapter}: remove its exception ({issue})");
    }
    // Every core crate and adapter is a workspace package, so the check is
    // not vacuous for a misspelt name.
    for name in CORE.iter().chain(all_adapters().iter()) {
        assert!(graph.contains_key(*name), "no workspace package {name}");
    }
}

/// Each host reaches its own harness's adapter and no other's.
#[test]
fn each_host_reaches_only_its_own_harness_s_adapter() {
    let graph = path_graph();
    for (host, harness) in HOSTS {
        let others: Vec<&str> = ADAPTERS.iter().filter(|(h, _)| h != harness).flat_map(|(_, c)| c.iter().copied()).collect();
        assert_links_none(&graph, host, &others);
        let own = ADAPTERS.iter().find(|(h, _)| h == harness).expect("a known harness").1;
        let linked = reach(&graph, host);
        assert!(own.iter().any(|a| linked.contains(*a)), "{host} links none of its own adapter {own:?}, so the check is vacuous");
    }
}

#[test]
fn the_codex_host_links_nothing_of_claude_code() {
    let graph = path_graph();
    assert_links_none(&graph, "agent-ways-codex", &["harness-claude", "claude-sessions"]);
    // The check reaches through the adapter, so it is not vacuous.
    let linked = reach(&graph, "agent-ways-codex");
    for expected in ["harness-codex", "hook-host", "harness-api", "ways-hooks"] {
        assert!(linked.contains(expected), "{expected} missing from {linked:?}");
    }
}

#[test]
fn the_claude_code_hosts_link_nothing_of_codex() {
    let graph = path_graph();
    for binary in ["ways", "attend"] {
        assert_links_none(&graph, binary, &["harness-codex", "agent-ways-codex"]);
    }
    // attend reaches claude-sessions, so a planted edge would be seen.
    assert!(reach(&graph, "attend").contains("claude-sessions"));
}

#[test]
fn the_ways_engine_core_links_nothing_of_claude_code() {
    let graph = path_graph();
    assert_links_none(&graph, "ways-core", &["harness-claude", "claude-sessions"]);
    // ways-core reaches the capability types, and harness-claude reaches
    // ways-core and claude-sessions, so an edge planted in either
    // direction would be seen.
    assert!(reach(&graph, "ways-core").contains("harness-api"));
    let adapter = reach(&graph, "harness-claude");
    assert!(adapter.contains("ways-core") && adapter.contains("claude-sessions"));
}

#[test]
fn the_shared_ways_operation_links_no_adapter_and_both_hosts_link_it() {
    let graph = path_graph();
    assert_links_none(&graph, "ways-hooks", &["harness-claude", "claude-sessions", "harness-codex"]);
    // Both hosts reach it, so an edge planted from it to an adapter would
    // be seen from each.
    for host in ["agent-ways-codex", "ways"] {
        assert!(reach(&graph, host).contains("ways-hooks"), "{host} does not link ways-hooks");
    }
}

/// The judge's question and its verdicts serve every harness, so the
/// crate that holds them links no harness adapter.
///
/// References:
/// - ADR-714 §1: one judge abstraction in agent-ways for every harness.
#[test]
fn the_judge_core_links_no_harness_adapter() {
    let graph = path_graph();
    let adapters = ["claude-sessions", "harness-claude", "harness-codex"];
    assert_links_none(&graph, "judge-core", &adapters);
    // Each adapter is a workspace package, so an edge planted from
    // judge-core to one would be seen; ways-agent-core links judge-core
    // beside claude-sessions, so the edge it must not have is one step away.
    for adapter in adapters {
        assert!(graph.contains_key(adapter), "no workspace package {adapter}");
    }
    let core = reach(&graph, "ways-agent-core");
    assert!(core.contains("judge-core") && core.contains("claude-sessions"));
}
