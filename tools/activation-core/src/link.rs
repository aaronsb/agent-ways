// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The link projector: a link from a path the spec names to a folder in
//! the app.
//!
//! A link at that path is agent-ways' when it resolves to the app folder
//! the spec names, or to the same folder under a root the base records,
//! whoever made it. A link elsewhere is the user's and is kept; a real file
//! or folder there blocks the item. Two targets may want one path only for
//! the same folder. Withdrawing a target removes a link of agent-ways'
//! unless another target the run leaves active records the same path, so a
//! shared link goes with the last target that wants it. When the record of
//! another target cannot be read, a withdrawal keeps every link of ours and
//! blocks its step, since that target may want the link.

use crate::plan::{Blocker, Mode, State, Step};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One link the plan acts on.
pub(crate) struct LinkWork {
    pub path: PathBuf,
    /// The folder the link should point at (converge), or `None` when the
    /// link is only withdrawn.
    pub want: Option<PathBuf>,
    pub step: Step,
}

/// Whether two paths name the same file, through any symlinks above them.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || canon(a) == canon(b)
}

fn resolved(path: &Path) -> Option<PathBuf> {
    let target = std::fs::read_link(path).ok()?;
    Some(if target.is_absolute() { target } else { path.parent().unwrap_or(Path::new("/")).join(target) })
}

/// Plan one link. `folder` is the folder relative to an app root;
/// `ours_under` are the folders it resolves to that make it agent-ways';
/// `others` maps each path another active target's base records to the
/// folder it points at; `unread` names the other targets' records that
/// could not be read.
pub(crate) fn plan(path: &Path, want: Option<&Path>, ours_under: &[PathBuf], others: &BTreeMap<String, String>, unread: &[String], mode: Mode) -> LinkWork {
    let subject = path.display().to_string();
    let other = others.get(&subject).map(PathBuf::from);
    let is_ours = |r: &Path| want.is_some_and(|w| same_path(r, w)) || ours_under.iter().any(|o| same_path(r, o)) || other.as_deref().is_some_and(|o| same_path(r, o));
    let mk = |state: State, detail: String| Step::new("link", subject.clone(), state, detail);
    let link = resolved(path);
    let exists = std::fs::symlink_metadata(path).is_ok();
    let step = match (mode, want) {
        (Mode::Converge, Some(w)) => {
            if let Some(o) = other.as_deref().filter(|o| !same_path(o, w)) {
                let mut s = mk(State::Blocked, format!("another active target links this path to {}", o.display()));
                s.blocked_by = Some(Blocker::Reason(format!("another target wants {} for {}", subject, o.display())));
                s
            } else {
                match link {
                    Some(r) if same_path(&r, w) => mk(State::Keep, format!("links to {}", w.display())),
                    Some(r) if is_ours(&r) => mk(State::Replace, format!("re-point from {} to {}", r.display(), w.display())),
                    Some(r) => mk(State::KeptForUser, format!("a link to {}, which is not agent-ways', is left as it is", r.display())),
                    None if exists => {
                        let mut s = mk(State::Blocked, "a real file or folder is there; agent-ways links only where nothing is".to_string());
                        s.blocked_by = Some(Blocker::Reason(format!("{subject} is a real file or folder")));
                        s
                    }
                    None => mk(State::Add, format!("link to {}", w.display())),
                }
            }
        }
        _ => match link {
            Some(r) if is_ours(&r) && other.is_some() => mk(State::Keep, "another active target keeps this link".to_string()),
            Some(r) if is_ours(&r) && !unread.is_empty() => {
                let why = format!("the record of another target cannot be read ({}), and that target may want this link", unread.join("; "));
                let mut s = mk(State::Blocked, format!("{why}; it stays until that record reads and the repair runs again"));
                s.blocked_by = Some(Blocker::Reason(why));
                s
            }
            Some(r) if is_ours(&r) => mk(State::Remove, format!("unlink from {}", r.display())),
            Some(r) => mk(State::KeptForUser, format!("a link to {}, which is not agent-ways', is left as it is", r.display())),
            None if exists => mk(State::KeptForUser, "a real file or folder, which is not agent-ways', is left as it is".to_string()),
            None => mk(State::Keep, "absent".to_string()),
        },
    };
    LinkWork { path: path.to_path_buf(), want: want.map(Path::to_path_buf), step }
}

/// Carry out a planned link step.
pub(crate) fn apply(w: &LinkWork) -> Result<Option<String>, String> {
    let p = &w.path;
    match w.step.state {
        State::Add | State::Replace => {
            let want = w.want.as_ref().ok_or("no folder to link to")?;
            if w.step.state == State::Replace {
                remove_link(p)?;
            }
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
            }
            symlink(want, p).map_err(|e| format!("linking {} to {}: {e}", p.display(), want.display()))?;
            Ok(Some(format!("linked {} to {}", p.display(), want.display())))
        }
        State::Remove => {
            remove_link(p)?;
            Ok(Some(format!("unlinked {}", p.display())))
        }
        _ => Ok(None),
    }
}

fn remove_link(p: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let r = std::fs::remove_dir(p).or_else(|_| std::fs::remove_file(p));
    #[cfg(not(windows))]
    let r = std::fs::remove_file(p);
    r.map_err(|e| format!("unlinking {}: {e}", p.display()))
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
}
