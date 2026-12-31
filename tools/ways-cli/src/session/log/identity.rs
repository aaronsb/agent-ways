// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The harness and the member id of a session, for its runtime folder and
//! for each log row about it.
//!
//! A hook names its harness when it starts ([`set_hook_harness`]): Claude
//! Code's `ways hook <event>` names Claude Code, and `ways hook inject`
//! names the harness its call carries. The hook records its harness and
//! its native session id in the session's runtime folder ([`MARKER`],
//! [`NATIVE`]).
//!
//! One resolver ([`resolve`]) maps any id a process is handed, a native
//! session id or a member id, to the session's harness and member id. The
//! runtime folder is named by that member id
//! ([`crate::session::session_dir`]), and each log row about the session
//! carries both, so the folder and the rows always agree. The order:
//!
//! 1. The hook's own session, by its native id or its member id: the
//!    hook's harness, and the member id derived from the native id.
//! 2. A folder of that name under the sessions root that holds a
//!    [`NATIVE`] file: the id is a member id, and the folder's marker
//!    names the harness.
//! 3. A folder whose [`NATIVE`] file names the id: that folder, and the
//!    harness its marker names. A folder of the id's name with no
//!    [`NATIVE`] file, such as one a process with no hook made, is used
//!    only when no folder's [`NATIVE`] file names the id. If its marker
//!    names a harness other than Claude Code, its name is that harness's
//!    native id, and the member id is derived from it.
//! 4. A tool shell whose harness variable names the id, such as Codex's
//!    `CODEX_THREAD_ID`: that harness, and the derived member id.
//! 5. A store under the state root (the record of shown ways, the judge state or
//!    the subagent switch) that holds an entry named by the member id a
//!    harness other than Claude Code derives from the id: that harness,
//!    and that member id. It finds a session whose runtime folder is gone,
//!    as after a reboot or a logout clears the runtime directory, for a
//!    command run outside the session's tool shell.
//! 6. Otherwise Claude Code, which has no variable: the id itself.
//!
//! A process with no hook, such as a detached judge a hook started or a
//! command run by hand, takes steps 2 to 6. A row that names no session,
//! in a process with no hook session, carries neither field.
//!
//! References:
//! - ADR-519 item 4: each session's runtime folder is named by its member
//!   id, and each row of the event log and the decision log carries
//!   `harness` and `member_id`.
//! - ADR-420 item 3: a Claude Code session's member id is its session id,
//!   and another harness's is derived from its harness and native id.

use harness_api::{HarnessKind, MemberId, NativeId, DESCRIPTORS};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ways_core::hook::{current as hook, Hook};

/// What [`resolve`] found this process, by sessions root and id. A
/// session's member id does not change, so an answer holds for the life of
/// the process; naming a hook empties it, since the hook is step 1.
static RESOLVED: Mutex<Option<Answers>> = Mutex::new(None);

/// [`resolve`]'s answers: the harness and member id of each (sessions
/// root, id) pair.
type Answers = HashMap<(String, String), (HarnessKind, String)>;

/// The file in a session's runtime folder that names the harness of the
/// session's hooks, for the processes that run without one.
const MARKER: &str = "harness";

/// The file beside [`MARKER`] that holds the session's native id, so a
/// process handed that id finds the folder its member id names.
const NATIVE: &str = "native";

/// Names the hook this process serves; every row written after carries its
/// harness, and the session's runtime folder records it
/// ([`record_hook_harness`]). Set once, at the hook's entry.
pub fn set_hook_harness(harness: HarnessKind, session: Option<&str>) {
    name_hook(Some(Hook { harness, session: session.map(str::to_string) }));
    record_hook_harness();
}

/// Sets the hook this process serves and drops [`resolve`]'s answers,
/// which were found without it.
fn name_hook(hook: Option<Hook>) {
    ways_core::hook::bind(hook);
    *RESOLVED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The harness of the hook this process serves, if it serves one.
pub fn hook_harness() -> Option<HarnessKind> {
    hook().map(|h| h.harness)
}

/// Writes the hook's harness and native id to its session's runtime
/// folder, unless the folder holds them already. The session-start clear
/// removes both with the rest of the folder and writes them again
/// ([`crate::session::record_hook_markers`]).
pub fn record_hook_harness() {
    let Some(Hook { harness, session: Some(session) }) = hook() else { return };
    if !known(&session) || !crate::session::is_plain_session_id(&session) {
        return;
    }
    let dir = crate::session::session_dir(&session);
    // The native file first: a folder whose marker names another harness
    // and that holds no native file is taken to be named by a native id.
    if read_trimmed(&dir.join(NATIVE)).as_deref() != Some(session.as_str()) {
        write_whole(&dir, NATIVE, &session);
    }
    if recorded_at(&dir.join(MARKER)) != Some(harness) {
        write_whole(&dir, MARKER, harness.as_str());
    }
}

/// Writes `text` to `name` in `dir`: beside and renamed over, so a reader
/// sees a whole value.
fn write_whole(dir: &Path, name: &str, text: &str) {
    let _ = std::fs::create_dir_all(dir);
    let tmp = dir.join(format!(".{name}.{}", std::process::id()));
    if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, dir.join(name)).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn recorded_at(path: &Path) -> Option<HarnessKind> {
    let text = read_trimmed(path)?;
    HarnessKind::ALL.into_iter().find(|h| h.as_str() == text)
}

/// The harness the marker of `session` names: that of the session's last
/// hook.
pub fn recorded_harness(session: &str) -> Option<HarnessKind> {
    (known(session) && crate::session::is_plain_session_id(session))
        .then(|| recorded_at(&crate::session::session_dir(session).join(MARKER)))
        .flatten()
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

/// Where the resolver looks a session up past the hook (steps 2 to 5).
struct Lookup<'a> {
    /// Whether a runtime folder has this name.
    folder: &'a dyn Fn(&str) -> bool,
    /// Whether the folder of this name holds a native file.
    has_native: &'a dyn Fn(&str) -> bool,
    /// The harness the marker in the folder of this name records.
    recorded: &'a dyn Fn(&str) -> Option<HarnessKind>,
    /// The folder whose native file holds this id, with the harness its
    /// marker records.
    native: &'a dyn Fn(&str) -> Option<(String, HarnessKind)>,
    /// An environment variable.
    var: &'a dyn Fn(&str) -> Option<String>,
    /// Whether a store under the state root holds an entry of this name.
    stored: &'a dyn Fn(&str) -> bool,
}

/// The harness and member id of `id` under `hook`, else from `lookup`, in
/// the module's six-step order.
fn resolve_with(id: &str, hook: Option<&Hook>, lookup: &Lookup<'_>) -> (HarnessKind, String) {
    if let Some(Hook { harness, session: Some(own) }) = hook {
        let member = member_id(*harness, own);
        if id == own || id == member {
            return (*harness, member);
        }
    }
    // A folder with a native file was named by a hook, by member id. One
    // without may be named by a native id: a process with no hook made it
    // while the member folder lacked its native file, or an earlier build
    // named it so. It yields to the folder whose native file names the id.
    let folder = (lookup.folder)(id);
    if folder && (lookup.has_native)(id) {
        return ((lookup.recorded)(id).unwrap_or(HarnessKind::ClaudeCode), id.to_string());
    }
    if let Some((member, harness)) = (lookup.native)(id) {
        return (harness, member);
    }
    if folder {
        // Only Claude Code's member id is its native id; another harness's
        // is always derived from it.
        let harness = (lookup.recorded)(id).unwrap_or(HarnessKind::ClaudeCode);
        return (harness, member_id(harness, id));
    }
    if let Some(harness) = shell_harness(id, lookup.var) {
        return (harness, member_id(harness, id));
    }
    // The runtime folder is gone and no shell names the id: a store the
    // session wrote under a derived member id outlives the folder.
    let derived = DESCRIPTORS.iter().map(|d| (d.harness, member_id(d.harness, id)));
    if let Some(found) = derived.filter(|(_, member)| member != id).find(|(_, member)| (lookup.stored)(member)) {
        return found;
    }
    (HarnessKind::ClaudeCode, id.to_string())
}

/// The harness and member id of the session `id` names, a native id or a
/// member id. An id that cannot name a runtime folder is Claude Code's and
/// its own member id.
pub(crate) fn resolve(id: &str) -> (HarnessKind, String) {
    if !known(id) || !crate::session::is_plain_session_id(id) {
        return (HarnessKind::ClaudeCode, id.to_string());
    }
    resolve_in(&crate::session::sessions_root(), id)
}

/// The harness of the session `id` names, a native id or a member id;
/// Claude Code where nothing names another.
pub fn harness_of_session(id: &str) -> HarnessKind {
    resolve(id).0
}

/// [`resolve`] under the sessions root `root`, for a caller that has
/// looked the root up already.
pub(crate) fn resolve_in(root: &str, id: &str) -> (HarnessKind, String) {
    if !known(id) || !crate::session::is_plain_session_id(id) {
        return (HarnessKind::ClaudeCode, id.to_string());
    }
    let key = (root.to_string(), id.to_string());
    if let Some(hit) = RESOLVED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&key)) {
        return hit.clone();
    }
    let root = Path::new(root);
    let found = resolve_with(
        id,
        hook().as_ref(),
        &Lookup {
            folder: &|name| root.join(name).is_dir(),
            has_native: &|name| root.join(name).join(NATIVE).is_file(),
            recorded: &|name| recorded_at(&root.join(name).join(MARKER)),
            native: &|native| native_folder(root, native),
            var: &|name| std::env::var(name).ok(),
            stored: &stored,
        },
    );
    RESOLVED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(key, found.clone());
    found
}

/// The native id a hook recorded in the runtime folder of the session `id`
/// names, a native id or a member id; `None` when it recorded none.
pub fn recorded_native(id: &str) -> Option<String> {
    read_trimmed(&crate::session::session_dir(id).join(NATIVE)).filter(|n| !n.is_empty())
}

/// Whether a store under the state root that is keyed by member id holds
/// an entry named `member`: the record of shown ways, the judge state or the
/// subagent switch.
fn stored(member: &str) -> bool {
    [
        crate::session::shown::root(),
        ways_agent_core::engine::judge_state_root(),
        crate::session::subagent_switch_root(),
    ]
    .iter()
    .any(|root| root.join(member).exists())
}

/// The folder under `root` whose native file holds `native`, with the
/// harness its marker records.
fn native_folder(root: &Path, native: &str) -> Option<(String, HarnessKind)> {
    std::fs::read_dir(root).ok()?.flatten().find_map(|entry| {
        let dir: PathBuf = entry.path();
        if read_trimmed(&dir.join(NATIVE)).as_deref() != Some(native) {
            return None;
        }
        Some((entry.file_name().to_str()?.to_string(), recorded_at(&dir.join(MARKER))?))
    })
}

/// The harness and member id of a row that names `row_session`, else of
/// the hook's own session.
fn identity(row_session: Option<&str>, hook: Option<&Hook>, resolve: &dyn Fn(&str) -> (HarnessKind, String)) -> Option<(HarnessKind, String)> {
    let own = hook.and_then(|h| h.session.as_deref());
    row_session.filter(|s| known(s)).or(own.filter(|s| known(s))).map(resolve)
}

/// Adds `harness` and `member_id` to `row` from its `session` field and the
/// hook this process serves, unless the row has them already.
pub fn stamp(row: &mut Map<String, Value>) {
    stamp_with(row, hook().as_ref(), &resolve);
}

fn stamp_with(row: &mut Map<String, Value>, hook: Option<&Hook>, resolve: &dyn Fn(&str) -> (HarnessKind, String)) {
    if row.contains_key("harness") && row.contains_key("member_id") {
        return;
    }
    let session = row.get("session").and_then(Value::as_str);
    if let Some((harness, member)) = identity(session, hook, resolve) {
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

    fn codex_shell(name: &str) -> Option<String> {
        (name == "CODEX_THREAD_ID").then(|| THREAD.to_string())
    }

    /// A sessions root that holds no folder.
    fn empty<'a>(var: &'a dyn Fn(&str) -> Option<String>) -> Lookup<'a> {
        Lookup { folder: &|_| false, has_native: &|_| false, recorded: &|_| None, native: &|_| None, var, stored: &|_| false }
    }

    /// A sessions root holding the folder a Codex hook for `THREAD` made:
    /// named by the member id, its marker naming Codex, its native file
    /// holding the thread id.
    fn codex_folder<'a>(var: &'a dyn Fn(&str) -> Option<String>) -> Lookup<'a> {
        Lookup {
            folder: &|name| name == THREAD_MEMBER,
            has_native: &|name| name == THREAD_MEMBER,
            recorded: &|name| (name == THREAD_MEMBER).then_some(HarnessKind::Codex),
            native: &|native| (native == THREAD).then(|| (THREAD_MEMBER.to_string(), HarnessKind::Codex)),
            var,
            stored: &|_| false,
        }
    }

    fn stamped(row: Value, hook: Option<&Hook>, lookup: &Lookup<'_>) -> Value {
        let Value::Object(mut map) = row else { panic!("an object") };
        stamp_with(&mut map, hook, &|id| resolve_with(id, hook, lookup));
        Value::Object(map)
    }

    fn codex_hook() -> Hook {
        Hook { harness: HarnessKind::Codex, session: Some(THREAD.into()) }
    }

    fn pair(harness: HarnessKind, member: &str) -> (HarnessKind, String) {
        (harness, member.to_string())
    }

    #[test]
    fn step_one_the_hooks_own_session_takes_the_hooks_harness() {
        let hook = codex_hook();
        // No folder yet, and no shell names the thread: the hook alone says
        // the session is Codex's.
        assert_eq!(resolve_with(THREAD, Some(&hook), &empty(&no_env)), pair(HarnessKind::Codex, THREAD_MEMBER));
        let claude = Hook { harness: HarnessKind::ClaudeCode, session: Some(CLAUDE.into()) };
        assert_eq!(resolve_with(CLAUDE, Some(&claude), &empty(&no_env)), pair(HarnessKind::ClaudeCode, CLAUDE));
    }

    /// A Codex hook that passes its own member id gets that id back, not an
    /// id derived from it a second time, with or without its folder.
    #[test]
    fn a_codex_hook_passing_its_member_id_is_not_derived_twice() {
        let hook = codex_hook();
        for lookup in [empty(&no_env), codex_folder(&no_env)] {
            assert_eq!(resolve_with(THREAD_MEMBER, Some(&hook), &lookup), pair(HarnessKind::Codex, THREAD_MEMBER));
        }
        // Nor in a process with no hook: the member id names its folder.
        assert_eq!(resolve_with(THREAD_MEMBER, None, &codex_folder(&no_env)), pair(HarnessKind::Codex, THREAD_MEMBER));
        // A member id with no folder and no hook is taken as it stands.
        assert_eq!(resolve_with(THREAD_MEMBER, None, &empty(&codex_shell)).1, THREAD_MEMBER);
    }

    /// Step 2 wins over step 4: a folder of the id's name is used even when
    /// a shell names the id for another harness.
    #[test]
    fn step_two_a_folder_of_the_ids_name_is_used() {
        let claude_folder = Lookup {
            folder: &|name| name == CLAUDE,
            has_native: &|name| name == CLAUDE,
            recorded: &|_| None,
            native: &|_| None,
            var: &|_| Some(CLAUDE.into()),
            stored: &|_| false,
        };
        assert_eq!(resolve_with(CLAUDE, None, &claude_folder), pair(HarnessKind::ClaudeCode, CLAUDE));
    }

    /// A detached judge or a hand-run verb handed the thread id finds the
    /// member folder by its native file, with no hook and no shell.
    #[test]
    fn step_three_a_native_file_names_the_folder() {
        assert_eq!(resolve_with(THREAD, None, &codex_folder(&no_env)), pair(HarnessKind::Codex, THREAD_MEMBER));
        // The native file wins over a shell that names the id.
        let claude_named = Lookup {
            folder: &|_| false,
            has_native: &|_| false,
            recorded: &|_| None,
            native: &|native| (native == THREAD).then(|| (CLAUDE.to_string(), HarnessKind::ClaudeCode)),
            var: &codex_shell,
            stored: &|_| false,
        };
        assert_eq!(resolve_with(THREAD, None, &claude_named), pair(HarnessKind::ClaudeCode, CLAUDE));
    }

    /// A folder named by the thread id that holds no native file, such as
    /// one a commit made while the member folder had none, yields to the
    /// member folder whose native file names the thread.
    #[test]
    fn a_folder_without_a_native_file_yields_to_the_native_files_folder() {
        for marker in [None, Some(HarnessKind::Codex), Some(HarnessKind::ClaudeCode)] {
            let both = Lookup {
                folder: &|name| name == THREAD || name == THREAD_MEMBER,
                has_native: &|name| name == THREAD_MEMBER,
                recorded: &|name| if name == THREAD { marker } else { (name == THREAD_MEMBER).then_some(HarnessKind::Codex) },
                native: &|native| (native == THREAD).then(|| (THREAD_MEMBER.to_string(), HarnessKind::Codex)),
                var: &no_env,
                stored: &|_| false,
            };
            assert_eq!(resolve_with(THREAD, None, &both), pair(HarnessKind::Codex, THREAD_MEMBER), "{marker:?}");
        }
    }

    /// With no member folder, a folder named by the thread id whose marker
    /// names Codex and that holds no native file, as an earlier build left
    /// one, gives the derived member id, never the thread id. One with no
    /// marker is Claude Code's and keeps its name.
    #[test]
    fn a_codex_folder_without_a_native_file_gives_the_derived_member_id() {
        let alone = |marker: Option<HarnessKind>| {
            let lookup = Lookup { folder: &|name| name == THREAD, has_native: &|_| false, recorded: &move |name| marker.filter(|_| name == THREAD), native: &|_| None, var: &no_env, stored: &|_| false };
            resolve_with(THREAD, None, &lookup)
        };
        assert_eq!(alone(Some(HarnessKind::Codex)), pair(HarnessKind::Codex, THREAD_MEMBER));
        assert_eq!(alone(None), pair(HarnessKind::ClaudeCode, THREAD));
    }

    /// An answer found before the process names its hook is dropped when it
    /// does: the hook is step 1, and the answer was found by steps 2 to 6.
    #[test]
    fn naming_a_hook_drops_the_answers_found_before_it() {
        struct Unhook;
        impl Drop for Unhook {
            fn drop(&mut self) {
                name_hook(None);
            }
        }
        let root = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-identity-hook-{}", std::process::id())));
        let root = root.to_str().unwrap().to_string();
        // A thread id no other test uses: the hook is the process's own.
        let thread = "019b1f7e-3c2a-7d41-9e8b-0a0a0a0a0a0a";
        assert_eq!(resolve_in(&root, thread), pair(HarnessKind::ClaudeCode, thread));
        let _unhook = Unhook;
        name_hook(Some(Hook { harness: HarnessKind::Codex, session: Some(thread.into()) }));
        assert_eq!(resolve_in(&root, thread), pair(HarnessKind::Codex, &member_id(HarnessKind::Codex, thread)));
    }

    #[test]
    fn step_four_a_shell_variable_names_the_harness() {
        assert_eq!(resolve_with(THREAD, None, &empty(&codex_shell)), pair(HarnessKind::Codex, THREAD_MEMBER));
    }

    /// With the runtime folder gone and no shell, a hand-run verb handed
    /// the thread id finds the session by the store its derived member id
    /// names.
    #[test]
    fn step_five_a_store_named_by_a_derived_member_id_names_the_harness() {
        let stored = Lookup { stored: &|name| name == THREAD_MEMBER, ..empty(&no_env) };
        assert_eq!(resolve_with(THREAD, None, &stored), pair(HarnessKind::Codex, THREAD_MEMBER));
        // The member id itself is not derived again: no store names the id
        // derived from it.
        assert_eq!(resolve_with(THREAD_MEMBER, None, &stored), pair(HarnessKind::ClaudeCode, THREAD_MEMBER));
    }

    /// Step 5 does not pre-empt steps 1 to 4: with a store under every
    /// derived name, each earlier step still answers as it does alone.
    #[test]
    fn step_five_yields_to_steps_one_to_four() {
        let everywhere = |name: &str| name != CLAUDE && name != THREAD;
        let claude = Hook { harness: HarnessKind::ClaudeCode, session: Some(CLAUDE.into()) };
        let step_one = Lookup { stored: &everywhere, ..empty(&no_env) };
        assert_eq!(resolve_with(CLAUDE, Some(&claude), &step_one), pair(HarnessKind::ClaudeCode, CLAUDE));
        let step_two = Lookup { folder: &|name| name == CLAUDE, has_native: &|name| name == CLAUDE, stored: &everywhere, ..empty(&no_env) };
        assert_eq!(resolve_with(CLAUDE, None, &step_two), pair(HarnessKind::ClaudeCode, CLAUDE));
        let step_three = Lookup { native: &|native| (native == THREAD).then(|| (CLAUDE.to_string(), HarnessKind::ClaudeCode)), stored: &everywhere, ..empty(&no_env) };
        assert_eq!(resolve_with(THREAD, None, &step_three), pair(HarnessKind::ClaudeCode, CLAUDE));
        // A folder named by the thread id with no marker is Claude Code's.
        let step_three_bare = Lookup { folder: &|name| name == THREAD, stored: &everywhere, ..empty(&no_env) };
        assert_eq!(resolve_with(THREAD, None, &step_three_bare), pair(HarnessKind::ClaudeCode, THREAD));
        // Codex is the one descriptor, so step 4 gives the answer step 5
        // would; it is checked to answer, not for its order.
        let step_four = Lookup { stored: &everywhere, ..empty(&codex_shell) };
        assert_eq!(resolve_with(THREAD, None, &step_four), pair(HarnessKind::Codex, THREAD_MEMBER));
    }

    #[test]
    fn step_six_otherwise_the_id_is_claude_codes() {
        assert_eq!(resolve_with(THREAD, None, &empty(&no_env)), pair(HarnessKind::ClaudeCode, THREAD));
        // A hook for another session does not claim this one.
        assert_eq!(resolve_with(CLAUDE, Some(&codex_hook()), &empty(&no_env)), pair(HarnessKind::ClaudeCode, CLAUDE));
    }

    #[test]
    fn a_claude_code_hook_row_carries_the_session_id_as_member_id() {
        let hook = Hook { harness: HarnessKind::ClaudeCode, session: Some(CLAUDE.into()) };
        let row = stamped(json!({"event": "way_fired", "session": CLAUDE}), Some(&hook), &empty(&no_env));
        assert_eq!(row["harness"], "claude-code");
        assert_eq!(row["member_id"], CLAUDE);
        // A row of the hook that names no session, such as
        // `judge_detach_failed`, takes the hook's.
        let row = stamped(json!({"event": "judge_detach_failed", "reason": "spawn"}), Some(&hook), &empty(&no_env));
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }

    #[test]
    fn a_codex_hook_row_carries_the_derived_member_id() {
        let hook = codex_hook();
        let row = stamped(json!({"event": "way_fired", "session": THREAD}), Some(&hook), &empty(&no_env));
        assert_eq!(row["harness"], "codex");
        assert_eq!(row["member_id"], THREAD_MEMBER);
        // A row of the hook that names no session takes the hook's.
        let row = stamped(json!({"event": "macro_skipped"}), Some(&hook), &empty(&no_env));
        assert_eq!(row["member_id"], THREAD_MEMBER);
    }

    #[test]
    fn a_hand_run_command_reads_the_harness_from_its_shell() {
        let row = stamped(json!({"event": "check_fired", "session": THREAD}), None, &empty(&codex_shell));
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("codex"), Some(THREAD_MEMBER)));
        // A session no descriptor names is Claude Code's.
        let row = stamped(json!({"event": "check_fired", "session": CLAUDE}), None, &empty(&codex_shell));
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }

    /// A process a Codex hook started, such as its detached judge, runs with
    /// no hook and no `CODEX_THREAD_ID`; the session's folder names Codex.
    #[test]
    fn a_process_with_no_hook_reads_the_harness_its_session_recorded() {
        let row = stamped(json!({"event": "way_judged", "session": THREAD}), None, &codex_folder(&no_env));
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("codex"), Some(THREAD_MEMBER)));
    }

    #[test]
    fn a_row_with_no_session_carries_neither() {
        for row in [json!({"event": "event_log_dropped"}), json!({"event": "session_start", "session": "unknown"})] {
            let row = stamped(row, None, &empty(&no_env));
            assert!(row.get("harness").is_none() && row.get("member_id").is_none(), "{row}");
        }
    }

    #[test]
    fn fields_a_caller_set_are_kept() {
        let hook = codex_hook();
        let row = stamped(json!({"session": THREAD, "harness": "claude-code", "member_id": CLAUDE}), Some(&hook), &empty(&no_env));
        assert_eq!((row["harness"].as_str(), row["member_id"].as_str()), (Some("claude-code"), Some(CLAUDE)));
    }
}
