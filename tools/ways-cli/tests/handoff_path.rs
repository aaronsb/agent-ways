// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways handoff path` and `ways handoff list` as a tool shell runs them:
//! a Claude Code shell and a Codex shell each get their own session's path
//! in the state folder, `--ensure` creates its folder and nothing in the
//! project, a Claude Code shell whose working directory moved still keys by
//! where its transcript says the session started, the listing names both
//! sessions' handoffs newest first, and a shell that names no session gets
//! exit 1.
//!
//! References:
//! - ADR-519 item 1 (amended 2026-12-15): one handoff per session in the
//!   state folder, keyed by attend's project key and the member id.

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

/// A scratch dir holding a home, a state folder and a git repository. The
/// dir is canonical and, on Windows, written as a harness reports a
/// session's directory: `C:\...`, not `canonicalize`'s `\\?\C:\...`.
fn repo(tag: &str) -> (Dir, PathBuf) {
    let d = std::env::temp_dir().join(format!("ways-handoff-path-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("home")).unwrap();
    let d = ways_core::util::strip_verbatim(&std::fs::canonicalize(&d).unwrap());
    let root = d.join("repo");
    std::fs::create_dir_all(root.join("src")).unwrap();
    assert!(Command::new("git").arg("-C").arg(&root).args(["init", "-q"]).status().unwrap().success());
    (Dir(d), root)
}

/// Runs the handoff verb with `args` in `cwd`, with only `env` naming a
/// session, and the home and the state folder under the scratch dir `d`.
/// The home is named by `USERPROFILE` as well as `HOME`, since Windows
/// reads `USERPROFILE` first.
fn ways(d: &Path, cwd: &Path, env: &[(&str, &str)], args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
    cmd.current_dir(cwd).arg("handoff").args(args);
    for v in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "CLAUDE_PROJECT_DIR", "CLAUDE_CONFIG_DIR"] {
        cmd.env_remove(v);
    }
    cmd.env("HOME", d.join("home")).env("USERPROFILE", d.join("home")).env("XDG_STATE_HOME", d.join("state")).env("XDG_RUNTIME_DIR", d.join("run"));
    cmd.envs(env.iter().copied());
    cmd.output().unwrap()
}

fn stdout(o: &Output) -> String {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim_end().to_string()
}

/// The handoffs folder of the project at `root`.
fn folder(d: &Path, root: &Path) -> PathBuf {
    d.join("state").join("agent-ways").join("handoffs").join(attend_presence::key::attend_key(&root.to_string_lossy()))
}

#[test]
fn a_claude_shell_and_a_codex_shell_get_their_own_paths() {
    let (d, root) = repo("shells");
    let claude = stdout(&ways(&d.0, &root.join("src"), &[("CLAUDE_CODE_SESSION_ID", SID)], &["path"]));
    assert_eq!(claude, folder(&d.0, &root).join(format!("{SID}.md")).display().to_string());
    let codex = stdout(&ways(&d.0, &root, &[("CODEX_THREAD_ID", THREAD)], &["path"]));
    let member = PathBuf::from(&codex).file_stem().unwrap().to_string_lossy().into_owned();
    assert_eq!(member.len(), 36, "a derived member id: {codex}");
    assert_ne!(member, THREAD);
    assert_eq!(codex, folder(&d.0, &root).join(format!("{member}.md")).display().to_string());
    // The same session named by hand gives the same path.
    assert_eq!(stdout(&ways(&d.0, Path::new("/"), &[], &["path", "--session", THREAD, "--harness", "codex", "--project", root.to_str().unwrap()])), codex);
    assert!(!d.0.join("state").join("agent-ways").join("handoffs").exists(), "printing the path creates nothing");
}

#[cfg(unix)]
#[test]
fn ensure_creates_a_private_folder_and_nothing_in_the_project() {
    use std::os::unix::fs::PermissionsExt;
    let (d, root) = repo("ensure");
    let path = PathBuf::from(stdout(&ways(&d.0, &root, &[("CLAUDE_CODE_SESSION_ID", SID)], &["path", "--ensure"])));
    let dir = path.parent().unwrap();
    assert_eq!(dir, folder(&d.0, &root));
    assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
    std::fs::write(&path, "2026-12-15 abcdef12 wrap=20261215T1200Z-00000001\n").unwrap();
    assert!(!root.join(".agents").exists(), "nothing is planted in the project");
    let st = Command::new("git").arg("-C").arg(&root).args(["status", "--porcelain", "--untracked-files=all"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&st.stdout), "");
}

/// A Bash tool shell has no `CLAUDE_PROJECT_DIR`, and a `cd` moved its
/// working directory into another repository: the first `cwd` of the
/// session's transcript names where it started.
#[test]
fn a_claude_shell_that_moved_keys_by_its_transcripts_first_cwd() {
    let (d, root) = repo("moved");
    let elsewhere = d.0.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join(".git")).unwrap();
    let projects = d.0.join("home/.claude/projects/-some-slug");
    std::fs::create_dir_all(&projects).unwrap();
    let first = serde_json::json!({ "type": "user", "cwd": root.join("src"), "sessionId": SID });
    let later = serde_json::json!({ "type": "user", "cwd": elsewhere, "sessionId": SID });
    std::fs::write(projects.join(format!("{SID}.jsonl")), format!("{first}\n{later}\n")).unwrap();
    let got = stdout(&ways(&d.0, &elsewhere, &[("CLAUDE_CODE_SESSION_ID", SID)], &["path"]));
    assert_eq!(got, folder(&d.0, &root).join(format!("{SID}.md")).display().to_string());
}

/// The listing names every handoff of the project, a Claude Code
/// session's and a Codex session's, newest first, with the harness
/// attend's member record names and this shell's own marked.
#[test]
fn the_listing_names_every_session_of_the_project() {
    let (d, root) = repo("list");
    let codex = stdout(&ways(&d.0, &root, &[("CODEX_THREAD_ID", THREAD)], &["path", "--ensure"]));
    let claude = stdout(&ways(&d.0, &root, &[("CLAUDE_CODE_SESSION_ID", SID)], &["path", "--ensure"]));
    std::fs::write(&claude, "2026-12-14 abcdef12 wrap=20261214T1200Z-3f9a1c2e\n").unwrap();
    std::fs::File::options().write(true).open(&claude).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600)).unwrap();
    std::fs::write(&codex, "2026-12-15 abcdef12 wrap=20261215T1200Z-019b1f7e\n").unwrap();
    // attend's member record names the Codex session's harness.
    let reg = attend_presence::registry::Registry::at(&d.0.join("state/attend"), &d.0.join("cache/attend"));
    reg.register(harness_api::HarnessKind::Codex, THREAD, root.to_str().unwrap()).unwrap();
    let out = stdout(&ways(&d.0, &root.join("src"), &[("CLAUDE_CODE_SESSION_ID", SID)], &["list", "--json"]));
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["project"], root.display().to_string());
    let rows: Vec<(String, Option<String>, String, bool)> = v["handoffs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["path"].as_str().unwrap().to_string(), h["harness"].as_str().map(str::to_string), h["wrap_id"].as_str().unwrap().to_string(), h["current"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        rows,
        [
            (codex.clone(), Some("codex".to_string()), "20261215T1200Z-019b1f7e".to_string(), false),
            (claude.clone(), None, "20261214T1200Z-3f9a1c2e".to_string(), true),
        ]
    );
    let text = stdout(&ways(&d.0, &root, &[], &["list"]));
    assert!(text.lines().nth(1).unwrap().contains("codex  wrap=20261215T1200Z-019b1f7e"), "{text}");
}

#[test]
fn a_shell_that_names_no_session_exits_one() {
    let (d, root) = repo("none");
    let o = ways(&d.0, &root, &[], &["path"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no session"), "{}", String::from_utf8_lossy(&o.stderr));
}
