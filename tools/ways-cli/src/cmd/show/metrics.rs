// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Jonathan Muse
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Session metrics and side-effectful display functions.

use std::path::Path;

use crate::session::{self, shown::Thread};

/// Whether the agent's thread was shown the way, in this context window or an
/// earlier one.
fn was_shown(way_id: &str, session_id: &str, thread: &Thread) -> bool {
    thread.showing(way_id).is_some() || session::way_is_shown(way_id, session_id)
}

/// Walk up the way ID path to compute tree depth, parent, and epoch distance.
/// The parent's epoch counts in the window that showed it, so a parent shown
/// before a compaction has none here, and no distance.
pub(crate) fn compute_tree_metrics(
    way_id: &str,
    session_id: &str,
    thread: &Thread,
) -> (u32, Option<String>, Option<u64>, Option<u64>) {
    let mut depth = 0u32;
    let mut parent_id: Option<String> = None;
    let mut parent_epoch: Option<u64> = None;
    let mut epoch_from_parent: Option<u64> = None;
    let current_epoch = session::get_epoch(session_id);

    let mut path = way_id.to_string();
    while let Some(idx) = path.rfind('/') {
        path = path[..idx].to_string();
        if was_shown(&path, session_id, thread) {
            depth += 1;
            if parent_id.is_none() {
                parent_id = Some(path.clone());
                if !session::way_is_shown(&path, session_id) {
                    continue;
                }
                let pe = session::get_way_epoch(&path, session_id);
                parent_epoch = Some(pe);
                epoch_from_parent = Some(current_epoch.saturating_sub(pe));
            }
        }
    }

    (depth, parent_id, parent_epoch, epoch_from_parent)
}

/// Count sibling ways (total and fired) under the same parent path.
pub(crate) fn count_siblings(way_id: &str, project_dir: &str, session_id: &str, thread: &Thread) -> (u32, u32) {
    let parent_path = match way_id.rfind('/') {
        Some(idx) => &way_id[..idx],
        None => return (0, 0),
    };

    let bases = crate::paths::ways_roots(Some(Path::new(project_dir)));
    let mut total = 0u32;
    let mut fired = 0u32;
    // One count per sibling id, whatever number of roots carry a copy.
    for sib_id in sibling_ids(&bases, parent_path) {
        if session::resolve_way_file(&sib_id, project_dir).is_some() {
            total += 1;
            if was_shown(&sib_id, session_id, thread) {
                fired += 1;
            }
        }
    }

    (total, fired)
}

/// The distinct sibling ids (`parent_path/<dir>`) found under `parent_path` in
/// any of `roots`.
fn sibling_ids(roots: &[std::path::PathBuf], parent_path: &str) -> std::collections::BTreeSet<String> {
    let mut ids = std::collections::BTreeSet::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root.join(parent_path)) else { continue };
        for entry in entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            ids.insert(format!("{parent_path}/{}", entry.file_name().to_string_lossy()));
        }
    }
    ids
}

/// Print update availability status from the cached state file.
pub(crate) fn update_status_text() -> String {
    // Path MUST match check-config-updates.sh (the writer). Unix keys by uid
    // under /tmp; Windows uses the per-user LOCALAPPDATA base (no uid namespace —
    // LOCALAPPDATA is already per-user and `id -u` / getuid disagree there).
    #[cfg(not(windows))]
    let cache_file = {
        let uid = unsafe { libc_getuid() };
        format!("/tmp/.claude-config-update-state-{uid}")
    };
    #[cfg(windows)]
    let cache_file = format!(
        "{}/.claude-config-update-state",
        std::env::var("LOCALAPPDATA")
            .unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().into_owned())
    );
    let content = match std::fs::read_to_string(&cache_file) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    render_update_status(&content)
}

/// Render the update-availability message from the cache file's content.
/// Pure (no IO) so every install-type branch is unit-testable.
pub(crate) fn render_update_status(content: &str) -> String {
    let get = |key: &str| -> Option<String> {
        content
            .lines()
            .find(|l| l.starts_with(&format!("{key}=")))
            .map(|l| l[key.len() + 1..].to_string())
    };

    let cached_type = get("type").unwrap_or_default();
    let behind: u32 = get("behind").and_then(|s| s.parse().ok()).unwrap_or(0);

    // Only the native XDG projection (ADR-142) is nudged. The in-place clone,
    // ADR-140 subdirectory, fork and plugin layouts are legacy; an old cache
    // entry of those types renders nothing.
    if cached_type != "native" || behind == 0 {
        return String::new();
    }

    let repo = get("repo").unwrap_or_default();
    let repo_disp = if repo.is_empty() { "$XDG_DATA_HOME/agent-ways" } else { &repo };
    let mut out = String::from("\n");
    out.push_str(&format!("**⚠ agent-ways is {behind} commit(s) behind upstream.** Update the app source and reproject:\n"));
    out.push_str("`ways manage update`, then `ways manage update --commit`\n");
    out.push_str(&format!("`ways manage update` reports what would change; with `--commit` it pulls `{repo_disp}`, refreshes the binaries, and reprojects `~/.claude`. A bare pull plus `make setup` skips existing binaries and leaves them stale.\n"));
    out
}

/// Get uid without pulling in libc crate. Only needed off Windows, where the
/// config-update cache is keyed by uid (Windows uses the per-user LOCALAPPDATA
/// base instead — see `update_status_text`).
#[cfg(not(windows))]
pub(crate) unsafe fn libc_getuid() -> u32 {
    #[cfg(unix)]
    unsafe {
        extern "C" {
            fn getuid() -> u32;
        }
        getuid()
    }
    #[cfg(not(unix))]
    0
}

#[cfg(test)]
mod tests {
    use super::{render_update_status, sibling_ids};

    #[test]
    fn a_sibling_in_two_roots_is_one_sibling() {
        let base = std::env::temp_dir().join(format!("ways-sibs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (a, b) = (base.join("a"), base.join("b"));
        for d in [a.join("fx/shared/kid"), b.join("fx/shared/kid"), b.join("fx/shared/other")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let ids: Vec<String> = sibling_ids(&[a, b], "fx/shared").into_iter().collect();
        assert_eq!(ids, vec!["fx/shared/kid", "fx/shared/other"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn native_behind_advises_ways_update() {
        let out = render_update_status("type=native\nbehind=2\nrepo=/home/u/.local/share/agent-ways\n");
        assert!(out.contains("2 commit(s) behind"));
        assert!(out.contains("`ways manage update`"));
        assert!(!out.contains("make update"));
        assert!(!out.contains("sync-to-home"));
    }

    #[test]
    fn native_zero_behind_is_silent() {
        assert!(render_update_status("type=native\nbehind=0\nrepo=/x\n").is_empty());
        assert!(render_update_status("").is_empty());
    }

    #[test]
    fn legacy_topologies_are_silent() {
        for t in ["subdirectory", "clone", "fork", "renamed_clone", "plugin"] {
            let c = format!("type={t}\nbehind=3\nunsynced=true\nrepo=/x\n");
            assert!(render_update_status(&c).is_empty(), "{t} should render nothing");
        }
    }
}
