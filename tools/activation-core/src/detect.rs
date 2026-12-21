// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Detection: which harnesses this host has, read only from what each
//! registry row names, so it needs no adapter linked.
//!
//! References:
//! - ADR-520 item 2: `ways manage detect` reports, for each harness in the
//!   registry, its program on `PATH` and its version, whether its home
//!   exists, and whether a target records it.

use crate::env::Runner;
use crate::link::same_path;
use harness_api::{Descriptor, HarnessKind};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// One harness, as this host has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Detected {
    pub harness: HarnessKind,
    pub name: &'static str,
    /// The program on `PATH`.
    pub program: Option<PathBuf>,
    /// The first line the program printed for its version arguments.
    pub version: Option<String>,
    /// The harness's home, when its descriptor declares one.
    pub home: Option<PathBuf>,
    pub home_exists: bool,
    /// Whether a target records the home.
    pub target: bool,
}

impl Detected {
    /// Whether the host has the harness: its program or its home.
    pub fn found(&self) -> bool {
        self.program.is_some() || self.home_exists
    }
}

/// The first file named `name` in `path` (a `PATH` value) that runs.
pub fn find_program(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let path = path?;
    std::env::split_paths(path).map(|dir| dir.join(name)).find(|p| runs(p))
}

fn runs(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file() || p.with_extension("exe").is_file() || p.with_extension("cmd").is_file()
    }
}

/// Detect the harness `d` describes. `path` is the `PATH` to search,
/// `user_home` the user's home folder, `var` reads an environment
/// variable, and `targets` are the homes the target list records.
pub fn detect(d: &Descriptor, path: Option<&OsStr>, user_home: &Path, var: &dyn Fn(&str) -> Option<String>, targets: &[PathBuf], runner: &dyn Runner) -> Detected {
    let program = find_program(d.program, path);
    let version = program.as_ref().and_then(|p| {
        let args: Vec<String> = d.version_args.iter().map(|a| a.to_string()).collect();
        let out = runner.run(&p.to_string_lossy(), &args, &[]).ok().filter(|o| o.success)?;
        out.stdout.lines().map(str::trim).find(|l| !l.is_empty()).map(str::to_string)
    });
    let home = d.home_dir(user_home, var);
    let home_exists = home.as_ref().is_some_and(|h| h.is_dir());
    let target = home.as_ref().is_some_and(|h| targets.iter().any(|t| same_path(t, h)));
    Detected { harness: d.harness, name: d.name, program, version, home, home_exists, target }
}

/// Check a configuration directory without launching a harness or opening
/// any of its files. During a recursive search a generic config filename
/// alone is too weak: projects also contain settings.json and config.toml.
pub fn home_matches(d: &Descriptor, dir: &Path, recursive: bool) -> bool {
    let config = d.approvals.is_some_and(|p| dir.join(p.file).is_file());
    let file = d.home_files.iter().any(|name| dir.join(name).is_file());
    let folder = d.home_dirs.iter().any(|name| dir.join(name).is_dir());
    let named = dir.file_name().is_some_and(|s| s.to_string_lossy().to_lowercase().contains(d.program));
    if recursive {
        (config || named) && (file || folder) || (file && folder)
    } else {
        config || (named && (folder || file)) || (folder && file)
    }
}
