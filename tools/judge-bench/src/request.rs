// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One rebuilt request as `select` writes it to `requests.jsonl`: what
//! every arm sends, what the live gate recorded for it, and the parts the
//! input variants read.

use serde::{Deserialize, Serialize};
#[cfg(test)]
use ways_agent_core::judge;

/// One rebuilt request: what every arm sends, and what the live gate
/// recorded for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub lane: String,
    pub stratum: String,
    pub ts: String,
    pub session: String,
    pub agent: String,
    /// The engine, provider and model the live call ran on, from the
    /// decision record and its `judge_call` event.
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    /// The live request's shape that the rebuild matched (`claude-code`,
    /// `structured` or `forced-tool`), and its token count, which equals
    /// `recorded_input_tokens`. Empty in a run selected before the shape
    /// was recorded, when only the claude-code text on Haiku 4.5 was counted.
    #[serde(default)]
    pub live_shape: String,
    #[serde(default)]
    pub rebuilt_input_tokens: Option<u64>,
    /// The project the scan ran in, whose `.claude/ways/` comes first.
    #[serde(default)]
    pub project: String,
    pub ways: Vec<String>,
    /// Each candidate's channel in the decision record, which tells the
    /// gate's fallback verdict ([`crate::score::fallback_pass`]). Empty in a
    /// run selected before it was kept; [`crate::select::backfill`] fills it.
    #[serde(default)]
    pub channels: Vec<String>,
    /// The gate's mode on the live scan as its record shows it
    /// ([`crate::select::infer_mode`]): `enforce`, `shadow` or `unknown`.
    /// The bench scores every arm as an enforcing gate whatever this says;
    /// `score` counts the items from shadow and unknown scans. Empty in a
    /// run selected before it was kept, until the backfill fills it.
    #[serde(default)]
    pub live_mode: String,
    pub n: usize,
    /// The lane's deadline: the profile's `timeout_ms` on the prompt and
    /// state lanes, `tool_timeout_ms` on the others.
    pub deadline_ms: u64,
    pub recorded_p_yes: Vec<f64>,
    pub recorded_judge_ms: u64,
    pub recorded_input_tokens: u64,
    pub recorded_output_tokens: u64,
    pub system: String,
    /// The key engine's user message ([`ways_agent_core::judge::render_prompt`]).
    pub prompt: String,
    /// The claude-code engine's ([`ways_agent_core::judge::render_json_prompt`]).
    pub json_prompt: String,
    pub max_tokens: usize,
    /// What the input variants (I1–I3) read beyond the live turns.
    #[serde(default)]
    pub parts: Parts,
}

#[cfg(test)]
impl Request {
    /// A key-engine request on Haiku 5.5 judging `n` candidates, for tests.
    pub fn sample(n: usize) -> Request {
        Request {
            id: "s".into(),
            lane: "command".into(),
            stratum: "pass".into(),
            ts: String::new(),
            session: String::new(),
            agent: "main".into(),
            engine: "anthropic".into(),
            provider: "anthropic".into(),
            model: "claude-haiku-5-5".into(),
            live_shape: String::new(),
            rebuilt_input_tokens: None,
            project: String::new(),
            ways: (1..=n).map(|i| format!("w/{i}")).collect(),
            channels: vec!["semantic:embedding:en".into(); n],
            live_mode: "enforce".into(),
            n,
            deadline_ms: 3000,
            recorded_p_yes: vec![0.5; n],
            recorded_judge_ms: 0,
            recorded_input_tokens: 0,
            recorded_output_tokens: 0,
            system: judge::SYSTEM.into(),
            prompt: "tool prompt".into(),
            json_prompt: "json prompt".into(),
            max_tokens: judge::max_tokens(n),
            parts: Parts::default(),
        }
    }
}

/// The pieces of a request the input variants rearrange, from the same
/// transcript cut as the live turns. None of it was in the live request
/// beyond what the turns already hold.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Parts {
    /// Human turns, newest first, up to two: on a tool lane the agent's
    /// requests (a subagent's brief when it had none), on the prompt and
    /// state lanes the prompt as the lane read it, then the turn before.
    pub requests: Vec<String>,
    /// A tool lane's call as the live turns carry it.
    pub call: Option<String>,
    /// Variant I2's effect line for the call.
    pub effect: Option<String>,
    /// The prompt and state lanes: the assistant's reply before the prompt.
    pub reply: Option<String>,
    /// Variant I4's digest of each candidate's way, in candidate order
    /// ([`crate::corpus::digest`]).
    #[serde(default)]
    pub digests: Vec<String>,
    /// Variant I6: what a post-tool call did, from its input: the path and
    /// whether it was created or edited, the start of what was written, or
    /// the call's main argument.
    #[serde(default)]
    pub detail: Option<String>,
    /// The call's command, path and tool, and a Write's line count, which
    /// the trigger reasons name.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub tool: Option<String>,
    #[serde(default)]
    pub written_lines: Option<usize>,
    /// Variant I7: why each candidate was proposed, for a deterministic
    /// trigger, in candidate order; empty for a semantic or keyword match.
    #[serde(default)]
    pub reasons: Vec<String>,
    /// Variant I5's model-written summary of each candidate's way, in
    /// candidate order, filled by `summarize` ([`crate::summarize`]).
    #[serde(default)]
    pub summaries: Vec<String>,
}
