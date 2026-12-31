// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Jonathan Muse
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Session state management — markers, epochs, token positions, scope detection.
//!
//! All session state lives under `sessions_root()/{member_id}/` as a directory
//! tree: `$XDG_RUNTIME_DIR/agent-ways/sessions/` where that variable is set,
//! else `/tmp/agent-ways-sessions-{uid}/` on Unix and
//! `%LOCALAPPDATA%/agent-ways/sessions/` on Windows ([`sessions_root`]). Way
//! IDs map directly to paths (no dash-encoding). This module owns all reads
//! and writes to session state.
//!
//! Each session's folder is named by attend's member id ([`session_dir`]):
//! a Claude Code session's own id, and an id derived from another
//! harness's native id. Every caller passes the id it holds, native or
//! member, and the folder is resolved from it.
//!
//! References:
//! - ADR-519 item 4: the root's location, and each session's folder keyed
//!   by member id.

use std::path::{Path, PathBuf};

pub mod deferred;
pub mod judge_jobs;
mod log;
pub mod request;
pub mod shown;

pub use log::{harness_of_session, hook_harness, log_decision, log_event, log_event_with, record_hook_markers, recorded_harness, recorded_native, set_hook_harness};
use log::append_jsonl_line;

// ── Session directory ──────────────────────────────────────────

/// `$XDG_RUNTIME_DIR/agent-ways/sessions`, or `None` when the variable is
/// unset or empty. Not the absolute-path guard of `paths::xdg_dir`: a
/// Windows `C:\…` value is a usable runtime dir here.
fn runtime_sessions_root(xdg: Option<String>) -> Option<String> {
    xdg.filter(|x| !x.is_empty()).map(|x| format!("{x}/agent-ways/sessions"))
}

/// Per-user sessions root. The one copy of the rule: the binary exports it to
/// every macro and postcheck it runs as `WAYS_SESSIONS_ROOT`, and other
/// scripts read it from `ways sessions-root`. Resolution order:
///   1. `$XDG_RUNTIME_DIR/agent-ways/sessions`        (Linux/systemd — already per-user)
///   2. Windows: `%LOCALAPPDATA%/agent-ways/sessions` (per-user)
///   3. `/tmp/agent-ways-sessions-{uid}`              (other Unix)
///
/// The `/tmp` root is shared ground, so it is made private to this user, or
/// refused ([`private_root`]): a process that cannot have it exits with the
/// reason rather than keep session state where another user could read or
/// plant it.
///
/// No path names a harness, and gen1's `claude-sessions` folder is neither
/// read nor removed.
///
/// References:
/// - ADR-519 item 4: the runtime folder's location, and its fallback
///   without the harness name. Each session's folder under this root is
///   keyed by member id ([`session_dir`]).
/// - ADR-519 item 5: gen2 reads no gen1 location.
pub fn sessions_root() -> String {
    // 1. XDG_RUNTIME_DIR (already per-user, no UID needed) — wins on any platform.
    if let Some(root) = runtime_sessions_root(std::env::var("XDG_RUNTIME_DIR").ok()) {
        return root;
    }

    // 2. Windows: per-user LOCALAPPDATA base.
    #[cfg(windows)]
    {
        fallback_sessions_root(&win_user_base())
    }

    // 3. Other Unix: /tmp with a UID namespace. Resolved and checked once
    // per process: the uid does not change, and a prompt hook asks for the
    // root hundreds of times.
    #[cfg(not(windows))]
    {
        cached_fallback_root()
    }
}

#[cfg(not(windows))]
fn cached_fallback_root() -> String {
    static FALLBACK_ROOT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let root = FALLBACK_ROOT.get_or_init(compute_fallback_root).clone();
    #[cfg(unix)]
    if let Err(e) = still_private(&root) {
        eprintln!("ways: refusing the session state folder: {e}");
        std::process::exit(1);
    }
    root
}

/// Checks the cached root again with one `lstat`. A `/tmp` cleaner can
/// remove the folder while a long-lived process runs; the full check then
/// runs again, so the folder is made private again, or a symlink left in its
/// place is refused, before anything is written under it.
#[cfg(unix)]
fn still_private(root: &str) -> Result<(), String> {
    match std::fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        _ => private_root(root),
    }
}

/// The `/tmp` root for this user, made private or refused. Runs once per
/// process behind the cache in [`sessions_root`].
#[cfg(not(windows))]
fn compute_fallback_root() -> String {
    #[cfg(test)]
    FALLBACK_COMPUTED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let uid = std::env::var("EUID").or_else(|_| std::env::var("UID")).unwrap_or_else(|_| {
        #[cfg(unix)]
        {
            // SAFETY: geteuid has no preconditions and cannot fail.
            unsafe { libc::geteuid() }.to_string()
        }
        #[cfg(not(unix))]
        {
            "0".to_string()
        }
    });
    let root = fallback_sessions_root(&uid);
    #[cfg(unix)]
    if let Err(e) = private_root(&root) {
        eprintln!("ways: refusing the session state folder: {e}");
        std::process::exit(1);
    }
    root
}

/// Counts how many times the fallback root was computed in this process.
#[cfg(all(test, not(windows)))]
static FALLBACK_COMPUTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Makes `root` a directory only this user can reach, or says why it cannot
/// be one: a missing root is created mode 0700, and an existing one must be
/// a real directory, not a symlink, owned by this user, with no group or
/// other access.
#[cfg(unix)]
fn private_root(root: &str) -> Result<(), String> {
    ways_agent_core::protocol::secure_dir(Path::new(root))
        .map_err(|e| format!("{e}; set XDG_RUNTIME_DIR, or remove {root} so it is made again for this user alone"))
}

/// The sessions root where `XDG_RUNTIME_DIR` is unset: under `%LOCALAPPDATA%`
/// (`base`) on Windows, and a per-uid directory in `/tmp` elsewhere.
#[cfg(windows)]
fn fallback_sessions_root(base: &str) -> String {
    format!("{base}/agent-ways/sessions")
}

/// The sessions root where `XDG_RUNTIME_DIR` is unset: under `%LOCALAPPDATA%`
/// on Windows, and a per-uid directory in `/tmp` elsewhere (`uid`).
#[cfg(not(windows))]
fn fallback_sessions_root(uid: &str) -> String {
    format!("/tmp/agent-ways-sessions-{uid}")
}

/// Per-user base directory for transient session state on Windows: `%LOCALAPPDATA%`,
/// falling back to the system temp dir if it is somehow unset.
#[cfg(windows)]
fn win_user_base() -> String {
    std::env::var("LOCALAPPDATA")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned())
}

/// Root directory for a session's state, named by the session's member id.
/// `session_id` is either id the session has, its native id or its member
/// id; the session log's resolver maps it, so the folder and the log rows
/// about the session name the same member id.
///
/// References:
/// - ADR-519 item 4: each session's runtime folder is keyed by member id.
pub fn session_dir(session_id: &str) -> PathBuf {
    let root = sessions_root();
    let (_, member) = log::resolve_session_in(&root, session_id);
    PathBuf::from(format!("{root}/{member}"))
}

/// The member id of the session `session_id` names, by the resolver
/// [`session_dir`] uses. The stores outside the runtime folder (the record of
/// shown ways, the subagent switch and the judge state) are keyed by it, so
/// every store of a session names it alike and either id reaches the same
/// entries. An id that is not a plain session id is returned as it is.
///
/// References:
/// - ADR-519 item 4: each session's state is keyed by member id.
pub fn member_key(session_id: &str) -> String {
    if !is_plain_session_id(session_id) {
        return session_id.to_string();
    }
    log::resolve_session_in(&sessions_root(), session_id).1
}

/// Whether `session_id` names one directory directly under the sessions root:
/// no separator, no leading dot, not empty. Every path that removes a
/// session's state checks it first, so an id from a hook payload or the
/// command line never reaches the root itself or a directory beside it.
pub use ways_agent_core::engine::is_plain_session_id;

/// Path to the per-session queued-message scan mark (ADR-161). Stores the newest
/// `queue-operation`/`enqueue` transcript timestamp already matched by the
/// PostToolUse queued-message lane, so each mid-turn operator message is scanned
/// at most once.
pub fn queued_scan_mark_path(session_id: &str) -> PathBuf {
    session_dir(session_id).join("queued-scan-mark")
}

/// Read the queued-message scan mark (an ISO-8601 timestamp), if one exists.
pub fn read_queued_scan_mark(session_id: &str) -> Option<String> {
    std::fs::read_to_string(queued_scan_mark_path(session_id))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Advance the queued-message scan mark to the newest consumed timestamp.
/// Best-effort: a write failure only risks re-scanning a message, never loss.
pub fn write_queued_scan_mark(session_id: &str, ts: &str) {
    let path = queued_scan_mark_path(session_id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, ts);
}

/// The Stop hook's record of Claude's last response, read by the next
/// UserPromptSubmit for the embed lane (ADR-155 §3). Session state like the
/// rest, so `ways session reset` and the SessionStart clear remove it with the session.
pub fn response_context_path(session_id: &str) -> PathBuf {
    session_dir(session_id).join("response-context.json")
}

/// Ensure a path's parent directories exist.
fn ensure_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
}

// ── Way markers ─────────────────────────────────────────────────

/// Check if a way has been shown for the current agent in this context
/// window. The marker goes with the runtime folder at a compaction;
/// [`shown`] keeps what the thread was shown in every window, and falls back
/// on this marker for a way its record does not name.
/// Subagent markers use agent_id — a subagent firing a way does NOT
/// prevent the main agent (or other subagents) from also getting it.
/// In a deferred run a way queued as shown counts as shown.
pub fn way_is_shown(way_id: &str, session_id: &str) -> bool {
    way_marker_path(way_id, session_id, &current_agent()).exists() || deferred::way_pending(way_id, session_id)
}

/// Write the way marker with token position, scope, and agent_id.
pub fn stamp_way_marker(way_id: &str, session_id: &str, token_position: u64) {
    let path = way_marker_path(way_id, session_id, &current_agent());
    ensure_parent(&path);
    let scope = detect_scope(session_id);
    let _ = std::fs::write(&path, format!("{token_position}\t{scope}\t{}", current_agent()));
}

fn way_marker_path(way_id: &str, session_id: &str, agent: &str) -> PathBuf {
    session_dir(session_id)
        .join("ways")
        .join(way_id)
        .join(format!(".marker.{agent}"))
}

// ── Agent identity (#815) ───────────────────────────────────────

/// The id the top-level agent's state is keyed by.
pub const MAIN_AGENT: &str = "main";

/// The agent this process serves. Claude Code reports a subagent's id only as
/// `agent_id` in the hook payload, and `ways hook` exports it as
/// `CLAUDE_AGENT_ID` for this reader and the macros it runs. Only an unset or
/// empty value is the main agent; any other value is keyed by [`agent_key`].
pub fn current_agent() -> String {
    std::env::var("CLAUDE_AGENT_ID")
        .ok()
        .filter(|a| !a.is_empty())
        .map_or_else(|| MAIN_AGENT.to_string(), |a| agent_key(&a))
}

/// Longest agent id used as a path component as it stands. Claude Code's ids
/// are 17 to 30 characters.
const MAX_AGENT_ID: usize = 64;

/// The key a reported agent id is stored under. A plain id of at most
/// [`MAX_AGENT_ID`] characters is its own key. Any other id (one with a
/// separator or a leading dot, an over-long one, or the literal `main`) is
/// keyed by `h` and the 16-hex FNV-1a hash of its bytes. Hashing rather than
/// falling back to `main` keeps such an agent's state its own, and keeps the
/// key short and safe as a path component. The mapping is idempotent.
pub fn agent_key(raw: &str) -> String {
    if raw != MAIN_AGENT && raw.len() <= MAX_AGENT_ID && is_plain_session_id(raw) {
        raw.to_string()
    } else {
        format!("h{:016x}", agent_identity::identity::fnv1a_64(raw.as_bytes()))
    }
}

/// The directory holding the current agent's window state: way tokens, way
/// epochs, the epoch counter, and check fires. The record of which ways it
/// was shown outlives the window and is kept in [`shown`]. Subagent hooks
/// report the parent's session id, so without this every agent in a session
/// would share them.
pub fn agent_state_dir(session_id: &str) -> PathBuf {
    agent_state_dir_for(session_id, &current_agent())
}

/// [`agent_state_dir`] for a named agent. The main agent keeps the session
/// root, so state written before per-agent keying reads as the main agent's;
/// a subagent's state lives under `agents/<agent_id>/`.
pub fn agent_state_dir_for(session_id: &str, agent: &str) -> PathBuf {
    let dir = session_dir(session_id);
    if agent == MAIN_AGENT {
        dir
    } else {
        dir.join("agents").join(agent)
    }
}

/// The agents with firing state in a session: `main` first, then each
/// subagent under `agents/`, by id.
pub fn agents_in(session_id: &str) -> Vec<String> {
    let mut subagents: Vec<String> = std::fs::read_dir(session_dir(session_id).join("agents"))
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    subagents.sort();
    std::iter::once(MAIN_AGENT.to_string()).chain(subagents).collect()
}

/// One agent's recorded state, for readers outside its hooks (`ways session
/// ways`): its epoch counter, a way's token position and check fires, and its
/// current token position.
pub struct AgentState<'a> {
    pub session_id: &'a str,
    pub agent: &'a str,
}

impl AgentState<'_> {
    fn value(&self, parts: &[&str]) -> u64 {
        let mut path = agent_state_dir_for(self.session_id, self.agent);
        for p in parts {
            path.push(p);
        }
        read_u64_path(&path)
    }

    pub fn epoch(&self) -> u64 {
        self.value(&["epoch"])
    }

    pub fn way_tokens(&self, way_id: &str) -> u64 {
        self.value(&["way-tokens", way_id, ".value"])
    }

    pub fn check_fires(&self, way_id: &str) -> u64 {
        self.value(&["check-fires", way_id, ".value"])
    }

    /// The agent's own transcript, found as its hooks find it.
    pub fn transcript(&self) -> Option<PathBuf> {
        if harness_of_session(self.session_id) != harness_api::HarnessKind::ClaudeCode {
            return None;
        }
        transcript_in(&harness_claude::claude_dir(), None, &crate::util::project_dir(), self.session_id, self.agent)
    }

    /// The agent's token position now, from its own transcript; 0 when none.
    pub fn token_position(&self) -> u64 {
        self.transcript().and_then(|t| token_position_of(&t)).unwrap_or(0)
    }

    /// This agent thread's record of the ways it was shown.
    pub fn shown(&self) -> shown::Thread {
        shown::thread_of(self.session_id, self.agent)
    }
}

/// The harness this command runs under ([`caller`]), for a command that names
/// no session or names the caller's own, by native id or by member id. Another
/// session's harness is not the caller's to say.
pub(crate) fn caller_harness(session: Option<&str>) -> Option<harness_api::HarnessKind> {
    let (harness, own) = caller()?;
    let same = |s: &str| own.as_deref().is_some_and(|own| own == s || log::member_id(harness, own) == s);
    session.is_none_or(same).then_some(harness)
}

/// What attend's records and the process tree say of this process's session.
fn resolution() -> harness_api::Resolution {
    harness_claude::ClaudeCode::user().resolve_caller(std::process::id(), &attend_presence::registry::Registered::user())
}

/// The harness that owns this process and the native id of the session a
/// record or attend's registry binds it to, without a look at any session
/// variable [`caller`] would fall back to; `None` where nothing shows a
/// harness.
pub(crate) fn owner() -> Option<(harness_api::HarnessKind, Option<String>)> {
    let found = resolution();
    Some((found.harness()?, found.session().map(|s| s.native_id.to_string())))
}

/// Bind CLI commands to the same session as Attend.
/// A nested harness can inherit another harness's environment variable.
/// Prefer the process binding, then the identified harness's own variable
/// for a shell whose Attend registration is unavailable.
///
/// References:
/// - ADR-420: Attend's registry records which session a process runs in.
pub(crate) fn caller() -> Option<(harness_api::HarnessKind, Option<String>)> {
    let resolution = resolution();
    if let Some(s) = resolution.session() {
        return Some((s.harness, Some(s.native_id.to_string())));
    }
    if let harness_api::Resolution::Ambiguous { harness, .. } | harness_api::Resolution::Stale { harness, .. } = resolution {
        return Some((harness, None));
    }
    let harness = resolution.harness().or_else(|| {
        ways_core::handoff::shell_member(&|name| std::env::var(name).ok()).map(|(kind, _)| kind)
    })?;
    let id = std::env::var(harness.registered().session_var).ok().filter(|s| is_plain_session_id(s));
    // A Claude Code process that nothing names a session for is answered as a
    // shell no harness runs, so a report falls back to the project's sessions.
    (harness != harness_api::HarnessKind::ClaudeCode || id.is_some()).then_some((harness, id))
}

// ── Epochs ──────────────────────────────────────────────────────

/// Read the current epoch for a session.
pub fn get_epoch(session_id: &str) -> u64 {
    let path = agent_state_dir(session_id).join("epoch");
    read_u64_path(&path)
}

/// Bump the epoch counter, returning the new value.
pub fn bump_epoch(session_id: &str) -> u64 {
    let path = agent_state_dir(session_id).join("epoch");
    ensure_parent(&path);
    let next = read_u64_path(&path) + 1;
    let _ = std::fs::write(&path, next.to_string());
    next
}

/// The current agent's last scan: its decision record's `scan_id` and the
/// agent's own epoch when the marker was written (ADR-701 §2). A pull joins
/// its turn's record through the `scan_id`, never through the epoch.
///
/// For the main agent the marker names the current turn's scan: the prompt
/// lane clears it first thing, and the prompt-surface scan (or a queued
/// message scanned later in the turn) writes it. A turn that is not scanned,
/// such as a Monitor notification, leaves it absent. A project switched off
/// with `enabled: false` never reaches the prompt lane, so nothing clears the
/// marker there; its pulls are not logged either. A subagent gets no user
/// prompts: SubagentStart writes its marker once, from the stash its dispatch
/// left, naming that dispatch's task scan, with the subagent's epoch at start.
pub fn last_scan_path(session_id: &str) -> PathBuf {
    agent_state_dir(session_id).join("last-scan")
}

/// Record the last scan, published whole so a reader never sees half of it.
/// Best-effort: a failed write loses only the join for this turn.
pub fn write_last_scan(session_id: &str, scan_id: &str, epoch: u64) {
    let path = last_scan_path(session_id);
    ensure_parent(&path);
    let body = serde_json::json!({ "scan_id": scan_id, "epoch": epoch }).to_string();
    let _ = agent_settings::writer::write_atomic(&path, body);
}

/// The `scan_id` the current agent's last-scan marker names, `None` when it
/// has none.
pub fn read_last_scan(session_id: &str) -> Option<String> {
    let text = std::fs::read_to_string(last_scan_path(session_id)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["scan_id"].as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Drop the current agent's last-scan marker as a new turn starts, so a pull
/// in a turn with no scan joins nothing rather than the turn before.
pub fn clear_last_scan(session_id: &str) {
    let _ = std::fs::remove_file(last_scan_path(session_id));
}

/// Stamp when a way was last shown (epoch).
pub fn stamp_way_epoch(way_id: &str, session_id: &str, epoch: u64) {
    let path = agent_state_dir(session_id).join("way-epochs").join(way_id).join(".value");
    ensure_parent(&path);
    let _ = std::fs::write(&path, epoch.to_string());
}

/// Get the epoch when a way was last shown.
pub fn get_way_epoch(way_id: &str, session_id: &str) -> u64 {
    let path = agent_state_dir(session_id).join("way-epochs").join(way_id).join(".value");
    read_u64_path(&path)
}

/// Get epoch distance since a way last fired.
pub fn epoch_distance(way_id: &str, session_id: &str) -> u64 {
    let current = get_epoch(session_id);
    let way_ep = get_way_epoch(way_id, session_id);
    current.saturating_sub(way_ep)
}

// ── Token position ──────────────────────────────────────────────────

/// The current agent's own transcript, the one file its token position and
/// its fire's model are read from. For the main agent: the
/// hook's `transcript_path` when it names this session, else the session-id
/// lookup. For a subagent: its `agent-<id>.jsonl` under the session's
/// `subagents/` directory. The parent's transcript never stands in for a
/// subagent's.
pub fn current_transcript(session_id: &str) -> Option<PathBuf> {
    if harness_of_session(session_id) != harness_api::HarnessKind::ClaudeCode {
        return None;
    }
    transcript_in(
        &harness_claude::claude_dir(),
        crate::cmd::show::firing_transcript(),
        &crate::util::project_dir(),
        session_id,
        &current_agent(),
    )
}

/// [`current_transcript`] against an explicit config dir, hook transcript
/// and agent, for tests.
pub(crate) fn transcript_in(
    claude: &claude_sessions::ClaudeDir,
    hook_transcript: Option<&str>,
    project_dir: &str,
    session_id: &str,
    agent: &str,
) -> Option<PathBuf> {
    if agent == MAIN_AGENT {
        session_transcript(claude, hook_transcript, project_dir, session_id)
    } else {
        subagent_transcript(claude, hook_transcript, project_dir, session_id, agent)
    }
}

/// The current agent's token position, read from [`current_transcript`]; 0
/// when there is none.
pub fn get_token_position(session_id: &str) -> u64 {
    read_token_position(session_id).unwrap_or(0)
}

/// [`get_token_position`], `None` when the agent has no readable transcript,
/// so a record can tell an unknown position from a real 0.
pub fn read_token_position(session_id: &str) -> Option<u64> {
    current_transcript(session_id).and_then(|t| token_position_of(&t))
}

/// The newest turn that reports usage, 0 before any does; a zero-usage
/// synthetic turn does not reset the position. `None` when the transcript
/// cannot be read.
fn token_position_of(transcript: &Path) -> Option<u64> {
    let content = std::fs::read_to_string(transcript).ok()?;
    Some(claude_sessions::usage::last_context_tokens(&content).unwrap_or(0))
}

#[cfg(test)]
fn token_position_in(
    claude: &claude_sessions::ClaudeDir,
    hook_transcript: Option<&str>,
    project_dir: &str,
    session_id: &str,
    agent: &str,
) -> u64 {
    transcript_in(claude, hook_transcript, project_dir, session_id, agent).and_then(|t| token_position_of(&t)).unwrap_or(0)
}

/// The session's own transcript: the hook's when its stem is the session id,
/// else the session-id lookup.
fn session_transcript(
    claude: &claude_sessions::ClaudeDir,
    hook_transcript: Option<&str>,
    project_dir: &str,
    session_id: &str,
) -> Option<PathBuf> {
    hook_transcript
        .map(PathBuf::from)
        .filter(|t| t.file_stem().is_some_and(|s| s == session_id) && t.is_file())
        .or_else(|| claude.find_transcript(Some(project_dir), session_id))
}

/// A subagent's transcript. Claude Code writes a Task subagent's to
/// `<session>/subagents/agent-<id>.jsonl` and a workflow agent's to
/// `<session>/subagents/workflows/<run>/agent-<id>.jsonl`, beside the
/// session's own `<session>.jsonl`. Claude Code's hooks reference says a
/// hook's `transcript_path` always names the main session's transcript, so
/// the first branch below does not fire today; it keeps the lookup right if
/// a hook ever names the subagent's own file.
fn subagent_transcript(
    claude: &claude_sessions::ClaudeDir,
    hook_transcript: Option<&str>,
    project_dir: &str,
    session_id: &str,
    agent: &str,
) -> Option<PathBuf> {
    let file = format!("agent-{agent}.jsonl");
    if let Some(t) = hook_transcript
        .map(PathBuf::from)
        .filter(|t| t.file_name().is_some_and(|n| n == file.as_str()) && t.is_file())
    {
        return Some(t);
    }
    let subagents = session_transcript(claude, hook_transcript, project_dir, session_id)?
        .with_extension("")
        .join("subagents");
    let direct = subagents.join(&file);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(subagents.join("workflows"))
        .ok()?
        .flatten()
        .map(|run| run.path().join(&file))
        .find(|p| p.is_file())
}

/// Stamp the token position when a way was last shown.
pub fn stamp_way_tokens(way_id: &str, session_id: &str, position: u64) {
    let path = agent_state_dir(session_id).join("way-tokens").join(way_id).join(".value");
    ensure_parent(&path);
    let _ = std::fs::write(&path, position.to_string());
}

/// Scan a transcript to detect the model, and resolve its context window through
/// the one resolver (ADR-166).
///
/// Uses `resolve_for_foreign_session`, **not** the env-honoring `resolve`: every
/// caller here is a replay tool — `introspect`
/// replay, live and dump — re-evaluating a *recorded* session identified by
/// project + id, not the operator's live session. The window of a recorded session
/// is a property of the model it ran, so the operator's `CLAUDE_CONTEXT_WINDOW`
/// (which states *their current* session's window) must not rescale it — the same
/// override-leak the peer sensor avoids. The live gauge (`cmd::context`) keeps
/// honoring the override, because there the operator's window is the right answer.
pub(crate) fn context_window_from_transcript(transcript: &std::path::Path) -> u64 {
    let content = std::fs::read_to_string(transcript).unwrap_or_default();
    harness_claude::usage::measure(&content, ways_core::context_fill::Owner::Foreign).window.tokens
}

#[cfg(test)]
mod context_window_tests {
    use super::*;

    #[test]
    fn detects_opus_1m_but_falls_back_before_first_model_turn() {
        let dir = std::env::temp_dir();
        let opus = dir.join(format!("ways-ctx-opus-{}.jsonl", std::process::id()));
        let early = dir.join(format!("ways-ctx-early-{}.jsonl", std::process::id()));

        // A transcript with an opus-4 assistant turn resolves to the 1M window.
        // This path resolves for a foreign/recorded session, so it never reads
        // CLAUDE_CONTEXT_WINDOW — the assertion is env-independent by construction.
        std::fs::write(
            &opus,
            "{\"type\":\"user\"}\n{\"type\":\"assistant\",\"message\":{\"model\":\"claude-opus-4-8\"}}\n",
        )
        .unwrap();
        assert_eq!(context_window_from_transcript(&opus), 1_000_000);

        // The launch race: the monitor can start seconds into a session, before the
        // first assistant turn is written. With no model to read, detection returns
        // the 200K default — NOT 1M — which is why the live view must re-detect on
        // refresh rather than cache this startup value for the whole session. Again
        // env-independent: the foreign-session resolver does not consult the override.
        std::fs::write(&early, "{\"type\":\"user\"}\n").unwrap();
        assert_eq!(context_window_from_transcript(&early), 200_000);

        let _ = std::fs::remove_file(&opus);
        let _ = std::fs::remove_file(&early);
    }

    #[test]
    fn walks_back_past_a_synthetic_newest_turn() {
        // Regression for the sentinel-skip: a real opus turn followed by a
        // `<synthetic>` interrupt must still resolve to opus's 1M window, not the
        // 200K default the sentinel alone would yield.
        let dir = std::env::temp_dir();
        let f = dir.join(format!("ways-ctx-synth-{}.jsonl", std::process::id()));
        std::fs::write(
            &f,
            "{\"type\":\"assistant\",\"message\":{\"model\":\"claude-opus-4-8\"}}\n\
             {\"type\":\"assistant\",\"message\":{\"model\":\"<synthetic>\"}}\n",
        )
        .unwrap();
        assert_eq!(
            context_window_from_transcript(&f),
            1_000_000,
            "a synthetic newest turn must not mask the real model behind it"
        );
        let _ = std::fs::remove_file(&f);
    }
}

// ── Check fire count ────────────────────────────────────────────

/// Count one showing of a check, and stamp the epoch it was shown at, which
/// [`epochs_since_check`] measures from.
pub fn bump_check_fires(way_id: &str, session_id: &str) -> u64 {
    stamp_check("check-epochs", way_id, session_id);
    bump_count(&check_count_path("check-fires", way_id, session_id))
}

/// The epochs since the check was last shown in this context window, `None`
/// when it was not. `discarded` asks for the check of a switched-off way,
/// stamped apart.
pub fn epochs_since_check(way_id: &str, session_id: &str, discarded: bool) -> Option<u64> {
    let path = check_count_path(if discarded { "discarded-check-epochs" } else { "check-epochs" }, way_id, session_id);
    path.exists().then(|| get_epoch(session_id).saturating_sub(read_u64_path(&path)))
}

fn stamp_check(kind: &str, way_id: &str, session_id: &str) {
    let path = check_count_path(kind, way_id, session_id);
    ensure_parent(&path);
    let _ = std::fs::write(&path, get_epoch(session_id).to_string());
}

/// Get current fire count without incrementing. In a deferred run the fires
/// it has queued count.
pub fn get_check_fires(way_id: &str, session_id: &str) -> u64 {
    read_u64_path(&check_count_path("check-fires", way_id, session_id)) + deferred::check_fires_pending(way_id, session_id)
}

/// [`bump_check_fires`] for a check discarded with its switched-off way,
/// which decays on its own count and leaves the real one untouched.
pub fn bump_discarded_check_fires(way_id: &str, session_id: &str) -> u64 {
    stamp_check("discarded-check-epochs", way_id, session_id);
    bump_count(&check_count_path("discarded-check-fires", way_id, session_id))
}

/// [`get_check_fires`] for a discarded check.
pub fn get_discarded_check_fires(way_id: &str, session_id: &str) -> u64 {
    read_u64_path(&check_count_path("discarded-check-fires", way_id, session_id))
}

fn check_count_path(kind: &str, way_id: &str, session_id: &str) -> PathBuf {
    agent_state_dir(session_id).join(kind).join(way_id).join(".value")
}

fn bump_count(path: &Path) -> u64 {
    ensure_parent(path);
    let count = read_u64_path(path) + 1;
    let _ = std::fs::write(path, count.to_string());
    count
}

// ── Core marker ─────────────────────────────────────────────────

/// Claims the deferred run `id` for its commit: true the first time, false
/// once it was claimed, so a commit applied twice records once. An id that
/// is not plain is never claimed.
pub fn claim_commit(session_id: &str, id: &str) -> bool {
    if !is_plain_session_id(id) {
        return false;
    }
    let path = session_dir(session_id).join("commits").join(id);
    ensure_parent(&path);
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::AlreadyExists,
    }
}

pub fn stamp_core(session_id: &str) {
    let path = session_dir(session_id).join("core");
    ensure_parent(&path);
    let _ = std::fs::write(&path, agent_fmt::when::now_secs().to_string());
}

pub fn core_is_shown(session_id: &str) -> bool {
    session_dir(session_id).join("core").exists()
}

/// Record the ways the core posture's line listed for the current agent in
/// this context window. The file goes with the runtime folder at the next
/// compaction, so it speaks for one window.
pub fn stamp_listed(session_id: &str, ways: &[String]) {
    if ways.is_empty() {
        return;
    }
    let path = agent_state_dir(session_id).join("listed");
    ensure_parent(&path);
    let _ = std::fs::write(&path, ways.join("\n"));
}

/// Whether this window's line listed the way for the current agent; `None`
/// when the window has had no line.
pub fn was_listed(session_id: &str, way_id: &str) -> Option<bool> {
    let listed = std::fs::read_to_string(agent_state_dir(session_id).join("listed")).ok()?;
    Some(listed.lines().any(|way| way == way_id))
}

// ── Scope detection ─────────────────────────────────────────────

/// Detect execution scope: "agent" or "teammate".
pub fn detect_scope(session_id: &str) -> String {
    let path = agent_state_dir(session_id).join("teammate");
    if path.exists() {
        "teammate".to_string()
    } else {
        "agent".to_string()
    }
}

/// Read team name from teammate marker.
pub fn detect_team(session_id: &str) -> Option<String> {
    let path = agent_state_dir(session_id).join("teammate");
    std::fs::read_to_string(&path).ok().map(|s| s.trim().to_string())
}

// ── Subagent switch (#768) ──────────────────────────────────────

/// The marker that switches ways off for one session's subagents and
/// teammates, named by the parent session's member id ([`member_key`]);
/// subagent hooks report the parent's session id. It lives under the
/// durable state root, outside the session directory that compaction and
/// `ways session reset` clear, so a long workflow keeps it.
fn subagents_off_marker(session_id: &str) -> PathBuf {
    subagent_switch_root().join(member_key(session_id))
}

/// The root of every session's subagent switch, one file per session,
/// named by its member id: `$XDG_STATE_HOME/agent-ways/subagent-switch`.
pub fn subagent_switch_root() -> PathBuf {
    crate::paths::state_root().join("subagent-switch")
}

/// Whether this session switched ways off for its subagents and teammates.
pub fn subagents_off(session_id: &str) -> bool {
    is_plain_session_id(session_id) && subagents_off_marker(session_id).exists()
}

/// Switch ways off (`false`) or back on (`true`) for one session's subagents
/// and teammates. Holds until switched back.
pub fn set_subagents(session_id: &str, on: bool) -> std::io::Result<()> {
    let marker = subagents_off_marker(session_id);
    if on {
        match std::fs::remove_file(&marker) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        ensure_parent(&marker);
        std::fs::write(&marker, "")
    }
}

/// Remove session switches untouched for longer than `max_age`. Only
/// `ways session subagents on` removes one otherwise, so a session that ended
/// switched off, a mistyped `--session`, and the old id a `/clear` leaves
/// behind would each keep a file forever. Run at SessionStart.
pub fn prune_subagent_switches(max_age: std::time::Duration) {
    let Ok(entries) = std::fs::read_dir(subagent_switch_root()) else { return };
    for entry in entries.flatten() {
        let stale = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > max_age);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Record a suppressed injection once per agent: a subagent's tool calls each
/// run the hooks, and one line says the whole agent ran without ways. Returns
/// whether this call is the first for the agent.
pub fn first_suppression_for(session_id: &str, agent: &str) -> bool {
    let marker = session_dir(session_id).join("suppressed").join(agent);
    ensure_parent(&marker);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&marker).is_ok()
}

/// Whether this call is the session's first to set the marker `name`, so a
/// line that would repeat on every hook is logged once per session.
pub fn first_mark(session_id: &str, name: &str) -> bool {
    let marker = session_dir(session_id).join("marks").join(name);
    ensure_parent(&marker);
    std::fs::OpenOptions::new().write(true).create_new(true).open(&marker).is_ok()
}

/// Check if a way's scope field matches the current scope.
pub fn scope_matches(scope_field: &str, current_scope: &str) -> bool {
    if scope_field.is_empty() {
        return current_scope == "agent";
    }
    scope_field.split(',').any(|s| s.trim() == current_scope)
}

// ── Metrics ─────────────────────────────────────────────────────

/// Append a tree disclosure metric.
pub fn append_metric(session_id: &str, metric: &serde_json::Value) {
    let path = session_dir(session_id).join("metrics.jsonl");
    ensure_parent(&path);
    if let Ok(line) = serde_json::to_string(metric) {
        append_jsonl_line(&path, &line);
    }
}

// ── Domain disable check ────────────────────────────────────────

/// Check if a domain is disabled.
/// config::global() — future migration: ctx.config.disabled_domains
pub fn domain_disabled(domain: &str) -> bool {
    crate::config::global().disabled_domains.iter().any(|d| d == domain)
}

/// Check if a specific way is disabled in the current project (ADR-131).
/// Project-scope only — sourced exclusively from `{project}/.agents/ways.yaml`.
/// Each toggle key is a pattern over way ids; the most specific match wins.
/// config::global() — future migration: ctx.config.disabled_ways
pub fn way_disabled(way_id: &str) -> bool {
    crate::config::global().way_disabled(way_id)
}


// ── Way file resolution ─────────────────────────────────────────

/// Resolve a way ID to its file path. Precedence: project > user > core (ADR-143).
/// Returns (path, is_project_local). User and core both report `false` (non-project),
/// but the user root is checked first so a user way shadows a same-named core way.
pub fn resolve_way_file(way_id: &str, project_dir: &str) -> Option<(PathBuf, bool)> {
    resolve_in_roots(way_id, project_dir, find_way_in_dir)
}

/// Resolve a way ID to its check file path. Precedence: project > user > core.
pub fn resolve_check_file(way_id: &str, project_dir: &str) -> Option<(PathBuf, bool)> {
    resolve_in_roots(way_id, project_dir, find_check_in_dir)
}

/// The first root, in `paths::ways_roots` order, whose `way_id` directory
/// `find` resolves; the flag says it was the project's own root.
fn resolve_in_roots(way_id: &str, project_dir: &str, find: fn(&Path) -> Option<PathBuf>) -> Option<(PathBuf, bool)> {
    let project_root = crate::paths::project_ways_dir(Path::new(project_dir));
    crate::paths::ways_roots(Some(Path::new(project_dir)))
        .into_iter()
        .find_map(|root| find(&root.join(way_id)).map(|f| (f, root == project_root)))
}

/// The way file in a way's directory: its first `.md` that opens with
/// frontmatter, whatever its name.
pub(crate) fn find_way_in_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let name = path.file_name()?.to_str()?;
        if name.contains(".check.") {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&path) {
            if crate::frontmatter::opens_with_fence(&content) {
                return Some(path);
            }
        }
    }
    None
}

fn find_check_in_dir(dir: &Path) -> Option<PathBuf> {
    if !dir.is_dir() {
        return None;
    }
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".check.md") {
            return Some(path);
        }
    }
    None
}

// ── Session enumeration (for list/reset) ────────────────────────

/// List all session IDs that have state directories.
pub fn list_sessions() -> Vec<String> {
    list_sessions_in(Path::new(&sessions_root()))
}

/// List session IDs under an explicit state root. Split out from
/// [`list_sessions`] so callers that already resolved a root enumerate and
/// test against *that* root — enumerating the real `~/.claude` while checking
/// liveness against an injected one is internally inconsistent, and silently
/// makes every injected root look empty.
pub fn list_sessions_in(root: &Path) -> Vec<String> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut sessions = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                if let Some(name) = entry.file_name().to_str() {
                    sessions.push(name.to_string());
                }
            }
        }
    }
    sessions.sort();
    sessions
}

/// List all way IDs that have fired in a session (from the ways/ subdirectory).
pub fn list_fired_ways(session_id: &str) -> Vec<String> {
    let ways_dir = session_dir(session_id).join("ways");
    collect_way_ids(&ways_dir, &ways_dir)
}

/// List all way IDs that have epoch stamps in a session.
pub fn list_way_epochs(session_id: &str, agent: &str) -> Vec<(String, u64)> {
    let epochs_dir = agent_state_dir_for(session_id, agent).join("way-epochs");
    let ids = collect_way_ids(&epochs_dir, &epochs_dir);
    ids.into_iter()
        .map(|id| {
            let epoch = read_u64_path(&epochs_dir.join(&id).join(".value"));
            (id, epoch)
        })
        .collect()
}

/// Recursively collect way IDs from a directory tree.
/// Way IDs are directories containing a .marker or .value sentinel file.
fn collect_way_ids(dir: &Path, base: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    if !dir.is_dir() {
        return ids;
    }
    // Check if this directory itself is a way (has .marker.* or old .marker or .value)
    let has_marker = dir.join(".marker").exists()
        || std::fs::read_dir(dir)
            .ok()
            .map(|entries| {
                entries.filter_map(|e| e.ok()).any(|e| {
                    e.file_name().to_string_lossy().starts_with(".marker.")
                })
            })
            .unwrap_or(false);
    if has_marker || dir.join(".value").exists() {
        if let Ok(rel) = dir.strip_prefix(base) {
            // A way id always uses `/`; on Windows `display()` would give `\`,
            // and the id would then miss its record and its frontmatter.
            let id = crate::util::path_to_id(rel);
            if !id.is_empty() {
                ids.push(id);
            }
        }
    }
    // Recurse into subdirectories
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                ids.extend(collect_way_ids(&path, base));
            }
        }
    }
    ids.sort();
    ids
}

// ── Helpers ─────────────────────────────────────────────────────

fn read_u64_path(path: &Path) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod token_position_tests {
    use super::*;

    #[test]
    fn plain_session_ids_stay_under_the_root() {
        for ok in ["sess-a", "abcdef12-0000-0000-0000-000000000000", "a.b", "_x"] {
            assert!(is_plain_session_id(ok), "{ok}");
        }
        for bad in ["", ".", "..", "../victim", "a/b", ".hidden", "a\\b", "x y"] {
            assert!(!is_plain_session_id(bad), "{bad}");
        }
    }

    /// An empty XDG_RUNTIME_DIR is unset: it once resolved to a root
    /// directly under `/`.
    #[test]
    fn empty_runtime_dir_is_unset() {
        assert_eq!(runtime_sessions_root(None), None);
        assert_eq!(runtime_sessions_root(Some(String::new())), None);
    }

    /// The `/tmp` fallback root is resolved and checked once per process,
    /// however many times a hook asks for it.
    #[cfg(unix)]
    #[test]
    fn the_fallback_root_is_computed_once() {
        use std::sync::atomic::Ordering;
        let first = cached_fallback_root();
        for _ in 0..200 {
            assert_eq!(cached_fallback_root(), first);
        }
        assert_eq!(FALLBACK_COMPUTED.load(Ordering::SeqCst), 1);
    }

    /// A cached root that a cleaner removed is made again, private; a
    /// symlink left in its place is refused.
    #[cfg(unix)]
    #[test]
    fn a_removed_root_is_made_private_again() {
        use std::os::unix::fs::PermissionsExt;
        let base = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-still-private-{}", std::process::id())));
        let root = base.join("root");
        let root_str = root.to_str().unwrap();
        still_private(root_str).unwrap();
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::remove_dir(&root).unwrap();
        still_private(root_str).unwrap();
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700, "a removed root is made again, private");
        std::fs::remove_dir(&root).unwrap();
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &root).unwrap();
        assert!(still_private(root_str).is_err(), "a symlink left in the root's place is refused");
    }

    /// The root sits in agent-ways' runtime folder and names no harness,
    /// with XDG_RUNTIME_DIR set and in each fallback.
    ///
    /// References:
    /// - ADR-519 item 4: the runtime folder and its fallbacks.
    #[test]
    fn the_sessions_root_is_agent_ways_own() {
        assert_eq!(runtime_sessions_root(Some("/run/user/1".into())).as_deref(), Some("/run/user/1/agent-ways/sessions"));
        #[cfg(not(windows))]
        assert_eq!(fallback_sessions_root("1000"), "/tmp/agent-ways-sessions-1000");
        #[cfg(windows)]
        assert_eq!(fallback_sessions_root("C:/Users/u/AppData/Local"), "C:/Users/u/AppData/Local/agent-ways/sessions");
    }

    /// The `/tmp` fallback root is made private, and a root another user
    /// could reach or redirect is refused.
    #[cfg(unix)]
    #[test]
    fn the_fallback_root_is_private_or_refused() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("ways-private-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let root = base.join("sessions");
        let root_str = root.to_str().unwrap();
        private_root(root_str).unwrap();
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        let open = private_root(root_str).unwrap_err();
        assert!(open.contains("XDG_RUNTIME_DIR"), "{open}");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(private_root(link.to_str().unwrap()).is_err(), "a symlinked root is refused");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn non_ascii_project_paths_find_their_transcript() {
        let root = std::env::temp_dir().join(format!("ways-tokpos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claude = claude_sessions::ClaudeDir::at(root.join(".claude"));
        let line = r#"{"type":"assistant","message":{"usage":{"input_tokens":1,"cache_read_input_tokens":41999,"cache_creation_input_tokens":0}}}"#;
        let synthetic = r#"{"type":"assistant","message":{"model":"<synthetic>","usage":{"input_tokens":0,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}"#;
        // Claude Code's names for these paths: `-srv----x` and `-srv----crab`.
        for (project, dir, sid) in [("/srv/项目 x", "-srv----x", "cjk"), ("/srv/🦀/crab", "-srv----crab", "crab")] {
            let d = root.join(".claude/projects").join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{sid}.jsonl")), format!("{line}\n{synthetic}\n")).unwrap();
            assert_eq!(token_position_in(&claude, None, project, sid, MAIN_AGENT), 42000, "{project}");
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// A subagent reads its position from its own transcript, in either
    /// layout Claude Code writes, and never from the parent's.
    #[test]
    fn subagents_read_their_own_transcript() {
        let root = std::env::temp_dir().join(format!("ways-tokpos-sub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let claude = claude_sessions::ClaudeDir::at(root.join(".claude"));
        let turn = |n: u64| {
            format!(r#"{{"type":"assistant","message":{{"usage":{{"input_tokens":{n},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#)
                + "\n"
        };
        let project = "/srv/p";
        let dir = root.join(".claude/projects/-srv-p");
        let subagents = dir.join("sess/subagents");
        std::fs::create_dir_all(subagents.join("workflows/wf_1")).unwrap();
        std::fs::write(dir.join("sess.jsonl"), turn(90_000)).unwrap();
        std::fs::write(subagents.join("agent-atask.jsonl"), turn(30_000)).unwrap();
        std::fs::write(subagents.join("workflows/wf_1/agent-awf.jsonl"), turn(20_000)).unwrap();

        assert_eq!(token_position_in(&claude, None, project, "sess", MAIN_AGENT), 90_000);
        assert_eq!(token_position_in(&claude, None, project, "sess", "atask"), 30_000);
        assert_eq!(token_position_in(&claude, None, project, "sess", "awf"), 20_000);
        // The parent's transcript named by the hook still leads to the subagent's.
        let parent = dir.join("sess.jsonl");
        assert_eq!(token_position_in(&claude, parent.to_str(), project, "sess", "atask"), 30_000);
        // No transcript of its own: zero, not the parent's position.
        assert_eq!(token_position_in(&claude, None, project, "sess", "agone"), 0);
        std::fs::remove_dir_all(&root).ok();
    }

    /// The main agent's state stays at the session root, where state written
    /// before per-agent keying lives; a subagent's goes under `agents/<id>`.
    #[test]
    fn main_keeps_the_legacy_state_root() {
        assert_eq!(agent_state_dir_for("s", MAIN_AGENT), session_dir("s"));
        assert_eq!(agent_state_dir_for("s", "a1"), session_dir("s").join("agents").join("a1"));
    }
}
