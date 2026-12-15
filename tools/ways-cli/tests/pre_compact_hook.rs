// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways hook pre-compact` as Claude Code runs it: the payload on stdin,
//! `CLAUDE_PROJECT_DIR` in the environment, the instructions on stdout, and
//! exit 0 whatever the payload holds. The attend it asks for the wrap id is
//! the one on PATH.
//!
//! References:
//! - ADR-417 item 3: a PreCompact hook steers each compaction with the wrap's handoff.
//! - ADR-519 item 1 (amended 2026-12-15): the handoff is the session's
//!   own, in the state folder keyed by attend's project key.

#![cfg(unix)]

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const ID: &str = "20261126T2140Z-3f9a1c2e";
const LEAD: &str = "Summarize this session as the handoff below; keep its TASKS and DO NEXT whole.";
const OUTLINE_START: &str = "Summarize this session as a continuation prompt a stranger could resume from";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("ways-pre-compact-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A git repository under `dir` with one commit.
fn repo(dir: &Path) -> PathBuf {
    let root = dir.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    for args in [&["init", "-q"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(Command::new("git").arg("-C").arg(&root).args(args).status().unwrap().success());
    }
    root
}

/// A `bin` dir under `dir` holding an attend that prints `id` for
/// `keepwarm wrap-id`, to put first on PATH.
fn attend_bin(dir: &Path, id: &str) -> PathBuf {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let attend = bin.join("attend");
    std::fs::write(&attend, format!("#!/bin/sh\n[ \"$1 $2\" = \"keepwarm wrap-id\" ] || exit 2\necho {id}\n")).unwrap();
    std::fs::set_permissions(&attend, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin
}

fn hook(state: &Path, stdin: Option<&str>, path_first: Option<&Path>) -> Output {
    hook_in(state, None, stdin, path_first)
}

/// [`hook`], with `CLAUDE_PROJECT_DIR` set to `project` where given and
/// unset otherwise, and `XDG_STATE_HOME` at `state`.
fn hook_in(state: &Path, project: Option<&Path>, stdin: Option<&str>, path_first: Option<&Path>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
    cmd.args(["hook", "pre-compact"]).env("XDG_STATE_HOME", state).stdout(Stdio::piped()).stderr(Stdio::piped());
    match project {
        Some(dir) => cmd.env("CLAUDE_PROJECT_DIR", dir),
        None => cmd.env_remove("CLAUDE_PROJECT_DIR"),
    };
    if let Some(dir) = path_first {
        let path = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{}:{path}", dir.display()));
    }
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut child = cmd.spawn().expect("run ways");
    if let Some(input) = stdin {
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn payload(cwd: &Path, custom: &str) -> String {
    serde_json::json!({ "session_id": "s", "trigger": "manual", "custom_instructions": custom, "cwd": cwd }).to_string()
}

/// The session's handoff in the project at `root`, under the state folder
/// `state` (`XDG_STATE_HOME`).
fn write_handoff(state: &Path, root: &Path, session: &str, text: &str) {
    let path = ways_core::handoff::path_in(&state.join("agent-ways/handoffs"), root, session).unwrap();
    ways_core::handoff::ensure_dir(&path).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_fresh_handoff_is_printed_as_instructions() {
    let d = scratch("fresh");
    let root = repo(&d.0);
    let state = d.0.join("state");
    write_handoff(&state, &root, "s", &format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — one.\n"));
    let bin = attend_bin(&d.0, ID);
    let out = hook(&state, Some(&payload(&root, "")), Some(&bin));
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with(&format!("{LEAD}\n\n2026-01-01 abcdef12 wrap={ID}")), "{text}");
}

/// A session started in a subdirectory of the repository is given its own
/// handoff in the project's folder of the state folder, though the payload's cwd has moved
/// below `CLAUDE_PROJECT_DIR` and another session's handoff sits beside
/// it; a gen1 `.claude/handoff.wrap.md` is never read.
#[test]
fn the_sessions_own_handoff_is_printed() {
    let d = scratch("subdir");
    let root = repo(&d.0);
    let state = d.0.join("state");
    write_handoff(&state, &root, "other", &format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — the other session's.\n"));
    write_handoff(&state, &root, "s", &format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — this session's.\n"));
    let sub = root.join("engineering");
    std::fs::create_dir_all(sub.join(".claude")).unwrap();
    std::fs::create_dir_all(sub.join("src")).unwrap();
    std::fs::write(sub.join(".claude/handoff.wrap.md"), format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — gen1's.\n")).unwrap();
    let bin = attend_bin(&d.0, ID);
    let out = hook_in(&state, Some(&sub), Some(&payload(&sub.join("src"), "")), Some(&bin));
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with(&format!("{LEAD}\n\n2026-01-01 abcdef12 wrap={ID}\nTASKS — this session's.")), "{text}");
}

#[test]
fn a_compaction_with_instructions_gets_nothing() {
    let d = scratch("custom");
    let root = repo(&d.0);
    let out = hook(&d.0.join("state"), Some(&payload(&root, "focus on the parser")), None);
    assert!(out.status.success());
    assert!(out.stdout.is_empty(), "{}", String::from_utf8_lossy(&out.stdout));
}

#[test]
fn bad_or_absent_input_exits_zero_with_the_outline() {
    let d = scratch("bad");
    for input in [Some("{not json"), Some(""), None] {
        let out = hook(&d.0.join("state"), input, None);
        assert!(out.status.success(), "{input:?}: {}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).starts_with(OUTLINE_START), "{input:?}");
    }
}
