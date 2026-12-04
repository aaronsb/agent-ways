// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The socket protocol between a hook and the ways agent (ADR-502 §1-4).
//!
//! One JSON object per line, one request and one reply per connection. Every
//! request carries the protocol number; the agent answers a different number
//! with an error, and the hook falls back.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::continuance;
use crate::cost::{JudgeCall, Usage};
use crate::judge::{Candidate, Turn};
use crate::profile::{Mode, Provider};

pub const PROTOCOL: u32 = 1;

/// A request, wrapped with the protocol number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub protocol: u32,
    #[serde(flatten)]
    pub request: Request,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// Judge every candidate against the turns.
    Judge(JudgeRequest),
    /// Judge whether a session stops, compacts or continues at a work boundary.
    /// An agent built before it answers [`Reply::Error`], which the caller
    /// takes as a fallback.
    Continuance(Box<ContinuanceRequest>),
    Status,
    Shutdown,
}

/// Self-contained: the agent keeps no per-session state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeRequest {
    pub session: String,
    /// The agent tool asking, e.g. `claude-code`.
    pub tool: String,
    pub turns: Vec<Turn>,
    pub candidates: Vec<Candidate>,
    /// The engine the session resolved to (ADR-708 §2), which the agent
    /// judges with in place of agent.yaml's: a session that took a key
    /// engine because no Claude Code host registered keeps it. `None` from a
    /// hook built before ADR-708 leaves agent.yaml's engine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// The turns this request needs read whatever the profile's `turns`: a
    /// tool lane sends the agent's request and the call in hand, and both are
    /// the judge's input. `None` reads the profile's.
    ///
    /// References:
    /// - ADR-712 §4: a tool lane's judge input is the request and the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_turns: Option<usize>,
    /// The milliseconds this request may take, which the agent holds the
    /// provider call to in place of the profile's `timeout_ms`: what is left
    /// of the lane's budget when the hook sends it. `None` from a hook built
    /// before #1372 leaves the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
}

/// A continuance request for a key engine. The agent renders the brief
/// with [`continuance::render_prompt`], makes the call with the engine's
/// continuance model, and answers [`Reply::Continued`] or a fallback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContinuanceRequest {
    pub session: String,
    /// The engine the session resolved to, whose profile's continuance
    /// judgement the agent reads.
    pub engine: String,
    /// The handoff's text, which the brief quotes as data.
    pub handoff: String,
    pub conditions: continuance::Conditions,
    /// The milliseconds this request may take, in place of the judgement's
    /// `timeout_ms`. `None` leaves the judgement's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
}

/// Which agent answered: its version, the version of this shared crate it was
/// built with, and the binary it runs from. A client built against a
/// different shared crate retires the agent after it answers (ADR-502 §4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentId {
    pub version: String,
    pub core: String,
    pub exe: String,
}

/// This crate's version, which client and agent compare.
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A reply, wrapped with the identity of the agent that sent it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyEnvelope {
    pub agent: AgentId,
    #[serde(flatten)]
    pub reply: Reply,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reply {
    Judged(Judged),
    /// The answer to a [`Request::Continuance`].
    Continued(Continued),
    /// The gate did not judge; the hook keeps the matcher's decision.
    /// `call` is set when a provider call was made, since it may be billed.
    Fallback {
        reason: String,
        latency_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<Box<JudgeCall>>,
    },
    Status(Status),
    Ok,
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    pub engine: String,
    pub provider: Provider,
    pub model: String,
    pub mode: Mode,
    pub threshold: f64,
    pub verdicts: Vec<Verdict>,
    pub latency_ms: u64,
    /// The provider call behind the verdicts. An agent older than #741
    /// sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<JudgeCall>,
}

/// A continuance verdict, with the call behind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Continued {
    pub engine: String,
    pub provider: Provider,
    pub model: String,
    pub verdict: continuance::Verdict,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<JudgeCall>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub id: String,
    pub p_yes: f64,
    /// The judge's reason for its answer, when it gave one. The shipped
    /// judge's answer schema has no field for it, so today none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critique: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub version: String,
    pub pid: u32,
    pub uptime_s: u64,
    pub engine: Option<String>,
    /// Whether agent.yaml names the engine, or key order picked it. Absent
    /// from an agent built before it was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_set: Option<bool>,
    pub model: Option<String>,
    pub mode: Option<Mode>,
    pub requests: u64,
    pub judged: u64,
    /// Fallbacks by reason.
    pub fallbacks: std::collections::BTreeMap<String, u64>,
    pub in_flight: usize,
    pub concurrency: usize,
    /// Judge latency over the most recent calls, in milliseconds.
    pub latency_p50_ms: Option<u64>,
    pub latency_p95_ms: Option<u64>,
}

/// A judge request for the `claude-code` engine (ADR-708 §4-5): what the
/// hook side hands the ways mod module, which sends it through
/// `$.model.complete` unchanged. The ways agent never sees one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JudgeJob {
    /// The profile's model, which Claude Code resolves and allowlist-checks
    /// like a `--model` value.
    pub model: String,
    /// [`crate::judge::SYSTEM`].
    pub system: String,
    /// [`crate::judge::render_json_prompt`]'s text.
    pub prompt: String,
    /// [`crate::judge::max_tokens`] for the candidates judged.
    pub max_tokens: usize,
    /// What remains of the profile's deadline when the job is written; the
    /// module abandons the call past it.
    pub timeout_ms: u64,
    /// The profile's effort, which `$.model.complete` sends where the
    /// model takes one and drops where it does not. Unset: the model's own
    /// default.
    ///
    /// References:
    /// - ADR-713 §5: the job carries the effort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<crate::profile::Effort>,
}

/// The module's answer to a [`JudgeJob`]: `$.model.complete`'s result,
/// passed through. The hook side parses `text` with
/// [`crate::judge::parse_reply`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct JudgeAnswer {
    /// The reply's text, when the model answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The reply's token usage, in Claude Code's `ModelUsage` shape. It
    /// carries no price: the spend is the account's usage (ADR-708 §10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Why there is no text: `api-error`, `empty-reply` or `aborted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The agent's socket: `$WAYS_AGENT_SOCK`, else
/// `$XDG_RUNTIME_DIR/agent-ways.sock`, else a per-user directory under the
/// system temp directory.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("WAYS_AGENT_SOCK").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    if let Some(dir) = ways_core::paths::xdg_dir("XDG_RUNTIME_DIR") {
        // A runtime directory others can reach is not used; the per-user
        // directory below is made safe instead.
        if runtime_dir_private(&dir) {
            return dir.join("agent-ways.sock");
        }
    }
    std::env::temp_dir().join(format!("agent-ways-{}", user_id())).join("agent.sock")
}

#[cfg(unix)]
pub(crate) fn user_id() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

/// Makes the socket's directory safe to serve from, or says why it is not.
/// A missing directory is created mode 0700. An existing one must be a real
/// directory (not a symlink), owned by this user, with no group or other
/// access: anyone else able to write there could replace the socket and read
/// the conversation turns hooks send.
#[cfg(unix)]
pub fn secure_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    if !dir.exists() {
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("creating {}: {e}", dir.display()))?;
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{} is not a plain directory", dir.display()));
    }
    if meta.uid() != user_id() {
        return Err(format!("{} is owned by uid {}, not this user", dir.display(), meta.uid()));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(format!("{} is mode {:o}; others can reach the socket", dir.display(), meta.mode() & 0o777));
    }
    Ok(())
}

/// True when the socket at `sock` is one this user's agent made: a socket,
/// owned by this user, in a directory [`secure_dir`] accepts.
#[cfg(unix)]
pub fn trusted_socket(sock: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let Ok(meta) = std::fs::symlink_metadata(sock) else { return false };
    meta.file_type().is_socket()
        && meta.uid() == user_id()
        && sock.parent().is_some_and(|dir| {
            std::fs::symlink_metadata(dir)
                .is_ok_and(|d| d.is_dir() && d.uid() == user_id() && d.mode() & 0o077 == 0)
        })
}

#[cfg(unix)]
fn runtime_dir_private(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(dir).is_ok_and(|m| m.is_dir() && m.uid() == user_id() && m.mode() & 0o077 == 0)
}

#[cfg(not(unix))]
fn runtime_dir_private(_dir: &Path) -> bool {
    true
}

#[cfg(not(unix))]
fn user_id() -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::Role;

    #[test]
    fn requests_and_replies_round_trip_with_tags() {
        let req = Envelope {
            protocol: PROTOCOL,
            request: Request::Judge(JudgeRequest {
                session: "s".into(),
                tool: "claude-code".into(),
                turns: vec![Turn { role: Role::User, text: "hi".into() }],
                candidates: vec![Candidate { id: "a/b".into(), text: "a › b\nd".into() }],
                engine: Some("anthropic".into()),
                min_turns: Some(2),
                deadline_ms: Some(2900),
            }),
        };
        let line = serde_json::to_string(&req).unwrap();
        assert!(line.contains("\"op\":\"judge\"") && line.contains("\"protocol\":1"));
        assert_eq!(serde_json::from_str::<Envelope>(&line).unwrap(), req);

        let status: Envelope = serde_json::from_str(r#"{"protocol":1,"op":"status"}"#).unwrap();
        assert_eq!(status.request, Request::Status);

        let reply = ReplyEnvelope {
            agent: AgentId { version: "0.1.0".into(), core: "0.1.0".into(), exe: "/x/ways-agent".into() },
            reply: Reply::Fallback { reason: "no_key".into(), latency_ms: 0, call: None },
        };
        let line = serde_json::to_string(&reply).unwrap();
        assert!(line.contains("\"kind\":\"fallback\"") && line.contains("\"exe\":\"/x/ways-agent\""));
        assert_eq!(serde_json::from_str::<ReplyEnvelope>(&line).unwrap(), reply);
    }

    #[test]
    fn a_continuance_request_and_its_reply_round_trip() {
        let conditions: continuance::Conditions = serde_json::from_str(include_str!("../tests/fixtures/conditions.json")).unwrap();
        let req = Envelope {
            protocol: PROTOCOL,
            request: Request::Continuance(Box::new(ContinuanceRequest {
                session: "s".into(),
                engine: "anthropic".into(),
                handoff: "Continue work on x.".into(),
                conditions,
                deadline_ms: Some(30_000),
            })),
        };
        let line = serde_json::to_string(&req).unwrap();
        assert!(line.contains(r#""op":"continuance""#), "{line}");
        assert_eq!(serde_json::from_str::<Envelope>(&line).unwrap(), req);
        let verdict =
            continuance::parse_reply(r#"{"verdict":"compact","handoff":"holds-detail","reason":"r","turns_left":4,"next_step":"n"}"#).unwrap();
        let reply = Reply::Continued(Continued {
            engine: "anthropic".into(),
            provider: Provider::Anthropic,
            model: "claude-haiku-5-5".into(),
            verdict,
            latency_ms: 900,
            call: None,
        });
        let line = serde_json::to_string(&reply).unwrap();
        assert!(line.contains(r#""kind":"continued""#) && line.contains(r#""handoff":"holds-detail""#), "{line}");
        assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), reply);
    }

    #[test]
    fn status_decodes_with_and_without_engine_set() {
        // An agent built before engine_set sends none; the client then reads agent.yaml.
        let old = r#"{"version":"0.5.0","pid":1,"uptime_s":2,"engine":"anthropic","model":"m","mode":"enforce","requests":0,"judged":0,"fallbacks":{},"in_flight":0,"concurrency":8,"latency_p50_ms":null,"latency_p95_ms":null}"#;
        let s: Status = serde_json::from_str(old).unwrap();
        assert_eq!(s.engine_set, None);
        let new = Status { engine_set: Some(true), ..s };
        let line = serde_json::to_string(&new).unwrap();
        assert!(line.contains("\"engine_set\":true"), "{line}");
        assert_eq!(serde_json::from_str::<Status>(&line).unwrap(), new);
    }

    #[test]
    fn replies_decode_across_the_call_field_in_both_directions() {
        // A hook built before #741 reading a new reply ignores `call`, and a
        // new hook reading an old reply gets none.
        let old = r#"{"kind":"judged","engine":"anthropic","provider":"anthropic","model":"m","mode":"enforce","threshold":0.3,"verdicts":[],"latency_ms":5}"#;
        let Reply::Judged(j) = serde_json::from_str::<Reply>(old).unwrap() else { panic!("not judged") };
        assert_eq!(j.call, None);
        let profile = crate::profile::shipped()["anthropic"].clone();
        let call = Box::new(JudgeCall::priced("anthropic", &profile, 2, None));
        let reply = Reply::Fallback { reason: "deadline".into(), latency_ms: 2000, call: Some(call) };
        let line = serde_json::to_string(&reply).unwrap();
        assert!(line.contains("\"cost_source\":\"unknown\"") && !line.contains("cost_usd"));
        assert_eq!(serde_json::from_str::<Reply>(&line).unwrap(), reply);
    }

    #[test]
    fn a_judge_job_and_its_answers_round_trip() {
        let job = JudgeJob {
            model: "claude-haiku-4-5".into(),
            system: crate::judge::SYSTEM.into(),
            prompt: crate::judge::render_json_prompt("p"),
            max_tokens: crate::judge::max_tokens(2),
            timeout_ms: 1800,
            effort: Some(crate::profile::Effort::Low),
        };
        let line = serde_json::to_string(&job).unwrap();
        assert!(line.contains(r#""model":"claude-haiku-4-5""#) && line.contains(r#""max_tokens":1024"#) && line.contains(r#""timeout_ms":1800"#));
        assert!(line.contains(r#""effort":"low""#), "{line}");
        assert_eq!(serde_json::from_str::<JudgeJob>(&line).unwrap(), job);
        // A job with no effort carries no field, and one written before the
        // field existed still reads.
        let bare = JudgeJob { effort: None, ..job.clone() };
        assert!(!serde_json::to_string(&bare).unwrap().contains("effort"));
        let old = r#"{"model":"m","system":"s","prompt":"p","max_tokens":96,"timeout_ms":1900}"#;
        assert_eq!(serde_json::from_str::<JudgeJob>(old).unwrap().effort, None);

        // `$.model.complete`'s answered result, its usage as Claude Code
        // names it.
        let answered = r#"{"text":"```json\n{}\n```","usage":{"input_tokens":500,"output_tokens":120,"cache_read_input_tokens":3,"cache_creation_input_tokens":4}}"#;
        let a: JudgeAnswer = serde_json::from_str(answered).unwrap();
        assert_eq!(a.text.as_deref(), Some("```json\n{}\n```"));
        assert_eq!(
            a.usage,
            Some(Usage { input_tokens: 500, output_tokens: 120, cache_read_tokens: 3, cache_write_tokens: 4, provider_cost_usd: None })
        );
        assert_eq!(a.reason, None);
        // Unanswered: a reason and zero usage, no text.
        let failed: JudgeAnswer = serde_json::from_str(
            r#"{"reason":"api-error","usage":{"input_tokens":0,"output_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}"#,
        )
        .unwrap();
        assert_eq!((failed.text, failed.reason.as_deref()), (None, Some("api-error")));
        let line = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<JudgeAnswer>(&line).unwrap(), a);
    }

    #[cfg(unix)]
    #[test]
    fn secure_dir_creates_0700_and_refuses_loose_or_linked_dirs() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("ways-agent-sock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("run");
        secure_dir(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(secure_dir(&dir).is_err());
        std::os::unix::fs::symlink(&dir, base.join("link")).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(secure_dir(&base.join("link")).is_err());
        assert!(!trusted_socket(&dir.join("agent.sock")));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
