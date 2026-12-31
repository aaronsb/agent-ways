// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A way is shown once to each agent thread, and returns only after the
//! agent reads it again.
//!
//! Each scenario runs `ways hook <event>` the way Claude Code does, against
//! an isolated HOME and XDG tree. The agents' transcripts are written by the
//! test, so it sets each thread's token position before each call. Every
//! transcript names `claude-haiku-4-5`, a 200k window, and the way `bo/w`
//! has `refire: 0.05`, which once brought it back every [`H`] tokens and now
//! decides nothing.
//!
//! References:
//! - ADR-715: shown once per thread, and the back-off counted in
//!   compactions after a read.

use std::path::PathBuf;
use std::process::{Command, Stdio};

fn ways_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ways"))
}

/// The sessions root the binary writes to, as `ways sessions-root` prints
/// it: the binary owns the rule (`session::sessions_root`), and the child
/// inherits this process's `XDG_RUNTIME_DIR`, as every command here does.
fn sessions_root() -> String {
    static ROOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_ways")).arg("sessions-root").output().expect("run ways sessions-root");
        assert!(out.status.success(), "ways sessions-root failed");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    })
    .clone()
}

/// The tokens `bo/w` once waited before it fired again: 0.05 of a 200k
/// window.
const H: u64 = 10_000;
const MODEL: &str = "claude-haiku-4-5";

struct Sim {
    base: PathBuf,
    home: PathBuf,
    state: PathBuf,
    project: PathBuf,
    session: String,
}

impl Sim {
    /// A tree with `bo/w` on `^git commit` (`refire: 0.05`), `bo/once` on
    /// `^git tag` (`refire: once`), and `bo/sub` for a dispatch that says
    /// "deploy", which reaches subagents. `config` is written as the user's
    /// config.yaml when given.
    fn new(name: &str, config: Option<&str>) -> Sim {
        let base = std::env::temp_dir().join(format!("ways-backoff-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let home = base.join("home");
        let state = base.join("state");
        let project = base.join("project");
        std::fs::create_dir_all(&project).unwrap();
        let ways = home.join(".local/share/agent-ways/hooks/ways/bo");
        for (id, fields) in [
            ("w", "commands: ^git\\ commit\nscope: agent\nrefire: 0.05"),
            ("once", "commands: ^git\\ tag\nscope: agent\nrefire: once"),
            ("sub", "pattern: \\bdeploy\\b\npattern_strict: true\ncommands: ^make\\ deploy\nscope: agent, subagent\nrefire: 0.05"),
        ] {
            let dir = ways.join(id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{id}.md")), format!("---\ndescription: test way {id}\n{fields}\n---\n# Marker {id}\n\nbody of {id}\n")).unwrap();
        }
        if let Some(yaml) = config {
            let dir = home.join(".config/agent-ways");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("config.yaml"), yaml).unwrap();
        }
        let session = format!("backoff-{name}-{}", std::process::id());
        let _ = std::fs::remove_dir_all(format!("{}/{session}", sessions_root()));
        let sim = Sim { base, home, state, project, session };
        sim.at(None, 0);
        sim
    }

    fn transcripts(&self) -> PathBuf {
        let slug: String = self.project.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        self.home.join(".claude/projects").join(slug)
    }

    fn transcript(&self) -> PathBuf {
        self.transcripts().join(format!("{}.jsonl", self.session))
    }

    /// Sets `agent`'s token position (main: `None`) to `tokens`, with one
    /// assistant turn of `model` that reports it.
    fn at_model(&self, agent: Option<&str>, tokens: u64, model: &str) {
        let path = match agent {
            None => self.transcript(),
            Some(a) => self.transcripts().join(&self.session).join(format!("subagents/agent-{a}.jsonl")),
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let line = format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","model":"{model}","content":[{{"type":"text","text":"working"}}],"usage":{{"input_tokens":{tokens},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        );
        std::fs::write(path, format!("{line}\n")).unwrap();
    }

    fn at(&self, agent: Option<&str>, tokens: u64) {
        self.at_model(agent, tokens, MODEL);
    }

    fn ways(&self) -> Command {
        let mut cmd = Command::new(ways_bin());
        cmd.current_dir(&self.project)
            .env("PWD", &self.project)
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("XDG_STATE_HOME", &self.state)
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_BIN_HOME", self.home.join(".local/bin"));
        for var in [
            "CLAUDE_PROJECT_DIR",
            "CLAUDE_AGENT_ID",
            "CLAUDE_SESSION_ID",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_CONTEXT_WINDOW",
            "WAYS_AGENT_SOCK",
            "WAYS_CLAUDE_BIN",
        ] {
            cmd.env_remove(var);
        }
        cmd
    }

    /// Runs `ways hook <event>` on `payload`, with the session, cwd and
    /// transcript filled in, and `agent_id` when given; returns stdout.
    fn hook(&self, event: &str, mut payload: serde_json::Value, agent: Option<&str>) -> String {
        payload["session_id"] = self.session.clone().into();
        payload["cwd"] = self.project.to_string_lossy().into_owned().into();
        payload["transcript_path"] = self.transcript().to_string_lossy().into_owned().into();
        if let Some(a) = agent {
            payload["agent_id"] = a.into();
        }
        let mut child = self.ways().args(["hook", event]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), payload.to_string().as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "hook {event}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn bash(&self, agent: Option<&str>, command: &str) -> String {
        self.hook(
            "command",
            serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}}),
            agent,
        )
    }

    /// Whether a `git commit` from `agent` at `tokens` delivers `bo/w`.
    fn commit_at(&self, agent: Option<&str>, tokens: u64) -> bool {
        self.at(agent, tokens);
        self.bash(agent, "git commit -m x").contains("# Marker w")
    }

    /// Compaction: SessionStart with `source: compact`.
    fn compact(&self) {
        self.start("compact");
    }

    /// SessionStart with `source` (`startup`, `resume`, `clear`, `compact`).
    fn start(&self, source: &str) {
        self.hook("session-start", serde_json::json!({"hook_event_name": "SessionStart", "source": source}), None);
    }

    /// The fire rows of this session (`way_fired` and `way_redisclosed`)
    /// for `way`, oldest first.
    fn fires(&self, way: &str) -> Vec<serde_json::Value> {
        self.events(|v| (v["event"] == "way_fired" || v["event"] == "way_redisclosed") && v["way"] == way)
    }

    fn events(&self, pick: impl Fn(&serde_json::Value) -> bool) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.state.join("agent-ways/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v["session"] == self.session.as_str() && pick(v))
            .collect()
    }

    /// The thread's record of `way`: the reads after its showing, and the
    /// compaction epoch of its last showing or read. `None` before it is
    /// shown.
    fn record(&self, agent: &str, way: &str) -> Option<(u64, u64)> {
        let v = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(self.record_path(agent)).ok()?).ok()?;
        Some((v[way]["reads"].as_u64()?, v[way]["epoch"].as_u64()?))
    }

    fn record_path(&self, agent: &str) -> PathBuf {
        self.state.join("agent-ways/refire-counts").join(&self.session).join(format!("{agent}.json"))
    }

    /// `agent` opens `way` through `ways_read`.
    fn read(&self, agent: Option<&str>, way: &str) {
        self.hook(
            "pull",
            serde_json::json!({"hook_event_name": "PostToolUse", "tool_name": "mcp__agent-ways__ways_read", "tool_input": {"id": way}}),
            agent,
        );
    }

    /// What each `shown_record_failed` row of this session says is wrong.
    fn faults(&self) -> Vec<String> {
        self.events(|v| v["event"] == "shown_record_failed").iter().map(|v| v["fault"].as_str().unwrap_or("").to_string()).collect()
    }

    /// The `way_suppressed` rows of this session for `way`, oldest first, as
    /// (reason, compaction epoch, compactions left).
    fn held(&self, way: &str) -> Vec<(String, u64, Option<u64>)> {
        let n = |v: &serde_json::Value| v.as_str().and_then(|s| s.parse().ok());
        self.events(|v| v["event"] == "way_suppressed" && v["way"] == way)
            .iter()
            .map(|v| (v["reason"].as_str().unwrap_or("").to_string(), n(&v["compaction_epoch"]).unwrap_or(u64::MAX), n(&v["compactions_left"])))
            .collect()
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(format!("{}/{}", sessions_root(), self.session));
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// The field `key` of each row, as a number.
fn field(rows: &[serde_json::Value], key: &str) -> Vec<u64> {
    rows.iter().map(|r| r[key].as_str().and_then(|s| s.parse().ok()).or_else(|| r[key].as_u64()).unwrap_or(u64::MAX)).collect()
}

fn shown(epoch: u64) -> (String, u64, Option<u64>) {
    ("shown".into(), epoch, None)
}

fn waiting(epoch: u64, left: u64) -> (String, u64, Option<u64>) {
    ("waiting".into(), epoch, Some(left))
}

/// A way that keeps matching fires once: not again in its window, not after
/// a compaction and not after a resume. Each window it matches in logs one
/// `way_suppressed` row with the reason `shown`, and a resume, which stays
/// in its window, logs no second one.
#[test]
fn a_way_fires_once_across_matches_a_compaction_and_a_resume() {
    let s = Sim::new("once-thread", None);
    assert!(s.commit_at(None, 1_000), "the first match fires");
    assert!(!s.commit_at(None, 1_100), "a match in the same window");
    s.compact();
    assert!(!s.commit_at(None, 5_000), "a match after a compaction");
    assert!(!s.commit_at(None, 6_000));
    s.start("resume");
    assert!(!s.commit_at(None, 7_000), "a match after a resume");
    s.compact();
    assert!(!s.commit_at(None, 2_000), "a match two windows later");
    assert_eq!(s.fires("bo/w").len(), 1);
    assert_eq!(s.record("main", "bo/w"), Some((0, 0)), "shown in epoch 0 and never read");
    assert_eq!(s.held("bo/w"), vec![shown(0), shown(1), shown(2)], "one row a window");
}

/// The tokens passed since the showing bring nothing back, and nor does a
/// token position that drops below it, as one does when the transcript
/// rotates. The rows carry the record's fields and no token threshold.
#[test]
fn no_token_position_brings_a_shown_way_back() {
    let s = Sim::new("tokens", None);
    assert!(s.commit_at(None, 1_000));
    for t in [1_000 + H, 1_001 + H, 1_001 + 8 * H, 199_000, 500, 0] {
        assert!(!s.commit_at(None, t), "at {t} tokens");
    }
    let fires = s.fires("bo/w");
    assert_eq!((field(&fires, "token_position"), field(&fires, "reads"), field(&fires, "compaction_epoch")), (vec![1_000], vec![0], vec![0]));
    let held = s.events(|v| v["event"] == "way_suppressed" && v["way"] == "bo/w");
    assert_eq!((field(&held, "token_position"), field(&held, "reads")), (vec![1_000 + H], vec![0]), "{held:#?}");
    for row in fires.iter().chain(&held) {
        assert!(row.get("refire_threshold").is_none() && row.get("refire_n").is_none(), "{row}");
    }
}

/// A way read in a later window than its showing may fire once the epoch
/// has moved by 2, then 4, then 8 since the read. Each window before that
/// logs `waiting` with the compactions left, and the fire that ends the wait
/// moves the epoch and keeps the reads.
#[test]
fn each_read_doubles_the_compactions_a_way_waits() {
    let s = Sim::new("reads", None);
    let mut epoch = 0;
    let mut compact = || {
        s.compact();
        epoch += 1;
        epoch
    };
    assert!(s.commit_at(None, 1_000));
    let mut fired = vec![0];
    for (reads, wait) in [(1, 2), (2, 4), (3, 8)] {
        let read_at = compact();
        s.read(None, "bo/w");
        assert_eq!(s.record("main", "bo/w"), Some((reads, read_at)));
        let before = s.held("bo/w").len();
        assert!(!s.commit_at(None, 1_000), "held in the window of read {reads}");
        for left in (1..wait).rev() {
            let now = compact();
            assert!(!s.commit_at(None, 1_000), "read {reads}, {left} compactions left");
            assert_eq!(s.held("bo/w").last(), Some(&waiting(now, left)));
        }
        assert_eq!(s.held("bo/w").len() - before, wait as usize, "one row a window");
        let now = compact();
        assert!(s.commit_at(None, 1_000), "returns {wait} compactions after read {reads}");
        assert!(!s.commit_at(None, 1_000), "once");
        assert_eq!(s.record("main", "bo/w"), Some((reads, now)), "the fire moves the epoch and keeps the reads");
        fired.push(now);
    }
    let fires = s.fires("bo/w");
    assert_eq!(field(&fires, "compaction_epoch"), fired);
    assert_eq!(field(&fires, "reads"), vec![0, 1, 2, 3]);
    let events: Vec<&str> = fires.iter().map(|v| v["event"].as_str().unwrap()).collect();
    assert_eq!(events, vec!["way_fired", "way_redisclosed", "way_redisclosed", "way_redisclosed"]);
}

/// A read in the window the way was shown or last read in changes nothing:
/// its text is still there.
#[test]
fn a_read_in_the_same_window_changes_nothing() {
    let s = Sim::new("same-window", None);
    assert!(s.commit_at(None, 1_000));
    s.read(None, "bo/w");
    assert_eq!(s.record("main", "bo/w"), Some((0, 0)), "read in the window it was shown in");
    s.compact();
    s.read(None, "bo/w");
    s.read(None, "bo/w");
    assert_eq!(s.record("main", "bo/w"), Some((1, 1)), "the second read of a window is not counted");
    s.start("resume");
    s.read(None, "bo/w");
    assert_eq!(s.record("main", "bo/w"), Some((1, 1)), "a resume opens no window");
}

/// A read of a way not yet shown stands for its showing: injection does not
/// repeat it, in this window or a later one.
#[test]
fn a_read_of_an_unshown_way_stands_for_its_showing() {
    let s = Sim::new("read-first", None);
    s.read(None, "bo/w");
    assert_eq!(s.record("main", "bo/w"), Some((0, 0)));
    assert!(!s.commit_at(None, 1_000));
    s.compact();
    assert!(!s.commit_at(None, 1_000));
    assert!(s.fires("bo/w").is_empty());
    assert_eq!(s.held("bo/w"), vec![shown(0), shown(1)]);
}

/// `refire_backoff: 1` keeps every wait at one compaction: a way that was
/// read returns in each later window it matches in, and one never read still
/// does not return.
#[test]
fn a_backoff_factor_of_one_keeps_every_wait_at_one_compaction() {
    let s = Sim::new("g1", Some("refire_backoff: 1\n"));
    assert!(s.commit_at(None, 1_000));
    s.compact();
    assert!(!s.commit_at(None, 1_000), "not read, so not back");
    for reads in 1..=3 {
        s.read(None, "bo/w");
        assert!(!s.commit_at(None, 1_000), "never twice in one window");
        s.compact();
        assert!(s.commit_at(None, 1_000), "one compaction after read {reads}");
        s.compact();
    }
    assert_eq!(field(&s.fires("bo/w"), "reads"), vec![0, 1, 2, 3]);
}

/// Main and two subagents keep separate records: each gets its own first
/// fire of the way, and a read in one opens it in no other.
#[test]
fn each_agent_thread_keeps_its_own_record() {
    let s = Sim::new("threads", None);
    assert!(s.commit_at(None, 1_000));
    for sub in ["asub1", "asub2"] {
        assert!(s.commit_at(Some(sub), 1_000), "{sub} first fire");
        assert!(!s.commit_at(Some(sub), 1_001 + H), "{sub} held");
    }
    s.compact();
    s.read(Some("asub1"), "bo/w");
    assert_eq!((s.record("main", "bo/w"), s.record("asub1", "bo/w"), s.record("asub2", "bo/w")), (Some((0, 0)), Some((1, 1)), Some((0, 0))));
    s.compact();
    s.compact();
    assert!(s.commit_at(Some("asub1"), 1_000), "asub1 read it");
    assert!(!s.commit_at(Some("asub2"), 1_000));
    assert!(!s.commit_at(None, 1_000));
    let agents: Vec<String> = s.fires("bo/w").iter().map(|r| r["agent_id"].as_str().unwrap().to_string()).collect();
    assert_eq!(agents, vec!["main", "asub1", "asub2", "asub1"]);
}

/// `refire: once` and a fraction behave alike: the way is shown once in
/// its thread, whatever the window.
#[test]
fn once_means_once_per_thread() {
    let s = Sim::new("once", None);
    let tag = |t: u64| {
        s.at(None, t);
        s.bash(None, "git tag v1").contains("# Marker once")
    };
    assert!(tag(1_000));
    assert!(!tag(199_000));
    s.compact();
    assert!(!tag(2_000), "a new window is the same thread");
    assert_eq!(s.fires("bo/once").len(), 1);
}

/// A way injected at SubagentStart is the subagent's first showing, so no
/// match in that subagent fires it, and main's record is untouched.
#[test]
fn a_subagent_start_injection_is_the_first_showing() {
    let s = Sim::new("inject", None);
    s.hook(
        "task",
        serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Task", "tool_input": {"prompt": "deploy the service"}}),
        None,
    );
    s.at(Some("ainj"), 1_000);
    let start = s.hook("subagent-start", serde_json::json!({"hook_event_name": "SubagentStart", "agent_type": "general-purpose"}), Some("ainj"));
    assert!(start.contains("# Marker sub"), "{start}");
    assert_eq!(s.record("ainj", "bo/sub"), Some((0, 0)));
    assert_eq!(s.record("main", "bo/sub"), None);
    let deploy = |t: u64| {
        s.at(Some("ainj"), t);
        s.bash(Some("ainj"), "make deploy").contains("# Marker sub")
    };
    assert!(!deploy(1_001 + H));
    s.compact();
    assert!(!deploy(1_000));
}

/// A record written before this rule holds the number of fires: 1 or more
/// reads as shown and never read, 0 as not shown. The next write keeps
/// every way in the new form.
#[test]
fn an_older_record_of_fire_counts_reads_as_shown() {
    let s = Sim::new("older", None);
    let path = s.record_path("main");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"bo/w":14,"bo/once":0}"#).unwrap();
    assert!(!s.commit_at(None, 1_000), "fired before the upgrade");
    assert!(s.bash(None, "git tag v1").contains("# Marker once"), "never fired");
    assert_eq!((s.record("main", "bo/w"), s.record("main", "bo/once")), (Some((0, 0)), Some((0, 0))));
}

/// A record that does not parse is moved aside, never written over, and a
/// new one started. A way shown in this window is still held, by its marker,
/// and is recorded again; one shown before it fires once more. One event a
/// window says so.
#[test]
fn an_unparsable_record_is_moved_aside_and_this_windows_ways_stay_held() {
    let s = Sim::new("garbage", None);
    let path = s.record_path("main");
    assert!(s.bash(None, "git tag v1").contains("# Marker once"));
    s.compact();
    assert!(s.commit_at(None, 1_000));
    let garbage = r#"{"bo/w": {"reads"#;
    std::fs::write(&path, garbage).unwrap();
    assert!(!s.commit_at(None, 1_000), "shown in this window");
    assert_eq!(std::fs::read_to_string(path.with_extension("json.unparsable")).unwrap(), garbage);
    assert_eq!(s.record("main", "bo/w"), Some((0, 1)), "the hold recorded it again");
    assert!(s.bash(None, "git tag v1").contains("# Marker once"), "the lost record held it");
    std::fs::write(&path, garbage).unwrap();
    assert!(!s.commit_at(None, 1_000));
    assert_eq!(s.faults(), ["unparsable"], "one event a window");
    s.compact();
    assert!(!s.commit_at(None, 1_000), "the new record outlives the window");
}

/// A record that cannot be read for any reason but its absence is left as
/// it is: nothing is written in its place. The window's markers hold what was
/// shown in it, for main and for a subagent injected at its start.
#[test]
fn an_unreadable_record_is_never_written_over() {
    let s = Sim::new("unreadable", None);
    // A directory where each file belongs: it exists and does not read.
    for agent in ["main", "ainj"] {
        std::fs::create_dir_all(s.record_path(agent).join("keep")).unwrap();
    }
    assert!(s.commit_at(None, 1_000));
    for _ in 0..3 {
        assert!(!s.commit_at(None, 1_000), "held by the marker");
    }
    s.hook("task", serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": "Task", "tool_input": {"prompt": "deploy the service"}}), None);
    let start = s.hook("subagent-start", serde_json::json!({"hook_event_name": "SubagentStart", "agent_type": "general-purpose"}), Some("ainj"));
    assert!(start.contains("# Marker sub"), "{start}");
    assert!(!s.bash(Some("ainj"), "make deploy").contains("# Marker sub"), "the injection holds it");
    assert!(s.record_path("main").join("keep").is_dir() && s.record_path("ainj").join("keep").is_dir());
    assert_eq!(s.faults(), ["unreadable", "unreadable"], "one event for each agent");
}

/// Each fault of the epoch file is logged at the compaction that meets it,
/// apart from the record's own, and the count goes on.
#[test]
fn a_broken_epoch_file_is_logged_and_the_count_goes_on() {
    let s = Sim::new("epoch-fault", None);
    s.compact();
    s.compact();
    assert!(s.commit_at(None, 1_000));
    let epoch = s.record_path("main").with_file_name("compactions");
    std::fs::write(&epoch, "not a number").unwrap();
    s.compact();
    assert_eq!(std::fs::read_to_string(&epoch).unwrap(), "3", "2 is the last epoch the record holds");
    assert!(!s.commit_at(None, 1_000));
    std::fs::remove_file(&epoch).unwrap();
    std::fs::create_dir(&epoch).unwrap();
    s.compact();
    assert!(epoch.is_dir(), "an unreadable epoch is not written over");
    assert_eq!(s.faults(), ["unparsable", "unreadable"]);
    let files: Vec<String> = s.events(|v| v["event"] == "shown_record_failed").iter().map(|v| v["file"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(files, ["epoch", "epoch"]);
}

/// A record that cannot be written does not remove the gate in its window,
/// and says so once.
#[cfg(unix)]
#[test]
fn an_unwritable_record_still_holds_this_windows_ways() {
    use std::os::unix::fs::PermissionsExt;
    let s = Sim::new("unwritable", None);
    let dir = s.record_path("main").parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    // A user the mode does not bind, such as root, has nothing to test.
    let bound = std::fs::write(dir.join("probe"), "").is_err();
    let fired: Vec<bool> = (0..4).map(|_| s.commit_at(None, 1_000)).collect();
    let faults = s.faults();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    if bound {
        assert_eq!(fired, [true, false, false, false]);
        assert_eq!(faults, ["unwritable"]);
    }
}

/// A way whose wait ends in the window the agent reads another copy of it
/// may still return: a marker stands in only for a way the record does not
/// name.
#[test]
fn a_marker_does_not_hold_a_way_the_record_lets_return() {
    let s = Sim::new("marker-return", None);
    assert!(s.commit_at(None, 1_000));
    s.compact();
    s.read(None, "bo/w");
    s.compact();
    s.compact();
    // The marker of a stamp this window made, beside a record that is open.
    let marker = PathBuf::from(format!("{}/{}/ways/bo/w/.marker.main", sessions_root(), s.session));
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, "0\tagent\tmain").unwrap();
    assert!(s.commit_at(None, 1_000));
}

/// `ways session ways` says of each (agent, way) row what brings it back:
/// a read, or the compactions left. A way shown in an earlier window is
/// named too, since it stays quiet.
#[test]
fn ways_list_shows_what_brings_each_way_back() {
    let s = Sim::new("list", None);
    assert!(s.commit_at(None, 1_000));
    assert!(s.bash(None, "git tag v1").contains("# Marker once"));
    s.compact();
    s.read(None, "bo/w");
    assert!(s.commit_at(Some("alist"), 1_000));
    let list = |args: &[&str]| {
        let out = s.ways().args(["session", "ways", "--session", &s.session]).args(args).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    let json: serde_json::Value = serde_json::from_str(&list(&["--json"])).unwrap();
    let row = |agent: Option<&str>| {
        json["ways"].as_array().unwrap().iter().find(|r| r["id"] == "bo/w" && r["agent_id"].as_str() == agent).unwrap_or_else(|| panic!("no row for {agent:?}: {json:#}")).clone()
    };
    let main = row(None);
    assert_eq!((main["returns"].as_str(), main["reads"].as_u64(), main["compactions_left"].as_u64()), (Some("waiting"), Some(1), Some(2)));
    let sub = row(Some("alist"));
    assert_eq!((sub["returns"].as_str(), sub["reads"].as_u64()), (Some("after_read"), Some(0)));
    assert!(sub.get("compactions_left").is_none() && sub.get("refire_threshold_k").is_none(), "{sub}");
    assert_eq!(json["shown_earlier"], serde_json::json!([{"id": "bo/once", "reads": 0, "returns": "after_read"}]));
    let text = list(&[]);
    assert!(text.contains("after a read") && text.contains("2 windows") && text.contains("bo/once"), "{text}");
}

/// `ways session reset --confirm` is the explicit action for a session
/// whose guidance went quiet, so it clears the record and the compaction
/// epoch: the next match fires as the thread's first.
#[test]
fn session_reset_clears_the_record_and_the_epoch() {
    let s = Sim::new("reset", None);
    assert!(s.commit_at(None, 1_000));
    s.compact();
    assert!(!s.commit_at(None, 2_000));
    let out = s.ways().args(["session", "reset", "--session", &s.session, "--confirm"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!s.state.join("agent-ways/refire-counts").join(&s.session).exists(), "the session's record is gone");
    assert!(s.commit_at(None, 2_500));
    let fires = s.fires("bo/w");
    assert_eq!(field(&fires, "compaction_epoch"), vec![0, 0], "{fires:#?}");
}

/// The `session_start` row names its source and the compaction epoch it
/// opens, so a later reading can tell a resume, which keeps the epoch,
/// from a compaction, which moves it.
#[test]
fn session_start_logs_its_source_and_the_epoch() {
    let s = Sim::new("start-row", None);
    for source in ["startup", "compact", "resume", "compact"] {
        s.start(source);
    }
    let starts = s.events(|v| v["event"] == "session_start");
    let sources: Vec<&str> = starts.iter().map(|v| v["source"].as_str().unwrap_or("")).collect();
    assert_eq!(sources, vec!["startup", "compact", "resume", "compact"], "{starts:#?}");
    assert_eq!(field(&starts, "compaction_epoch"), vec![0, 1, 1, 2]);
}

/// A resume, or a startup that reuses the session id, keeps the record and
/// the epoch, so no shown way fires, however long the session was idle: the
/// prune of old records passes over the session that starts. `/clear`
/// arrives with a new session id, which is a new thread with no record.
#[test]
fn resume_and_startup_keep_the_record_and_clear_starts_fresh() {
    let mut s = Sim::new("sources", None);
    assert!(s.commit_at(None, 1_000));
    let idle = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 24 * 3600);
    for source in ["resume", "startup"] {
        for f in std::fs::read_dir(s.record_path("main").parent().unwrap()).unwrap().flatten() {
            std::fs::File::options().write(true).open(f.path()).unwrap().set_modified(idle).unwrap();
        }
        s.start(source);
        assert_eq!(s.record("main", "bo/w"), Some((0, 0)), "{source} keeps the record");
        assert!(!s.commit_at(None, 2_100), "{source} fires nothing shown before");
    }
    assert_eq!(s.fires("bo/w").len(), 1);

    let old = std::mem::replace(&mut s.session, format!("backoff-sources-cleared-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(format!("{}/{old}", sessions_root()));
    s.start("clear");
    assert_eq!(s.record("main", "bo/w"), None, "a new session id has no record");
    assert!(s.commit_at(None, 100));
    assert_eq!(field(&s.fires("bo/w"), "compaction_epoch"), vec![0]);
}
