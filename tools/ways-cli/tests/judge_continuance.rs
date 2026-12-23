// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways judge continuance` end to end: the built binary, an isolated HOME
//! and XDG tree, and on a key engine a stub agent on the socket in place of
//! the ways agent.
//!
//! References:
//! - ADR-418 §10: the continuance request through the judge interface.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const CONDITIONS: &str = include_str!("../../judge-core/tests/fixtures/conditions.json");
const HANDOFF: &str = "<!-- wrap=wrap-0001 head=abc -->\nContinue work on the brief.\nDO NEXT: run the tests\n";
const VERDICT: &str = r#"{"verdict":"stop","handoff":"sufficient","reason":"the card landed and nothing is pending","turns_left":0,"next_step":"start the brief card"}"#;

struct Fx {
    base: PathBuf,
    session: String,
}

impl Fx {
    fn new(name: &str, agent_yaml: &str) -> Fx {
        let base = std::env::temp_dir().join(format!("ways-cont-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        for d in ["home", "config/agent-ways/keys", "state", "runtime", "run", "proj"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        for d in ["runtime", "run"] {
            std::fs::set_permissions(base.join(d), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(base.join("config/agent-ways/agent.yaml"), agent_yaml).unwrap();
        std::fs::write(base.join("config/agent-ways/keys/anthropic"), "sk-ant-test-not-a-key\n").unwrap();
        std::fs::write(base.join("proj/handoff.md"), HANDOFF).unwrap();
        Fx { base, session: format!("cont-{name}-{}", std::process::id()) }
    }

    fn sock(&self) -> PathBuf {
        self.base.join("run/agent.sock")
    }

    fn ways(&self, args: &[&str], stdin: &str) -> Output {
        let mut c = Command::new(env!("CARGO_BIN_EXE_ways"));
        c.args(args);
        self.run(c, stdin)
    }

    /// Runs `c` in the project, with the fixture's folders for its environment.
    fn run(&self, mut c: Command, stdin: &str) -> Output {
        c.current_dir(self.base.join("proj"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.base.join("home"))
            .env("XDG_CONFIG_HOME", self.base.join("config"))
            .env("XDG_STATE_HOME", self.base.join("state"))
            .env("XDG_RUNTIME_DIR", self.base.join("runtime"))
            .env("XDG_CACHE_HOME", self.base.join("cache"))
            .env("XDG_DATA_HOME", self.base.join("data"))
            .env("WAYS_AGENT_SOCK", self.sock())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    fn continuance(&self) -> Output {
        self.ways(&["judge", "continuance", "--session", &self.session, "--handoff", "handoff.md"], CONDITIONS)
    }

    /// `ways judge continuance --parse` with `answer` on stdin.
    fn parse(&self, session: &str, answer: &serde_json::Value) -> Output {
        self.ways(&["judge", "continuance", "--session", session, "--parse", "--host"], &answer.to_string())
    }

    /// Where the records of the calls are.
    fn briefs_dir(&self) -> PathBuf {
        self.base.join("state/agent-ways/briefs/continuance")
    }

    /// The records of the calls, oldest first: every file in the folder.
    fn briefs(&self) -> Vec<serde_json::Value> {
        let Ok(entries) = std::fs::read_dir(self.briefs_dir()) else { return Vec::new() };
        let mut paths: Vec<PathBuf> = entries.map(|e| e.unwrap().path()).collect();
        paths.sort();
        paths.iter().map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()).collect()
    }

    /// The one record the calls left.
    fn brief(&self) -> serde_json::Value {
        let mut kept = self.briefs();
        assert_eq!(kept.len(), 1, "one record: {kept:#?}");
        kept.remove(0)
    }

    /// Makes the client take an agent start as failed moments ago, so it
    /// starts none and nothing outside the fixture is spawned.
    fn agent_start_failed(&self) {
        let marker = self.base.join("state/agent-ways/agent/start-failed");
        std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
        std::fs::write(&marker, "").unwrap();
    }

    fn events(&self) -> String {
        std::fs::read_to_string(self.base.join("state/agent-ways/events.jsonl")).unwrap_or_default()
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn line(out: &Output) -> serde_json::Value {
    assert!(out.status.success(), "exit {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert_eq!(text.lines().count(), 1, "one line: {text:?}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text:?}"))
}

/// The prompt a reader renders from a record's handoff and conditions.
fn rendered(brief: &serde_json::Value) -> String {
    render(&brief["handoff"], &brief["conditions"])
}

fn render(handoff: &serde_json::Value, conditions: &serde_json::Value) -> String {
    ways_agent_core::continuance::render_prompt(handoff.as_str().unwrap(), &serde_json::from_value(conditions.clone()).unwrap())
}

#[test]
fn on_a_key_engine_a_stub_agent_answers_and_the_verb_prints_the_verdict() {
    let fx = Fx::new("key", "engine: anthropic\n");
    let listener = UnixListener::bind(fx.sock()).unwrap();
    let agent = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut request = String::new();
        BufReader::new(&stream).read_line(&mut request).unwrap();
        let reply = serde_json::json!({
            // The current core, so the client does not retire the stub.
            "agent": {"version": "0", "core": ways_agent_core::protocol::CORE_VERSION, "exe": "/stub"},
            "kind": "continued",
            "engine": "anthropic",
            "provider": "anthropic",
            "model": "claude-haiku-5-5",
            "verdict": serde_json::from_str::<serde_json::Value>(VERDICT).unwrap(),
            "latency_ms": 800,
            "call": {"engine": "anthropic", "provider": "anthropic", "model": "claude-haiku-5-5", "candidates": 0,
                     "usage": {"input_tokens": 3000, "output_tokens": 90}, "cost_usd": 0.000345, "cost_source": "price_table"}
        });
        (&stream).write_all(format!("{reply}\n").as_bytes()).unwrap();
        serde_json::from_str::<serde_json::Value>(&request).unwrap()
    });
    let out = fx.continuance();
    let request = agent.join().unwrap();
    assert_eq!((request["op"].as_str(), request["engine"].as_str()), (Some("continuance"), Some("anthropic")));
    assert_eq!(request["deadline_ms"], 30_000);
    assert!(request["handoff"].as_str().unwrap().contains("DO NEXT: run the tests"));
    assert_eq!(line(&out), serde_json::from_str::<serde_json::Value>(VERDICT).unwrap());
    let events = fx.events();
    let call = events.lines().find(|l| l.contains("\"judge_call\"")).unwrap_or_else(|| panic!("no judge_call: {events}"));
    assert!(call.contains("\"purpose\":\"continuance\"") && call.contains("\"model\":\"claude-haiku-5-5\""), "{call}");
    // The call leaves one record. The prompt a reader renders from it is the
    // one the agent renders from the request it got.
    let b = fx.brief();
    assert_eq!((b["session"].as_str(), b["wrap_id"].as_str()), (Some(fx.session.as_str()), Some("wrap-0001")));
    assert_eq!(b["handoff"], HANDOFF);
    assert_eq!(b["conditions"], serde_json::from_str::<serde_json::Value>(CONDITIONS).unwrap());
    assert_eq!((b["engine"].as_str(), b["provider"].as_str(), b["model"].as_str()), (Some("anthropic"), Some("anthropic"), Some("claude-haiku-5-5")));
    assert!(b["ways_version"].as_str().unwrap().starts_with(env!("CARGO_PKG_VERSION")), "{b}");
    assert_eq!(b["outcome"], serde_json::json!({"status": "verdict", "verdict": serde_json::from_str::<serde_json::Value>(VERDICT).unwrap()}));
    assert_eq!((b["usage"]["input_tokens"].as_u64(), b["usage"]["output_tokens"].as_u64()), (Some(3000), Some(90)));
    let seen = render(&request["handoff"], &request["conditions"]);
    assert_eq!((rendered(&b), b["prompt"].as_str()), (seen.clone(), Some(seen.as_str())));
    assert_eq!(b["system"], ways_agent_core::continuance::SYSTEM);
}

#[test]
fn with_the_agent_unreachable_it_prints_a_fallback_naming_why_and_exits_0() {
    let fx = Fx::new("absent", "engine: anthropic\n");
    fx.agent_start_failed();
    let v = line(&fx.continuance());
    assert_eq!(v, serde_json::json!({"fallback": "agent_start_backoff"}));
}

#[test]
fn with_host_claude_code_prints_the_job_with_no_ways_mod_registered() {
    let fx = Fx::new("cc-host", "engine: claude-code\n");
    // No `ways judge host`, and a key on disk: without --host the session
    // would stand in on anthropic and ask the agent.
    let args = ["judge", "continuance", "--session", &fx.session, "--handoff", "handoff.md", "--host"];
    let v = line(&fx.ways(&args, CONDITIONS));
    assert_eq!(v["job"]["model"], "claude-haiku-5-5", "{v}");
    // Nothing was published: the session's disclosure engine is not held.
    assert!(!fx.base.join(format!("state/agent-ways/judge/{}/resolution.json", fx.session)).exists());
    // Without --host, the same session goes to the agent: here a fallback,
    // since a start failed moments ago.
    fx.agent_start_failed();
    assert_eq!(line(&fx.continuance()), serde_json::json!({"fallback": "agent_start_backoff"}));
}

#[test]
fn on_claude_code_it_prints_the_job_and_parse_prints_the_verdict() {
    let fx = Fx::new("cc", "engine: claude-code\nmode: off\n");
    let host = fx.ways(&["judge", "host", "--session", &fx.session], "");
    assert!(host.status.success(), "{}", String::from_utf8_lossy(&host.stderr));
    let v = line(&fx.continuance());
    let job = &v["job"];
    assert_eq!((job["model"].as_str(), job["max_tokens"].as_u64(), job["timeout_ms"].as_u64()), (Some("claude-haiku-5-5"), Some(4096), Some(30_000)));
    assert!(job["prompt"].as_str().unwrap().contains("```handoff\n<!-- wrap=wrap-0001 head=abc -->\nContinue work on the brief."));
    let answer = serde_json::json!({"text": VERDICT, "usage": {"input_tokens": 3000, "output_tokens": 90, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}});
    let parsed = fx.ways(&["judge", "continuance", "--session", &fx.session, "--parse"], &answer.to_string());
    assert_eq!(line(&parsed), serde_json::from_str::<serde_json::Value>(VERDICT).unwrap());
    assert!(fx.events().contains("\"cost_source\":\"account\""), "{}", fx.events());
    // Prose besides the verdict falls back, and still exits 0.
    let prose = serde_json::json!({"text": format!("I say stop.\n{VERDICT}")});
    let v = line(&fx.ways(&["judge", "continuance", "--session", &fx.session, "--parse"], &prose.to_string()));
    assert!(v["fallback"].as_str().unwrap().starts_with("invalid_reply: "), "{v}");
    // Stdin that is not the conditions is a usage error.
    let bad = fx.ways(&["judge", "continuance", "--session", &fx.session, "--handoff", "handoff.md"], "{}");
    assert_eq!(bad.status.code(), Some(2));
}

fn answer() -> serde_json::Value {
    serde_json::json!({"text": VERDICT, "usage": {"input_tokens": 3000, "output_tokens": 90, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0}})
}

/// The job step's arguments, as the attend mod passes them.
fn job_args(session: &str) -> [&str; 7] {
    ["judge", "continuance", "--session", session, "--handoff", "handoff.md", "--host"]
}

#[test]
fn on_claude_code_the_job_and_the_parse_leave_one_record_between_them() {
    let fx = Fx::new("kept-cc", "engine: claude-code\n");
    let v = line(&fx.ways(&job_args(&fx.session), CONDITIONS));
    let b = fx.brief();
    assert_eq!(b["outcome"], serde_json::json!({"status": "pending"}));
    // The next wrap overwrites the handoff before anyone reads the record.
    std::fs::write(fx.base.join("proj/handoff.md"), "another handoff\n").unwrap();
    line(&fx.parse(&fx.session, &answer()));
    let b = fx.brief();
    assert_eq!((rendered(&b).as_str(), b["prompt"].as_str()), (v["job"]["prompt"].as_str().unwrap(), v["job"]["prompt"].as_str()));
    assert_eq!((b["system"].as_str(), b["model"].as_str()), (v["job"]["system"].as_str(), v["job"]["model"].as_str()));
    assert_eq!((b["handoff"].as_str(), b["wrap_id"].as_str(), b["engine"].as_str()), (Some(HANDOFF), Some("wrap-0001"), Some("claude-code")));
    assert_eq!(b["outcome"], serde_json::json!({"status": "verdict", "verdict": serde_json::from_str::<serde_json::Value>(VERDICT).unwrap()}));
    assert_eq!(b["usage"]["input_tokens"], 3000);
    // A second boundary whose model call fails is a second record.
    line(&fx.ways(&job_args(&fx.session), CONDITIONS));
    line(&fx.parse(&fx.session, &serde_json::json!({"reason": "api-error"})));
    let kept = fx.briefs();
    assert_eq!(kept.len(), 2, "{kept:#?}");
    assert_eq!(kept[1]["handoff"], "another handoff\n");
    assert_eq!(kept[1]["outcome"], serde_json::json!({"status": "fallback", "reason": "model_error: api-error"}));
}

#[test]
fn a_fallback_before_any_provider_call_leaves_one_record() {
    // The agent cannot be reached.
    let fx = Fx::new("kept-absent", "engine: anthropic\n");
    fx.agent_start_failed();
    line(&fx.continuance());
    let b = fx.brief();
    assert_eq!(b["outcome"], serde_json::json!({"status": "fallback", "reason": "agent_start_backoff"}));
    assert_eq!((b["handoff"].as_str(), b["engine"].as_str(), &b["usage"]), (Some(HANDOFF), Some("anthropic"), &serde_json::Value::Null));
    assert_eq!(b["prompt"].as_str(), Some(rendered(&b).as_str()));
    // The handoff cannot be read: the record says why, and holds the conditions.
    let fx = Fx::new("kept-gone", "engine: anthropic\n");
    std::fs::remove_file(fx.base.join("proj/handoff.md")).unwrap();
    let v = line(&fx.continuance());
    let b = fx.brief();
    assert_eq!(b["outcome"], serde_json::json!({"status": "fallback", "reason": v["fallback"]}));
    assert!(v["fallback"].as_str().unwrap().starts_with("handoff: reading "), "{v}");
    assert_eq!((&b["handoff"], &b["prompt"]), (&serde_json::Value::Null, &serde_json::Value::Null));
    assert_eq!(b["conditions"], serde_json::from_str::<serde_json::Value>(CONDITIONS).unwrap());
    // No engine: a session with no host and no key.
    let fx = Fx::new("kept-none", "engine: claude-code\n");
    std::fs::remove_file(fx.base.join("config/agent-ways/keys/anthropic")).unwrap();
    let v = line(&fx.continuance());
    let b = fx.brief();
    assert_eq!(b["outcome"], serde_json::json!({"status": "fallback", "reason": v["fallback"]}));
    assert_eq!((b["handoff"].as_str(), &b["engine"]), (Some(HANDOFF), &serde_json::Value::Null));
}

#[test]
fn a_record_is_the_users_alone_and_outside_the_project() {
    let fx = Fx::new("private", "engine: claude-code\n");
    // An open umask leaves the modes to the verb.
    let script = "umask 000; exec \"$0\" \"$@\"";
    let mut c = Command::new("/bin/sh");
    c.args(["-c", script, env!("CARGO_BIN_EXE_ways")]).args(job_args(&fx.session));
    line(&fx.run(c, CONDITIONS));
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let only = || {
        let paths: Vec<PathBuf> = std::fs::read_dir(fx.briefs_dir()).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(paths.len(), 1, "{paths:?}");
        mode(&paths[0])
    };
    assert_eq!((mode(&fx.briefs_dir()), only()), (0o700, 0o600));
    line(&fx.parse(&fx.session, &answer()));
    assert_eq!((mode(&fx.briefs_dir()), only()), (0o700, 0o600));
    let project: Vec<_> = std::fs::read_dir(fx.base.join("proj")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(project, ["handoff.md"]);
}

#[test]
fn a_record_that_cannot_be_written_changes_neither_the_answer_nor_the_exit() {
    let fx = Fx::new("blocked", "engine: claude-code\n");
    let open = [fx.ways(&job_args(&fx.session), CONDITIONS), fx.parse(&fx.session, &answer())];
    assert_eq!(fx.brief()["outcome"]["status"], "verdict");
    // A file where the folder goes blocks every write, for root too.
    std::fs::remove_dir_all(fx.briefs_dir()).unwrap();
    std::fs::write(fx.briefs_dir(), "").unwrap();
    let blocked = [fx.ways(&job_args(&fx.session), CONDITIONS), fx.parse(&fx.session, &answer())];
    for (open, blocked) in open.iter().zip(&blocked) {
        assert_eq!((line(open), &open.stdout), (line(blocked), &blocked.stdout));
        let why = String::from_utf8_lossy(&blocked.stderr);
        assert!(why.lines().count() == 1 && why.contains("not kept"), "{why:?}");
    }
}

#[test]
fn an_answer_that_cannot_be_written_leaves_the_record_pending_and_waiting() {
    let fx = Fx::new("full", "engine: claude-code\n");
    line(&fx.ways(&job_args(&fx.session), CONDITIONS));
    let names = || -> Vec<String> { std::fs::read_dir(fx.briefs_dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect() };
    let pending = names();
    // A file size limit of 0 fails each write as a full disk does: the file
    // is made, no byte goes in, and a rename still works.
    let script = "trap '' XFSZ; ulimit -f 0; exec \"$0\" \"$@\"";
    let mut c = Command::new("/bin/sh");
    c.args(["-c", script, env!("CARGO_BIN_EXE_ways"), "judge", "continuance", "--session", &fx.session, "--parse", "--host"]);
    let out = fx.run(c, &answer().to_string());
    assert_eq!(line(&out), serde_json::from_str::<serde_json::Value>(VERDICT).unwrap());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not kept"), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(names(), pending, "the record keeps its pending name, and no dot-file stays");
    // It still takes an answer once there is room.
    line(&fx.parse(&fx.session, &answer()));
    let b = fx.brief();
    assert_eq!((b["handoff"].as_str(), b["outcome"]["status"].as_str()), (Some(HANDOFF), Some("verdict")));
}

#[test]
fn of_processes_answering_one_job_at_once_one_joins_and_none_is_lost() {
    let fx = Fx::new("race", "engine: claude-code\n");
    line(&fx.ways(&job_args(&fx.session), CONDITIONS));
    let ready = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                ready.wait();
                let out = fx.parse(&fx.session, &answer());
                line(&out);
                assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
            });
        }
    });
    let kept = fx.briefs();
    assert_eq!(kept.len(), 8, "{kept:#?}");
    assert!(kept.iter().all(|b| b["outcome"]["status"] == "verdict"), "{kept:#?}");
    assert_eq!(kept.iter().filter(|b| b["handoff"] == HANDOFF).count(), 1, "{kept:#?}");
}

#[test]
fn sessions_judging_at_once_keep_their_own_records() {
    let fx = Fx::new("many", "engine: claude-code\n");
    let sessions: Vec<String> = (0..8).map(|i| format!("{}-{i}", fx.session)).collect();
    let all_jobs_out = std::sync::Barrier::new(sessions.len());
    std::thread::scope(|scope| {
        for (i, session) in sessions.iter().enumerate() {
            let (fx, all_jobs_out) = (&fx, &all_jobs_out);
            scope.spawn(move || {
                let file = format!("handoff-{i}.md");
                std::fs::write(fx.base.join("proj").join(&file), format!("wrap=wrap-000{i}\nthe handoff of {session}\n")).unwrap();
                let job = fx.ways(&["judge", "continuance", "--session", session, "--handoff", &file, "--host"], CONDITIONS);
                all_jobs_out.wait();
                line(&job);
                line(&fx.parse(session, &serde_json::json!({"text": VERDICT, "usage": {"input_tokens": 1000 + i, "output_tokens": 1}})));
            });
        }
    });
    let kept = fx.briefs();
    assert_eq!(kept.len(), sessions.len(), "{kept:#?}");
    for (i, session) in sessions.iter().enumerate() {
        let b = kept.iter().find(|b| b["session"] == *session).unwrap_or_else(|| panic!("no record of {session}"));
        assert_eq!(b["handoff"], format!("wrap=wrap-000{i}\nthe handoff of {session}\n"));
        assert_eq!((b["usage"]["input_tokens"].as_u64(), b["outcome"]["status"].as_str()), (Some(1000 + i as u64), Some("verdict")));
    }
}
