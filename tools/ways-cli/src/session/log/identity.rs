// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The harness and the member id each log row carries.
//!
//! A hook names its harness when it starts ([`set_hook_harness`]): Claude
//! Code's `ways hook <event>` names Claude Code, and `ways hook inject`
//! names the harness its call carries. A row about a session then carries
//! that harness and the session's member id, as attend knows the session.
//! A command run by hand has no hook: a session it names belongs to the
//! harness whose tool shell names that session (a descriptor's variable,
//! such as Codex's `CODEX_THREAD_ID`), and otherwise to Claude Code, which
//! has no descriptor. A row that names no session, in a process with no
//! hook session, carries neither field.
//!
//! References:
//! - ADR-519 item 4: each row of the event log and the decision log
//!   carries `harness` and `member_id`.
//! - ADR-420 item 3: a Claude Code session's member id is its session id,
//!   and another harness's is derived from its harness and native id.

use harness_api::{HarnessKind, MemberId, NativeId, DESCRIPTORS};
use serde_json::{Map, Value};
use std::sync::Mutex;

/// What the hook this process serves says about the rows it writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Hook {
    /// A hook of `harness` for `session`, when the payload names one.
    Of { harness: HarnessKind, session: Option<String> },
    /// A hook whose harness is not known: a neutral call that names none.
    /// Its rows carry neither field.
    Unknown,
}

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// Names the hook this process serves; every row written after carries its
/// harness. Set once, at the hook's entry.
pub fn set_hook_harness(harness: Option<HarnessKind>, session: Option<&str>) {
    let hook = match harness {
        Some(harness) => Hook::Of { harness, session: session.map(str::to_string) },
        None => Hook::Unknown,
    };
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
}

fn hook() -> Option<Hook> {
    HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The member id of `session` in `harness`: Claude Code's session id
/// itself, any other harness's id derived from it.
pub fn member_id(harness: HarnessKind, session: &str) -> String {
    match harness {
        HarnessKind::ClaudeCode => session.to_string(),
        _ => NativeId::new(session).map_or_else(|_| session.to_string(), |n| MemberId::derive(harness, &n).to_string()),
    }
}

/// The harness whose tool shell names `session` in `var`'s place in the
/// environment, read through `var`.
fn shell_harness(session: &str, var: &dyn Fn(&str) -> Option<String>) -> Option<HarnessKind> {
    DESCRIPTORS.iter().find(|d| var(d.session_var).as_deref() == Some(session)).map(|d| d.harness)
}

/// A session id a row can be keyed by: not empty and not the `unknown`
/// placeholder a hook writes when its payload names no session.
fn known(session: &str) -> bool {
    !session.is_empty() && session != "unknown"
}

/// The harness and member id of a row that names `row_session`, under
/// `hook`, with the environment read through `var`.
fn identity(row_session: Option<&str>, hook: Option<&Hook>, var: &dyn Fn(&str) -> Option<String>) -> Option<(HarnessKind, String)> {
    let row_session = row_session.filter(|s| known(s));
    let (harness, session) = match hook {
        Some(Hook::Unknown) => return None,
        Some(Hook::Of { harness, session }) => (*harness, row_session.or(session.as_deref().filter(|s| known(s)))?),
        None => {
            let session = row_session?;
            (shell_harness(session, var).unwrap_or(HarnessKind::ClaudeCode), session)
        }
    };
    Some((harness, member_id(harness, session)))
}

/// Adds `harness` and `member_id` to `row` from its `session` field and the
/// hook this process serves, unless the row has them already.
pub fn stamp(row: &mut Map<String, Value>) {
    stamp_with(row, hook().as_ref(), &|name| std::env::var(name).ok());
}

fn stamp_with(row: &mut Map<String, Value>, hook: Option<&Hook>, var: &dyn Fn(&str) -> Option<String>) {
    if row.contains_key("harness") && row.contains_key("member_id") {
        return;
    }
    let session = row.get("session").and_then(Value::as_str);
    if let Some((harness, member)) = identity(session, hook, var) {
        row.entry("harness").or_insert_with(|| harness.as_str().into());
        row.entry("member_id").or_insert_with(|| member.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const CLAUDE: &str = "6a6c93a6-4e04-4393-8b21-fc6fadddd562";
    const THREAD: &str = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";
    /// What `MemberId::derive` gives Codex's `THREAD` (harness-api's test).
    const THREAD_MEMBER: &str = "91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f";

    fn no_env(_: &str) -> Option<String> {
        None
    }

    fn stamped(row: Value, hook: Option<&Hook>, var: &dyn Fn(&str) -> Option<String>) -> Value {
        let Value::Object(mut map) = row else { panic!("an object") };
        stamp_with(&mut map, hook, var);
        Value::Object(map)
    }

    #[test]
    fn a_claude_code_hook_row_carries_the_session_id_as_member_id() {
        let hook = Hook::Of { harness: HarnessKind::ClaudeCode, session: Some(CLAUDE.into()) };
        let row = stamped(json!({"event": "way_fired", "session": CLAUDE}), Some(&hook), &no_env);
        assert_eq!(row["harness"], "claude-code");
        assert_eq!(row["member_id"], CLAUDE);
    }

    #[test]
    fn a_codex_hook_row_carries_the_derived_member_id() {
        let hook = Hook::Of { harness: HarnessKind::Codex, session: Some(THREAD.into()) };
        let row = stamped(json!({"event": "way_fired", "session": THREAD}), Some(&hook), &no_env);
        assert_eq!(row["harness"], "codex");
        assert_eq!(row["member_id"], THREAD_MEMBER);
        // A row of the hook that names no session takes the hook's.
        let row = stamped(json!({"event": "macro_skipped"}), Some(&hook), &no_env);
        assert_eq!(row["member_id"], THREAD_MEMBER);
    }

    #[test]
    fn a_hand_run_command_reads_the_harness_from_its_shell() {
        let codex_shell = |name: &str| (name == "CODEX_THREAD_ID").then(|| THREAD.to_string());
        let row = stamped(json!({"event": "check_fired", "session": THREAD}), None, &codex_shell);
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("codex"), Some(THREAD_MEMBER)));
        // A session no descriptor names is Claude Code's.
        let row = stamped(json!({"event": "check_fired", "session": CLAUDE}), None, &codex_shell);
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }

    #[test]
    fn a_row_with_no_session_or_an_unknown_harness_carries_neither() {
        for (row, hook) in [
            (json!({"event": "event_log_dropped"}), None),
            (json!({"event": "session_start", "session": "unknown"}), None),
            (json!({"event": "session_start", "session": THREAD}), Some(Hook::Unknown)),
        ] {
            let row = stamped(row, hook.as_ref(), &no_env);
            assert!(row.get("harness").is_none() && row.get("member_id").is_none(), "{row}");
        }
    }

    #[test]
    fn fields_a_caller_set_are_kept() {
        let hook = Hook::Of { harness: HarnessKind::Codex, session: Some(THREAD.into()) };
        let row = stamped(json!({"session": THREAD, "harness": "claude-code", "member_id": CLAUDE}), Some(&hook), &no_env);
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }
}
