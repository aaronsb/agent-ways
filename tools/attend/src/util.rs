// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Shared helpers reused across the `cmd::*` subcommand modules.
//!
//! These were free functions in the top of `main.rs` before the
//! dispatcher split (issue #51). Addressing-layer concerns — the
//! signals base path, project-name encoding, own-session resolution,
//! and the `Groups` builder that joins the two — collect here so every
//! command module can import them from a single place instead of
//! reaching into `main`.

use crate::groups;

pub(crate) fn signals_base() -> std::path::PathBuf {
    attend_presence::cache::signals_dir()
}

/// Where keepwarm's per-session arm file and ledger live (ADR-182).
/// Attend-owned state: the CLI verbs are the only sanctioned readers.
#[cfg(feature = "sensor-keepwarm")]
pub(crate) fn keepwarm_dir() -> std::path::PathBuf {
    attend_presence::cache::dir().join("keepwarm")
}

/// Claude Code's per-project data dirs: those of the config directory this
/// process runs under (`CLAUDE_CONFIG_DIR`) and of `~/.claude` (#1469). A
/// project whose encoded-cwd subdir exists in one of them is one where
/// Claude Code keeps a session that may come back, so its message tray
/// lives, as it does while a registered session of any harness works there
/// ([`attend_presence::presence::kept_trays`]).
///
/// References:
/// - ADR-136: tray lifetime follows the project.
/// - ADR-420 item 4: a tray lives while any adapter has a live or offline
///   session in its project.
pub(crate) fn projects_dirs() -> Vec<std::path::PathBuf> {
    claude_sessions::sessions_dirs().iter().filter_map(|d| d.parent()).map(|root| claude_sessions::ClaudeDir::at(root).projects_dir()).collect()
}

/// Install the record reader and the terminal lifetime adapters used by
/// the CLI, MCP server and chat roster.
///
/// References:
/// - ADR-420 item 1: only a binary's composition root chooses adapters.
/// - ADR-420 item 4: the registry is the one record of every session.
pub(crate) fn install_adapters() {
    let mut adapters: Vec<Box<dyn harness_api::Lifecycle>> = vec![Box::new(harness_claude::ClaudeSessions::user())];
    for d in harness_api::DESCRIPTORS.iter().filter(|d| d.wakes_through_host()) {
        adapters.push(Box::new(attend_presence::process::TerminalSessions(d.harness)));
    }
    attend_presence::presence::install(adapters);
}

/// Register the Claude Code session this process runs in, or renew the
/// attachment that stands, so a session that runs any attend command is on
/// the roster under its own id and the origin its record gives. A session
/// of another harness registers through its own hooks; an id the registry
/// cannot hold is left as it is.
///
/// References:
/// - ADR-420 item 4: every adapter registers its session.
pub(crate) fn register_own() {
    let me = current_session();
    if me.harness == Some(harness_api::HarnessKind::ClaudeCode) && me.resolved() {
        let process = harness_claude::ClaudeSessions::user().process_of(&me.session_id);
        let _ = attend_presence::registry::Registry::user().ensure(harness_api::HarnessKind::ClaudeCode, &me.session_id, &me.origin_path, process.as_deref());
    }
}

/// The name of a project's signal tray, `attend_presence::key::attend_key`: the
/// project slug, so the project-liveness lookup that reaps trays reads the
/// project directory from it (ADR-136 Decision 3), and a hash of the full
/// path, so two projects with one slug never share a tray.
pub(crate) fn encode_project(path: &str) -> String {
    attend_presence::key::attend_key(path)
}

/// Delegate to the canonical identity derivation (issue #378). No
/// longer gated on the sensor-peers feature — a minimal attend build
/// used to degrade own-identity to `pid-<pid>`, which polluted
/// `_groups.yaml` member ids.
pub(crate) fn own_session_id() -> Option<String> {
    attend_presence::session::find_own_session_id(std::process::id())
}

/// The value in force of the option `name`, under `cwd`, for a session of
/// `harness`; a session of no known harness reads it as Claude Code does.
/// The resolver knows the option's former names, so no caller asks for one.
///
/// References:
/// - ADR-521 item 1: an option has one name for every agent, and a value
///   for one agent is in the settings file of its home.
pub(crate) fn option(harness: Option<harness_api::HarnessKind>, cwd: &std::path::Path, name: &str) -> Option<serde_yaml::Value> {
    resolved(harness, cwd, name)?.0
}

/// [`option`], with the layer that sets it; no layer for a default.
fn resolved(harness: Option<harness_api::HarnessKind>, cwd: &std::path::Path, name: &str) -> Option<(Option<serde_yaml::Value>, Option<agent_settings::Layer>)> {
    use ways_core::settings;
    let key = agent_settings::Registry::new(vec![&settings::SCHEMA]).lookup(name)?;
    let root = settings::project_root(cwd);
    let mut layers = settings::layers_for(harness.unwrap_or(ways_core::config::DEFAULT_HARNESS), root.as_deref().unwrap_or(cwd));
    let r = agent_settings::load::resolve(key.spec, &key.bound, &layers);
    Some((r.value, r.layer.map(|i| layers.swap_remove(i))))
}

/// Whether attend runs in the sessions of `harness` under `cwd`: the option
/// `attend.enabled`. With it off attend delivers nothing to a session, starts
/// no turn in it and marks nothing read.
///
/// References:
/// - ADR-521 item 3: attend has its own switch, and each of its hooks checks it.
pub(crate) fn enabled(harness: Option<harness_api::HarnessKind>, cwd: &std::path::Path) -> bool {
    switched_off(harness, cwd).is_none()
}

/// What switches attend off for a session.
pub(crate) struct Off {
    /// In one line: the option and its file, or what is wrong with the file.
    pub(crate) why: String,
    /// The line each load of a broken file prints: the file, the line, the
    /// error and what it closes. `None` where the option itself says false.
    ///
    /// References:
    /// - ADR-503, addendum: a file that does not parse fails closed, and each
    ///   hook that reads it says so in one line on stderr.
    pub(crate) diagnostic: Option<String>,
}

impl Off {
    pub(crate) fn warn(&self) {
        if let Some(line) = &self.diagnostic {
            eprintln!("{line}");
        }
    }
}

/// What switches attend off for the sessions of `harness` under `cwd`;
/// `None` where it is on.
pub(crate) fn switched_off(harness: Option<harness_api::HarnessKind>, cwd: &std::path::Path) -> Option<Off> {
    let (value, layer) = resolved(harness, cwd, ways_core::settings::ATTEND_SWITCH)?;
    if value.and_then(|v| v.as_bool()) != Some(false) {
        return None;
    }
    let layer = layer?;
    // Another section of the file, such as the switch of ways, may be broken
    // too: only a finding on attend's own says why attend is off.
    let own = |f: &agent_settings::Finding| {
        f.section.as_deref() == Some(ways_core::settings::ATTEND_SECTION)
            && (f.closed || f.key.as_deref().is_some_and(|k| k == "enabled" || k.ends_with(".enabled")))
    };
    let broken = layer.findings.iter().find(|f| f.fallback && (f.is_parse_failure() || own(f)));
    let file = layer.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    Some(match broken {
        Some(f) => Off { why: f.to_string(), diagnostic: Some(f.diagnostic("attend")) },
        None => Off { why: format!("{} is false in {file}", ways_core::settings::ATTEND_SWITCH), diagnostic: None },
    })
}

/// Unread status and the wake drain must agree on whether a cold cache
/// holds the batch. Only check this after finding a qualifying message.
pub(crate) fn held_for_cache(ident: &Session) -> bool {
    if !ident.resolved() {
        return true;
    }
    let cwd = std::path::Path::new(&ident.origin_path);
    let allow = option(ident.harness, cwd, "attend.wake_on_cold").and_then(|v| v.as_bool());
    allow != Some(true) && sensor_keepwarm::session_cache_lapsed(&ident.session_id, &ident.origin_path, sensor_trait::epoch_secs())
}

/// The identity of the session this process runs in, as one value.
pub(crate) type Session = attend_presence::session::SessionIdentity;

/// Resolve process `pid`: this binary's composition root, the one place
/// that chooses adapters. Claude Code's resolver is asked first, and a
/// session it finds is taken whole, with the fields only its record walk
/// knows (its process, whether the record gave the origin). Otherwise the
/// generic resolver binds a harness's tool shell through its descriptor and
/// attend's registry, and its answer maps to the identity tuple
/// ([`compose`]). A process in an identified harness whose session cannot
/// be bound gets a tuple that carries the reason ([`Session::refusal`]), so
/// nothing acts on it as the person at the machine.
///
/// References:
/// - ADR-420 item 1: only a binary's composition root chooses adapters.
/// - ADR-420 item 2, Discover: Claude Code first, then the descriptors.
pub(crate) fn resolve(pid: u32) -> Session {
    let found = harness_claude::ClaudeCode::user().find(pid);
    compose(found, pid, || harness_api::resolve_first(&[&attend_presence::registry::Registered::user()], pid))
}

/// The identity of `pid` from what the Claude Code walk found and, when it
/// found no session, the descriptor resolvers' answer (`registered`), held to
/// the harness whose process the walk stopped at
/// ([`harness_api::hold_to_nearest`]). With evidence of another harness, or a
/// Codex hook process's lack of a `CODEX_THREAD_ID`, the caller is unbound in
/// that harness, never the person.
///
/// A Claude Code process no record names, with no evidence of another harness,
/// is a session in its first moments: it writes its record soon after it
/// starts, and until then it is read as a process in no harness.
///
/// References:
/// - ADR-420 item 2, Discover: conflicting evidence selects no session.
pub(crate) fn compose(found: attend_presence::session::Walk<Session>, pid: u32, registered: impl FnOnce() -> harness_api::Resolution) -> Session {
    use attend_presence::session::Walk;
    use harness_api::{HarnessKind, Resolution};
    let nearest = match found {
        Walk::Session(session) => return session,
        Walk::Harness(h) => Some(h),
        Walk::Root => None,
    };
    let said = registered();
    let nearest = nearest.filter(|h| *h != HarnessKind::ClaudeCode || said != Resolution::NoHarness);
    attend_presence::session::identity_of(&harness_api::hold_to_nearest(nearest, said), pid)
}

/// This process's session, resolved now ([`resolve`]). Not the memoized
/// [`own_session`]: a library caller outlives one verb, and `/clear` can
/// give its session a new id between two calls. A verb resolves this once
/// at its start and hands the same value to every helper, so one call
/// never mixes two ids.
pub(crate) fn current_session() -> Session {
    resolve(std::process::id())
}

/// This process's session, resolved once for the process's lifetime, for a
/// one-shot command.
pub(crate) fn own_session() -> Session {
    static OWN: std::sync::OnceLock<Session> = std::sync::OnceLock::new();
    OWN.get_or_init(current_session).clone()
}

/// The channel membership view for session `me`.
pub(crate) fn groups_for(me: &Session) -> groups::Groups {
    groups::Groups::new(&signals_base(), &me.session_id)
}

/// The cwd this session is *about* — the session record's origin path
/// (issue #378), falling back to the process cwd only when no Claude
/// session owns this process. Every subcommand that means "my
/// project" (send identity, tray scan, status, registration) resolves
/// through here, so a stray shell `cd` can no longer put the session
/// on the bus as a different persona. A verb that already holds its
/// [`Session`] reads `origin_path` from it instead.
pub(crate) fn own_origin_cwd() -> String {
    current_session().origin_path
}

/// When session `ident` is not enrolled but its Claude Code process enrolled
/// under an earlier id (`/clear` gives the process a new one), move that
/// enrollment here with its seen-set and channels.
/// Returns whether `ident` is enrolled afterwards. The process key costs a
/// `ps` off Linux, so it is computed only when some enrollment was ever
/// recorded under a process key.
pub(crate) fn adopt_previous_enrollment(ident: &Session) -> bool {
    use attend_presence::enrollment;
    if enrollment::is_enrolled(&ident.session_id) {
        return true;
    }
    let previous = enrollment::any_indexed()
        .then(|| ident.claude_key())
        .flatten()
        .and_then(|key| enrollment::previous_id(&key, &ident.session_id));
    let Some(old) = previous else { return false };
    attend_membership::move_session(&attend_membership::Bus::here(), &old, &ident.session_id, &ident.origin_path);
    enrollment::is_enrolled(&ident.session_id)
}

/// Enroll session `ident` by `source`: `attend listen on`, or a channel
/// join. A session that was not listening before has its cold
/// start reopened (`StateStore::reopen_cold_start`), and its enrollment
/// record notes when it started listening. Whichever way it listens again,
/// the next conduit delivers what was addressed to its project since its
/// Claude Code process started and what `#open` and its channels carried
/// since it started listening, and holds back the older backlog
/// (`attend_state::cold_start`).
/// An enrollment this Claude Code process made under its id before
/// `/clear` counts as listening, and moves here first. Returns whether the
/// session was listening before. Only a resolved session enrolls: the
/// drain never runs for any other. `host` records what hosts delivery (the
/// attend mod); `None` keeps the host already recorded.
pub(crate) fn enroll_as(
    ident: &Session,
    source: attend_presence::enrollment::Source,
    host: Option<attend_presence::enrollment::Host>,
) -> std::io::Result<bool> {
    enroll_with(ident, |sid| attend_presence::enrollment::enroll(sid, source, host))
}

/// [`enroll_as`] by listening, unless the session was told to stop listening
/// in this process ([`attend_presence::enrollment::enroll_unless_off`]).
/// Returns whether it enrolled.
pub(crate) fn enroll_unless_off(ident: &Session, host: Option<attend_presence::enrollment::Host>) -> std::io::Result<bool> {
    let was = adopt_previous_enrollment(ident);
    let enrolled = attend_presence::enrollment::enroll_unless_off(&ident.session_id, host)?;
    if enrolled && !was {
        attend_state::StateStore::new(Some(ident.session_id.clone())).reopen_cold_start();
    }
    Ok(enrolled)
}

fn enroll_with(ident: &Session, write: impl FnOnce(&str) -> std::io::Result<()>) -> std::io::Result<bool> {
    let was = adopt_previous_enrollment(ident);
    write(&ident.session_id)?;
    if !was {
        attend_state::StateStore::new(Some(ident.session_id.clone())).reopen_cold_start();
    }
    Ok(was)
}

/// Record that this session enrolled by joining a channel (#720).
pub(crate) fn enroll_by_join(ident: &Session) {
    if ident.resolved() {
        enroll_as(ident, attend_presence::enrollment::Source::Join, None).ok();
    }
}

/// Before this session joins channel `name`: mark the channel's old
/// messages seen, as the cold start does for every room (ADR-136
/// Decision 2, ADR-172's cold-start rule), so joining a channel late does
/// not deliver its history. Messages younger than the fresh window stay
/// live. A channel the session is already in is left alone: what it has
/// not consumed there is still owed to it. Returns how many were marked;
/// only a resolved session keeps a seen-set, so any other marks nothing.
pub(crate) fn baseline_joined_room(ident: &Session, groups: &groups::Groups, name: &str) -> usize {
    if !ident.resolved() || groups.my_groups().iter().any(|(n, _)| n == name) {
        return 0;
    }
    let backlog = attend_state::cold_start::room_backlog(&groups.group_dir(name));
    let n = backlog.len();
    attend_state::StateStore::new(Some(ident.session_id.clone())).mark_seen(backlog);
    n
}

/// Before this session joins channel `name` in answer to an invitation:
/// the room's history is a briefing, so it stays deliverable, the newest
/// [`attend_state::cold_start::ADDRESSED_MAX`] of it, as addressed mail
/// is. A session that has not had its cold start yet has it now, over the
/// rooms it already receives, so the first scan after the join is warm and
/// does not baseline the briefing away. Returns the line the join prints.
pub(crate) fn brief_invited_room(ident: &Session, groups: &groups::Groups, name: &str) -> String {
    if !ident.resolved() || groups.my_groups().iter().any(|(n, _)| n == name) {
        return String::new();
    }
    let store = attend_state::StateStore::new(Some(ident.session_id.clone()));
    let snapshot = store.load();
    let mut note = None;
    if !snapshot.as_ref().is_some_and(|s| s.baselined) {
        let seen = snapshot.map(|s| s.seen_signals).unwrap_or_default();
        let ids = attend_presence::enrollment::reading_ids(ident);
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let marks = attend_groups::tombstones::Marks::load(&signals_base());
        let scan = crate::cmd::inbox::scan_pending(&groups.receive_dirs(&ident.origin_path), &seen, &ids, true, &marks, sensor_trait::epoch_secs());
        let owed: std::collections::HashSet<String> = scan.delivered.iter().map(|d| d.key.clone()).collect();
        store.baseline(scan.mark.into_iter().filter(|k| !owed.contains(k)));
        note = scan.note;
    }
    let dir = groups.group_dir(name);
    let split = attend_state::cold_start::split_room(&dir, attend_state::cold_start::ADDRESSED_MAX);
    let held_n = split.held.len();
    store.mark_seen(split.held);
    let mut line = format!(" (invited: {} earlier message(s) to read", split.kept);
    if held_n > 0 {
        line += &format!(", {held_n} older not shown");
    }
    line += ")";
    if let Some(n) = note {
        line += &format!("; {n}");
    }
    line
}

/// What a join prints after its line for the backlog it did not hand over.
pub(crate) fn backlog_note(n: usize) -> String {
    attend_state::cold_start::held_back_note(n).map(|note| format!(" ({note})")).unwrap_or_default()
}

/// The line an enrollment prints so session `me` learns the name peers see
/// it by: `you are <name>`, on its own line, in the Bash output the model
/// reads. `None` for an unresolved session, which peers do not see by name.
pub(crate) fn you_are_line(me: &Session) -> Option<String> {
    you_are(me).map(|name| format!("you are {name}"))
}

/// The name peers see session `me` by, or `None` for an unresolved session.
pub(crate) fn you_are(me: &Session) -> Option<String> {
    me.resolved().then(|| display_name(me))
}

/// The rendered display name: the origin path's nickname, bare for the
/// first live session at that origin, with the instance suffix for one
/// that joined it, and with a short session id for one with no registry
/// row. The name peers see this session by; enrollment, the startup banner
/// and the first drain print it, and `attend peer status` names each run's
/// owner by it.
///
/// References:
/// - ADR-129, amendment of 2026-11-24: the first live session is bare.
pub(crate) fn display_name(ident: &Session) -> String {
    let nickname = agent_identity::Identity::for_cwd(&ident.origin_path, agent_theme::ColorDepth::detect()).nickname;
    let instance = attend_instances::Registry::new()
        .lookup(&ident.origin_path, &ident.session_id);
    attend_instances::session_name(nickname, &ident.session_id, instance.as_deref(), &[])
}

/// After this session's channels changed: a session in no channel any more
/// withdraws the enrollment a join or an add gave it
/// ([`attend_membership::release`]). One that also turned listening on
/// stays enrolled through that.
pub(crate) fn settle_channel_enrollment(ident: &Session) {
    if ident.resolved() {
        attend_membership::release(&attend_membership::Bus::here(), &ident.session_id);
    }
}

pub(crate) fn count_signals(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("signal"))
                .count()
        })
        .unwrap_or(0)
}

pub(crate) fn get_groups() -> groups::Groups {
    let session_id = own_session_id().unwrap_or_else(|| format!("pid-{}", std::process::id()));
    groups::Groups::new(&signals_base(), &session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use attend_presence::session::Walk;
    use harness_api::{HarnessKind, MemberId, NativeId, Resolution, SessionRef};

    fn bound(h: HarnessKind) -> Resolution {
        let native_id = NativeId::new("thread-1").unwrap();
        Resolution::Bound(SessionRef { harness: h, member_id: MemberId::derive(h, &native_id), native_id, origin: "/w".into() })
    }

    /// A walk that stopped at a Codex process makes the caller Codex's:
    /// with no variable, as in a hook, it is unbound, never the person; a
    /// registered thread binds; an unregistered one stays unbound. With no
    /// harness seen, the resolvers' answer stands.
    #[test]
    fn a_walk_stopped_at_codex_leaves_the_caller_codexs() {
        let under = |answer: Resolution| compose(Walk::Harness(HarnessKind::Codex), 1, move || answer);
        let hook = under(Resolution::NoHarness);
        assert_eq!((hook.session_resolved, hook.harness), (false, Some(HarnessKind::Codex)));
        assert!(hook.refusal().is_some_and(|r| r.contains("CODEX_THREAD_ID")), "{hook:?}");
        assert!(under(bound(HarnessKind::Codex)).session_resolved);
        let unbound = under(Resolution::Unbound { harness: HarnessKind::Codex, reason: "not registered".into() });
        assert_eq!(unbound.refusal(), Some("not registered"));
        let person = compose(Walk::Root, 1, || Resolution::NoHarness);
        assert_eq!((person.harness, person.refusal()), (None, None), "a person's shell");
        assert!(compose(Walk::Root, 1, || bound(HarnessKind::Codex)).session_resolved, "a sandbox that hides its host");
    }

    /// A Claude Code process no record names never acts as the Codex session
    /// whose variable it inherited, registered or not. With no such variable
    /// it is a session whose record is still to come, read as before.
    #[test]
    fn a_walk_stopped_at_claude_code_never_binds_a_codex_thread() {
        let under = |answer: Resolution| compose(Walk::Harness(HarnessKind::ClaudeCode), 1, move || answer);
        for said in [bound(HarnessKind::Codex), Resolution::Unbound { harness: HarnessKind::Codex, reason: "not registered".into() }] {
            let me = under(said);
            assert_eq!((me.session_resolved, me.harness), (false, Some(HarnessKind::ClaudeCode)));
            assert!(me.refusal().is_some_and(|r| r.contains("names a codex session")), "{me:?}");
        }
        let early = under(Resolution::NoHarness);
        assert_eq!((early.harness, early.refusal()), (None, None));
    }
}
