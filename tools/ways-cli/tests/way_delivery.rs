// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the shipped ways deliver by the moment an agent acts.
//!
//! A long way is split into a parent and children, and one hook output does
//! not always hold both. So a rule the agent needs as it acts stays in the
//! parent, or its child fires on the act itself. Each test here plays the
//! prompts and tool calls of one piece of work, through the hooks Claude
//! Code runs and through the calls Codex's host makes under Codex's budget,
//! and checks what text has arrived by a given step.
//!
//! The corpus is the shipped one. No embedding engine is installed in the
//! fixture home, so a way fires by its `pattern:`, `commands:` and `files:`
//! alone, the same on every machine.

#![cfg(unix)]

use harness_api::HarnessKind;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const HOSTS: [HarnessKind; 2] = [HarnessKind::ClaudeCode, HarnessKind::Codex];

/// One thing that happens in a session.
#[derive(Clone, Copy)]
enum Step {
    Prompt(&'static str),
    Bash(&'static str),
}
use Step::{Bash, Prompt};

/// A home whose app holds the checkout's ways, and a project on the adr/v1
/// contract with the shipped ADR tool.
struct Fixture {
    base: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        // Read at run time: a test binary reused from another checkout keeps
        // the path it was built at.
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into());
        let hooks = PathBuf::from(manifest).join("../../hooks").canonicalize().unwrap();
        let base = std::env::temp_dir().join(format!("way-delivery-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let f = Fixture { base };
        let app = f.base.join("home/.local/share/agent-ways");
        for dir in [app.clone(), f.base.join("run"), f.project().join(".agents"), f.project().join("docs/scripts"), f.project().join("docs/architecture")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::os::unix::fs::symlink(&hooks, app.join("hooks")).unwrap();
        std::fs::write(f.project().join(".agents/ways.yaml"), "").unwrap();
        std::fs::copy(hooks.join("ways/documentation/adr/adr-tool"), f.project().join("docs/scripts/adr")).unwrap();
        std::fs::write(f.project().join("docs/architecture/adr.yaml"), "contract: adr/v1\ndomains: {}\n").unwrap();
        assert!(Command::new("git").args(["init", "-q"]).current_dir(f.project()).status().unwrap().success());
        f
    }

    fn project(&self) -> PathBuf {
        self.base.join("project")
    }

    /// What `ways hook <args>` prints for `input`.
    fn ways(&self, args: &[&str], input: &str) -> String {
        let home = self.base.join("home");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ways"));
        cmd.arg("hook").args(args).current_dir(self.project()).env_clear();
        cmd.env("PATH", std::env::var_os("PATH").unwrap()).env("PWD", self.project()).env("HOME", &home).env("XDG_RUNTIME_DIR", self.base.join("run"));
        for (var, dir) in [("DATA", ".local/share"), ("STATE", ".local/state"), ("CONFIG", ".config"), ("CACHE", ".cache")] {
            cmd.env(format!("XDG_{var}_HOME"), home.join(dir));
        }
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "ways hook {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// The guidance Claude Code receives for `step`.
    fn claude(&self, session: &str, step: Step) -> String {
        let (hook, fields) = match step {
            Prompt(text) => ("prompt", json!({ "hook_event_name": "UserPromptSubmit", "prompt": text })),
            Bash(command) => ("command", json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": command } })),
        };
        let out = self.ways(&[hook], &self.payload(session, fields).to_string());
        let context = |l: &str| serde_json::from_str::<Value>(l).ok()?["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string);
        out.lines().filter_map(context).collect()
    }

    /// The guidance Codex receives for `event`: its payload decoded and
    /// mapped by the adapter, and the call its host makes to the engine.
    fn codex(&self, session: &str, event: Value) -> String {
        let event = harness_codex::decode(self.payload(session, event).to_string().as_bytes()).unwrap();
        let lanes = harness_codex::map_tools(&event).iter().flat_map(ways_hooks::lanes).collect();
        let call = ways_hooks::Call {
            protocol: ways_hooks::PROTOCOL,
            harness: HarnessKind::Codex,
            session_id: session.into(),
            agent_id: None,
            project: self.project().to_str().unwrap().into(),
            lanes,
            budget_bytes: harness_codex::budget_bytes(&event.kind),
            deadline_ms: harness_codex::DEADLINE.as_millis() as u64,
        };
        let reply: ways_hooks::Reply = serde_json::from_str(&self.ways(&["inject"], &serde_json::to_string(&call).unwrap())).unwrap();
        self.ways(&["commit"], &Value::from(reply.commit).to_string());
        reply.additional_context.unwrap_or_default()
    }

    fn payload(&self, session: &str, fields: Value) -> Value {
        let mut v = json!({ "session_id": session, "cwd": self.project().to_str().unwrap() });
        v.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        v
    }

    /// All the guidance `host` has given a new session after `steps`.
    fn play(&self, host: HarnessKind, session: &str, steps: &[Step]) -> String {
        let session = format!("{session}-{}", host.as_str());
        if host == HarnessKind::ClaudeCode {
            return steps.iter().map(|s| self.claude(&session, *s)).collect();
        }
        // The core posture takes most of the first output, as in a session.
        let core = self.codex(&session, json!({ "hook_event_name": "SessionStart", "source": "startup" }));
        assert!(core.contains("Core Ways of Working"), "{core}");
        steps
            .iter()
            .map(|step| {
                self.codex(
                    &session,
                    match step {
                        Prompt(text) => json!({ "hook_event_name": "UserPromptSubmit", "turn_id": "t", "prompt": text }),
                        Bash(command) => json!({ "hook_event_name": "PreToolUse", "turn_id": "t", "tool_name": "Bash", "tool_input": { "command": command } }),
                    },
                )
            })
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// In a plain project the shipped posture, with what its macro prints, and a
/// full line of 20 ids of 30 characters arrive whole in Codex.
#[test]
fn the_posture_and_a_full_line_reach_codex_whole() {
    let f = Fixture::new("full-line");
    std::fs::create_dir_all(f.base.join("home/.codex")).unwrap();
    std::fs::write(f.base.join("home/.codex/config.toml"), "[plugins.\"agent-ways@agent-ways\"]\nenabled = true\n").unwrap();
    let ids: Vec<String> = (0..20).map(|n| format!("project/way-with-long-names-{n:02}")).collect();
    assert!(ids.iter().all(|id| id.len() == 30), "{}", ids[0].len());
    for id in &ids {
        let dir = f.project().join(".agents/ways").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.md", id.rsplit('/').next().unwrap())), "---\ndescription: x\nrefire: 0.15\n---\nbody\n").unwrap();
        f.codex("full-line", json!({ "hook_event_name": "PostToolUse", "tool_name": "mcp__agent_ways__ways_read", "tool_input": { "id": id }, "tool_response": {} }));
    }
    let text = f.codex("full-line", json!({ "hook_event_name": "SessionStart", "source": "compact" }));
    assert_has(&text, "## Available Ways", "the macro's table");
    assert_has(&text, "documentation/markdown gives the reasons.", "the posture's last sentence");
    let line = text.lines().find(|l| l.starts_with("Ways shown to you earlier")).expect("the line");
    assert!(ids.iter().all(|id| line.contains(id.as_str())) && !line.contains(" more"), "{line}");
    assert!(text.len() <= harness_codex::START_BUDGET_BYTES, "{} bytes", text.len());
}

/// The titles of the ways in `text`, for a failure message.
fn titles(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("# ")).collect()
}

fn assert_has(text: &str, wanted: &str, when: &str) {
    assert!(text.contains(wanted), "{when}: no {wanted:?} in what arrived: {:?}", titles(text));
}

const CONSIDER: &str = "docs/scripts/adr consider 100 --said \"yes\" --via \"this session\"";

/// An advisor's answer is recorded under the advisor's name, and the tool's
/// default is the git user, so the flag is known before the first
/// `adr consider`.
#[test]
fn an_advisor_s_answer_is_named_before_it_is_recorded() {
    let f = Fixture::new("consider");
    for host in HOSTS {
        let prompt = f.play(host, "absent", &[Prompt("accept the adr, no one is around to answer the probes")]);
        assert_has(&prompt, "--operator advisor", &format!("{host:?}, on the prompt"));
        let first = f.play(host, "command", &[Bash(CONSIDER)]);
        assert_has(&first, "--operator advisor", &format!("{host:?}, on the first adr consider"));
        let second = f.play(host, "again", &[Bash(CONSIDER), Bash(CONSIDER)]);
        assert_has(&second, "# Considering a Decision When No One Is Present", &format!("{host:?}, by the second adr consider"));
    }
}

/// The record format arrives with the command that creates or changes a
/// record, before the agent edits its text.
#[test]
fn the_record_format_arrives_before_the_record_is_written() {
    let f = Fixture::new("record");
    const FORMAT: &str = "## Record Format (adr/v1)";
    for host in HOSTS {
        let new = [Prompt("write an adr for the cache decision"), Bash("docs/scripts/adr new core \"Cache lists\" --kind decision")];
        assert_has(&f.play(host, "commands", &new[..1]), "adr new <domain> <title>", &format!("{host:?}, on the prompt"));
        assert_has(&f.play(host, "new", &new), FORMAT, &format!("{host:?}, by adr new"));
        assert_has(&f.play(host, "set", &[Bash("docs/scripts/adr set 100 capability=core")]), FORMAT, &format!("{host:?}, on adr set"));
        // With the parent already shown, the prompt alone brings it.
        let twice = [new[0], new[0]];
        assert_has(&f.play(host, "twice", &twice), FORMAT, &format!("{host:?}, on a second prompt"));
    }
}

/// The command that answers whether CI is green arrives before the first
/// merge, whether the user asked in a prompt or the agent went ahead.
#[test]
fn the_green_ci_command_arrives_before_the_first_merge() {
    let f = Fixture::new("green");
    const COMMAND: &str = "gh pr checks <n> --json bucket -q 'all(.[]; .bucket==\"pass\" or .bucket==\"skipping\")'";
    let merge = Bash("gh pr merge 5 --merge");
    for host in HOSTS {
        let ask = Prompt("merge it once ci is green");
        assert_has(&f.play(host, "ask", &[ask]), COMMAND, &format!("{host:?}, on the prompt"));
        assert_has(&f.play(host, "merge", &[merge]), COMMAND, &format!("{host:?}, on the first gh pr merge"));
        assert_has(&f.play(host, "both", &[ask, merge]), "# Green CI Is a Command", &format!("{host:?}, by the first merge after the prompt"));
    }
}

/// The ways an owned finding leaves a change arrive with the request to fix
/// the findings.
#[test]
fn the_exits_for_a_finding_arrive_with_the_request_to_fix_them() {
    let f = Fixture::new("findings");
    for host in HOSTS {
        let text = f.play(host, "fix", &[Prompt("fix the findings")]);
        for exit in ["far larger than the change", "commits the project", "another in-flight change's files", "verification this change cannot run"] {
            assert_has(&text, exit, &format!("{host:?}, on the prompt"));
        }
    }
    // Claude Code's output holds the parent and the child.
    let text = f.play(HarnessKind::ClaudeCode, "child", &[Prompt("fix the findings")]);
    assert_has(&text, "# When an Owned Finding May Leave the Change", "Claude Code, on the prompt");
}

/// The parents that split a section off still state its key rule, since the
/// child may arrive on a later match. Two of these ways fire by meaning
/// alone, which the fixture has no engine for, so this reads the text each
/// way delivers rather than playing a session.
#[test]
fn a_parent_states_the_key_rule_of_the_section_it_split_off() {
    let f = Fixture::new("parents");
    let rules: [(&str, &[&str]); 3] = [
        (
            "meta/subagents",
            &[
                "starts from the default branch",
                "restores it from the backup and runs `touch`",
                "\"not found\" rather than a guess",
                "sized to the fix",
            ],
        ),
        ("softwaredev/code/testing/gates", &["the value it observes, the declaration it reads", "update the assertion", "fix the defect"]),
        ("documentation/adr/migration", &["keep, split, rename or delete each one"]),
    ];
    for (id, wanted) in rules {
        let file = f.base.join("home/.local/share/agent-ways/hooks/ways").join(id).join(format!("{}.md", id.rsplit('/').next().unwrap()));
        let body = ways_core::frontmatter::body_text(&std::fs::read_to_string(file).unwrap());
        for rule in wanted {
            assert_has(&body, rule, id);
        }
    }
}

/// The fixture reaches the shipped ways: a control for the tests above.
#[test]
fn the_fixture_reads_the_shipped_ways_and_no_engine() {
    let f = Fixture::new("control");
    assert!(f.base.join("home/.local/share/agent-ways/hooks/ways/softwaredev/delivery/merge/merge.md").is_file());
    assert!(!Path::new(&f.base.join("home/.local/share/agent-ways/bin")).exists());
    for host in HOSTS {
        let text = f.play(host, "quiet", &[Prompt("what is the capital of mongolia")]);
        assert!(!text.contains("# Merging"), "{host:?}: {text}");
    }
}
