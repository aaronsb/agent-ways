// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend peer whoami` and `attend peer status` name both roots they use.
//!
//! Presence lives under the cache root and messages under the state root.
//! Two processes with different `XDG_CACHE_HOME` see neither each other
//! nor an error. Two that share the cache but not `XDG_STATE_HOME` list
//! each other as live while messages land where the other never reads.
//! Either split shows only when both roots are visible.

use std::path::Path;
use std::process::Command;

fn stdout_of(args: &[&str], cache: &Path, state: &Path, home: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_attend"))
        .args(args)
        .env("HOME", home)
        .env("XDG_CACHE_HOME", cache)
        .env("XDG_STATE_HOME", state)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env_remove("CLAUDE_SESSION_ID")
        .output()
        .expect("run attend");
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn whoami_and_status_print_the_cache_and_state_roots() {
    let home = std::env::temp_dir().join(format!("attend-cache-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    // Long, as a TMPDIR or a deep home makes it: the row must not be cut.
    let cache = home.join(format!("elsewhere-cache-{}", "deep".repeat(30)));
    let state = home.join(format!("elsewhere-state-{}", "deep".repeat(30)));
    let cache_root = format!("cache: {}", cache.join("attend").display());
    let state_root = format!("state: {}", state.join("attend").display());

    let whoami = stdout_of(&["peer", "whoami"], &cache, &state, &home);
    assert!(whoami.contains(&cache_root), "whoami does not print {cache_root}: {whoami}");
    assert!(whoami.contains(&state_root), "whoami does not print {state_root}: {whoami}");
    let status = stdout_of(&["peer", "status"], &cache, &state, &home);
    assert!(status.contains(&cache_root), "status does not print {cache_root}: {status}");
    assert!(status.contains(&state_root), "status does not print {state_root}: {status}");

    let json = stdout_of(&["peer", "status", "--json"], &cache, &state, &home);
    let v: serde_json::Value = serde_json::from_str(&json).expect("status --json parses");
    let field = |k: &str| v[k].as_str().map(str::to_owned);
    assert_eq!(field("cache"), Some(cache.join("attend").to_string_lossy().into_owned()), "{json}");
    assert_eq!(field("state"), Some(state.join("attend").to_string_lossy().into_owned()), "{json}");
    std::fs::remove_dir_all(&home).ok();
}
