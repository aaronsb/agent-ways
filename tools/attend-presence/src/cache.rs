// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Attend's cache root and the directories under it, and its durable
//! state root beside it.
//!
//! Every attend-owned path that can be rebuilt (signal trays, seen-sets,
//! heartbeats, the instance registry, keepwarm's ledger, presence leases)
//! sits under one root: `$XDG_CACHE_HOME/attend`, or `~/.cache/attend`
//! when `XDG_CACHE_HOME` is unset, empty or relative, as the XDG
//! base-directory spec requires. What must survive a cleared cache, the
//! binding of a member id to its session and first origin, sits under
//! [`durable_dir`]: `$XDG_STATE_HOME/attend`, or `~/.local/state/attend`.
//! Attend owns both trees; the CLI is the contract for reading them.
//!
//! References:
//! - ADR-420 item 4: the cache-home fallback is harness-neutral, and the
//!   member-to-origin binding lives under the state directory.

use std::path::PathBuf;

/// The user's home directory as the environment names it: `USERPROFILE`
/// first on Windows, else `HOME`, else `/tmp`. An empty value counts as
/// unset.
pub fn home_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(p) = std::env::var_os("USERPROFILE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    std::env::var_os("HOME").filter(|p| !p.is_empty()).map_or_else(|| PathBuf::from("/tmp"), PathBuf::from)
}

/// `$<var>/attend`, or `~/<fallback>/attend` when the variable is unset,
/// empty or relative.
fn xdg_attend(var: &str, fallback: &str) -> PathBuf {
    let base = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home_dir().join(fallback));
    base.join("attend")
}

/// The attend cache root.
pub fn dir() -> PathBuf {
    xdg_attend("XDG_CACHE_HOME", ".cache")
}

/// attend's durable state root, which a cleared cache leaves in place:
/// `$XDG_STATE_HOME/attend`, or `~/.local/state/attend`.
pub fn durable_dir() -> PathBuf {
    xdg_attend("XDG_STATE_HOME", ".local/state")
}

/// The signals base: project trays, `_broadcast`, `@group` rooms and
/// `_groups.yaml`.
pub fn signals_dir() -> PathBuf {
    dir().join("signals")
}

/// Per-session sensor state: seen-sets, drain counters, last-inbound ids.
pub fn state_dir() -> PathBuf {
    dir().join("state")
}

#[cfg(test)]
mod tests {
    use super::*;
    /// `HOME` and one XDG variable set for `f`, restored after.
    fn with_env_var(home: &str, var: &str, xdg: Option<&str>, f: impl FnOnce()) {
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (prev_home, prev_xdg) = (std::env::var_os("HOME"), std::env::var_os(var));
        std::env::set_var("HOME", home);
        match xdg {
            Some(v) => std::env::set_var(var, v),
            None => std::env::remove_var(var),
        }
        f();
        match prev_home {
            Some(v) => std::env::set_var("HOME", v),
            None => std::env::remove_var("HOME"),
        }
        match prev_xdg {
            Some(v) => std::env::set_var(var, v),
            None => std::env::remove_var(var),
        }
    }

    fn with_env(home: &str, xdg: Option<&str>, f: impl FnOnce()) {
        with_env_var(home, "XDG_CACHE_HOME", xdg, f)
    }

    #[cfg(unix)]
    #[test]
    fn the_durable_root_honours_xdg_state_home_and_falls_back_to_local_state() {
        with_env_var("/home/u", "XDG_STATE_HOME", Some("/var/state/u"), || {
            assert_eq!(durable_dir(), PathBuf::from("/var/state/u/attend"));
        });
        for xdg in [None, Some(""), Some("relative/state")] {
            with_env_var("/home/u", "XDG_STATE_HOME", xdg, || {
                assert_eq!(durable_dir(), PathBuf::from("/home/u/.local/state/attend"), "XDG_STATE_HOME={xdg:?}");
            });
        }
    }

    #[test]
    fn xdg_cache_home_is_honoured() {
        with_env("/home/u", Some("/var/cache/u"), || {
            assert_eq!(dir(), PathBuf::from("/var/cache/u/attend"));
            assert_eq!(signals_dir(), PathBuf::from("/var/cache/u/attend/signals"));
        });
    }

    #[cfg(unix)]
    #[test]
    fn unset_empty_or_relative_falls_back_to_home() {
        for xdg in [None, Some(""), Some("relative/cache")] {
            with_env("/home/u", xdg, || {
                assert_eq!(dir(), PathBuf::from("/home/u/.cache/attend"), "XDG_CACHE_HOME={xdg:?}");
            });
        }
    }
}
