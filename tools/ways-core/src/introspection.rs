// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Session-introspection substrate (ADR-153 §2).
//!
//! One typed, serde-serializable model that joins the firing-event log to way
//! frontmatter: for a session, *which ways were injected, on which turn, and —
//! as far as the recorded data honestly allows — why*. It lives in `ways-core`
//! (not the CLI) because the ADR-201 finding pipeline shares this exact
//! correlation; building it once keeps findings and introspection from drifting.
//!
//! **Join honesty (ADR-153).** The turn ↔ fired-way link is *heuristic* until
//! fire-time enrichment (increment 3) records a transcript uuid: today the finest
//! signal is a `(session, ts, token_position)` bucket. Every [`Turn`] is labelled
//! [`JoinConfidence::Heuristic`] so a consumer never mistakes a proximity guess
//! for a foreign key, and [`Turn::transcript_uuid`] / [`FiredWay::match_detail`]
//! stay `None` until that enrichment lands.
//!
//! **No fabricated semantic "why."** There is one embedding per way, so a
//! semantic fire has no recoverable matched term — only a way-level
//! [`FiredWay::fire_score`]. `match_detail` will carry a span only for the
//! keyword/command/file channels, and only once enrichment records it.
//!
//! This model is the *analytical* substrate (why a way fired: criteria, matched
//! span, transcript key). The **replay** pipeline (`ways session replay`, in `ways-cli`)
//! stays a distinct *animation* projection — `build_frames` folds the full event
//! stream into cumulative "what's active at epoch N" frames. The two are **not**
//! unified into one clustering (decided 2026-07-03, ADR-153 module note / ADR-154
//! §1): they are different views serving different jobs, joined only where they
//! meet — the why-fired drill-down looks up a frame's focused way in this model
//! **by `way_id`**, which needs no epoch alignment.
//!
//! **The clustering shares the `≤3s` gap *rule* with the replay's `build_frames`, but
//! is deliberately not identical to it** — and, per the boundary above, is not
//! meant to be. Deliberate differences: this model clusters the *fire* stream only
//! (a [`Turn`] is defined by the ways that fired, were re-disclosed, or were
//! matched and withheld, not by the `session_start` / `check_fired` events the
//! replay also folds in), sorts by timestamp, numbers
//! epochs over fire-bearing clusters only, and takes each turn's token position
//! from the event's own recorded value rather than a transcript-timeline lookup.
//! A consumer that needs the cumulative timeline reads `build_frames`; one that
//! needs the per-turn "why" reads this model; the drill-down bridges them by id.

use agent_fmt::when::parse_utc_iso;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

// ── Model ─────────────────────────────────────────────────────

/// One prompt injection resolved to the user message it augmented: the
/// injection's timestamp, for matching to a turn's fires, and the user
/// message's id in the transcript. A harness adapter reads these from its
/// transcript; a harness without one gives none, and the join stays
/// heuristic.
///
/// References:
/// - ADR-153 §3: the transcript key.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptTurn {
    pub ts: String,
    pub user_uuid: String,
}

/// How confident the join between a fired way and its turn is (ADR-153 §2).
/// `Keyed` = a foreign key (a transcript uuid) ties them; `Heuristic` = only a
/// time/token-bucket proximity guess. Never present `Heuristic` as if `Keyed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinConfidence {
    Keyed,
    Heuristic,
}

/// A way's fire-bearing match criteria, unified from the frontmatter fields that
/// decide whether a way fires. Consolidates the two inconsistent representations
/// that exist today (the typed `Frontmatter`, which omits pattern/files/commands/
/// trigger, and the untyped `WayCandidate` scan) into one honest surface.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MatchCriteria {
    /// Keyword channel — the regex matched against the prompt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// Bash channel — commands whose invocation fires the way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commands: Option<String>,
    /// File channel — path globs whose touch fires the way.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
    /// Tool channel — tool names whose call fires the way (ADR-704).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// State / explicit trigger channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// Semantic channel — the vocabulary the way's embedding is built from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vocabulary: Option<String>,
    /// Scope constraint (e.g. `subagent`, `teammate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// What actually matched, when known (ADR-153 §3, forward-only enrichment).
/// Absent for every record today; the type exists so the model's shape is stable
/// once enrichment starts recording it. Semantic fires never get a `matched_span`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MatchDetail {
    /// The matched span (regex / glob / command hit) for keyword/command/file
    /// channels. `None` for semantic — there is no term to recover.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_span: Option<String>,
    pub confidence: JoinConfidence,
}

/// One way injected into context at a turn, with why it fired — or, for a
/// `gated: true` row, a suppressed candidate: a pattern hit vetoed by the
/// semantic keyword gate (ADR-155), shown so "why didn't X fire" is
/// answerable from the session record. Gated rows inject nothing and are
/// excluded from the fire counts. A row with `suppressed` set is a way that
/// matched and was withheld (a `way_suppressed` event): its agent thread
/// was already shown it, or the hook's context cap had no room. It too injects nothing
/// and is excluded from the fire counts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FiredWay {
    pub way_id: String,
    /// The match *channel* the event recorded: `keyword` / `semantic:embedding:*`
    /// / `semantic:bash:*` (the PreToolUse embed lane, ADR-155 §4) / `bash` /
    /// `file` / `state`. Gated rows carry `keyword:gated`. The mechanism,
    /// never the matched term.
    pub trigger_channel: String,
    /// `true` for a suppressed candidate (ADR-155 keyword gate) — the pattern
    /// matched (see `match_detail`) but the way did not fire.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gated: bool,
    /// Why a matched way was withheld (`shown`, `waiting`, `context_cap`,
    /// `deadline`, or `refire` on a row from before a way was shown once), from a
    /// `way_suppressed` event. `None` for a fire.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<String>,
    /// `true` for a re-disclosure (a `way_redisclosed` event): the way's body
    /// injected again, after the agent read it and its wait ended. It injected, so it can
    /// carry a verdict, but it is not a fire: the summary counts it in
    /// `redisclosures`, as `session replay --json` does.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub redisclosed: bool,
    /// Way-level cosine for semantic fires; `None` for deterministic channels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fire_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub way_path: Option<String>,
    pub criteria: MatchCriteria,
    /// What hit — `None` until fire-time enrichment (increment 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_detail: Option<MatchDetail>,
    /// The relevance judge's verdict on this way, from its `way_judged`
    /// event (ADR-196). A way the judge blocked is a withheld row with
    /// `suppressed: judge`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge: Option<JudgeVerdict>,
}

/// What the relevance judge decided about one way in one turn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JudgeVerdict {
    /// `pass`, `block` (enforce, below threshold) or `would_block` (shadow).
    pub verdict: String,
    pub p_yes: f64,
    pub threshold: f64,
    pub mode: String,
    pub engine: String,
    pub model: String,
    /// The judge call's latency.
    pub judge_ms: u64,
    /// `ancestor` when the way was blocked with an ancestor the judge
    /// blocked, unjudged itself; the P(yes) and threshold are the ancestor's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The blocked ancestor, when `reason` is `ancestor`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ancestor: Option<String>,
}

impl JudgeVerdict {
    fn from_value(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        Some(JudgeVerdict {
            verdict: v["verdict"].as_str().filter(|s| !s.is_empty())?.to_string(),
            p_yes: str_or_num_f64(&v["p_yes"])?,
            threshold: str_or_num_f64(&v["threshold"]).unwrap_or(0.0),
            mode: s("mode"),
            engine: s("engine"),
            model: s("model"),
            judge_ms: str_or_num_u64(&v["judge_ms"]).unwrap_or(0),
            reason: v["reason"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            ancestor: v["ancestor"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
        })
    }
}

impl FiredWay {
    /// Whether this row put the way's body into context: neither gated nor
    /// suppressed.
    pub fn injected(&self) -> bool {
        !self.gated && self.suppressed.is_none()
    }
}

/// One turn (an epoch cluster of fires) of a session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Turn {
    pub epoch: u64,
    /// Recorded token position of the fires in this turn: the highest a row
    /// of it carries, `None` when none carries one, as for a harness that
    /// reports no position.
    pub token_position: Option<u64>,
    pub ts: String,
    /// The triggering message id — `None` until enrichment (increment 3) turns the
    /// heuristic time-join into a foreign key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_uuid: Option<String>,
    /// Confidence of this turn's fired-way join. `Heuristic` until enrichment.
    pub join_confidence: JoinConfidence,
    pub fired_ways: Vec<FiredWay>,
}

/// Aggregate counts over a session's introspection.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct IntrospectionSummary {
    pub turns: usize,
    pub distinct_ways: usize,
    pub total_fires: u64,
    /// Re-disclosures (`way_redisclosed`). Counted apart from `total_fires`
    /// and `distinct_ways`, which count first fires as `session replay
    /// --json` does.
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub redisclosures: u64,
    /// Pattern hits vetoed by the semantic keyword gate (ADR-155). Counted
    /// separately — a gated candidate injected nothing, so it never inflates
    /// `total_fires` or `distinct_ways`.
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub gated_candidates: u64,
    /// Matched ways withheld by the record of shown ways or the hook context cap
    /// (`way_suppressed`), and those the relevance judge blocked. Counted
    /// separately, like `gated_candidates`.
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub suppressed_candidates: u64,
    /// Of `suppressed_candidates`, the ways the relevance judge blocked.
    #[serde(skip_serializing_if = "u64_is_zero")]
    pub judge_blocked: u64,
    /// Discarded fires by what switched each way off: switched-off ways that
    /// would have fired. They reached no turn, so no row carries them.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub discarded: BTreeMap<String, u64>,
    /// Turns whose join was upgraded to `Keyed` by a transcript foreign key
    /// (ADR-153 §3). `0` until [`SessionIntrospection::join_transcript`] runs.
    pub keyed_turns: usize,
}

fn u64_is_zero(v: &u64) -> bool {
    *v == 0
}

/// A session's introspection: its turns and the ways each fired.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionIntrospection {
    pub id: String,
    pub project: String,
    /// The context window in thousands of tokens, `None` when unknown.
    pub window_k: Option<u64>,
    pub summary: IntrospectionSummary,
    pub turns: Vec<Turn>,
}

/// A way's resolved metadata: its file path and parsed criteria.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WayMeta {
    pub path: Option<String>,
    pub criteria: MatchCriteria,
}

/// Lookup from way id to its resolved metadata, built once per introspection.
pub type CriteriaMap = HashMap<String, WayMeta>;

// ── Build (the join) ──────────────────────────────────────────

impl SessionIntrospection {
    /// Build the introspection for one session from the raw event log, joining
    /// each `way_fired` event to its frontmatter criteria via `criteria`.
    ///
    /// The turn↔fire join is HEURISTIC — every [`Turn`] is labelled as such —
    /// until enrichment (ADR-153 §3) supplies a transcript uuid. Fires are grouped
    /// into turns by the same `≤3s` timestamp-gap *rule* the replay's `build_frames`
    /// uses (over the fire stream only — see the module note; the two are
    /// reconciled at increment 4, not assumed identical). A way absent from
    /// `criteria` still appears, with empty criteria — unknown, not invented.
    pub fn build(
        events: &[Value],
        session_id: &str,
        project: &str,
        window_k: impl Into<Option<u64>>,
        criteria: &CriteriaMap,
    ) -> Self {
        // A discarded fire reached no turn: it is counted in the summary and
        // has no row.
        let mut discarded: BTreeMap<String, u64> = BTreeMap::new();
        let way_events = events.iter().filter(|e| e["session"].as_str() == Some(session_id) && e["event"].as_str() == Some("way_fired"));
        for filter in way_events.filter_map(crate::firing::discarded_filter) {
            *discarded.entry(filter.to_string()).or_insert(0) += 1;
        }
        let mut fires: Vec<FireRow> = events
            .iter()
            .filter(|e| e["session"].as_str() == Some(session_id))
            .filter(|e| crate::firing::discarded_filter(e).is_none())
            .filter(|e| {
                matches!(
                    e["event"].as_str(),
                    Some("way_fired") | Some("way_redisclosed") | Some("way_keyword_gated") | Some("way_suppressed")
                )
            })
            .filter_map(FireRow::from_value)
            .collect();
        attach_verdicts(&mut fires, events, session_id);
        fires.sort_by(|a, b| a.ts.cmp(&b.ts));

        let mut turns: Vec<Turn> = Vec::new();
        let mut epoch: u64 = 0;
        let mut cluster: Vec<&FireRow> = Vec::new();
        let mut last_secs: u64 = 0;

        // A row whose stamp is not UTC is skipped: read as 0 it would open a
        // turn of its own and split the one it sits in.
        for (secs, f) in fires.iter().filter_map(|f| Some((parse_utc_iso(&f.ts)?, f))) {
            if !cluster.is_empty() && secs > last_secs + 3 {
                epoch += 1;
                turns.push(build_turn(&cluster, epoch, criteria));
                cluster.clear();
            }
            cluster.push(f);
            last_secs = secs;
        }
        if !cluster.is_empty() {
            epoch += 1;
            turns.push(build_turn(&cluster, epoch, criteria));
        }

        // Gated and suppressed candidates are shown in their turn but never
        // counted as fires — they injected nothing (ADR-155, #528).
        let count = |pred: fn(&FiredWay) -> bool| -> u64 {
            turns
                .iter()
                .map(|t| t.fired_ways.iter().filter(|w| pred(w)).count() as u64)
                .sum()
        };
        let fired = |w: &FiredWay| w.injected() && !w.redisclosed;
        let total_fires = count(fired);
        let redisclosures = count(|w| w.redisclosed);
        let gated_candidates = count(|w| w.gated);
        let suppressed_candidates = count(|w| w.suppressed.is_some());
        let judge_blocked = count(|w| w.suppressed.as_deref() == Some("judge"));
        let distinct: HashSet<&str> = turns
            .iter()
            .flat_map(|t| t.fired_ways.iter().filter(|w| fired(w)).map(|w| w.way_id.as_str()))
            .collect();
        let summary = IntrospectionSummary {
            turns: turns.len(),
            distinct_ways: distinct.len(),
            total_fires,
            redisclosures,
            gated_candidates,
            suppressed_candidates,
            judge_blocked,
            discarded,
            keyed_turns: 0, // set by join_transcript once a transcript is joined
        };

        SessionIntrospection {
            id: session_id.to_string(),
            project: project.to_string(),
            window_k: window_k.into(),
            summary,
            turns,
        }
    }

    /// The model without the rows of ways the relevance judge blocked, and
    /// without the turns that held only those: what reached the session.
    /// The summary keeps its counts, so it still says how many were blocked.
    /// Turns keep the epochs they have with `--matched`, so the numbers skip
    /// where a turn held only blocked ways.
    pub fn injected_only(mut self) -> Self {
        for t in &mut self.turns {
            t.fired_ways.retain(|w| w.suppressed.as_deref() != Some("judge"));
        }
        self.turns.retain(|t| !t.fired_ways.is_empty());
        self.summary.turns = self.turns.len();
        self
    }

    /// Convenience: build for a session from the live event log (the increment-1
    /// union reader) and the project-aware way corpus (so a fired way resolves to
    /// the criteria that actually fired, honoring ADR-143 override precedence),
    /// then upgrade the join with `prompt_turns`, the injections the harness's
    /// adapter read from the session transcript; empty when there is none.
    pub fn from_session(session_id: &str, project: &str, window_k: Option<u64>, prompt_turns: &[PromptTurn]) -> Self {
        let events = crate::firing::load_events_for_session(session_id);
        let criteria = project_criteria_map(project);
        let mut s = Self::build(&events, session_id, project, window_k, &criteria);
        s.join_transcript(prompt_turns);
        s
    }

    /// Attach `transcript_uuid` to each turn by matching its fire timestamp to the
    /// nearest `UserPromptSubmit` injection, flipping matched turns
    /// `Heuristic`→`Keyed` (ADR-153 §3). The turn→injection match is the one
    /// heuristic step (session + sub-second timestamp — the fire happens *inside*
    /// the hook); the injection→message link the adapter's transcript reader
    /// already followed is keyed. Turns with no injection within tolerance keep
    /// their `Heuristic` label. Passing an empty slice (absent transcript) is a
    /// no-op — the model stays honestly heuristic.
    pub fn join_transcript(&mut self, prompt_turns: &[PromptTurn]) {
        for turn in &mut self.turns {
            if let Some(pt) = nearest_prompt_turn(&turn.ts, prompt_turns) {
                turn.transcript_uuid = Some(pt.user_uuid.clone());
                turn.join_confidence = JoinConfidence::Keyed;
            }
        }
        self.summary.keyed_turns = self
            .turns
            .iter()
            .filter(|t| t.join_confidence == JoinConfidence::Keyed)
            .count();
    }
}

/// The tolerance for matching a turn's fire timestamp to a prompt injection. The
/// injection is recorded when the hook returns — at/just after the fires it
/// carries — so a few seconds covers hook runtime and clock skew without reaching
/// an adjacent prompt.
const JOIN_TOLERANCE_SECS: u64 = 8;

/// The prompt injection whose timestamp is closest to `turn_ts`, within tolerance
/// — but only when the match is **unambiguous**. If two prompts submitted within
/// tolerance of each other collapse into one turn (fires ≤3s apart cluster, and a
/// rapid re-submit can land inside that window), their injections resolve to
/// *different* user messages; there is then no single correct key for the turn, so
/// this returns `None` and the turn stays `Heuristic`. `Keyed` thus always means an
/// unambiguous foreign key — never a coin-flip between two candidate messages.
fn nearest_prompt_turn<'a>(
    turn_ts: &str,
    prompt_turns: &'a [PromptTurn],
) -> Option<&'a PromptTurn> {
    let turn_secs = parse_utc_iso(turn_ts)?;
    let in_tolerance: Vec<(&PromptTurn, u64)> = prompt_turns
        .iter()
        .filter_map(|pt| Some((pt, parse_utc_iso(&pt.ts)?.abs_diff(turn_secs))))
        .filter(|(_, diff)| *diff <= JOIN_TOLERANCE_SECS)
        .collect();

    // Ambiguity guard: ≥2 candidates pointing at different messages → don't key.
    let distinct: HashSet<&str> = in_tolerance.iter().map(|(pt, _)| pt.user_uuid.as_str()).collect();
    if distinct.len() > 1 {
        return None;
    }
    in_tolerance
        .into_iter()
        .min_by_key(|(_, diff)| *diff)
        .map(|(pt, _)| pt)
}

fn build_turn(cluster: &[&FireRow], epoch: u64, criteria: &CriteriaMap) -> Turn {
    let ts = cluster.first().map(|f| f.ts.clone()).unwrap_or_default();
    let token_position = cluster.iter().filter_map(|f| f.token_position).max();
    let fired_ways = cluster
        .iter()
        .map(|f| {
            let meta = criteria.get(&f.way).cloned().unwrap_or_default();
            FiredWay {
                way_id: f.way.clone(),
                trigger_channel: f.trigger.clone(),
                gated: f.gated,
                suppressed: f.suppressed.clone(),
                redisclosed: f.redisclosed,
                fire_score: f.fire_score,
                way_path: meta.path,
                criteria: meta.criteria,
                // The matched span is a fire-time record of exactly what hit, so
                // it is itself Keyed when present (ADR-153 §3). Absent for semantic
                // (no term) and for pre-enrichment records.
                match_detail: f.matched_span.clone().map(|span| MatchDetail {
                    matched_span: Some(span),
                    confidence: JoinConfidence::Keyed,
                }),
                judge: f.judge.clone(),
            }
        })
        .collect();
    Turn {
        epoch,
        token_position,
        ts,
        transcript_uuid: None,                    // enrichment: increment 3
        join_confidence: JoinConfidence::Heuristic,
        fired_ways,
    }
}

/// A single `way_fired` row, projected from the JSONL. `log_event` writes every
/// field as a JSON *string*, so numeric fields are parsed from strings (with a
/// number fallback for robustness).
struct FireRow {
    ts: String,
    way: String,
    trigger: String,
    fire_score: Option<f64>,
    token_position: Option<u64>,
    matched_span: Option<String>,
    /// `true` for a `way_keyword_gated` event (ADR-155): a suppressed
    /// candidate, not a fire.
    gated: bool,
    /// The `reason` of a `way_suppressed` event: a matched way withheld.
    suppressed: Option<String>,
    /// `true` for a `way_redisclosed` event.
    redisclosed: bool,
    judge: Option<JudgeVerdict>,
}

impl FireRow {
    fn from_value(v: &Value) -> Option<Self> {
        let way = v["way"].as_str().filter(|s| !s.is_empty())?;
        let gated = v["event"].as_str() == Some("way_keyword_gated");
        let suppressed = (v["event"].as_str() == Some("way_suppressed"))
            .then(|| v["reason"].as_str().unwrap_or("unknown").to_string());
        Some(FireRow {
            ts: v["ts"].as_str().unwrap_or("").to_string(),
            way: way.to_string(),
            // The gated event's `trigger` field records the surface
            // (prompt/task, the near-miss convention); the channel shown is
            // the gate's own name so a suppressed row is unmistakable.
            trigger: if gated {
                "keyword:gated".to_string()
            } else {
                v["trigger"].as_str().unwrap_or("").to_string()
            },
            fire_score: str_or_num_f64(&v["fire_score"]),
            token_position: str_or_num_u64(&v["token_position"]),
            matched_span: v["matched_span"].as_str().map(|s| s.to_string()),
            gated,
            suppressed,
            redisclosed: v["event"].as_str() == Some("way_redisclosed"),
            judge: None,
        })
    }
}

/// A way the relevance judge kept out of a session: when, and the verdict.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JudgeBlock {
    pub way: String,
    pub ts: String,
    #[serde(flatten)]
    pub verdict: JudgeVerdict,
}

/// The ways the relevance judge blocked in `session_id`, oldest first, from
/// the event log's text. A verdict on a candidate the record held kept
/// nothing out, so it is no block.
pub fn judge_blocks(events_text: &str, session_id: &str) -> Vec<JudgeBlock> {
    events_text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|e| is_judged(e, session_id))
        .filter_map(|e| {
            let verdict = JudgeVerdict::from_value(&e).filter(|v| v.verdict == "block")?;
            Some(JudgeBlock { way: e["way"].as_str()?.to_string(), ts: e["ts"].as_str().unwrap_or("").to_string(), verdict })
        })
        .collect()
}

/// A `way_judged` line of `session_id`, apart from a detached judge's
/// verdict on a candidate the record held, which it marks
/// `held_refire`.
fn is_judged(e: &Value, session_id: &str) -> bool {
    e["session"].as_str() == Some(session_id) && e["event"].as_str() == Some("way_judged") && e["held_refire"].as_str() != Some("true")
}

/// The gate logs `way_judged` just before the fire it allows, in the same
/// hook run. A pass or a shadow would-block joins the nearest row of the same
/// way within 3 s that has no verdict yet: a fire, a re-disclosure, or a way
/// the context cap then withheld. A block becomes a withheld row of its own,
/// since no fire follows it. A verdict on a candidate the record held
/// marks nothing: the way was not shown either way.
fn attach_verdicts(fires: &mut Vec<FireRow>, events: &[Value], session_id: &str) {
    let judged = events.iter().filter(|e| is_judged(e, session_id));
    for e in judged {
        let (Some(way), Some(verdict)) = (e["way"].as_str().filter(|w| !w.is_empty()), JudgeVerdict::from_value(e)) else { continue };
        let ts = e["ts"].as_str().unwrap_or("").to_string();
        let Some(at) = parse_utc_iso(&ts) else { continue };
        if verdict.verdict == "block" {
            fires.push(FireRow {
                ts,
                way: way.to_string(),
                trigger: "judge".into(),
                fire_score: None,
                token_position: str_or_num_u64(&e["token_position"]),
                matched_span: None,
                gated: false,
                suppressed: Some("judge".into()),
                redisclosed: false,
                judge: Some(verdict),
            });
            continue;
        }
        let near = fires
            .iter_mut()
            .filter(|f| f.way == way && f.judge.is_none() && !f.gated)
            .filter_map(|f| Some((parse_utc_iso(&f.ts)?.abs_diff(at), f)))
            .filter(|(d, _)| *d <= 3)
            .min_by_key(|(d, _)| *d);
        if let Some((_, f)) = near {
            f.judge = Some(verdict);
        }
    }
}

fn str_or_num_f64(v: &Value) -> Option<f64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_f64())
}

fn str_or_num_u64(v: &Value) -> Option<u64> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64())
}

// ── Criteria parsing ──────────────────────────────────────────

impl MatchCriteria {
    /// Parse the fire-bearing fields from a way's raw frontmatter YAML. Reads each
    /// field leniently and per-field, so an unexpected type on one field never
    /// nukes the rest, and list-valued fields (`files: [a, b]`) join with `, `.
    pub fn from_frontmatter_str(fm: &str) -> Self {
        let map: Value = serde_yaml::from_str::<serde_yaml::Value>(fm)
            .ok()
            .and_then(|y| serde_json::to_value(y).ok())
            .unwrap_or(Value::Null);
        let get = |k: &str| flex_string(&map[k]);
        MatchCriteria {
            pattern: get("pattern"),
            commands: get("commands"),
            files: get("files"),
            tool_name: get("tool_name"),
            trigger: get("trigger"),
            vocabulary: get("vocabulary"),
            scope: get("scope"),
        }
    }
}

/// A scalar (string/number/bool) → its text; a sequence → its items joined with
/// `, `; anything else (map/null/missing/empty seq) → `None`.
fn flex_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Array(seq) => {
            let parts: Vec<String> = seq.iter().filter_map(flex_string).collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        _ => None,
    }
}

/// The YAML frontmatter block of a way file — the text between the first two
/// `---` fences. `None` if the file doesn't open with a fence.
fn frontmatter_block(content: &str) -> Option<String> {
    crate::frontmatter::split(content).map(|(yaml, _)| yaml)
}

// ── Corpus resolver ───────────────────────────────────────────

/// Build a [`CriteriaMap`] by scanning way roots once. First writer wins per id,
/// so pass roots **highest-precedence first** (ADR-143: project > user > core, a
/// user way shadows the core way of the same id). Unreadable roots/files skipped.
///
/// Recognition matches the *fire path* (`scan::candidates`), not the stricter
/// [`crate::scanner`]: any `.md` with a frontmatter block is a way (skipping
/// `.check.` re-fire files). Requiring a `description:` — as `scanner` does —
/// would miss trigger-only ways like `meta/todos`, which fire but resolve to
/// nothing. The key is the *domain-prefixed* id the fire sites record
/// (`util::path_to_id` of the way file's parent dir — the same derivation
/// `candidates::way_id_from_path` uses), so it joins the event `way` field.
///
/// A way whose id has since changed on disk (corpus evolution) simply won't be
/// found by an old event referencing the former id — that fire keeps empty
/// criteria (unknown, not invented), which the model surfaces honestly.
pub fn build_criteria_map(roots: &[PathBuf]) -> CriteriaMap {
    let mut map = CriteriaMap::new();
    for root in roots {
        for path in crate::scanner::md_files(root, crate::scanner::MdKind::Ways) {
            let path = path.as_path();
            let Ok(content) = std::fs::read_to_string(path) else {
                continue;
            };
            if !crate::frontmatter::opens_with_fence(&content) {
                continue;
            }
            let Some(rel) = path.parent().and_then(|p| p.strip_prefix(root).ok()) else {
                continue;
            };
            let id = crate::util::path_to_id(rel);
            if id.is_empty() || map.contains_key(&id) {
                continue;
            }
            let criteria = frontmatter_block(&content)
                .map(|fm| MatchCriteria::from_frontmatter_str(&fm))
                .unwrap_or_default();
            map.insert(
                id,
                WayMeta {
                    path: Some(path.to_string_lossy().into_owned()),
                    criteria,
                },
            );
        }
    }
    map
}

/// The env-independent corpus in ADR-143 precedence order: user shadows core.
pub fn default_criteria_map() -> CriteriaMap {
    build_criteria_map(&crate::paths::ways_roots(None))
}

/// The full ADR-143 corpus for a given project: project ways shadow user, user
/// shadows core — so a fired way resolves to the criteria that actually fired.
/// An empty `project` (unknown project) resolves user+core only — never a
/// *relative* `.agents/ways` that would fold in whatever repo the CWD happens to
/// be inside.
pub fn project_criteria_map(project: &str) -> CriteriaMap {
    if project.is_empty() {
        return default_criteria_map();
    }
    build_criteria_map(&crate::paths::ways_roots(Some(std::path::Path::new(project))))
}

// ── Tests ─────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    /// A fire whose timestamp is not UTC is skipped, not read as 1970: the
    /// zero split the turn it sat in.
    #[test]
    fn a_non_utc_fire_is_skipped_not_epoch_zero() {
        let fire = |ts: &str, way: &str| json!({"ts": ts, "event": "way_fired", "session": "s", "way": way});
        let events = vec![
            fire("2026-01-01T00:00:00Z", "d/a"),
            fire("2026-01-01T00:00:01+00:00", "d/x"),
            fire("2026-01-01T00:00:02Z", "d/b"),
        ];
        let intro = SessionIntrospection::build(&events, "s", "/nonexistent-project", 200, &CriteriaMap::new());
        assert_eq!(intro.turns.len(), 1, "one turn: a and b are 2s apart");
    }
    use serde_json::json;

    fn crit(pattern: &str) -> MatchCriteria {
        MatchCriteria {
            pattern: Some(pattern.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn criteria_parses_lenient_fields() {
        let fm = "\
description: A way
pattern: foo|bar
files:
  - src/**/*.rs
  - README.md
vocabulary: commit changes
scope: subagent
";
        let c = MatchCriteria::from_frontmatter_str(fm);
        assert_eq!(c.pattern.as_deref(), Some("foo|bar"));
        assert_eq!(c.files.as_deref(), Some("src/**/*.rs, README.md")); // list joined
        assert_eq!(c.vocabulary.as_deref(), Some("commit changes"));
        assert_eq!(c.scope.as_deref(), Some("subagent"));
        assert!(c.commands.is_none()); // absent stays None
    }

    #[test]
    fn criteria_tolerates_missing_and_empty() {
        assert_eq!(MatchCriteria::from_frontmatter_str(""), MatchCriteria::default());
        // A bad type on one field must not nuke the others.
        let c = MatchCriteria::from_frontmatter_str("pattern: ok\nfiles: {a: 1}\n");
        assert_eq!(c.pattern.as_deref(), Some("ok"));
        assert!(c.files.is_none()); // a map is not a fire-bearing string
    }

    #[test]
    fn frontmatter_block_extracts_between_fences() {
        let doc = "---\npattern: x\nscope: y\n---\n# body\ntext\n";
        let fm = frontmatter_block(doc).unwrap();
        assert_eq!(fm, "pattern: x\nscope: y");
        assert!(frontmatter_block("no frontmatter here").is_none());
    }

    #[test]
    fn frontmatter_block_reads_crlf() {
        let doc = "---\r\npattern: x\r\nscope: y\r\n---\r\n# body\r\n";
        assert_eq!(frontmatter_block(doc).unwrap(), "pattern: x\nscope: y");
    }

    #[test]
    fn build_clusters_turns_and_labels_heuristic() {
        // Two fires 1s apart (one turn), then a third 10s later (a second turn).
        // A fire from another session and a non-fire event must be excluded.
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword","token_position":"100","matched_span":"commit"}),
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:01Z","way":"d/b","trigger":"semantic:embedding:en","fire_score":"0.73","token_position":"120"}),
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:11Z","way":"d/a","trigger":"keyword","token_position":"400"}),
            json!({"event":"way_fired","session":"other","ts":"2026-01-01T00:00:01Z","way":"d/z","trigger":"keyword"}),
            json!({"event":"session_start","session":"s1","ts":"2026-01-01T00:00:00Z"}),
        ];
        let mut criteria = CriteriaMap::new();
        criteria.insert("d/a".into(), WayMeta { path: Some("/w/a.md".into()), criteria: crit("aaa") });
        // d/b intentionally absent → resolves to empty criteria, not a panic.

        let s = SessionIntrospection::build(&events, "s1", "/proj", 200, &criteria);

        assert_eq!(s.id, "s1");
        assert_eq!(s.turns.len(), 2, "two epoch clusters");
        assert_eq!(s.summary.turns, 2);
        assert_eq!(s.summary.total_fires, 3, "other-session fire excluded");
        assert_eq!(s.summary.distinct_ways, 2, "d/a and d/b");

        let t0 = &s.turns[0];
        assert_eq!(t0.epoch, 1);
        assert_eq!(t0.token_position, Some(120), "max token_position in the cluster");
        assert_eq!(t0.join_confidence, JoinConfidence::Heuristic);
        assert_eq!(t0.transcript_uuid, None);
        assert_eq!(t0.fired_ways.len(), 2);

        // Resolved way carries its criteria + path; semantic carries a score.
        let a = &t0.fired_ways[0];
        assert_eq!(a.way_id, "d/a");
        assert_eq!(a.trigger_channel, "keyword");
        assert_eq!(a.fire_score, None);
        assert_eq!(a.way_path.as_deref(), Some("/w/a.md"));
        assert_eq!(a.criteria.pattern.as_deref(), Some("aaa"));
        // The recorded matched_span becomes a Keyed MatchDetail.
        let md = a.match_detail.as_ref().expect("matched_span → match_detail");
        assert_eq!(md.matched_span.as_deref(), Some("commit"));
        assert_eq!(md.confidence, JoinConfidence::Keyed);

        let b = &t0.fired_ways[1];
        assert_eq!(b.way_id, "d/b");
        assert_eq!(b.fire_score, Some(0.73)); // parsed from string
        assert_eq!(b.criteria, MatchCriteria::default()); // unresolved → empty
        assert!(b.match_detail.is_none(), "semantic fire has no matched span");

        assert_eq!(s.turns[1].epoch, 2);
        assert_eq!(s.turns[1].token_position, Some(400));
    }

    #[test]
    fn gated_candidates_join_as_suppressed_rows_not_fires() {
        // ADR-155: a way_keyword_gated event lands in its turn as a gated row
        // with the gate's own channel label, but never counts as a fire.
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword","token_position":"100","matched_span":"commit"}),
            json!({"event":"way_keyword_gated","session":"s1","ts":"2026-01-01T00:00:01Z","way":"d/g","trigger":"prompt","matched_span":"remember","prob_en":"0.0759","floor":"0.1500"}),
        ];
        let s = SessionIntrospection::build(&events, "s1", "/proj", 200, &CriteriaMap::new());

        assert_eq!(s.summary.total_fires, 1, "gated row is not a fire");
        assert_eq!(s.summary.distinct_ways, 1, "gated way not counted as fired");
        assert_eq!(s.summary.gated_candidates, 1);

        let t0 = &s.turns[0];
        assert_eq!(t0.fired_ways.len(), 2, "gated row still shown in its turn");
        let g = t0.fired_ways.iter().find(|w| w.gated).expect("gated row present");
        assert_eq!(g.way_id, "d/g");
        assert_eq!(g.trigger_channel, "keyword:gated");
        let md = g.match_detail.as_ref().expect("gated row records what hit");
        assert_eq!(md.matched_span.as_deref(), Some("remember"));
        assert!(!t0.fired_ways.iter().find(|w| w.way_id == "d/a").unwrap().gated);
    }

    #[test]
    fn suppressed_ways_join_as_withheld_rows_not_fires() {
        // #528: a way_suppressed event (already shown, or context cap) lands in
        // its turn with its reason, and never counts as a fire.
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"bash"}),
            json!({"event":"way_suppressed","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/b","trigger":"bash","reason":"shown"}),
            json!({"event":"way_suppressed","session":"s1","ts":"2026-01-01T00:00:01Z","way":"d/c","trigger":"bash","reason":"context_cap"}),
        ];
        let s = SessionIntrospection::build(&events, "s1", "/proj", 200, &CriteriaMap::new());

        assert_eq!(s.summary.total_fires, 1);
        assert_eq!(s.summary.distinct_ways, 1);
        assert_eq!(s.summary.suppressed_candidates, 2);
        assert_eq!(s.summary.gated_candidates, 0);

        let rows = &s.turns[0].fired_ways;
        let reason = |id: &str| rows.iter().find(|w| w.way_id == id).unwrap().suppressed.clone();
        assert_eq!(reason("d/a"), None);
        assert_eq!(reason("d/b").as_deref(), Some("shown"));
        assert_eq!(reason("d/c").as_deref(), Some("context_cap"));
        assert_eq!(rows.iter().find(|w| w.way_id == "d/b").unwrap().trigger_channel, "bash");
    }

    #[test]
    fn criteria_map_keys_match_event_ids_and_first_root_wins() {
        let base = std::env::temp_dir().join(format!("ways-critmap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hi = base.join("hi");
        let lo = base.join("lo");
        let write = |root: &std::path::Path, rel: &str, body: &str| {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, body).unwrap();
        };
        write(&hi, "api-design/dual-modes/dual-modes.md", "---\ndescription: d\npattern: HIGH\n---\nx\n");
        write(&lo, "api-design/dual-modes/dual-modes.md", "---\ndescription: d\npattern: LOW\n---\nx\n");
        write(&lo, "build/build.md", "---\ndescription: d\npattern: B\n---\nx\n");
        // A trigger-only way with NO `description:` — fires in reality, so it must
        // resolve here (the recognition bug that missed `meta/todos`).
        write(&lo, "meta/todos/todos.md", "---\ntrigger: context-threshold\nthreshold: 75\n---\nx\n");
        // A `.check.` re-fire file must be skipped.
        write(&lo, "meta/todos/todos.check.md", "---\ndescription: check\n---\nx\n");

        let map = build_criteria_map(&[hi.clone(), lo.clone()]);
        // Keyed by the domain-prefixed id the fire sites record — not the
        // scanner's domain-stripped id — or the join to events resolves nothing.
        let dm = map.get("api-design/dual-modes").expect("keyed by domain-prefixed id");
        assert_eq!(dm.criteria.pattern.as_deref(), Some("HIGH"), "first root shadows later");
        assert!(!map.contains_key("dual-modes"), "domain-stripped id must not be a key");
        // A top-level way keeps the bare domain as its id (matches events like `build`).
        assert_eq!(map.get("build").and_then(|m| m.criteria.pattern.as_deref()), Some("B"));
        // The description-less trigger way resolves, carrying its trigger criterion.
        let todos = map.get("meta/todos").expect("trigger-only way must resolve");
        assert_eq!(todos.criteria.trigger.as_deref(), Some("context-threshold"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn join_transcript_keys_matching_turns_only() {
        // Two turns, 5 min apart (distinct epochs).
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword"}),
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:05:00Z","way":"d/b","trigger":"keyword"}),
        ];
        let mut s = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(s.turns.len(), 2);
        assert!(s.turns.iter().all(|t| t.join_confidence == JoinConfidence::Heuristic));

        // One injection ~1s after the first turn; nothing near the second.
        let pts = vec![PromptTurn {
            ts: "2026-01-01T00:00:01Z".into(),
            user_uuid: "user-1".into(),
        }];
        s.join_transcript(&pts);

        assert_eq!(s.turns[0].join_confidence, JoinConfidence::Keyed);
        assert_eq!(s.turns[0].transcript_uuid.as_deref(), Some("user-1"));
        assert_eq!(s.turns[1].join_confidence, JoinConfidence::Heuristic, "no injection within tolerance");
        assert_eq!(s.turns[1].transcript_uuid, None);
        assert_eq!(s.summary.keyed_turns, 1);

        // Absent transcript (empty slice) is a no-op — stays as-is.
        let mut s2 = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        s2.join_transcript(&[]);
        assert_eq!(s2.summary.keyed_turns, 0);
        assert!(s2.turns.iter().all(|t| t.join_confidence == JoinConfidence::Heuristic));
    }

    #[test]
    fn join_leaves_ambiguous_turns_heuristic() {
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword"}),
        ];
        // Two DIFFERENT prompts within tolerance of the one turn → can't attribute.
        let ambiguous = vec![
            PromptTurn { ts: "2026-01-01T00:00:01Z".into(), user_uuid: "user-A".into() },
            PromptTurn { ts: "2026-01-01T00:00:02Z".into(), user_uuid: "user-B".into() },
        ];
        let mut s = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        s.join_transcript(&ambiguous);
        assert_eq!(s.turns[0].join_confidence, JoinConfidence::Heuristic, "ambiguous → not keyed");
        assert_eq!(s.turns[0].transcript_uuid, None);
        assert_eq!(s.summary.keyed_turns, 0);

        // Two injections resolving to the SAME message are not ambiguous — key it.
        let same = vec![
            PromptTurn { ts: "2026-01-01T00:00:01Z".into(), user_uuid: "user-A".into() },
            PromptTurn { ts: "2026-01-01T00:00:02Z".into(), user_uuid: "user-A".into() },
        ];
        let mut s2 = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        s2.join_transcript(&same);
        assert_eq!(s2.turns[0].join_confidence, JoinConfidence::Keyed);
        assert_eq!(s2.turns[0].transcript_uuid.as_deref(), Some("user-A"));
    }

    #[test]
    fn judge_verdicts_join_their_fires_and_a_block_is_a_withheld_row() {
        let judged = |ts: &str, way: &str, verdict: &str, p: &str| {
            json!({"event":"way_judged","session":"s1","ts":ts,"way":way,"p_yes":p,"threshold":"0.30","verdict":verdict,"mode":"enforce","engine":"anthropic","model":"claude-haiku-4-5","judge_ms":"700"})
        };
        let events = vec![
            judged("2026-01-01T00:00:00Z", "d/a", "pass", "0.910"),
            judged("2026-01-01T00:00:00Z", "d/b", "block", "0.050"),
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:01Z","way":"d/a","trigger":"semantic:embedding:en"}),
        ];
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(m.turns.len(), 1);
        let ways = &m.turns[0].fired_ways;
        let a = ways.iter().find(|w| w.way_id == "d/a").unwrap();
        assert!(a.injected());
        let v = a.judge.as_ref().unwrap();
        assert_eq!((v.verdict.as_str(), v.p_yes, v.threshold, v.judge_ms), ("pass", 0.91, 0.3, 700));
        let b = ways.iter().find(|w| w.way_id == "d/b").unwrap();
        assert!(!b.injected() && b.suppressed.as_deref() == Some("judge") && b.trigger_channel == "judge");
        assert_eq!((m.summary.total_fires, m.summary.suppressed_candidates, m.summary.judge_blocked), (1, 1, 1));
    }

    #[test]
    fn injected_only_drops_judge_blocked_rows_and_turns_that_held_only_them() {
        let judged = |ts: &str, way: &str, verdict: &str| {
            json!({"event":"way_judged","session":"s1","ts":ts,"way":way,"p_yes":"0.05","threshold":"0.30","verdict":verdict,"mode":"enforce","engine":"e","model":"m","judge_ms":"1"})
        };
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword"}),
            judged("2026-01-01T00:00:00Z", "d/b", "block"),
            judged("2026-01-01T00:01:00Z", "d/c", "block"),
        ];
        let text: String = events.iter().map(|e| format!("{e}\n")).collect();
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(m.turns.len(), 2);
        let m = m.injected_only();
        assert_eq!(m.turns.len(), 1);
        assert_eq!(m.turns[0].fired_ways.iter().map(|w| w.way_id.as_str()).collect::<Vec<_>>(), ["d/a"]);
        assert_eq!(m.summary.judge_blocked, 2, "the summary still counts what was kept out");
        let blocks = judge_blocks(&text, "s1");
        assert_eq!(blocks.iter().map(|b| b.way.as_str()).collect::<Vec<_>>(), ["d/b", "d/c"]);
    }

    /// A detached judge's block on a candidate the record held kept
    /// nothing out: the way was not shown either way. It is no judge-blocked
    /// row and no judge block.
    #[test]
    fn a_held_candidates_detached_block_is_no_judge_block() {
        let events = vec![
            json!({"event":"way_fired","session":"s1","ts":"2026-01-01T00:00:00Z","way":"d/a","trigger":"keyword"}),
            json!({"event":"way_judged","session":"s1","ts":"2026-01-01T00:00:01Z","way":"d/h","p_yes":"0.05","threshold":"0.30","verdict":"block","mode":"enforce","engine":"e","model":"m","judge_ms":"1","detached":"true","held_refire":"true"}),
        ];
        let text: String = events.iter().map(|e| format!("{e}\n")).collect();
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        let ways: Vec<&str> = m.turns.iter().flat_map(|t| &t.fired_ways).map(|w| w.way_id.as_str()).collect();
        assert_eq!(ways, ["d/a"]);
        assert_eq!(m.summary.judge_blocked, 0);
        assert!(judge_blocks(&text, "s1").is_empty());
    }

    fn verdict_at(ts: &str, way: &str, verdict: &str, p: &str) -> Value {
        json!({"event":"way_judged","session":"s1","ts":ts,"way":way,"p_yes":p,"threshold":"0.30","verdict":verdict,"mode":"shadow","engine":"e","model":"m","judge_ms":"1"})
    }

    fn row_at(ts: &str, event: &str, way: &str) -> Value {
        json!({"event":event,"session":"s1","ts":ts,"way":way,"trigger":"keyword","reason":"context_cap"})
    }

    /// The verdicts on each row of `way`, in turn order.
    fn p_yes_of(m: &SessionIntrospection, way: &str) -> Vec<Option<f64>> {
        m.turns.iter().flat_map(|t| &t.fired_ways).filter(|w| w.way_id == way).map(|w| w.judge.as_ref().map(|v| v.p_yes)).collect()
    }

    /// A re-disclosure is an injected row that carries its verdict; the
    /// summary counts it apart from the fires.
    #[test]
    fn a_redisclosure_carries_its_verdict_and_is_not_a_fire() {
        let events = vec![
            row_at("2026-01-01T00:00:00Z", "way_fired", "d/a"),
            verdict_at("2026-01-01T00:10:00Z", "d/a", "would_block", "0.100"),
            row_at("2026-01-01T00:10:00Z", "way_redisclosed", "d/a"),
        ];
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        let r = &m.turns[1].fired_ways[0];
        assert!(r.redisclosed && r.injected());
        assert_eq!(r.judge.as_ref().map(|v| v.verdict.as_str()), Some("would_block"));
        let s = &m.summary;
        assert_eq!((s.total_fires, s.distinct_ways, s.redisclosures), (1, 1, 1));
    }

    /// A verdict joins a row within 3 s of it, never one further away.
    #[test]
    fn a_verdict_joins_a_row_within_three_seconds_only() {
        let events = vec![
            verdict_at("2026-01-01T00:00:00Z", "d/a", "pass", "0.900"),
            row_at("2026-01-01T00:00:03Z", "way_fired", "d/a"),
            verdict_at("2026-01-01T00:01:00Z", "d/b", "pass", "0.900"),
            row_at("2026-01-01T00:01:04Z", "way_fired", "d/b"),
        ];
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(p_yes_of(&m, "d/a"), [Some(0.9)]);
        assert_eq!(p_yes_of(&m, "d/b"), [None], "4 s is another hook run");
    }

    /// Two verdicts on one way close together each join their nearest row.
    #[test]
    fn two_close_verdicts_on_one_way_each_join_the_nearest_row() {
        let events = vec![
            verdict_at("2026-01-01T00:00:00Z", "d/a", "pass", "0.900"),
            row_at("2026-01-01T00:00:00Z", "way_fired", "d/a"),
            verdict_at("2026-01-01T00:00:02Z", "d/a", "would_block", "0.100"),
            row_at("2026-01-01T00:00:02Z", "way_redisclosed", "d/a"),
        ];
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(p_yes_of(&m, "d/a"), [Some(0.9), Some(0.1)]);
    }

    /// A way the judge passed and the context cap then withheld keeps the
    /// verdict on its withheld row; it is not counted as a fire.
    #[test]
    fn a_verdict_whose_fire_the_context_cap_withheld_joins_the_withheld_row() {
        let events = vec![
            verdict_at("2026-01-01T00:00:00Z", "d/a", "pass", "0.900"),
            row_at("2026-01-01T00:00:00Z", "way_suppressed", "d/a"),
        ];
        let m = SessionIntrospection::build(&events, "s1", "/p", 200, &CriteriaMap::new());
        let w = &m.turns[0].fired_ways[0];
        assert_eq!(w.suppressed.as_deref(), Some("context_cap"));
        assert_eq!(w.judge.as_ref().map(|v| v.p_yes), Some(0.9));
        assert_eq!((m.summary.total_fires, m.summary.suppressed_candidates), (0, 1));
    }

    /// A way blocked with its ancestor carries the ancestor's verdict and
    /// names it; the block's JSON keeps the verdict's fields flat.
    #[test]
    fn an_ancestor_block_names_the_ancestor() {
        let mut v = verdict_at("2026-01-01T00:00:00Z", "p/c", "block", "0.050");
        v["reason"] = json!("ancestor");
        v["ancestor"] = json!("p");
        let m = SessionIntrospection::build(std::slice::from_ref(&v), "s1", "/p", 200, &CriteriaMap::new());
        let j = m.turns[0].fired_ways[0].judge.clone().unwrap();
        assert_eq!((j.reason.as_deref(), j.ancestor.as_deref()), (Some("ancestor"), Some("p")));
        let blocks = judge_blocks(&format!("{v}\n"), "s1");
        let out = serde_json::to_value(&blocks).unwrap();
        assert_eq!((out[0]["way"].as_str(), out[0]["p_yes"].as_f64(), out[0]["ancestor"].as_str()), (Some("p/c"), Some(0.05), Some("p")));
    }

    #[test]
    fn build_on_empty_events_is_empty() {
        let s = SessionIntrospection::build(&[], "s1", "/p", 200, &CriteriaMap::new());
        assert_eq!(s.turns.len(), 0);
        assert_eq!(s.summary, IntrospectionSummary::default());
    }
}
