// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the ways engine does with Claude Code's context figures: the window,
//! how full it is, and the token position its rows carry. Each test runs the
//! hooks Claude Code runs, in a home of its own.
//!
//! References:
//! - ADR-166: the window's order of sources.
//! - ADR-521 item 7: the Claude Code answers move to its adapter with no
//!   change in behaviour.

#![cfg(unix)]

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const SID: &str = "5c0e7a11-0000-4000-8000-000000000001";

/// A home with a small corpus: a way at 80% of the window, and one a prompt
/// matches.
struct Fixture {
    base: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let base = std::env::temp_dir().join(format!("ways-context-facts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let f = Fixture { base };
        std::fs::create_dir_all(f.project().join(".agents")).unwrap();
        std::fs::write(f.project().join(".agents/ways.yaml"), "").unwrap();
        std::fs::create_dir_all(f.base.join("run")).unwrap();
        f.way("facts/full", "trigger: context-threshold\nthreshold: 80", "# Marker full");
        f.way("facts/probe", "pattern: \\bprobe\\b", "# Marker probe");
        std::fs::write(f.corpus().join("core.md"), "---\nname: core\n---\nFixture core.\n").unwrap();
        f
    }

    fn project(&self) -> PathBuf {
        self.base.join("project")
    }

    fn corpus(&self) -> PathBuf {
        self.base.join("home/.local/share/agent-ways/hooks/ways")
    }

    fn way(&self, id: &str, trigger: &str, body: &str) {
        let dir = self.corpus().join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let name = id.rsplit('/').next().unwrap();
        let text = format!("---\ndescription: {name} guidance\nvocabulary: {name} words\n{trigger}\nscope: agent\nrefire: 0.15\n---\n{body}\n");
        std::fs::write(dir.join(format!("{name}.md")), text).unwrap();
    }

    /// Session `SID`'s transcript, holding `text`.
    fn transcript(&self, text: &str) -> PathBuf {
        let dir = self.base.join("home/.claude/projects").join(claude_sessions::project_slug(&self.project().to_string_lossy()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{SID}.jsonl"));
        std::fs::write(&path, text).unwrap();
        path
    }

    fn ways(&self, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> String {
        let home = self.base.join("home");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
        cmd.args(args).current_dir(self.project()).env_clear();
        cmd.env("PATH", std::env::var_os("PATH").unwrap()).env("PWD", self.project()).env("HOME", &home).env("XDG_RUNTIME_DIR", self.base.join("run"));
        for (var, dir) in [("DATA", ".local/share"), ("STATE", ".local/state"), ("CONFIG", ".config"), ("CACHE", ".cache")] {
            cmd.env(format!("XDG_{var}_HOME"), home.join(dir));
        }
        cmd.envs(env.iter().copied());
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "ways {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// `ways hook <event>` for a prompt, with the transcript the payload
    /// names.
    fn prompt(&self, event: &str, text: &str, transcript: Option<&PathBuf>, env: &[(&str, &str)]) -> String {
        let mut payload = json!({ "session_id": SID, "cwd": self.project(), "hook_event_name": "UserPromptSubmit", "prompt": text });
        if let Some(t) = transcript {
            payload["transcript_path"] = json!(t);
        }
        self.ways(&["hook", event], &payload.to_string(), env)
    }

    /// Whether the threshold way fires on a prompt over `transcript`.
    fn full_fires(&self, transcript: Option<&PathBuf>, env: &[(&str, &str)]) -> bool {
        self.prompt("state", "carry on", transcript, env).contains("Marker full")
    }

    fn rows(&self, log: &str) -> Vec<Value> {
        let path = self.base.join(format!("home/.local/state/agent-ways/{log}.jsonl"));
        std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    fn fired(&self, way: &str) -> Vec<Value> {
        self.rows("events").into_iter().filter(|r| r["event"] == "way_fired" && r["way"] == way).collect()
    }

    fn session_ways(&self) -> Value {
        serde_json::from_str(&self.ways(&["session", "ways", "--session", SID, "--json"], "", &[])).unwrap()
    }
}

fn turn(model: &str, tokens: u64) -> String {
    let usage = json!({ "input_tokens": 0, "cache_read_input_tokens": tokens, "cache_creation_input_tokens": 0 });
    format!("{}\n", json!({ "type": "assistant", "message": { "model": model, "usage": usage } }))
}

#[test]
fn a_threshold_way_fires_at_its_share_of_the_models_window() {
    for (tag, tokens, fires) in [("under", 799_999, false), ("at", 800_000, true)] {
        let f = Fixture::new(tag);
        let t = f.transcript(&turn("claude-opus-4-8", tokens));
        assert_eq!(f.full_fires(Some(&t), &[]), fires, "{tokens} of 1M");
    }
}

#[test]
fn the_operators_window_outranks_the_models() {
    let f = Fixture::new("override");
    let t = f.transcript(&turn("claude-opus-4-8", 100_000));
    assert!(!f.full_fires(Some(&t), &[]), "10% of the model's window");
    assert!(f.full_fires(Some(&t), &[("CLAUDE_CONTEXT_WINDOW", "120000")]), "83% of the operator's");
}

/// A model the table lacks is measured against the assumed 200K window, and
/// a transcript with no turn yet by its size.
#[test]
fn an_unlisted_model_and_a_session_before_its_first_turn_use_the_assumed_window() {
    let f = Fixture::new("unlisted");
    let t = f.transcript(&turn("claude-nonexistent-9", 160_000));
    assert!(f.full_fires(Some(&t), &[]));
    for (tag, bytes, fires) in [("small", 1_000, false), ("large", 1_100_000, true)] {
        let f = Fixture::new(tag);
        let t = f.transcript(&format!("{}\n", json!({ "type": "user", "message": { "content": "x".repeat(bytes) } })));
        assert_eq!(f.full_fires(Some(&t), &[]), fires, "{bytes} bytes and no turn");
    }
}

/// The threshold reads the transcript the payload names and looks for no
/// other, though the session has one.
#[test]
fn a_threshold_way_needs_the_payload_to_name_a_transcript() {
    let f = Fixture::new("unnamed");
    f.transcript(&turn("claude-opus-4-8", 950_000));
    assert!(!f.full_fires(None, &[]));
    assert!(!f.full_fires(Some(&f.base.join("absent.jsonl")), &[]));
}

/// The rows of a session with no transcript carry position 0; with one, the
/// newest turn's count and its model.
#[test]
fn a_fires_rows_carry_the_token_position() {
    for (tag, tokens, position, model) in [("bare", None, "0", "unknown"), ("turn", Some(42_000), "42000", "claude-opus-4-8")] {
        let f = Fixture::new(tag);
        let t = tokens.map(|n| f.transcript(&turn("claude-opus-4-8", n)));
        assert!(f.prompt("prompt", "a probe", t.as_ref(), &[]).contains("Marker probe"));
        let fired = f.fired("facts/probe");
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!((fired[0]["token_position"].as_str(), fired[0]["model"].as_str()), (Some(position), Some(model)));
        let scans: Vec<Value> = f.rows("decisions").into_iter().filter(|r| r["kind"] == "scan").collect();
        assert!(!scans.is_empty());
        assert!(scans.iter().all(|r| r["token_position"] == json!(position.parse::<u64>().unwrap())), "{scans:?}");
    }
}

#[test]
fn the_session_table_gives_the_gauge_and_falls_back_to_an_empty_200k_window() {
    let f = Fixture::new("table");
    f.prompt("prompt", "a probe", None, &[]);
    let bare = f.session_ways();
    assert_eq!((&bare["current_tokens_k"], &bare["context_window_k"], &bare["ways"][0]["token_pos_k"]), (&json!(0), &json!(200), &json!(0)));
    f.transcript(&turn("claude-opus-4-8", 42_000));
    let read = f.session_ways();
    assert_eq!((&read["current_tokens_k"], &read["context_window_k"], &read["ways"][0]["token_distance_k"]), (&json!(42), &json!(1000), &json!(42)));
}

/// One hook's text is counted as Claude Code counts it, in UTF-16 units up
/// to 10,000. A way over that alone still goes out, and one that would take
/// the output over it waits.
#[test]
fn one_hooks_text_is_held_to_claude_codes_cap() {
    let f = Fixture::new("cap");
    f.way("facts/a", "pattern: \\bbig\\b", &format!("# Marker a\n{}", "é".repeat(6_000)));
    f.way("facts/b", "pattern: \\bbig\\b", &format!("# Marker b\n{}", "é".repeat(3_000)));
    f.way("facts/c", "pattern: \\bbig\\b", &format!("# Marker c\n{}", "é".repeat(3_000)));
    let out = f.prompt("prompt", "a big one", None, &[]);
    let shown = ["Marker a", "Marker b", "Marker c"].iter().filter(|m| out.contains(**m)).count();
    assert_eq!(shown, 2, "9,000 two-byte characters fit and 12,000 do not");
    let held: Vec<Value> = f.rows("events").into_iter().filter(|r| r["event"] == "way_suppressed" && r["reason"] == "context_cap").collect();
    assert_eq!(held.len(), 1, "{held:?}");

    let f = Fixture::new("over");
    f.way("facts/huge", "pattern: \\bhuge\\b", &format!("# Marker huge\n{}", "x".repeat(10_500)));
    assert!(f.prompt("prompt", "a huge one", None, &[]).contains("Marker huge"));
}
