// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways manage detect`: which harnesses this host has, read from each
//! harness's registry row, so it needs no adapter.
//!
//! References:
//! - ADR-520 item 2: detection reports each harness in the registry: its
//!   program on `PATH` and its version, whether its home exists, and
//!   whether a target records it.

use activation_core::detect::{detect, Detected};
use anyhow::Result;

/// Every harness in the registry, as this host has it.
pub fn all() -> Vec<Detected> {
    let path = std::env::var_os("PATH");
    let home = crate::util::home_dir();
    let targets: Vec<std::path::PathBuf> = crate::config::Config::load(&crate::util::project_dir()).targets().iter().map(|t| t.dir()).collect();
    let runner = activation_core::SystemRunner { timeout: std::time::Duration::from_secs(10) };
    let var = |name: &str| std::env::var(name).ok();
    harness_api::REGISTRY.iter().map(|d| detect(d, path.as_deref(), &home, &var, &targets, &runner)).collect()
}

/// One line per harness, or with `json` one JSON array.
pub fn run(json: bool) -> Result<()> {
    let found = all();
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(());
    }
    for d in &found {
        println!("{}", line(d));
    }
    Ok(())
}

fn line(d: &Detected) -> String {
    let program = match (&d.program, &d.version) {
        (Some(p), Some(v)) => format!("{} ({v})", p.display()),
        (Some(p), None) => format!("{} (no version printed)", p.display()),
        (None, _) => "not on PATH".to_string(),
    };
    let home = match &d.home {
        Some(h) if d.home_exists => format!("{} (present)", h.display()),
        Some(h) => format!("{} (absent)", h.display()),
        None => "not declared yet".to_string(),
    };
    let target = if d.target { "a target records it" } else { "no target records it" };
    format!("{}: program {program}; home {home}; {target}", d.name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_line_names_program_home_and_target() {
        let d = Detected {
            harness: harness_api::HarnessKind::Codex,
            name: "Codex",
            program: Some(PathBuf::from("/usr/bin/codex")),
            version: Some("codex-cli 0.178.0".into()),
            home: None,
            home_exists: false,
            target: false,
        };
        assert_eq!(line(&d), "Codex: program /usr/bin/codex (codex-cli 0.178.0); home not declared yet; no target records it");
    }
}
