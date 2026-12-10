// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The background work still in flight, as the last Stop hook's
//! `background_tasks` listed it: shells, watchers, and agents. attend's
//! Stop hook pipes its payload to `attend message inbox --drain`, which
//! records it here at every Stop. While an exit is armed, `attend keepwarm
//! check` counts it as pending where the host's `--pending` names no count
//! of that kind, and `attend keepwarm brief` lists it.
//!
//! The record is the last Stop's. At an idle due point no turn has run
//! since, so it is the latest word there is. A shell that finishes after
//! the Stop stays counted until the next turn ends, which only keeps the
//! pings going longer, never ends the session early. Inside a turn it is
//! not the latest word: a completion that reached the session after the
//! Stop, in the turn it started or delivered into a running one, is not in
//! it. The record keeps the task id the Stop named for each line, and
//! [`Background::without`] takes out the work whose end the session heard
//! of after the Stop.
//!
//! A Stop that lists nothing in flight leaves no file, so a session's
//! record stands only while its work runs, and no record reads as a last
//! Stop with nothing in flight.
//!
//! Read and write it only through [`record`] and [`read`].
//!
//! References:
//! - ADR-418 item 5: agents, shells and watchers in flight are pending.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What one Stop listed in flight: a one-line description of each shell,
/// each watcher and each agent, the task id of each, and when it was
/// recorded, in epoch seconds and in epoch milliseconds. An agent line names its kind, `subagent:
/// <description>`, `teammate: …`, `cloud session: …` or `workflow:
/// <name>`; a workflow orchestrates agents, so it counts as one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    #[serde(default)]
    pub shells: Vec<String>,
    #[serde(default)]
    pub watchers: Vec<String>,
    /// Read from `workflows` too, the name a record before the subagents,
    /// teammates and cloud sessions were counted gave it.
    #[serde(default, alias = "workflows")]
    pub agents: Vec<String>,
    #[serde(default)]
    pub at: u64,
    /// When the Stop was recorded, in epoch milliseconds, which an end
    /// heard in the same second is measured against. `at` stays for an
    /// older attend; a record that attend wrote has no `at_ms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<u64>,
    /// The task id of each line, in the order of the lines. The ids sit
    /// beside the lines rather than in them, so an attend that predates
    /// them reads the record as before and ignores this field, and a record
    /// that attend wrote reads here with no ids.
    #[serde(default, skip_serializing_if = "Ids::is_empty")]
    pub ids: Ids,
}

/// The task id of each line of a [`Background`], list by list; `""` where
/// the Stop named none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ids {
    #[serde(default)]
    pub shells: Vec<String>,
    #[serde(default)]
    pub watchers: Vec<String>,
    #[serde(default)]
    pub agents: Vec<String>,
}

impl Ids {
    fn is_empty(&self) -> bool {
        self.shells.is_empty() && self.watchers.is_empty() && self.agents.is_empty()
    }
}

/// A task notification's report that a background task ended: the task's
/// id, and when the session heard it, in epoch milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub id: String,
    pub at_ms: u64,
}

impl Background {
    /// Nothing in flight.
    pub fn is_empty(&self) -> bool {
        self.shells.is_empty() && self.watchers.is_empty() && self.agents.is_empty()
    }

    /// The record less each task whose end the session heard of after this
    /// Stop, to the millisecond. A report from before the Stop is about an
    /// earlier run: Claude Code keeps a task's id when an agent is resumed,
    /// and a Stop after the resume records it running again. A record with
    /// no `at_ms` is measured from the start of its second, so an end heard
    /// earlier in that second counts as after it. A line with no id stays,
    /// since nothing can say it ended.
    pub fn without(mut self, ended: &[Ended]) -> Background {
        let stop_ms = self.at_ms.unwrap_or(self.at.saturating_mul(1000));
        let gone = |id: &str| !id.is_empty() && ended.iter().any(|e| e.id == id && e.at_ms > stop_ms);
        keep(&mut self.shells, &mut self.ids.shells, &gone);
        keep(&mut self.watchers, &mut self.ids.watchers, &gone);
        keep(&mut self.agents, &mut self.ids.agents, &gone);
        self
    }

    fn push(&mut self, kind: Kind, id: &str, line: String) {
        let (lines, ids) = match kind {
            Kind::Shell => (&mut self.shells, &mut self.ids.shells),
            Kind::Watcher => (&mut self.watchers, &mut self.ids.watchers),
            Kind::Agent => (&mut self.agents, &mut self.ids.agents),
        };
        lines.push(line);
        ids.push(id.to_string());
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Shell,
    Watcher,
    Agent,
}

/// Keeps the lines, and their ids beside them, whose id is not `gone`. A
/// line past the end of `ids` has no id.
fn keep(lines: &mut Vec<String>, ids: &mut Vec<String>, gone: &impl Fn(&str) -> bool) {
    let padded = std::mem::take(ids).into_iter().chain(std::iter::repeat(String::new()));
    (*lines, *ids) = std::mem::take(lines).into_iter().zip(padded).filter(|(_, id)| !gone(id)).unzip();
}

/// The longest description kept, in characters.
const LINE_MAX: usize = 200;

fn path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{session_id}.background.json"))
}

/// Records `b` as the session's background work in flight, replacing the
/// last record; one with nothing in flight removes it and writes none.
pub fn record(dir: &Path, session_id: &str, b: &Background) -> std::io::Result<()> {
    let path = path(dir, session_id);
    if b.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_string(b).map_err(std::io::Error::other)?;
    crate::write_atomic(dir, &path, &text)
}

/// The session's last record, or `None` where none was written, the last
/// Stop listed nothing, or it does not read.
pub fn read(dir: &Path, session_id: &str) -> Option<Background> {
    let text = std::fs::read_to_string(path(dir, session_id)).ok()?;
    serde_json::from_str(&text).ok()
}

/// The background work a Stop hook payload lists at `now_ms`, in epoch
/// milliseconds, read leniently: `None`
/// where the payload is no JSON object or carries no `background_tasks`
/// array, so a payload of another shape records nothing. A task no longer
/// running is left out. A task whose status is `idle` is left out too, as a
/// defence only: Claude Code 2.1.332's declarations say a teammate between
/// turns reports `running`, and no Stop payload seen so far says `idle`, so
/// this filter may never apply. What keeps idle teammates out of the agents
/// in flight is the attend mod's live `$.agent.list()`, whose list replaces
/// this record's subagents and teammates in the brief. Each task's `id`
/// goes beside its line. The types
/// are those Claude Code 2.1.332 writes:
///
/// - shells: `shell`, by its command line;
/// - watchers: `monitor` and `MCP task`, by their description;
/// - agents: `subagent`, `teammate` and `cloud session` by their
///   description, and `workflow` by its name, each line led by its type.
///
/// `dream`, `auto-mode scan` and `memory save` are the host's own
/// housekeeping, which no one waits on, and a type this does not know is
/// left out too.
pub fn from_stop_payload(payload: &str, now_ms: u64) -> Option<Background> {
    let doc: serde_json::Value = serde_json::from_str(payload).ok()?;
    let tasks = doc.get("background_tasks")?.as_array()?;
    let mut b = Background { at: now_ms / 1000, at_ms: Some(now_ms), ..Background::default() };
    for t in tasks {
        let field = |k: &str| t.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        if field("status").is_some_and(|s| matches!(s, "completed" | "failed" | "killed" | "stopped" | "idle")) {
            continue;
        }
        let described = || field("description").or(field("name"));
        let (list, kind, text) = match field("type") {
            Some("shell") => (Kind::Shell, None, field("command").or(field("description"))),
            Some("monitor") => (Kind::Watcher, None, field("description").or(field("tool"))),
            Some("MCP task") => (Kind::Watcher, None, field("description").or(field("tool"))),
            Some(kind @ ("subagent" | "teammate" | "cloud session")) => (Kind::Agent, Some(kind), described()),
            Some("workflow") => (Kind::Agent, Some("workflow"), field("name").or(field("description"))),
            // The host's own work, which keeps nothing of the session's waiting.
            Some("dream" | "auto-mode scan" | "memory save") => continue,
            _ => continue,
        };
        let text = text.unwrap_or("(no description)");
        let line = one_line(&match kind {
            Some(k) => format!("{k}: {text}"),
            None => text.to_string(),
        });
        b.push(list, field("id").unwrap_or(""), line);
    }
    Some(b)
}

fn one_line(s: &str) -> String {
    let first = s.lines().next().unwrap_or("").trim();
    if first.chars().count() <= LINE_MAX {
        return first.to_string();
    }
    let mut cut: String = first.chars().take(LINE_MAX - 1).collect();
    cut.push('…');
    cut
}


#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kw-bg-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        d
    }

    #[test]
    fn a_running_shell_and_a_monitor_are_recorded_and_read_back() {
        let payload = r#"{"hook_event_name":"Stop","stop_hook_active":false,"background_tasks":[
            {"id":"b1","type":"shell","status":"running","description":"run the suite","command":"cargo test\n--all"},
            {"id":"m1","type":"monitor","status":"running","description":"watch CI on #1403","server":"gh","tool":"watch"},
            {"id":"a1","type":"subagent","status":"running","description":"review","agent_type":"Explore"},
            {"id":"w1","type":"workflow","status":"running","description":"build the wave","name":"wave3"},
            {"id":"b2","type":"shell","status":"completed","description":"done","command":"true"}]}"#;
        let b = from_stop_payload(payload, 42_500).unwrap();
        assert_eq!(b.shells, strings(&["cargo test"]));
        assert_eq!(b.watchers, strings(&["watch CI on #1403"]));
        assert_eq!(b.agents, strings(&["subagent: review", "workflow: wave3"]));
        assert_eq!(b.ids, Ids { shells: strings(&["b1"]), watchers: strings(&["m1"]), agents: strings(&["a1", "w1"]) });
        assert_eq!((b.at, b.at_ms), (42, Some(42_500)));
        let dir = dir("roundtrip");
        record(&dir, "s1", &b).unwrap();
        assert_eq!(read(&dir, "s1"), Some(b));
        assert_eq!(read(&dir, "s2"), None);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// One task of each type the 2.1.332 serializer writes: shells and
    /// monitors, MCP tasks as watchers, subagents, teammates, cloud
    /// sessions and workflows as agents, and the host's own housekeeping
    /// left out, as is a type this does not know.
    #[test]
    fn each_task_type_lands_in_its_bucket() {
        let payload = r#"{"background_tasks":[
            {"type":"subagent","status":"running","description":"review the diff","agent_type":"Explore"},
            {"type":"workflow","status":"running","name":"wave3"},
            {"type":"shell","status":"running","command":"cargo build"},
            {"type":"monitor","status":"running","description":"watch CI"},
            {"type":"MCP task","status":"running","description":"index the docs","server":"kg","tool":"ingest"},
            {"type":"teammate","status":"running","description":"scout@crew"},
            {"type":"cloud session","status":"running","description":"port the parser"},
            {"type":"dream","status":"running","description":"consolidate"},
            {"type":"auto-mode scan","status":"running","description":"classify"},
            {"type":"memory save","status":"running","description":"save"},
            {"type":"something new","status":"running","description":"unknown"}]}"#;
        let b = from_stop_payload(payload, 1).unwrap();
        assert_eq!(b.shells, strings(&["cargo build"]));
        assert_eq!(b.watchers, strings(&["watch CI", "index the docs"]));
        assert_eq!(b.agents, strings(&["subagent: review the diff", "workflow: wave3", "teammate: scout@crew", "cloud session: port the parser"]));
        // The payload named no ids: each line has "" beside it.
        assert_eq!(b.ids.agents, strings(&["", "", "", ""]));
    }

    /// A task the Stop lists as `idle` records nothing; one running stays.
    /// Claude Code is not known to write `idle` here, so this pins the
    /// defensive filter only.
    #[test]
    fn an_idle_teammate_is_not_recorded() {
        let payload = r#"{"background_tasks":[
            {"id":"t1","type":"teammate","status":"idle","description":"engineering"},
            {"id":"t2","type":"teammate","status":"running","description":"comms"}]}"#;
        let b = from_stop_payload(payload, 1).unwrap();
        assert_eq!((b.agents, b.ids.agents), (strings(&["teammate: comms"]), strings(&["t2"])));
    }

    fn ended(id: &str, at_ms: u64) -> Ended {
        Ended { id: id.to_string(), at_ms }
    }

    /// A Stop at 100 s records a shell, two monitors and an agent. The
    /// session then hears, after the Stop, that the shell, one monitor and
    /// the agent ended: only the other monitor stays in flight, with its
    /// id beside it.
    #[test]
    fn work_whose_end_was_heard_after_the_stop_leaves_the_record() {
        let payload = r#"{"background_tasks":[
            {"id":"b1","type":"shell","status":"running","command":"cargo test"},
            {"id":"m1","type":"monitor","status":"running","description":"watch CI"},
            {"id":"m2","type":"monitor","status":"running","description":"watch logs"},
            {"id":"a1","type":"subagent","status":"running","description":"review"}]}"#;
        let b = from_stop_payload(payload, 100_000).unwrap();
        let left = b.without(&[ended("b1", 100_400), ended("m1", 130_000), ended("a1", 101_000)]);
        assert!(left.shells.is_empty(), "{left:?}");
        assert_eq!((left.watchers.clone(), left.ids.watchers.clone()), (strings(&["watch logs"]), strings(&["m2"])));
        assert!(left.agents.is_empty(), "{left:?}");
        // A line with no id stays: nothing can say it ended.
        let bare = Background { shells: strings(&["sleep 9"]), at: 100, ..Background::default() };
        assert_eq!(bare.clone().without(&[ended("b1", 200_000)]).shells, strings(&["sleep 9"]));
    }

    /// Claude Code keeps a task's id when it resumes an agent. The agent's
    /// first run ended at 50 s; it was resumed, and the Stop at 100.9 s
    /// records it running again under the same id. The earlier end is about
    /// the earlier run, so the agent stays listed, also when it came at
    /// 100.4 s, in the Stop's own second: the record's `at_ms` measures it.
    #[test]
    fn an_agent_resumed_under_an_id_that_ended_before_the_stop_stays_listed() {
        let payload = r#"{"background_tasks":[{"id":"a1","type":"teammate","status":"running","description":"scout@crew"}]}"#;
        let b = from_stop_payload(payload, 100_900).unwrap();
        assert_eq!(b.clone().without(&[ended("a1", 50_000)]).agents, strings(&["teammate: scout@crew"]));
        assert_eq!(b.clone().without(&[ended("a1", 100_400)]).agents, strings(&["teammate: scout@crew"]));
        assert!(b.without(&[ended("a1", 101_000)]).agents.is_empty());
    }

    /// A record with no `at_ms`, as an older attend wrote it, is measured
    /// from the start of its second: an end at 100.4 s counts as after a
    /// Stop recorded at 100 s, and one at 99 s does not.
    #[test]
    fn a_record_without_milliseconds_is_measured_from_the_start_of_its_second() {
        let b: Background = serde_json::from_str(r#"{"shells":["cargo test"],"at":100,"ids":{"shells":["b1"]}}"#).unwrap();
        assert_eq!(b.at_ms, None);
        assert_eq!(b.clone().without(&[ended("b1", 99_000)]).shells, strings(&["cargo test"]));
        assert!(b.without(&[ended("b1", 100_400)]).shells.is_empty());
    }

    /// The ids sit beside the lines, so the record keeps the shape an older
    /// attend reads: its plain string lists, with the ids in a field it
    /// ignores. A record that attend wrote reads here with no ids.
    #[test]
    fn the_record_keeps_the_shape_an_older_attend_reads() {
        #[derive(Deserialize, Debug, PartialEq)]
        struct Older {
            #[serde(default)]
            shells: Vec<String>,
            #[serde(default)]
            watchers: Vec<String>,
            #[serde(default, alias = "workflows")]
            agents: Vec<String>,
            #[serde(default)]
            at: u64,
        }
        let payload = r#"{"background_tasks":[{"id":"b1","type":"shell","status":"running","command":"cargo test"},{"id":"m1","type":"monitor","status":"running","description":"watch CI"}]}"#;
        let text = serde_json::to_string(&from_stop_payload(payload, 7_000).unwrap()).unwrap();
        let older: Older = serde_json::from_str(&text).unwrap();
        assert_eq!(older, Older { shells: strings(&["cargo test"]), watchers: strings(&["watch CI"]), agents: vec![], at: 7 });
        let b: Background = serde_json::from_str(r#"{"shells":["cargo test"],"watchers":["watch CI"],"agents":[],"at":1}"#).unwrap();
        assert_eq!((b.shells.clone(), b.ids.clone()), (strings(&["cargo test"]), Ids::default()));
        assert_eq!(b.without(&[ended("b1", 9_000)]).shells, strings(&["cargo test"]));
    }

    #[test]
    fn an_empty_list_records_nothing_in_flight() {
        let b = from_stop_payload(r#"{"background_tasks":[]}"#, 7_000).unwrap();
        assert_eq!(b, Background { at: 7, at_ms: Some(7_000), ..Background::default() });
        assert!(b.is_empty());
    }

    /// A Stop that lists nothing in flight removes the last record and
    /// writes none, so a session's file stands only while work runs, and no
    /// file reads as an empty last Stop.
    #[test]
    fn an_empty_record_removes_the_file_and_writes_none() {
        let dir = dir("empty");
        let running = from_stop_payload(r#"{"background_tasks":[{"type":"shell","status":"running","command":"sleep 9"}]}"#, 1).unwrap();
        record(&dir, "s1", &running).unwrap();
        assert!(path(&dir, "s1").exists());
        record(&dir, "s1", &from_stop_payload(r#"{"background_tasks":[]}"#, 2).unwrap()).unwrap();
        assert!(!path(&dir, "s1").exists(), "the empty Stop removes the record");
        assert_eq!(read(&dir, "s1"), None);
        // With no record on file, an empty Stop writes none and is no error.
        record(&dir, "s2", &Background { at: 3, ..Background::default() }).unwrap();
        assert!(!path(&dir, "s2").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A record written before the bucket was named `agents` reads its
    /// workflows as agents.
    #[test]
    fn an_older_record_s_workflows_read_as_agents() {
        let b: Background = serde_json::from_str(r#"{"shells":[],"watchers":[],"workflows":["wave3"],"at":1}"#).unwrap();
        assert_eq!(b.agents, strings(&["wave3"]));
    }

    #[test]
    fn a_payload_of_another_shape_records_nothing() {
        for p in ["", "not json", "[]", r#"{"stop_hook_active":true}"#, r#"{"background_tasks":"x"}"#, r#"{"background_tasks":null}"#] {
            assert_eq!(from_stop_payload(p, 1), None, "{p}");
        }
        // Items of an unknown shape are left out, not fatal.
        let b = from_stop_payload(r#"{"background_tasks":[1,"x",{"type":7},{"type":"shell"}]}"#, 1).unwrap();
        assert_eq!(b.shells, strings(&["(no description)"]));
    }

    #[test]
    fn a_long_line_is_cut() {
        let long = "x".repeat(500);
        assert_eq!(one_line(&long).chars().count(), LINE_MAX);
    }
}
