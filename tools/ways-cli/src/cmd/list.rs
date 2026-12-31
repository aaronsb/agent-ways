// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! List ways triggered in the current session with epoch and disclosure state.
//! Shows conversation-ordered progression of way firings, epoch distances,
//! check fire counts, and what brings each way back.

use anyhow::Result;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;

use crate::cmd::{context, harness};
use crate::cmd::render::{self, WayRow};
use crate::session::{self, shown::Standing};

/// A fired way with all its session state.
struct FiredWay {
    id: String,
    epoch_at_fire: u64,
    /// `None` when unknown, as is every figure below that may be.
    token_pos: Option<u64>,
    trigger: String,
    depth: u64,
    check_fires: u64,
    #[allow(dead_code)]
    parent: String,
    agent_id: String,
    /// The epoch counter and token position (in thousands) of the agent this
    /// row belongs to, which its distances are measured from.
    agent_epoch: u64,
    agent_tokens_k: Option<u64>,
    /// How many times the agent read the way after its showing.
    reads: u64,
    /// Where the way stands in its agent's thread.
    standing: Standing,
}

impl WayRow for FiredWay {
    fn id(&self) -> &str { &self.id }
    fn epoch_fired(&self) -> u64 { self.epoch_at_fire }
    fn trigger(&self) -> &str { &self.trigger }
    fn check_fires(&self) -> u64 { self.check_fires }
    fn depth(&self) -> u64 { self.depth }
    fn agent_id(&self) -> &str { &self.agent_id }
    fn compactions_left(&self) -> Option<u64> { self.standing.compactions_left() }
}

/// A way an agent was shown in an earlier context window and not in this
/// one.
struct ShownEarlier {
    id: String,
    agent_id: String,
    reads: u64,
    standing: Standing,
}

impl ShownEarlier {
    /// The way's name, its agent when that is not main, and its wait.
    fn label(&self) -> String {
        let mut notes = Vec::new();
        if self.agent_id != session::MAIN_AGENT {
            notes.push(self.agent_id.clone());
        }
        match self.standing.compactions_left() {
            Some(0) => notes.push("now".into()),
            Some(n) => notes.push(format!("{n} more window{}", if n == 1 { "" } else { "s" })),
            None => {}
        }
        if notes.is_empty() { self.id.clone() } else { format!("{} ({})", self.id, notes.join(", ")) }
    }
}

/// `returns`, `reads` and `compactions_left`: what brings a way back.
fn standing_json(entry: &mut serde_json::Value, standing: Standing, reads: u64) {
    entry["reads"] = json!(reads);
    entry["returns"] = json!(match standing {
        Standing::Unshown | Standing::Open => "now",
        Standing::Waiting(_) => "waiting",
        Standing::Shown => "after_read",
    });
    if let Standing::Waiting(left) = standing {
        entry["compactions_left"] = json!(left);
    }
}

pub fn run(session: Option<&str>, sort: &str, json_out: bool, matched: bool) -> Result<()> {
    // Auto-detect session if not provided
    let session_id = match session {
        Some(s) => s.to_string(),
        None => match detect_session() {
            Ok(s) => s,
            Err(why) => {
                let mut out = String::new();
                match why {
                    NoSession::NoMarkers => agent_fmt::say!(out, "No session markers found. Ways will appear after the first hook fires."),
                    NoSession::AllOrphaned => agent_fmt::say!(
                        out,
                        "Session markers found, but no matching transcript. List candidates with \
                         `ways session list`, then pass --session <id> to inspect one directly."
                    ),
                }
                if matched {
                    agent_fmt::say!(out, "{NO_SESSION_BLOCKS}");
                }
                agent_fmt::print_block(&out);
                return Ok(());
            }
        },
    };

    let current_epoch = session::get_epoch(&session_id);

    // Use accurate context data from transcript when available.
    // Pinning to session_id keeps detection correct when cwd is outside
    // the session's project (e.g. a session rooted in ~/.claude while the
    // shell has cd'd elsewhere) — otherwise the cwd-walk can land on
    // ~/.claude (global config) and miss the real transcript.
    let (current_tokens_k, context_window_k) = match context::get_context_for_session(&session_id) {
        Ok(ctx) => (Some(ctx.tokens_used / 1000), Some(ctx.tokens_total / 1000)),
        // Nothing on record: the position, where the harness reports one, in
        // its assumed window, else both unknown.
        Err(_) => session::token_position(&session_id).map(|tokens| (tokens / 1000, harness::ASSUMED_WINDOW / 1000)).unzip(),
    };

    // Collect metrics from JSONL (has trigger, depth, parent)
    let metrics = load_metrics(&session_id);

    // Collect all fired ways from markers
    let mut ways = collect_fired_ways(&session_id, &metrics, (current_epoch, current_tokens_k));
    let earlier = collect_shown_earlier(&session_id, &ways);

    let blocks = matched.then(|| ways_core::introspection::judge_blocks(&ways_core::firing::load_events_text_for_session(&session_id), &session_id));
    if ways.is_empty() && earlier.is_empty() {
        if json_out && matched {
            print_json(&ways, &earlier, current_epoch, current_tokens_k, context_window_k, blocks.as_deref());
            return Ok(());
        }
        let mut out = String::from("No ways triggered yet this session.\n");
        if let Some(b) = &blocks {
            out.push_str(&crate::cmd::introspect::judge_blocks_text(b));
        }
        agent_fmt::print_block(&out);
        return Ok(());
    }

    // Sort. Rows arrive main's first, then each subagent's; the sorts are
    // stable, and epochs order rows only within one agent.
    match sort {
        "name" => ways.sort_by(|a, b| a.id.cmp(&b.id)),
        "distance" => ways.sort_by(|a, b| {
            let da = a.agent_epoch.saturating_sub(a.epoch_at_fire);
            let db = b.agent_epoch.saturating_sub(b.epoch_at_fire);
            db.cmp(&da) // highest distance first
        }),
        // epoch = conversation order, per agent
        _ => ways.sort_by_key(|w| (w.agent_id != session::MAIN_AGENT, w.agent_id.clone(), w.epoch_at_fire)),
    }

    if json_out {
        print_json(&ways, &earlier, current_epoch, current_tokens_k, context_window_k, blocks.as_deref());
        return Ok(());
    }

    // Render to buffer then print
    let mut out = String::new();
    use std::fmt::Write;

    // Header
    let short_id = &session_id[..session_id.len().min(12)];
    let _ = writeln!(out);
    let _ = writeln!(
        out,
        "{} {short_id}...  {}",
        agent_theme::paint(agent_theme::Style::new().bold(), "Session"),
        agent_theme::paint(
            agent_theme::Role::Muted,
            format!("epoch {current_epoch} · {}{} ways fired", context_window_k.map(|w| format!("{w}K ctx · ")).unwrap_or_default(), distinct_ways(&ways))
        )
    );
    let _ = writeln!(out);

    let groups = render::return_groups(&ways);
    let layout = render::Layout::for_rows(&ways);
    if !ways.is_empty() {
        render::write_table_header_with(&mut out, &layout);
    }
    for w in &ways {
        // Each row's distance counts from its own agent's epoch.
        render::write_way_row_with(&mut out, w, w.agent_epoch, &groups, "", "", &layout);
    }

    // Token gauge, and how many ways may return and when
    if let (Some(tokens_k @ 1..), Some(window_k)) = (current_tokens_k, context_window_k) {
        let _ = writeln!(out);
        render::write_token_timeline(&mut out, &ways, tokens_k, window_k, &layout);
    }
    if !earlier.is_empty() {
        let _ = writeln!(out);
        let names: Vec<String> = earlier.iter().map(ShownEarlier::label).collect();
        render::write_shown_earlier(&mut out, &names, &layout);
    }

    let _ = writeln!(out);
    if let Some(b) = &blocks {
        out.push_str(&crate::cmd::introspect::judge_blocks_text(b));
    }
    agent_fmt::print_block(&out);
    Ok(())
}

// ── Data collection ────────────────────────────────────────────

/// One row per (agent, way) the session's agents have fired, main's first.
/// Each agent's rows read its own state (#815). `main_now` is main's epoch
/// and token position (thousands), already resolved by the caller.
fn collect_fired_ways(
    session_id: &str,
    metrics: &HashMap<(String, String), MetricEntry>,
    main_now: (u64, Option<u64>),
) -> Vec<FiredWay> {
    let mut ways = Vec::new();
    for agent in session::agents_in(session_id) {
        let state = session::AgentState { session_id, agent: &agent };
        let (agent_epoch, agent_tokens_k) = if agent == session::MAIN_AGENT {
            main_now
        } else {
            (state.epoch(), state.token_position().map(|t| t / 1000))
        };
        // Each thread has a record of its own.
        let thread = state.shown();
        for (way_id, epoch_at_fire) in session::list_way_epochs(session_id, &agent) {
            let (trigger, depth, parent) = metrics
                .get(&(agent.clone(), way_id.clone()))
                .map(|m| (m.trigger.clone(), m.depth, m.parent.clone()))
                .unwrap_or_else(|| ("unknown".to_string(), 0, "none".to_string()));
            ways.push(FiredWay {
                token_pos: state.way_tokens(&way_id),
                check_fires: state.check_fires(&way_id),
                reads: thread.showing(&way_id).map_or(0, |s| s.reads),
                standing: thread.standing(&way_id),
                id: way_id,
                epoch_at_fire,
                trigger,
                depth,
                parent,
                agent_id: agent.clone(),
                agent_epoch,
                agent_tokens_k,
            });
        }
    }
    ways
}

/// The ways each of the session's agents was shown in an earlier context
/// window, which have no row among `ways`: their window state went with the
/// compaction, and the record that holds them back did not.
fn collect_shown_earlier(session_id: &str, ways: &[FiredWay]) -> Vec<ShownEarlier> {
    let mut earlier = Vec::new();
    for agent in session::agents_in(session_id) {
        let thread = session::AgentState { session_id, agent: &agent }.shown();
        for id in thread.ways().filter(|id| !ways.iter().any(|w| w.agent_id == agent && w.id == **id)) {
            earlier.push(ShownEarlier {
                id: id.to_string(),
                agent_id: agent.clone(),
                reads: thread.showing(id).map_or(0, |s| s.reads),
                standing: thread.standing(id),
            });
        }
    }
    earlier
}

/// How many distinct ways fired, whichever agents fired them. The rows are
/// per (agent, way), so a way two agents fired is one way and two rows.
fn distinct_ways(ways: &[FiredWay]) -> usize {
    ways.iter().map(|w| w.id.as_str()).collect::<std::collections::HashSet<_>>().len()
}

struct MetricEntry {
    trigger: String,
    depth: u64,
    parent: String,
}

/// The newest metric per (agent, way). Rows written before the field existed
/// carry no `agent_id` and read as main's.
fn load_metrics(session_id: &str) -> HashMap<(String, String), MetricEntry> {
    let path = crate::session::session_dir(session_id).join("metrics.jsonl");
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return HashMap::new(),
    };

    let mut map = HashMap::new();
    for line in content.lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            if let Some(way) = v["way"].as_str() {
                let agent = v["agent_id"].as_str().unwrap_or(session::MAIN_AGENT);
                map.insert(
                    (agent.to_string(), way.to_string()),
                    MetricEntry {
                        trigger: v["trigger"].as_str().unwrap_or("unknown").to_string(),
                        depth: v["depth"].as_u64().unwrap_or(0),
                        parent: v["parent"].as_str().unwrap_or("none").to_string(),
                    },
                );
            }
        }
    }
    map
}

/// Whether a Claude Code session has a state dir and a matching transcript.
///
/// The state dir under `sessions_root()` outlives the transcript it describes,
/// so `is_dir()` alone happily returns an orphan — a session whose markers were
/// written once and whose transcript has since been removed or was never
/// created. Downstream, `get_context_for_session` then fails and the caller
/// silently drops to marker-derived token positions, so the render looks
/// plausible while describing a session that is not this one.
/// Pure core of the liveness check: both roots passed in. Split out because
/// `sessions_root()` reads `XDG_RUNTIME_DIR` and can shell out to `id -u`,
/// and env vars are process-global while Rust tests run in parallel — a test
/// that set it would race every other test resolving a session.
fn session_is_live_in(
    sessions_root: &Path,
    projects_root: &Path,
    session_id: &str,
) -> bool {
    sessions_root.join(session_id).is_dir()
        && claude_sessions::find_transcript_in(projects_root, None, session_id).is_some()
}

/// Why auto-detection found nothing, so the caller can say which of the two
/// it was rather than always blaming missing markers.
pub(crate) enum NoSession {
    /// No state dirs at all — no way has fired yet anywhere.
    NoMarkers,
    /// State dirs exist, but none of them has a transcript still on disk.
    AllOrphaned,
}

pub(crate) fn detect_session() -> Result<String, NoSession> {
    if let Some((_, id)) = session::caller() {
        return id.ok_or(NoSession::NoMarkers);
    }
    let sessions_root = crate::session::sessions_root();
    let sessions_root = Path::new(&sessions_root);
    let projects_root = crate::cmd::context::projects_root();
    detect_session_in(sessions_root, &projects_root)
}

/// Core of [`detect_session`], with both roots passed in.
///
/// Resolved once by the caller: `session_is_live_in` runs per candidate, and
/// re-deriving `sessions_root()` inside the loop would shell out to `id -u`
/// once per session on platforms without `XDG_RUNTIME_DIR`.
///
/// **Not yet fully injectable.** Enumeration and liveness both honor the passed
/// roots, but the project lookup still reads the global events log via
/// `paths::events_log()`, so the project-scoped branch escapes them. Closing
/// that is what stands between this and a temp-dir test of the full precedence.
fn detect_session_in(sessions_root: &Path, projects_root: &Path) -> Result<String, NoSession> {
    let project = crate::util::project_root();

    if let Some(ref proj) = project {
        let content = ways_core::firing::load_events_text_for_project_sessions(proj);
        let mut rows = super::introspect::sessions::gather_sessions(&content, Some(proj));
        rows.sort_by(|a, b| b.last_event.cmp(&a.last_event));
        for row in rows {
            if row.project != *proj || !session::is_plain_session_id(&row.member_id) {
                continue;
            }
            // Another harness has no transcript to look for here, so the
            // epoch its scans write is what shows it ran.
            let live = if row.harness == harness_api::HarnessKind::ClaudeCode.as_str() {
                session_is_live_in(sessions_root, projects_root, &row.id)
            } else {
                sessions_root.join(&row.member_id).join("epoch").is_file()
            };
            if live {
                return Ok(row.id);
            }
        }
    }

    let all = session::list_sessions_in(sessions_root);
    if all.is_empty() {
        return Err(NoSession::NoMarkers);
    }

    let sessions: Vec<String> = all
        .into_iter()
        .filter(|sid| session_is_live_in(sessions_root, projects_root, sid))
        .collect();
    if sessions.is_empty() {
        return Err(NoSession::AllOrphaned);
    }
    if sessions.len() == 1 {
        return Ok(sessions.into_iter().next().unwrap());
    }

    let mut newest: Option<(std::time::SystemTime, String)> = None;
    for sid in sessions {
        if let Ok(meta) = std::fs::metadata(sessions_root.join(&sid)) {
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            if newest.as_ref().is_none_or(|(t, _)| mtime > *t) {
                newest = Some((mtime, sid));
            }
        }
    }
    newest.map(|(_, s)| s).ok_or(NoSession::AllOrphaned)
}

/// `--matched` without a session to read the judge's blocks from.
const NO_SESSION_BLOCKS: &str = "The relevance judge's blocks are listed per session: pass --session <id>.";

fn print_json(ways: &[FiredWay], earlier: &[ShownEarlier], current_epoch: u64, current_tokens_k: Option<u64>, context_window_k: Option<u64>, blocks: Option<&[ways_core::introspection::JudgeBlock]>) {
    let output = json_output(ways, earlier, current_epoch, current_tokens_k, context_window_k, blocks);
    println!("{}", serde_json::to_string_pretty(&output).unwrap_or_default());
}

/// `blocks` is set with `--matched`: the ways the relevance judge kept out,
/// as `judge_blocks`. `earlier` is left out when it is empty.
fn json_output(ways: &[FiredWay], earlier: &[ShownEarlier], current_epoch: u64, current_tokens_k: Option<u64>, context_window_k: Option<u64>, blocks: Option<&[ways_core::introspection::JudgeBlock]>) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = ways
        .iter()
        .map(|w| {
            // Distances count from the row's own agent; main's rows use the
            // session's figures, as they always have.
            let is_main = w.agent_id == session::MAIN_AGENT;
            let (now_epoch, now_tokens_k) =
                if is_main { (current_epoch, current_tokens_k) } else { (w.agent_epoch, w.agent_tokens_k) };
            let distance = now_epoch.saturating_sub(w.epoch_at_fire);
            let token_pos_k = w.token_pos.map(|t| t / 1000);
            let token_distance_k = now_tokens_k.zip(token_pos_k).map(|(now, then)| now.saturating_sub(then));
            let mut entry = json!({
                "id": w.id,
                "epoch_at_fire": w.epoch_at_fire,
                "epoch_distance": distance,
                "token_pos_k": token_pos_k,
                "token_distance_k": token_distance_k,
                "trigger": w.trigger,
                "depth": w.depth,
                "check_fires": w.check_fires,
                "parent": w.parent,
            });
            standing_json(&mut entry, w.standing, w.reads);
            // A subagent's row names its agent; a row without the field is
            // main's, so main-only output is unchanged.
            if !is_main {
                entry["agent_id"] = json!(w.agent_id);
            }
            entry
        })
        .collect();

    let output = json!({
        "session": "current",
        "current_epoch": current_epoch,
        "current_tokens_k": current_tokens_k,
        "context_window_k": context_window_k,
        "ways_fired": distinct_ways(ways),
        "ways": entries,
    });
    let mut output = output;
    if !earlier.is_empty() {
        let entries = earlier.iter().map(|w| {
            let mut entry = json!({ "id": w.id });
            standing_json(&mut entry, w.standing, w.reads);
            if w.agent_id != session::MAIN_AGENT {
                entry["agent_id"] = json!(w.agent_id);
            }
            entry
        });
        output["shown_earlier"] = entries.collect();
    }
    if let Some(b) = blocks {
        output["judge_blocks"] = serde_json::to_value(b).unwrap_or_default();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{json_output, session_is_live_in, FiredWay};
    use std::path::PathBuf;

    /// `--matched` adds `judge_blocks`, each block's verdict fields flat
    /// beside its way and time; without it the key is absent.
    #[test]
    fn json_output_carries_the_judge_blocks_with_matched_only() {
        let text = r#"{"event":"way_judged","session":"s","ts":"2026-01-01T00:00:00Z","way":"d/b","p_yes":"0.050","threshold":"0.30","verdict":"block","mode":"enforce","engine":"e","model":"m","judge_ms":"9"}"#;
        let blocks = ways_core::introspection::judge_blocks(text, "s");
        let way = FiredWay {
            id: "d/a".into(),
            epoch_at_fire: 1,
            token_pos: Some(0),
            trigger: "keyword".into(),
            depth: 0,
            check_fires: 0,
            parent: "none".into(),
            agent_id: "main".into(),
            agent_epoch: 2,
            agent_tokens_k: Some(10),
            reads: 0,
            standing: crate::session::shown::Standing::Shown,
        };
        let out = json_output(std::slice::from_ref(&way), &[], 2, Some(10), Some(200), Some(&blocks));
        let b = &out["judge_blocks"][0];
        assert_eq!((b["way"].as_str(), b["verdict"].as_str(), b["p_yes"].as_f64(), b["threshold"].as_f64()), (Some("d/b"), Some("block"), Some(0.05), Some(0.3)));
        assert_eq!(out["ways"][0]["id"], "d/a");
        assert!(json_output(&[way], &[], 2, Some(10), Some(200), None).get("judge_blocks").is_none());
    }

    /// Build a sessions root holding a state dir per id, and a projects root
    /// holding a transcript per (slug, id). Passing an id to one and not the
    /// other is how a half-present session is staged.
    fn temp_roots(
        unique: u32,
        state_dirs: &[&str],
        transcripts: &[(&str, &str)],
    ) -> (PathBuf, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("ways_list_test_{}_{}", std::process::id(), unique));
        let _ = std::fs::remove_dir_all(&base);
        let sessions_root = base.join("sessions");
        let projects_root = base.join("projects");
        std::fs::create_dir_all(&sessions_root).unwrap();
        std::fs::create_dir_all(&projects_root).unwrap();
        for sid in state_dirs {
            std::fs::create_dir_all(sessions_root.join(sid)).unwrap();
        }
        for (slug, sid) in transcripts {
            let dir = projects_root.join(slug);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{sid}.jsonl")), "{}\n").unwrap();
        }
        (sessions_root, projects_root)
    }

    #[test]
    fn orphaned_state_dir_is_not_live() {
        // A state dir outlives its transcript. Pre-fix, `detect_session` took
        // `is_dir()` as sufficient, so an orphan won detection and the gauge
        // silently fell back to marker-derived token positions.
        let (sessions, projects) = temp_roots(line!(), &["orphan-sid"], &[]);
        assert!(!session_is_live_in(&sessions, &projects, "orphan-sid"));
        std::fs::remove_dir_all(sessions.parent().unwrap()).ok();
    }

    #[test]
    fn state_dir_plus_transcript_is_live() {
        // The positive case must still resolve, in any project dir — session
        // ids are globally unique, so the slug is irrelevant.
        let (sessions, projects) =
            temp_roots(line!(), &["real-sid"], &[("-home-aaron-someproj", "real-sid")]);
        assert!(session_is_live_in(&sessions, &projects, "real-sid"));
        std::fs::remove_dir_all(sessions.parent().unwrap()).ok();
    }

    #[test]
    fn transcript_without_state_dir_is_not_live() {
        // The other half-present shape: a transcript exists but the session
        // never wrote markers, so there is no fired-way state to render.
        let (sessions, projects) =
            temp_roots(line!(), &[], &[("-home-aaron-someproj", "no-state-sid")]);
        assert!(!session_is_live_in(&sessions, &projects, "no-state-sid"));
        std::fs::remove_dir_all(sessions.parent().unwrap()).ok();
    }
}
