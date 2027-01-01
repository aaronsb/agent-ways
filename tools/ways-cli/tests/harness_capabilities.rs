// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways harness capabilities --json` prints the facility tables
//! harness-api declares, and `docs/reference/harness-capabilities.json`,
//! the copy `docs/scripts/features check` reads, holds the same document.
//!
//! References:
//! - ADR-520 item 7: features.yaml becomes a checked copy of the
//!   capability declaration.

use std::path::Path;
use std::process::Command;

#[test]
fn the_committed_capabilities_equal_what_ways_prints() {
    let out = Command::new(env!("CARGO_BIN_EXE_ways")).args(["harness", "capabilities", "--json"]).output().expect("run ways");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let printed: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(printed, harness_api::capabilities_json());
    // The committed copy is Linux's table: a harness can offer a facility on
    // one platform alone, as Codex's idle wake is.
    if !cfg!(target_os = "linux") {
        return;
    }
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/harness-capabilities.json");
    let committed: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&committed).expect("the committed copy")).expect("JSON");
    assert_eq!(
        committed, printed,
        "docs/reference/harness-capabilities.json is stale; write it again with `ways harness capabilities --json`"
    );
}

/// The home is named by `USERPROFILE` as well as `HOME`, since `ways`
/// reads `USERPROFILE` first on Windows (`agent_fmt::permissions::env_home_dir`),
/// and the run starts in the scratch home with no project named, so no
/// project configuration is read.
#[test]
fn detect_reports_every_harness_and_changes_nothing() {
    let home = std::env::temp_dir().join(format!("ways-detect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ways"))
        .args(["manage", "detect", "--json"])
        .current_dir(&home)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env_remove("CLAUDE_PROJECT_DIR")
        .env_remove("PWD")
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_STATE_HOME", home.join(".state"))
        .env("XDG_DATA_HOME", home.join(".data"))
        .env("PATH", home.join("bin"))
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .expect("run ways");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let found: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    let names: Vec<&str> = found.as_array().unwrap().iter().map(|d| d["harness"].as_str().unwrap()).collect();
    assert_eq!(names, ["claude-code", "codex"]);
    assert!(found.as_array().unwrap().iter().all(|d| d["program"].is_null() && d["home_exists"] == false), "{found}");
    let left: Vec<_> = std::fs::read_dir(&home).unwrap().flatten().map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "detect wrote {left:?}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn every_facility_has_an_interface_review() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/harness-interfaces.md");
    let review = std::fs::read_to_string(path).expect("the harness interface review");
    let rows: Vec<_> = review.lines().filter_map(|line| line.strip_prefix("| `")).map(|line| {
        let (facility, cells) = line.split_once("` | ").expect("facility row");
        let (contract, check) = cells.split_once(" | ").expect("contract and verification");
        assert!(!contract.trim().is_empty() && !check.trim_end_matches('|').trim().is_empty(), "{facility}");
        facility
    }).collect();
    assert_eq!(rows, harness_api::Facility::ALL.map(|f| f.as_str()));
}
