// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways context` as each harness's tool shell runs it, in a project that
//! holds a Claude Code session's transcript: a Codex shell is told its usage
//! is unavailable and never given the Claude Code session's figures, and a
//! Claude Code shell reads its own.
//!
//! References:
//! - ADR-420 item 2, Discover: which harness a process runs in.

use std::path::PathBuf;
use std::process::{Command, Output};

const SID: &str = "3f9a1c2e-0000-0000-0000-000000000000";
const THREAD: &str = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";

/// The `ways` binary, run by a shell whose name is `agent`, which stands in
/// for that agent's process. The nearest agent process decides whose shell
/// this is, and the tests may themselves run under one.
#[cfg(unix)]
fn ways_under(agent: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new("bash");
    cmd.arg0(agent).args(["-c", "\"$0\" \"$@\"; exit $?", env!("CARGO_BIN_EXE_ways")]);
    cmd
}

/// Where no test runs under an agent, the variable alone names it.
#[cfg(not(unix))]
fn ways_under(_: &str) -> Command {
    Command::new(env!("CARGO_BIN_EXE_ways"))
}

struct Fixture {
    base: PathBuf,
    project: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    /// A home and a project whose newest Claude Code transcript is `SID`'s,
    /// at half of a 1M window.
    fn new(tag: &str) -> Fixture {
        let base = std::env::temp_dir().join(format!("ways-context-harness-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("repo/.git")).unwrap();
        let base = ways_core::util::strip_verbatim(&std::fs::canonicalize(&base).unwrap());
        let project = base.join("repo");
        let transcripts = base.join("home/.claude/projects").join(claude_sessions::project_slug(&project.to_string_lossy()));
        std::fs::create_dir_all(&transcripts).unwrap();
        let line = r#"{"type":"assistant","message":{"model":"claude-opus-4-8","usage":{"cache_read_input_tokens":500000,"cache_creation_input_tokens":0,"input_tokens":0}}}"#;
        std::fs::write(transcripts.join(format!("{SID}.jsonl")), format!("{line}\n")).unwrap();
        Fixture { base, project }
    }

    /// Records this test process as Claude Code session `SID`, so the
    /// `ways` it starts runs inside that session.
    fn run_inside_claude(&self) {
        let dir = self.base.join("home/.claude/sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let pid = std::process::id();
        let record = serde_json::json!({ "pid": pid, "sessionId": SID, "cwd": self.project });
        std::fs::write(dir.join(format!("{pid}.json")), record.to_string()).unwrap();
    }

    /// `ways context --json` with `args`, only `env` naming a session.
    fn context(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        self.context_of(Command::new(env!("CARGO_BIN_EXE_ways")), env, args)
    }

    /// [`Fixture::context`], from a Codex process's shell.
    fn codex_context(&self, env: &[(&str, &str)], args: &[&str]) -> Output {
        self.context_of(ways_under("codex"), env, args)
    }

    fn context_of(&self, mut cmd: Command, env: &[(&str, &str)], args: &[&str]) -> Output {
        let home = self.base.join("home");
        cmd.current_dir(&self.project).args(["context", "--json"]).args(args);
        for v in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "CLAUDE_PROJECT_DIR", "CLAUDE_CONFIG_DIR", "CLAUDE_CONTEXT_WINDOW"] {
            cmd.env_remove(v);
        }
        cmd.env("HOME", &home).env("USERPROFILE", &home);
        for (var, dir) in [("XDG_STATE_HOME", "state"), ("XDG_CACHE_HOME", "cache"), ("XDG_CONFIG_HOME", "config"), ("XDG_RUNTIME_DIR", "run")] {
            cmd.env(var, self.base.join(dir));
        }
        cmd.envs(env.iter().copied()).output().unwrap()
    }
}

fn assert_unavailable(o: &Output) {
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "", "no figures on stdout");
    assert!(err.contains("unavailable for a Codex session"), "{err}");
}

fn assert_reads_claude(o: &Output) {
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!((v["session"].as_str(), v["pct_used"].as_u64()), (Some(SID), Some(50)));
}

/// The defect: this printed the Claude Code session's id and fill.
#[test]
fn a_codex_shell_is_not_given_a_claude_sessions_figures() {
    let f = Fixture::new("codex");
    assert_unavailable(&f.codex_context(&[("CODEX_THREAD_ID", THREAD)], &[]));
}

/// A Codex session started from a Claude Code tool shell inherits its
/// session variable.
#[test]
fn a_codex_shell_that_inherits_claudes_variable_is_still_codex() {
    let f = Fixture::new("inherits");
    assert_unavailable(&f.codex_context(&[("CODEX_THREAD_ID", THREAD), ("CLAUDE_CODE_SESSION_ID", SID)], &[]));
}

/// The other nesting: the Claude Code process is the nearest harness, and
/// the thread variable is inherited.
#[test]
fn a_claude_session_started_from_a_codex_shell_reads_its_own() {
    let f = Fixture::new("nested");
    f.run_inside_claude();
    assert_reads_claude(&f.context(&[("CODEX_THREAD_ID", THREAD), ("CLAUDE_CODE_SESSION_ID", SID)], &[]));
}

#[test]
fn naming_a_codex_session_is_unavailable_and_naming_a_claude_one_reads_it() {
    let f = Fixture::new("named");
    let codex = [("CODEX_THREAD_ID", THREAD)];
    assert_unavailable(&f.context(&codex, &["--session", THREAD]));
    assert_reads_claude(&f.context(&codex, &["--session", SID]));
}

/// Unchanged: a Claude Code shell reads its own session, and a person's
/// shell the project's newest.
#[test]
fn a_claude_shell_and_a_plain_shell_read_as_before() {
    let f = Fixture::new("claude");
    assert_reads_claude(&f.context(&[("CLAUDE_CODE_SESSION_ID", SID)], &[]));
    assert_reads_claude(&f.context(&[], &[]));
}

/// A transcript that cannot be read fails with the reason, not with a
/// general message.
#[test]
fn an_unreadable_transcript_says_why() {
    let f = Fixture::new("unreadable");
    let transcripts = f.base.join("home/.claude/projects").join(claude_sessions::project_slug(&f.project.to_string_lossy()));
    std::fs::write(transcripts.join(format!("{SID}.jsonl")), [0xff, 0xfe]).unwrap();
    let out = f.context(&[], &["--session", SID]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1));
    assert!(err.contains("stream did not contain valid UTF-8"), "{err}");
}
