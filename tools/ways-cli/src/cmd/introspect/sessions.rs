// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Session enumeration: the sessions the event log records, the plain
//! table `session list` prints and the shared input to the picker and JSON.

use std::collections::HashMap;

use anyhow::Result;

use agent_fmt::when::parse_utc_iso;

use super::scope::project_matches;
use agent_theme::{paint, Role, Style};

#[derive(serde::Serialize)]
pub(crate) struct SessionInfo {
    pub(crate) id: String,
    pub(crate) harness: String,
    pub(crate) member_id: String,
    pub(crate) turns: Option<u64>,
    pub(crate) ts: String,
    pub(crate) last_event: String,
    pub(crate) project: String,
    pub(crate) event_count: u32,
    pub(crate) way_fires: u32,
    pub(crate) duration_secs: u64,
    /// Native transcript available for optional detail.
    pub(crate) transcript: bool,
    #[serde(skip)]
    pub(crate) activity_path: Option<std::path::PathBuf>,
    /// Last observed write to the transcript or Ways activity marker.
    pub(crate) last_write: Option<String>,
    pub(crate) live: bool,
}

/// The fields of an event line that [`gather_sessions`] reads. Each is a
/// `Value`, so a field of another type reads as `v[field]` does on a fully
/// parsed line. The line's other fields are skipped without being built, which
/// keeps a scan of every archive fast.
///
/// The typed parse differs from a full parse on malformed lines the event
/// writer does not produce. It drops a line that repeats one of these keys.
/// It does not validate the skipped fields, so it accepts a line with a lone
/// surrogate escape, an out-of-range number, or deep nesting in one of them.
/// [`gather_sessions`] skips any line that is not a JSON object before parsing,
/// since a derived struct would also read a JSON array by position.
#[derive(serde::Deserialize)]
struct LogLine {
    #[serde(default)]
    session: serde_json::Value,
    #[serde(default)]
    harness: Option<String>,
    #[serde(default)]
    member_id: Option<String>,
    #[serde(default)]
    event: serde_json::Value,
    #[serde(default)]
    ts: serde_json::Value,
    #[serde(default)]
    project: serde_json::Value,
    #[serde(default)]
    discarded: serde_json::Value,
}

impl LogLine {
    /// Whether the line is a delivered fire, as
    /// [`ways_core::firing::is_delivered_fire`] judges it.
    fn is_delivered_fire(&self) -> bool {
        if self.event.as_str() != Some("way_fired") {
            return false;
        }
        let mut fire = serde_json::json!({ "event": "way_fired" });
        if !self.discarded.is_null() {
            fire["discarded"] = self.discarded.clone();
        }
        ways_core::firing::is_delivered_fire(&fire)
    }
}

impl SessionInfo {
    pub(super) fn agent(&self) -> &str {
        self.harness.parse::<harness_api::HarnessKind>().map_or(&self.harness, |h| h.registered().name)
    }

    pub(super) fn date(&self) -> String {
        self.ts.replace('T', " ").chars().take(19).collect()
    }

    pub(super) fn turn_label(&self) -> String {
        self.turns.map_or_else(|| "—".into(), |n| n.to_string())
    }
}

/// Group by member, so equal native ids from different harnesses stay apart.
/// The first project-bearing event anchors a resumed session if startup
/// predates retention. Later compactions do not change its origin.
pub(crate) fn gather_sessions(content: &str, project_filter: Option<&str>) -> Vec<SessionInfo> {
    gather_lines(content.lines(), project_filter)
}

pub(super) fn recorded(content: &str, id: &str) -> Option<SessionInfo> {
    gather_lines(content.lines().filter(|l| l.contains(id)), None).into_iter().find(|s| s.id == id)
}

fn gather_lines<'a>(lines: impl Iterator<Item = &'a str>, project_filter: Option<&str>) -> Vec<SessionInfo> {
    let mut rows = HashMap::new();
    let mut sessions = Vec::<SessionInfo>::new();
    for line in lines.filter(|l| l.trim_start().starts_with('{')) {
        let Ok(v) = serde_json::from_str::<LogLine>(line) else { continue };
        let Some(id) = v.session.as_str().filter(|s| !s.is_empty() && *s != "unknown") else { continue };
        let ts = v.ts.as_str().unwrap_or("");
        let project = v.project.as_str().unwrap_or("");
        let member = v.member_id.as_deref().unwrap_or(id);
        let delivered = v.is_delivered_fire();
        let i = *rows.entry(member.to_owned()).or_insert_with(|| {
            sessions.push(SessionInfo {
                id: id.into(),
                harness: v.harness.unwrap_or_else(|| ways_core::config::DEFAULT_HARNESS.to_string()),
                member_id: member.into(),
                ts: ts.into(),
                last_event: ts.into(),
                project: String::new(),
                event_count: 0,
                way_fires: 0,
                turns: None,
                duration_secs: 0,
                transcript: false,
                activity_path: None,
                last_write: None,
                live: false,
            });
            sessions.len() - 1
        });
        let s = &mut sessions[i];
        if s.project.is_empty() && !project.is_empty() && project != "unknown" {
            s.project = project.into();
        }
        s.event_count += 1;
        s.way_fires += u32::from(delivered);
        if !ts.is_empty() && (s.ts.is_empty() || ts < s.ts.as_str()) {
            s.ts = ts.into();
        }
        if ts > s.last_event.as_str() {
            s.last_event = ts.into();
        }
    }
    sessions.retain(|s| !s.project.is_empty() && project_filter.is_none_or(|pf| project_matches(&s.project, pf)));
    for s in &mut sessions {
        if let (Some(start), Some(end)) = (parse_utc_iso(&s.ts), parse_utc_iso(&s.last_event)) {
            s.duration_secs = end.saturating_sub(start);
        }
    }
    sessions.sort_by(|a, b| a.ts.cmp(&b.ts));
    sessions
}

pub(super) fn inventory(content: &str, scope: Option<&str>) -> Vec<SessionInfo> {
    let mut sessions = gather_sessions(content, scope);
    if !sessions.is_empty() {
        let turns = ways_core::decisions::member_turns(ways_core::decisions::sources());
        let sources = super::source::Sources::installed();
        for s in &mut sessions {
            s.turns = turns.get(&s.member_id).copied();
            sources.attach(s);
        }
    }
    sessions
}

/// The plain session table of `session list`, newest first.
pub(super) fn list_sessions(content: &str, project_filter: Option<&str>) -> Result<()> {
    let mut sessions = inventory(content, project_filter);
    if sessions.is_empty() {
        println!("No sessions found.");
        return Ok(());
    }
    mark_live(&mut sessions, &super::live::stat_file, (super::live::system_clock())());
    let mut out = String::new();
    let header = format!("  {:<19} {:<11} {:>5}  {:<20} {:>6} {:>5} {:>8}  {}", "Date (UTC)", "Agent", "Turns", "Project", "Events", "Ways", "Duration", "Session");
    agent_fmt::say!(out, "{}", paint(Style::new().bold(), header));
    for s in sessions.iter().rev().take(50) {
        let date = s.date();
        let project = s.project.rsplit('/').next().unwrap_or(&s.project);
        let duration = agent_fmt::when::duration(s.duration_secs);
        let mark = if s.live { paint(Role::Ok, "●") } else { " ".into() };
        agent_fmt::say!(out, "{mark} {date:<19} {:<11} {:>5}  {project:<20} {:>6} {:>5} {duration:>8}  {}",
            s.agent(), s.turn_label(), s.event_count, s.way_fires, super::short_id(&s.id));
    }
    agent_fmt::say!(out, "{} sessions total. ● recent activity. Open `ways session` to choose one.", sessions.len());
    agent_fmt::print_block(&out);
    Ok(())
}

pub(crate) fn mark_live(sessions: &mut [SessionInfo], stat: &dyn Fn(&std::path::Path) -> Option<super::live::Probe>, now_ms: u64) {
    for s in sessions {
        let probe = s.activity_path.as_deref().and_then(stat);
        s.last_write = probe.map(|p| agent_fmt::when::utc_iso(p.mtime_ms / 1000));
        s.live = probe.is_some_and(|p| super::live::is_live(p.mtime_ms, now_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session's transcript is found in its project's directory, named by
    /// claude-sessions' encoder (an `_` becomes `-`), or by its id under
    /// another project; one Claude Code no longer holds is marked gone.
    #[test]
    fn transcripts_are_found_by_project_or_by_id() {
        let root = std::env::temp_dir().join(format!("ways-introspect-tx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let projects = root.join("projects");
        let own = projects.join(claude_sessions::project_slug("/p/my_proj"));
        let other = projects.join("-elsewhere");
        for (d, id) in [(&own, "s1"), (&other, "s2")] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join(format!("{id}.jsonl")), "{}\n").unwrap();
        }
        let content: String = ["s1", "s2", "s3"]
            .iter()
            .map(|id| format!("{{\"event\":\"session_start\",\"session\":\"{id}\",\"ts\":\"2026-01-01T00:00:00Z\",\"project\":\"/p/my_proj\"}}\n"))
            .collect();
        let mut sessions = gather_sessions(&content, None);
        let sources = super::super::source::Sources::new(vec![claude_sessions::ClaudeDir::at(&root)]);
        for s in &mut sessions {
            sources.attach(s);
        }
        let found: Vec<(&str, bool)> = sessions.iter().map(|s| (s.id.as_str(), s.transcript)).collect();
        assert_eq!(found, [("s1", true), ("s2", true), ("s3", false)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A start stamp that is not UTC gives no duration, not one measured from 1970.
    #[test]
    fn a_non_utc_start_gives_no_duration() {
        let content = concat!(
            r#"{"event":"session_start","session":"s1","ts":"2026-01-01T00:00:00+02:00","project":"/p"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:01:00Z","way":"a/b"}"#, "\n",
        );
        let sessions = gather_sessions(content, Some("/p"));
        assert_eq!(sessions[0].duration_secs, 0);
    }

    #[test]
    fn gather_sessions_dedups_compaction_restarts() {
        // Same session id with two `session_start` lines (initial + post-compaction).
        let content = concat!(
            r#"{"event":"session_start","session":"s1","ts":"2026-01-01T00:00:00Z","project":"/p"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:01:00Z","way":"a/b"}"#, "\n",
            r#"{"event":"session_start","session":"s1","ts":"2026-01-02T00:00:00Z","project":"/p"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-02T00:01:00Z","way":"a/c"}"#, "\n",
        );
        let sessions = gather_sessions(content, Some("/p"));
        assert_eq!(sessions.len(), 1, "one entry per session id, not per session_start");
        assert_eq!(sessions[0].id, "s1");
        assert_eq!(sessions[0].ts, "2026-01-01T00:00:00Z", "keeps the origin start");
        assert_eq!(sessions[0].event_count, 4, "counts aggregate across the whole session");
        assert_eq!(sessions[0].way_fires, 2);
    }

    #[test]
    fn gather_sessions_counts_only_delivered_fires() {
        let content = concat!(
            r#"{"event":"session_start","session":"s1","ts":"2026-01-01T00:00:00Z","project":"/p"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:01:00Z","way":"a/delivered"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:02:00Z","way":"a/off","discarded":{"filter":"domain"}}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:03:00Z","way":"a/odd","discarded":"x"}"#, "\n",
            r#"{"event":"way_fired","session":"s1","ts":"2026-01-01T00:04:00Z","way":"a/null","discarded":null}"#, "\n",
        );
        let sessions = gather_sessions(content, Some("/p"));
        assert_eq!(sessions[0].event_count, 5, "every line counts as an event");
        assert_eq!(sessions[0].way_fires, 3, "a discarded object marks the fire discarded; a string or null does not");
    }

    #[test]
    fn gather_sessions_skips_lines_that_are_not_objects() {
        let content = concat!(
            r#"{"event":"session_start","session":"s1","ts":"2026-01-01T00:00:00Z","project":"/p"}"#, "\n",
            r#"["s1","way_fired","2026-01-01T00:01:00Z"]"#, "\n",
            "not json\n",
        );
        let sessions = gather_sessions(content, Some("/p"));
        assert_eq!(sessions[0].event_count, 1, "an array line is not read by position");
    }
}
