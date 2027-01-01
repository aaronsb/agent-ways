// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the tests that run the `ways` binary share.
//!
//! `ways` keeps a session's state in the user's runtime folder, and without
//! one in a folder in `/tmp` that is the user's too, so a test that inherits
//! or clears `XDG_RUNTIME_DIR` leaves its sessions among the live ones. Every
//! command here sets it to [`runtime_dir`].

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static RUNTIME: OnceLock<PathBuf> = OnceLock::new();

/// This test process's own runtime folder, reachable by this user alone, as
/// a real one is, and removed when the process exits. Its name is short,
/// since a socket's path under it has a limit of about 100 bytes.
pub fn runtime_dir() -> &'static Path {
    RUNTIME.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("wrt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            // SAFETY: the handler takes nothing, and does not unwind.
            unsafe { libc::atexit(remove_runtime_dir) };
        }
        dir
    })
}

#[cfg(unix)]
extern "C" fn remove_runtime_dir() {
    if let Some(dir) = RUNTIME.get() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The sessions root of a command run with [`runtime_dir`], as `ways
/// sessions-root` prints it: the binary owns the rule
/// (`session::sessions_root`).
pub fn sessions_root() -> String {
    static ROOT: OnceLock<String> = OnceLock::new();
    ROOT.get_or_init(|| {
        let out = Command::new(env!("CARGO_BIN_EXE_ways")).arg("sessions-root").env("XDG_RUNTIME_DIR", runtime_dir()).output().expect("run ways sessions-root");
        assert!(out.status.success(), "ways sessions-root failed");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    })
    .clone()
}

/// The places the user's own sessions are kept: the runtime folder this
/// process was started with, and the folder in `/tmp`.
#[cfg(unix)]
pub fn shared_sessions_roots() -> Vec<PathBuf> {
    // SAFETY: geteuid has no preconditions and cannot fail.
    let tmp = PathBuf::from(format!("/tmp/agent-ways-sessions-{}", unsafe { libc::geteuid() }));
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()).map(|d| PathBuf::from(d).join("agent-ways/sessions"));
    std::iter::once(tmp).chain(runtime).collect()
}
