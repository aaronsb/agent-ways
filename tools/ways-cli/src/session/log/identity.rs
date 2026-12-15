// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The harness and the member id each log row carries.
//!
//! A hook names its harness when it starts ([`set_hook_harness`]): Claude
//! Code's `ways hook <event>` names Claude Code, and `ways hook inject`
//! names the harness its call carries. A row about a session then carries
//! that harness and the session's member id, as attend knows the session.
//! The hook also records its harness in the session's runtime folder
//! ([`MARKER`]).
//!
//! A process with no hook, such as a detached judge a hook started or a
//! command run by hand, reads a session's harness from that record. With
//! no record, the session belongs to the harness whose tool shell names it
//! (a descriptor's variable, such as Codex's `CODEX_THREAD_ID`), and
//! otherwise to Claude Code, which has no descriptor. A row that names no
//! session, in a process with no hook session, carries neither field.
//!
//! References:
//! - ADR-519 item 4: each row of the event log and the decision log
//!   carries `harness` and `member_id`.
//! - ADR-420 item 3: a Claude Code session's member id is its session id,
//!   and another harness's is derived from its harness and native id.

use harness_api::{HarnessKind, MemberId, NativeId, DESCRIPTORS};
use serde_json::{Map, Value};
use std::sync::Mutex;

/// The hook this process serves: a hook of `harness` for `session`, when
/// the payload names one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hook {
    harness: HarnessKind,
    session: Option<String>,
}

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// The file in a session's runtime folder that names the harness of the
/// session's hooks, for the processes that run without one.
const MARKER: &str = "harness";

/// Names the hook this process serves; every row written after carries its
/// harness, and the session's runtime folder records it
/// ([`record_hook_harness`]). Set once, at the hook's entry.
pub fn set_hook_harness(harness: HarnessKind, session: Option<&str>) {
    let hook = Hook { harness, session: session.map(str::to_string) };
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = Some(hook);
    record_hook_harness();
}

/// The harness of the hook this process serves, if it serves one.
pub fn hook_harness() -> Option<HarnessKind> {
    hook().map(|h| h.harness)
}

fn hook() -> Option<Hook> {
    HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The marker of `session`, when the id can name a runtime folder.
fn marker_path(session: &str) -> Option<std::path::PathBuf> {
    (known(session) && crate::session::is_plain_session_id(session)).then(|| crate::session::session_dir(session).join(MARKER))
}

/// Writes the hook's harness to its session's marker, unless the marker
/// names it already. The session-start clear removes the marker with the
/// rest of the runtime folder, and the session's next hook writes it again.
fn record_hook_harness() {
    let Some(Hook { harness, session: Some(session) }) = hook() else { return };
    let Some(path) = marker_path(&session) else { return };
    if recorded_at(&path) == Some(harness) {
        return;
    }
    let Some(dir) = path.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    // Written beside and renamed over, so a reader sees a whole name.
    let tmp = dir.join(format!(".{MARKER}.{}", std::process::id()));
    if std::fs::write(&tmp, harness.as_str()).is_ok() && std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn recorded_at(path: &std::path::Path) -> Option<HarnessKind> {
    let text = std::fs::read_to_string(path).ok()?;
    HarnessKind::ALL.into_iter().find(|h| h.as_str() == text.trim())
}

/// The harness the marker of `session` names: that of the session's last
/// hook.
pub fn recorded_harness(session: &str) -> Option<HarnessKind> {
    recorded_at(&marker_path(session)?)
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

/// Where a process with no hook looks up a session's harness: the
/// session's marker, then the environment.
struct Lookup<'a> {
    recorded: &'a dyn Fn(&str) -> Option<HarnessKind>,
    var: &'a dyn Fn(&str) -> Option<String>,
}

/// The harness and member id of a row that names `row_session`, under
/// `hook`, else from `lookup`.
fn identity(row_session: Option<&str>, hook: Option<&Hook>, lookup: &Lookup<'_>) -> Option<(HarnessKind, String)> {
    let row_session = row_session.filter(|s| known(s));
    let (harness, session) = match hook {
        Some(Hook { harness, session }) => (*harness, row_session.or(session.as_deref().filter(|s| known(s)))?),
        None => {
            let session = row_session?;
            let harness = (lookup.recorded)(session).or_else(|| shell_harness(session, lookup.var)).unwrap_or(HarnessKind::ClaudeCode);
            (harness, session)
        }
    };
    Some((harness, member_id(harness, session)))
}

/// Adds `harness` and `member_id` to `row` from its `session` field and the
/// hook this process serves, unless the row has them already.
pub fn stamp(row: &mut Map<String, Value>) {
    stamp_with(row, hook().as_ref(), &Lookup { recorded: &recorded_harness, var: &|name| std::env::var(name).ok() });
}

fn stamp_with(row: &mut Map<String, Value>, hook: Option<&Hook>, lookup: &Lookup<'_>) {
    if row.contains_key("harness") && row.contains_key("member_id") {
        return;
    }
    let session = row.get("session").and_then(Value::as_str);
    if let Some((harness, member)) = identity(session, hook, lookup) {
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

    fn no_record(_: &str) -> Option<HarnessKind> {
        None
    }

    fn stamped(row: Value, hook: Option<&Hook>, var: &dyn Fn(&str) -> Option<String>) -> Value {
        stamped_from(row, hook, &Lookup { recorded: &no_record, var })
    }

    fn stamped_from(row: Value, hook: Option<&Hook>, lookup: &Lookup<'_>) -> Value {
        let Value::Object(mut map) = row else { panic!("an object") };
        stamp_with(&mut map, hook, lookup);
        Value::Object(map)
    }

    #[test]
    fn a_claude_code_hook_row_carries_the_session_id_as_member_id() {
        let hook = Hook { harness: HarnessKind::ClaudeCode, session: Some(CLAUDE.into()) };
        let row = stamped(json!({"event": "way_fired", "session": CLAUDE}), Some(&hook), &no_env);
        assert_eq!(row["harness"], "claude-code");
        assert_eq!(row["member_id"], CLAUDE);
        // A row of the hook that names no session, such as
        // `judge_detach_failed`, takes the hook's.
        let row = stamped(json!({"event": "judge_detach_failed", "reason": "spawn"}), Some(&hook), &no_env);
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }

    #[test]
    fn a_codex_hook_row_carries_the_derived_member_id() {
        let hook = Hook { harness: HarnessKind::Codex, session: Some(THREAD.into()) };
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

    /// A process a Codex hook started, such as its detached judge, runs with
    /// no hook and no `CODEX_THREAD_ID`; the session's marker names Codex,
    /// and it wins over a shell that names the session for another harness.
    #[test]
    fn a_process_with_no_hook_reads_the_harness_its_session_recorded() {
        let codex_recorded = |session: &str| (session == THREAD).then_some(HarnessKind::Codex);
        let row = stamped_from(json!({"event": "way_judged", "session": THREAD}), None, &Lookup { recorded: &codex_recorded, var: &no_env });
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("codex"), Some(THREAD_MEMBER)));
        let claude_recorded = |session: &str| (session == THREAD).then_some(HarnessKind::ClaudeCode);
        let codex_shell = |name: &str| (name == "CODEX_THREAD_ID").then(|| THREAD.to_string());
        let row = stamped_from(json!({"session": THREAD}), None, &Lookup { recorded: &claude_recorded, var: &codex_shell });
        assert_eq!(row["harness"], "claude-code");
    }

    #[test]
    fn a_row_with_no_session_carries_neither() {
        for row in [json!({"event": "event_log_dropped"}), json!({"event": "session_start", "session": "unknown"})] {
            let row = stamped(row, None, &no_env);
            assert!(row.get("harness").is_none() && row.get("member_id").is_none(), "{row}");
        }
    }

    #[test]
    fn fields_a_caller_set_are_kept() {
        let hook = Hook { harness: HarnessKind::Codex, session: Some(THREAD.into()) };
        let row = stamped(json!({"session": THREAD, "harness": "claude-code", "member_id": CLAUDE}), Some(&hook), &no_env);
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }
}
