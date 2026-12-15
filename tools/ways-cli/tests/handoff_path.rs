// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways handoff path` as a tool shell runs it: a Claude Code shell and a
//! Codex shell each get their own session's path, `--ensure` creates the
//! folder with a `.gitignore` that keeps it out of `git status`, and a
//! shell that names no session gets exit 1.
//!
//! References:
//! - ADR-519 item 1: one handoff per session at
//!   `.agents/handoffs/<member-id>.md`, kept out of git by the folder's own
//!   `.gitignore`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SID: &str = "3f9a1c2e-0000-0000-0000-000000000000";
const THREAD: &str = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn repo(tag: &str) -> (Dir, PathBuf) {
    let d = std::env::temp_dir().join(format!("ways-handoff-path-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let d = std::fs::canonicalize(&d).unwrap();
    let root = d.join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    assert!(Command::new("git").arg("-C").arg(&root).args(["init", "-q"]).status().unwrap().success());
    (Dir(d), root)
}

/// `ways handoff path args` in `cwd`, with only `env` naming a session.
fn ways(cwd: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
    cmd.current_dir(cwd).args(["handoff", "path"]).args(args);
    for v in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "CLAUDE_PROJECT_DIR"] {
        cmd.env_remove(v);
    }
    cmd.envs(env.iter().copied());
    cmd.output().unwrap()
}

fn stdout(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim_end().to_string()
}

#[test]
fn a_claude_shell_and_a_codex_shell_get_their_own_paths() {
    let (_d, root) = repo("shells");
    let claude = stdout(&ways(&root.join("src"), &[("CLAUDE_CODE_SESSION_ID", SID)], &[]));
    assert_eq!(claude, root.join(format!(".agents/handoffs/{SID}.md")).display().to_string());
    let codex = stdout(&ways(&root, &[("CODEX_THREAD_ID", THREAD)], &[]));
    let member = PathBuf::from(&codex).file_stem().unwrap().to_string_lossy().into_owned();
    assert_eq!(member.len(), 36, "a derived member id: {codex}");
    assert_ne!(member, THREAD);
    assert_eq!(codex, root.join(format!(".agents/handoffs/{member}.md")).display().to_string());
    // The same session named by hand gives the same path.
    assert_eq!(stdout(&ways(Path::new("/"), &[], &["--session", THREAD, "--harness", "codex", "--project", root.to_str().unwrap()])), codex);
    assert!(!root.join(".agents").exists(), "printing the path creates nothing");
}

#[test]
fn ensure_creates_the_folder_and_git_status_does_not_show_it() {
    let (_d, root) = repo("ensure");
    let path = stdout(&ways(&root, &[("CLAUDE_CODE_SESSION_ID", SID)], &["--ensure"]));
    assert!(root.join(".agents/handoffs/.gitignore").is_file());
    std::fs::write(&path, "2026-12-15 abcdef12 wrap=20261215T1200Z-00000001\n").unwrap();
    let st = Command::new("git").arg("-C").arg(&root).args(["status", "--porcelain", "--untracked-files=all"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&st.stdout), "", "the handoffs stay out of git status");
}

#[test]
fn a_shell_that_names_no_session_exits_one() {
    let (_d, root) = repo("none");
    let o = ways(&root, &[], &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no session"), "{}", String::from_utf8_lossy(&o.stderr));
}
