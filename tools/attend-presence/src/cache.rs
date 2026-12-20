// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Attend's cache root and its durable state root, and the directories
//! under each.
//!
//! Every attend-owned path that attend rebuilds from live sessions
//! (heartbeats, the instance registry, enrollment, keepwarm's ledger,
//! presence leases) sits under one root: `$XDG_CACHE_HOME/attend`, or
//! `~/.cache/attend` when `XDG_CACHE_HOME` is unset, empty or relative,
//! as the XDG base-directory spec requires. What must survive a cleared
//! cache sits under [`durable_dir`]: `$XDG_STATE_HOME/attend`, or
//! `~/.local/state/attend`. That is the message store ([`signals_dir`]),
//! the seen-sets and drain checkpoints ([`state_dir`]), and the binding
//! of a member id to its session and first origin. The two functions
//! here are the only owners of the message store's and the seen-sets'
//! paths; nothing reads them from the cache root. Attend owns both
//! trees; the CLI is the contract for reading them.
//!
//! References:
//! - ADR-420 item 4: the cache-home fallback is harness-neutral, and the
//!   member-to-origin binding lives under the state directory.
//! - ADR-519 item 2: messages, seen-sets and drain checkpoints live under
//!   the state directory, and gen2 reads none of them from the cache.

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

/// The signals base, under the durable root: project trays,
/// `_broadcast`, `@group` rooms, `_people`, `_groups.yaml` and
/// `_tombstones`.
pub fn signals_dir() -> PathBuf {
    durable_dir().join("signals")
}

/// Per-session state, under the durable root: seen-sets, drain
/// checkpoints, last-inbound ids.
pub fn state_dir() -> PathBuf {
    durable_dir().join("state")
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
        });
    }

    /// The message store and the seen-sets follow `XDG_STATE_HOME`, and
    /// neither sits under the cache root.
    ///
    /// References:
    /// - ADR-519 item 2: attend's durable data lives in the state directory.
    #[cfg(unix)]
    #[test]
    fn the_message_store_and_seen_sets_live_under_the_state_root() {
        let _g = crate::ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let saved: Vec<_> = ["HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"].iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::set_var("HOME", "/home/u");
        std::env::set_var("XDG_CACHE_HOME", "/var/cache/u");
        std::env::set_var("XDG_STATE_HOME", "/var/state/u");
        let got = (signals_dir(), state_dir(), dir());
        std::env::remove_var("XDG_STATE_HOME");
        let fallback = (signals_dir(), state_dir());
        for (k, v) in saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        assert_eq!(got.0, PathBuf::from("/var/state/u/attend/signals"));
        assert_eq!(got.1, PathBuf::from("/var/state/u/attend/state"));
        assert!(!got.0.starts_with(&got.2) && !got.1.starts_with(&got.2), "{got:?}");
        assert_eq!(fallback, (PathBuf::from("/home/u/.local/state/attend/signals"), PathBuf::from("/home/u/.local/state/attend/state")));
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
