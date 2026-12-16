// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How a judge request reaches a model. agent-ways builds each request and
//! reads each verdict; a judge engine carries the request to a model and
//! brings the answer back. [`JudgeEngine`] is that seam, with two engines:
//!
//! - [`ApiEngine`] sends the request to the ways agent on its socket, and
//!   the agent calls the provider on agent-ways' key.
//! - [`JobEngine`] hands the request over as a judge job, which a taker in
//!   the harness sends to the model: a relevance job waits in the
//!   session's job store, and a continuance job goes back to the verb's
//!   caller.
//!
//! [`for_provider`] picks one of them for a profile's provider.
//!
//! References:
//! - ADR-714 §2: judge engines are a declared type with two kinds.
//! - ADR-708 §4-5: the claude-code engine's job and its host.

use std::time::Duration;

use ways_agent_core::continuance;
use ways_agent_core::cost::{CostSource, JudgeCall, Usage};
use ways_agent_core::engine::Continuance;
use ways_agent_core::judge;
use ways_agent_core::profile::{Provider, Settings};
use ways_agent_core::protocol::{ContinuanceRequest, JudgeAnswer, JudgeJob, JudgeRequest, Judged, Reply, Request, Verdict};

use crate::clock::{Clock, SystemClock};
use crate::session::judge_jobs::{Store, Waited};

/// Grace beyond the engine's deadline for the hook's read, so the agent's own
/// fallback reply arrives before the hook gives up. The agent waits for a
/// provider slot inside its deadline; starting an agent (up to 1.5 s, in the
/// client) comes before the read, so a cold start can take about
/// `timeout_ms` plus 3 s.
pub(crate) const READ_GRACE: Duration = Duration::from_millis(1500);

/// The least budget a Claude Code job is written with. `$.model.complete`
/// refuses a `timeoutMs` of 0, and a call given less than this cannot answer.
pub(crate) const MIN_JOB: Duration = Duration::from_millis(50);

/// How long a written job waits for a host to claim it. A host that is up
/// claims within milliseconds of the scan writing it, 22 ms end to end as
/// measured; past this the host is taken to be gone, and the prompt fails
/// open now instead of waiting out the whole budget.
///
/// References:
/// - ADR-709: the 22 ms measured from the scan's write to the host's claim.
pub(crate) const CLAIM_WINDOW: Duration = Duration::from_millis(500);

/// Test seam: when set, a handoff's claim window is what it says, not
/// [`CLAIM_WINDOW`]. A test sets it beside the gate's judge-budget seam,
/// for the reason given there.
const TEST_CLAIM_WINDOW_MS: &str = "WAYS_TEST_JUDGE_CLAIM_WINDOW_MS";

/// The milliseconds a test seam's variable `var` names, when it is set.
pub(crate) fn test_ms(var: &str) -> Option<Duration> {
    std::env::var(var).ok().and_then(|v| v.parse().ok()).map(Duration::from_millis)
}

/// One judge engine: how the relevance request and the continuance request
/// reach a model.
pub trait JudgeEngine {
    /// Judges `req` under `settings` within `budget`, what the gate left of
    /// the lane's deadline. A failure after the engine took the request
    /// comes back as a fallback reply, and `Err` names why the engine could
    /// not be reached.
    fn relevance(&mut self, settings: &Settings, req: JudgeRequest, budget: Duration) -> Result<Reply, String>;

    /// Carries `req` under `c`: the ways agent's reply, or a job for the caller.
    fn continuance(&mut self, req: ContinuanceRequest, c: &Continuance) -> Continuing;
}

/// What an engine did with a continuance request.
#[derive(Debug)]
pub enum Continuing {
    /// The ways agent's reply, or why none came.
    Replied(Result<Reply, String>),
    /// The job, which the verb prints for its caller to send through
    /// `$.model.complete` and answer with `--parse`.
    Job(JudgeJob),
}

/// The reason a relevance request fails on a [`JobEngine`] with no job
/// store.
pub(crate) const NO_STORE: &str = "internal: a claude-code session with no judge store";

/// The API engine: the ways agent, which calls the provider on
/// agent-ways' key. `call` sends one request on the agent's socket and
/// waits for the reply as long as it is told.
pub struct ApiEngine<C> {
    call: C,
}

impl<C: FnMut(Request, Duration) -> Result<Reply, String>> ApiEngine<C> {
    pub fn new(call: C) -> Self {
        ApiEngine { call }
    }
}

impl<C: FnMut(Request, Duration) -> Result<Reply, String>> JudgeEngine for ApiEngine<C> {
    /// The request names the session's engine, which the agent judges with
    /// in place of agent.yaml's, and is read until the budget plus
    /// [`READ_GRACE`].
    fn relevance(&mut self, settings: &Settings, mut req: JudgeRequest, budget: Duration) -> Result<Reply, String> {
        req.engine = Some(settings.engine.clone());
        (self.call)(Request::Judge(req), budget + READ_GRACE)
    }

    /// The reply is read until the judgement's deadline, plus an agent
    /// start, plus [`READ_GRACE`].
    fn continuance(&mut self, req: ContinuanceRequest, c: &Continuance) -> Continuing {
        let wait = Duration::from_millis(c.timeout_ms) + ways_agent_core::client::START_WAIT + READ_GRACE;
        Continuing::Replied((self.call)(Request::Continuance(Box::new(req)), wait))
    }
}

/// The job engine: the request as a [`JudgeJob`], which a taker in the
/// harness sends to the model. A relevance job goes to the session's job
/// store ([`handoff`]); the continuance verb's caller is its own taker, so
/// a continuance job needs no store.
pub struct JobEngine<'a> {
    store: Option<&'a Store>,
}

impl<'a> JobEngine<'a> {
    /// Jobs written to `store`. With no store a relevance request fails
    /// with [`NO_STORE`].
    pub fn new(store: Option<&'a Store>) -> Self {
        JobEngine { store }
    }
}

impl JudgeEngine for JobEngine<'_> {
    fn relevance(&mut self, settings: &Settings, req: JudgeRequest, budget: Duration) -> Result<Reply, String> {
        let store = self.store.ok_or_else(|| NO_STORE.to_string())?;
        handoff(store, settings, req, budget)
    }

    fn continuance(&mut self, req: ContinuanceRequest, c: &Continuance) -> Continuing {
        Continuing::Job(JudgeJob {
            model: c.model.clone(),
            system: continuance::SYSTEM.to_string(),
            prompt: continuance::render_prompt(&req.handoff, &req.conditions),
            max_tokens: c.max_tokens as usize,
            timeout_ms: c.timeout_ms,
            // The continuance judgement sets no effort of its own: its
            // model thinks at its default, which its budget leaves room for.
            effort: None,
        })
    }
}

/// The engine `provider` judges on: the job engine for `claude-code`, the
/// API engine for every other provider.
pub fn for_provider<'a>(provider: Provider, api: impl JudgeEngine + 'a, job: JobEngine<'a>) -> Box<dyn JudgeEngine + 'a> {
    match provider {
        Provider::ClaudeCode => Box::new(job),
        _ => Box::new(api),
    }
}

/// Judges `req` through the session's Claude Code host: writes
/// the JSON-only request as a job whose `timeout_ms` is `budget`, what the
/// gate's loop left of the lane's deadline for this request, waits for the
/// host's answer until that budget plus [`READ_GRACE`] runs out, and parses
/// it with [`judge::parse_reply`]. Every failure comes back as a fallback
/// reply, carrying a call when the host took the job and so may have spent
/// one: `deadline: unclaimed` when no host claims the job within the claim
/// window ([`CLAIM_WINDOW`]), `deadline` on silence after a claim,
/// `invalid_reply: …` on a reply that does not parse, `model_error: …` when
/// the model call failed.
///
/// References:
/// - ADR-708 §5: the session's host takes the job and answers it.
pub(crate) fn handoff(store: &Store, settings: &Settings, req: JudgeRequest, budget: Duration) -> Result<Reply, String> {
    let claim_window = test_ms(TEST_CLAIM_WINDOW_MS).unwrap_or(CLAIM_WINDOW);
    handoff_on(&SystemClock, claim_window, store, settings, req, budget)
}

/// [`handoff`] with its clock and claim window given.
pub(crate) fn handoff_on(clock: &dyn Clock, claim_window: Duration, store: &Store, settings: &Settings, req: JudgeRequest, budget: Duration) -> Result<Reply, String> {
    let p = &settings.profile;
    if budget < MIN_JOB {
        return Ok(Reply::Fallback { reason: "deadline: before call".into(), latency_ms: 0, call: None });
    }
    let n = req.candidates.len();
    let turns = judge::render_turns(&req.turns, judge::window(p.turns, req.min_turns), p.max_turn_chars);
    let job = JudgeJob {
        model: p.model.clone(),
        system: judge::SYSTEM.to_string(),
        prompt: judge::render_json_prompt(&judge::render_prompt(&turns, &req.candidates)),
        max_tokens: judge::max_tokens(n),
        timeout_ms: budget.as_millis() as u64,
        effort: p.effort,
    };
    let id = store.write_job(&job).map_err(|e| format!("job: {e}"))?;
    let written = clock.now();
    let waited = store.wait_answer_on(clock, &id, written + claim_window, written + budget + READ_GRACE);
    store.finish(&id);
    let latency_ms = clock.now().saturating_duration_since(written).as_millis() as u64;
    // The spend is the account's usage, with no price. A call that reported
    // tokens is an account call. One with no usage, or a usage block of zeros
    // (an aborted call sends one), is of unknown cost.
    //
    // References:
    // - ADR-708 §10: account calls carry tokens and no price.
    let call = |usage: Option<Usage>| JudgeCall {
        engine: settings.engine.clone(),
        provider: p.provider,
        model: p.model.clone(),
        candidates: n,
        cost_source: if usage.as_ref().is_some_and(|u| u.input_tokens + u.output_tokens + u.cache_read_tokens + u.cache_write_tokens > 0) {
            CostSource::Account
        } else {
            CostSource::Unknown
        },
        usage,
        cost_usd: None,
    };
    let JudgeAnswer { text, usage, reason } = match waited {
        Waited::Answered(a) => a,
        Waited::Unclaimed => return Ok(Reply::Fallback { reason: "deadline: unclaimed".into(), latency_ms, call: None }),
        Waited::Silent { taken } => {
            return Ok(Reply::Fallback { reason: "deadline".into(), latency_ms, call: taken.then(|| Box::new(call(None))) })
        }
    };
    // A reason is a failed call whatever text came with it.
    let (Some(text), None) = (text, &reason) else {
        let reason = format!("model_error: {}", reason.as_deref().unwrap_or("no text"));
        return Ok(Reply::Fallback { reason, latency_ms, call: Some(Box::new(call(usage))) });
    };
    match judge::parse_reply(&text, n) {
        Ok(p_yes) => Ok(Reply::Judged(Judged {
            engine: settings.engine.clone(),
            provider: p.provider,
            model: p.model.clone(),
            mode: settings.mode,
            threshold: p.threshold,
            verdicts: req.candidates.iter().zip(p_yes).map(|(c, p_yes)| Verdict { id: c.id.clone(), p_yes, critique: None }).collect(),
            latency_ms,
            call: Some(call(usage)),
        })),
        Err(e) => Ok(Reply::Fallback { reason: e.reason(), latency_ms, call: Some(Box::new(call(usage))) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ways_agent_core::profile::{self, Mode};
    use ways_agent_core::client::START_WAIT;

    fn settings(engine: &str) -> Settings {
        Settings { engine: engine.into(), engine_set: true, profile: profile::shipped()[engine].clone(), mode: Mode::Enforce }
    }

    fn judge_request() -> JudgeRequest {
        JudgeRequest {
            session: "s".into(),
            tool: "claude-code".into(),
            turns: vec![],
            candidates: vec![],
            engine: None,
            min_turns: None,
            deadline_ms: None,
        }
    }

    fn continuance_request() -> ContinuanceRequest {
        ContinuanceRequest {
            session: "s".into(),
            engine: "claude-code".into(),
            handoff: "the handoff".into(),
            conditions: serde_json::from_str(include_str!("../../judge-core/tests/fixtures/conditions.json")).unwrap(),
            deadline_ms: None,
        }
    }

    fn judgement(provider: Provider) -> Continuance {
        Continuance { engine: "e".into(), provider, model: "m".into(), timeout_ms: 7000, max_tokens: 300 }
    }

    fn fallback() -> Result<Reply, String> {
        Ok(Reply::Fallback { reason: "test".into(), latency_ms: 0, call: None })
    }

    /// The API engine names the session's engine in the request and reads
    /// until the budget plus the read grace.
    #[test]
    fn the_api_engine_reads_a_relevance_reply_for_the_budget_plus_the_grace() {
        let mut seen = None;
        let mut engine = ApiEngine::new(|req, wait| {
            seen = Some((req, wait));
            fallback()
        });
        let budget = Duration::from_millis(2000);
        engine.relevance(&settings("anthropic"), judge_request(), budget).unwrap();
        let (req, wait) = seen.unwrap();
        let Request::Judge(sent) = req else { panic!("not a judge request") };
        assert_eq!(sent.engine.as_deref(), Some("anthropic"));
        assert_eq!(wait, budget + READ_GRACE);
    }

    /// A continuance reply is read until the deadline, an agent start and the
    /// read grace.
    #[test]
    fn the_api_engine_reads_a_continuance_reply_for_the_deadline_plus_a_start_and_the_grace() {
        let mut seen = None;
        let mut engine = ApiEngine::new(|req, wait| {
            seen = Some((req, wait));
            fallback()
        });
        let c = judgement(Provider::Anthropic);
        let got = engine.continuance(continuance_request(), &c);
        assert!(matches!(got, Continuing::Replied(Ok(Reply::Fallback { .. }))));
        let (req, wait) = seen.unwrap();
        assert!(matches!(req, Request::Continuance(_)));
        assert_eq!(wait, Duration::from_millis(7000) + START_WAIT + READ_GRACE);
    }

    /// The job engine turns a continuance request into a job from the
    /// judgement and the brief, with no effort of its own.
    #[test]
    fn the_job_engine_writes_a_continuance_job_with_no_effort() {
        let req = continuance_request();
        let prompt = continuance::render_prompt(&req.handoff, &req.conditions);
        let c = judgement(Provider::ClaudeCode);
        let Continuing::Job(job) = JobEngine::new(None).continuance(req, &c) else { panic!("not a job") };
        assert_eq!(job.model, "m");
        assert_eq!(job.system, continuance::SYSTEM);
        assert_eq!(job.prompt, prompt);
        assert_eq!(job.max_tokens, 300);
        assert_eq!(job.timeout_ms, 7000);
        assert_eq!(job.effort, None);
    }

    /// A relevance request on a job engine with no store fails, named.
    #[test]
    fn the_job_engine_without_a_store_refuses_a_relevance_request() {
        let err = JobEngine::new(None).relevance(&settings("anthropic"), judge_request(), Duration::from_secs(1)).unwrap_err();
        assert_eq!(err, NO_STORE);
    }

    /// `claude-code` judges on the job engine and every other provider on the
    /// API engine; the two are told apart by what a continuance request becomes.
    #[test]
    fn for_provider_picks_the_job_engine_for_claude_code_and_the_api_engine_otherwise() {
        let api = || ApiEngine::new(|_, _| fallback());
        let c = judgement(Provider::ClaudeCode);
        let mut engine = for_provider(Provider::ClaudeCode, api(), JobEngine::new(None));
        assert!(matches!(engine.continuance(continuance_request(), &c), Continuing::Job(_)));
        let mut engine = for_provider(Provider::Openrouter, api(), JobEngine::new(None));
        assert!(matches!(engine.continuance(continuance_request(), &c), Continuing::Replied(_)));
    }
}
