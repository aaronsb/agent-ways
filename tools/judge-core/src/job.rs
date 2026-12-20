// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A judge job and its answer: the request a subscription engine carries
//! to the model unchanged, and the reply's text and usage it brings back.

use serde::{Deserialize, Serialize};

use crate::call::Usage;

/// A judge request for the `claude-code` engine: what the hook side hands
/// the ways mod module, which sends it through `$.model.complete`
/// unchanged. The ways agent never sees one.
///
/// References:
/// - ADR-708 §4-5: the claude-code engine's job and its host.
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
    pub effort: Option<crate::call::Effort>,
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
    /// carries no price: the spend is the account's usage.
    ///
    /// References:
    /// - ADR-708 §10: account calls carry tokens and no price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// Why there is no text: `api-error`, `empty-reply` or `aborted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_judge_job_and_its_answers_round_trip() {
        let job = JudgeJob {
            model: "claude-haiku-4-5".into(),
            system: crate::judge::SYSTEM.into(),
            prompt: crate::judge::render_json_prompt("p"),
            max_tokens: crate::judge::max_tokens(2),
            timeout_ms: 1800,
            effort: Some(crate::call::Effort::Low),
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
}
