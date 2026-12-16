// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How every harness's sessions name a project: the origin a session
//! counts as having started in, and the key attend names the project's
//! tray, instance registry and handoffs folder by.
//!
//! A tray is a delivery address: two projects must never share one, or a
//! directed message reaches a session it was not meant for. The readable
//! slug alone is lossy (`/srv/my proj` and `/srv/my-proj` both give
//! `-srv-my-proj`; two all-CJK names of one length collide), so attend adds
//! a hash of the full path. The slug stays the readable prefix, and the
//! part before the last `-` is the slug, which is how cleanup finds the
//! project a tray belongs to.
//!
//! The key is a persisted name that every harness's sessions share, so it
//! lives in harness-neutral code. It was built from Claude Code's project
//! directory name (`sanitizePath` in Claude Code 2.1.287), and keeps that
//! rule as a copy here: a later change in Claude Code's naming changes
//! `claude_sessions::project_slug`, and never the names of existing trays.
//! Both functions are pure: they read no file and no environment variable.
//!
//! References:
//! - ADR-420 item 4: the project-key function moves to harness-neutral
//!   code, keeping exactly the names it produces.
//! - ADR-171: a session's identity anchor cuts the managed-worktree suffix.

/// The longest readable slug before it is cut and followed by a hash.
const MAX_SLUG_LEN: usize = 200;

/// The tray and registry name of the project at `path`: its readable
/// slug, `-`, and the base-36 hash of the full path. Empty for an empty
/// path.
pub fn attend_key(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    format!("{}-{}", slug(path), base36(path_hash(path).unsigned_abs()))
}

/// The slug part of an [`attend_key`]: everything before its last `-`.
/// `None` when the name holds no `-` or holds a character an attend key
/// never does.
pub fn attend_key_slug(name: &str) -> Option<&str> {
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let (slug, hash) = name.rsplit_once('-')?;
    (!hash.is_empty()).then_some(slug)
}

/// A session's root path, its identity anchor: `cwd` with a managed
/// worktree's suffix (`<root>/.claude/worktrees/<name>`) cut off, so a hop
/// into a worktree does not change the session's persona or its project.
/// Every other cwd passes through unchanged.
pub fn normalize_origin(cwd: &str) -> String {
    // A Windows path names the same folder with backslashes, so either
    // separator marks the managed worktree; the earliest match wins.
    let at = ["/.claude/worktrees/", "\\.claude\\worktrees\\"].iter().filter_map(|m| cwd.find(m)).min();
    match at {
        // idx == 0 would leave an empty root — a pathological cwd like
        // "/.claude/worktrees/x" is passed through rather than emptied.
        Some(idx) if idx > 0 => cwd[..idx].to_string(),
        _ => cwd.to_string(),
    }
}

/// Every character outside ASCII `[A-Za-z0-9]` becomes `-`, one per UTF-16
/// code unit. A slug longer than [`MAX_SLUG_LEN`] is cut there and
/// followed by `-` and the path's hash.
fn slug(path: &str) -> String {
    let mut slug = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else {
            slug.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    if slug.len() > MAX_SLUG_LEN {
        // Every char in `slug` is ASCII, so the byte cut is a char cut.
        slug.truncate(MAX_SLUG_LEN);
        slug.push('-');
        slug.push_str(&base36(path_hash(path).unsigned_abs()));
    }
    slug
}

/// `h = (h << 5) - h + unit`, wrapping at 32 bits, over UTF-16 code units.
fn path_hash(path: &str) -> i32 {
    path.encode_utf16().fold(0i32, |h, unit| h.wrapping_shl(5).wrapping_sub(h).wrapping_add(i32::from(unit)))
}

/// Lowercase base 36, as JavaScript's `Number.prototype.toString(36)`.
fn base36(mut n: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).expect("base-36 digits are ASCII")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names the key gave before it left `claude_sessions`, computed
    /// with `claude_sessions::attend_key` at the commit that moved it. A
    /// tray or registry file already on disk is found only while these
    /// hold.
    #[test]
    fn the_key_keeps_the_names_it_gave_before_the_move() {
        let pinned = [
            ("/srv/my proj", "-srv-my-proj-bte5w6".to_string()),
            ("/srv/my-proj", "-srv-my-proj-bm8u6h".to_string()),
            ("/home/u/项目", "-home-u----nmq2j4".to_string()),
            ("/home/aaron/Projects/ai/harness/agent-ways", "-home-aaron-Projects-ai-harness-agent-ways-rt205g".to_string()),
            ("/x/llama.cpp-kv", "-x-llama-cpp-kv-wxj36c".to_string()),
            ("/", "--1b".to_string()),
            ("", String::new()),
        ];
        for (path, key) in pinned {
            assert_eq!(attend_key(path), key, "{path}");
        }
        assert_eq!(attend_key(&format!("/{}", "a".repeat(200))), format!("-{}-b6ymvl-b6ymvl", "a".repeat(199)), "a cut slug");
        assert_eq!(attend_key(&format!("/x/{}", "🦀".repeat(120))), format!("-x{}-cxbkkq-cxbkkq", "-".repeat(198)), "UTF-16 units");
    }

    #[test]
    fn keys_of_colliding_slugs_differ() {
        assert_eq!(slug("/srv/my proj"), slug("/srv/my-proj"));
        assert_ne!(attend_key("/srv/my proj"), attend_key("/srv/my-proj"));
        assert_eq!(slug("/home/u/项目"), slug("/home/u/工作"));
        assert_ne!(attend_key("/home/u/项目"), attend_key("/home/u/工作"));
    }

    #[test]
    fn the_slug_part_is_read_back_and_legacy_names_are_refused() {
        assert_eq!(attend_key_slug(&attend_key("/srv/my proj")), Some("-srv-my-proj"));
        assert_eq!(attend_key_slug("-srv-my proj"), None);
        assert_eq!(attend_key_slug("nodash"), None);
        assert_eq!(attend_key_slug("trailing-"), None);
    }

    #[test]
    fn normalize_strips_managed_worktree_suffix() {
        assert_eq!(normalize_origin("/home/a/proj/.claude/worktrees/feature-x"), "/home/a/proj");
        assert_eq!(normalize_origin("/home/a/proj/.claude/worktrees/x/nested/dir"), "/home/a/proj");
        // A Windows path, written with backslashes, folds the same way.
        assert_eq!(normalize_origin(r"C:\Users\a\proj\.claude\worktrees\feature-x"), r"C:\Users\a\proj");
        assert_eq!(normalize_origin(r"\\?\C:\Users\a\proj\.claude\worktrees\x\deep"), r"\\?\C:\Users\a\proj");
    }

    #[test]
    fn normalize_passes_ordinary_paths_through() {
        assert_eq!(normalize_origin("/home/a/proj"), "/home/a/proj");
        assert_eq!(normalize_origin("/home/a/.claude"), "/home/a/.claude");
        // Pathological root-level worktree path stays untouched rather
        // than normalizing to the empty string.
        assert_eq!(normalize_origin("/.claude/worktrees/x"), "/.claude/worktrees/x");
    }

    #[test]
    fn base36_matches_javascript() {
        assert_eq!(base36(0), "0");
        assert_eq!(base36(35), "z");
        assert_eq!(base36(36), "10");
        assert_eq!(base36(i32::MIN.unsigned_abs()), "zik0zk");
    }
}
