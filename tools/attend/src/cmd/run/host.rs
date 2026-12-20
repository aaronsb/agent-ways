// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend sensor host --session <id> --cwd <dir> [--moved-from <old id>]
//! [--parent <pid>]`: one session's sensors, run for as long as the attend
//! mod keeps it.
//!
//! The host polls the sensors the files declare for the session's
//! directory through the tick loop: scheduling,
//! intervals and decay, the event lane's salience, refractory and governor,
//! the checkpoint, the stamp sweep and the re-exec on a changed binary or
//! sensor file. What the governor lets through becomes a system signal in
//! the session's project tray, addressed to the session, and each write
//! prints one line on stdout, `signal <id>`, which the mod takes as a cue
//! to poll at once. Logs go to stderr.
//!
//! For a scheduled adapter, the same loop cues its wake check instead of
//! writing to a mod. Otherwise the mod's drain delivers what it writes, and
//! the mod spawns a new host after a
//! `/clear`, and it does not run the keepwarm sensor. The
//! peers sensor reports presence alone. With `--moved-from` the stores and
//! the session memory of the id the session had before `/clear` carry
//! over, so a trigger kept for the session that fired under the old id
//! stays spent.
//!
//! The host holds the session's instance slot, which sets the name peers
//! see it by (bare, or with a suffix when it joined another live session
//! in its directory), and refreshes it every minute. With `--moved-from` the
//! old id's slot moves to the new id before the host registers, so the
//! name stays the same across `/clear`.
//!
//! TERM, HUP or INT ends the host at its next look, within a second: it
//! returns, and the sensors it drops end their MCP servers. A host killed
//! with SIGKILL ends nothing, so a starting host first ends the servers a
//! killed process left running for its project.
//!
//! References:
//! - ADR-416 items 2 to 5: the host, its stdout, the store as transport,
//!   the system sender and what the host runs.
//! - ADR-416 item 8: stores keyed by session, carried by a session's move.
//! - ADR-129: the instance slot and its suffix.

use std::collections::BinaryHeap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::governor::{DisclosureGovernor, ScheduledSensor};
use super::sink::{Delivery, Disclosure, Sink};
use super::tick::{self, build_engagement, TickState};
use crate::cli::HostArgs;
use crate::sensors::{self, writer::Writer, Focus};
use crate::{config, emit, state};

const RELOAD_CHECK_INTERVAL: Duration = Duration::from_secs(10);

/// The longest the loop sleeps between looks at its parent, so a sensor
/// polled once a week does not hold it asleep for a week.
const WAKE_INTERVAL: Duration = Duration::from_secs(1);

/// Set by TERM, HUP or INT: the host ends at its next look.
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// Take TERM, HUP and INT as a request to end, so the host returns and
/// drops its sensors, which ends their servers, instead of dying with
/// them running.
fn end_on_signals() {
    #[cfg(unix)]
    for sig in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        // SAFETY: the handler only stores to an atomic, which is
        // async-signal-safe; it is set before any thread starts.
        unsafe {
            libc::signal(sig, on_stop as *const () as libc::sighandler_t);
        }
    }
}

/// The host's sink: each line a system signal, and a cue on stdout. An
/// event-lane batch under the cut ([`crate::sensors::writer::EVENT_CUT`]) is
/// logged and not written.
struct Signals {
    writer: Writer,
    cue: bool,
    /// A cue met a closed stdout: the mod stopped reading, and the host
    /// exits once the tick that wrote it has checkpointed.
    closed: bool,
}

impl Sink for Signals {
    fn deliver(&mut self, batch: &[Disclosure]) -> Vec<Vec<Delivery>> {
        let mut out = std::io::stdout().lock();
        let verdicts = batch
            .iter()
            .map(|d| {
                let lane = if d.message_lane { sensor_spec::Lane::Message } else { sensor_spec::Lane::Event };
                if crate::sensors::writer::below_cut(lane, d.magnitude) {
                    for (line, _) in &d.lines {
                        emit::log(&format!("{}: under the event lane's cut ({:.1} of {:.1}), not written: {line}", d.sensor, d.magnitude, crate::sensors::writer::EVENT_CUT));
                    }
                    return vec![Delivery::Cut; d.lines.len()];
                }
                d.lines
                    .iter()
                    .map(|(line, lapse)| match self.writer.write(&d.sensor, lane, *lapse, line) {
                        Ok(id) => {
                            self.cue = true;
                            emit::log(&format!("{}: wrote {id}: {line}", d.sensor));
                            if let Err(e) = writeln!(out, "signal {id}") {
                                self.closed |= e.kind() == std::io::ErrorKind::BrokenPipe;
                            }
                            Delivery::Written
                        }
                        Err(why) => {
                            emit::log(&format!("{}: not written: {why}", d.sensor));
                            Delivery::Failed
                        }
                    })
                    .collect()
            })
            .collect();
        out.flush().ok();
        verdicts
    }
}

pub(crate) fn cmd_host(a: &HostArgs) {
    // The parent is read first, so a parent that leaves during startup is
    // still seen to leave. One that left before this line, between the
    // spawn and attend's main, is seen only through --parent: the host was
    // adopted already, and its parent reads as the adopter's.
    let parent = parent_id();
    if is_gone(a.parent) {
        emit::log("the process that started the sensor host is gone; it exits");
        return;
    }
    // attend's main restores SIGPIPE's default (agent_fmt::
    // exit_quietly_on_closed_pipe), under which a cue written to a closed
    // pipe kills the host before the tick that wrote it checkpoints. The
    // host ignores it again, so the write returns BrokenPipe to handle. A
    // child the host runs, and the host re-executed, get the default back.
    #[cfg(unix)]
    // SAFETY: setting a signal disposition before any thread starts.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    end_on_signals();
    std::env::remove_var("ATTEND_RELOADED_FROM");
    let refuse = |why: String| -> ! { crate::cmd::refuse_usage(&format!("attend sensor host: {why}"), &why, false) };
    if !std::path::Path::new(&a.cwd).is_dir() {
        refuse(format!("{} is not a directory", a.cwd));
    }
    let writer = Writer::new(&a.session, &a.cwd).unwrap_or_else(|why| refuse(why));
    let session = writer.session().to_string();
    let mut focus = Focus::default_focus();
    focus.working_dir = writer.cwd().to_string();
    emit::log(&format!("sensor host for session {session} in {}", focus.working_dir));

    let moved_from = a.moved_from.as_deref().filter(|old| !old.is_empty() && *old != session);
    if let Some(old) = moved_from {
        let moved = sensors::hosted::move_stores(old, &session);
        emit::log(&format!("moved {moved} sensor store(s) from {old}"));
    }
    let mut scheduled = match a.generation {
        Some(generation) => match super::wake::Driver::open(&session, generation, &focus.working_dir) {
            Some(driver) => Some(driver),
            None => return,
        },
        None => None,
    };
    let mut attachment = if scheduled.is_none() { attach(&session, &focus.working_dir, moved_from) } else { None };
    let registry = attend_instances::Registry::new();
    let mut instance_held = register(&registry, &focus.working_dir, &session, moved_from);

    let swept = sensors::sweep_mcp_servers(&focus.working_dir);
    if swept > 0 {
        emit::log(&format!("ended {swept} MCP server(s) a killed process left running"));
    }

    let cfg = config::Config::load(&focus.working_dir);
    // The session's Claude Code: --parent when the mod passed it, else the
    // Claude Code above the host. The processes sensor reports only the
    // builds that run under it. A host whose parent is gone has been
    // adopted, so its own parent would be init, which every build runs
    // under, and is not used.
    let root = if scheduled.is_some() { Some(std::process::id()) } else {
        a.parent.or_else(|| attend_presence::process::claude_ancestor(std::process::id()))
    };
    if root.is_none() {
        emit::log("no Claude Code found above the host; the processes sensor reports every build the user runs");
    }
    let (mut slots, names) = sensors::register_host_sensors(&cfg, &focus, &session, root);
    let curve = build_engagement(&cfg);
    for slot in &mut slots {
        slot.engagement = sensor_trait::EngagementState::new(curve.clone());
    }
    let state_store = state::StateStore::new(Some(session.clone()));
    if let Some(snapshot) = restored(&state_store, moved_from) {
        for slot in &mut slots {
            let saved = tick::restored_state(slot.name(), slot.crate_id.as_deref(), &snapshot);
            if !saved.is_empty() {
                slot.import_state(&saved);
            }
        }
    }
    emit::log(&format!("running {} sensor(s): {}", slots.len(), names.join(", ")));

    let live = super::stamps::live_sessions();
    let swept = super::stamps::sweep_stale(
        &attend_presence::cache::state_dir(),
        |key| super::stamps::is_live(key, &live),
        std::time::SystemTime::now(),
        super::stamps::STAMP_MAX_AGE,
        super::stamps::SWEEP_MAX_CANDIDATES,
    );
    if swept > 0 {
        emit::log(&format!("removed {swept} stamp file(s) of sessions gone for over a week"));
    }

    let mut governor = DisclosureGovernor::new(cfg.governor.base_cooldown, cfg.governor.max_per_window, cfg.governor.rate_window);
    let mut msg_governor = DisclosureGovernor::new_permissive(Duration::from_secs(3), 30, Duration::from_secs(60));
    let mut queue: BinaryHeap<ScheduledSensor> = slots.iter().enumerate().map(|(index, s)| ScheduledSensor { fire_at: s.next_fire, index }).collect();
    let mut last_checkpoint = Instant::now();
    let mut last_instance_touch = Instant::now();
    let mut last_cleanup: Option<Instant> = None;
    let mut sink = Signals { writer, closed: false, cue: false };

    let self_exe = std::env::current_exe().ok();
    let mut exe_mtime = self_exe.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok());
    let exe_hash = tick::initial_self_hash(self_exe.as_deref());
    let sensor_files = sensors::files_stamp(&focus.working_dir);
    let mut last_reload_check = Instant::now();

    loop {
        if scheduled.is_none() && (parent_id() != parent || is_gone(a.parent)) {
            emit::log("the process that started the sensor host is gone; it exits");
            return;
        }
        if STOP.load(Ordering::Relaxed) {
            emit::log("asked to end by a signal; the sensor host exits");
            return;
        }
        if last_reload_check.elapsed() >= RELOAD_CHECK_INTERVAL {
            let why = match () {
                _ if tick::binary_changed(self_exe.as_deref(), &mut exe_mtime, exe_hash) => Some("binary changed"),
                _ if sensors::files_stamp(&focus.working_dir) != sensor_files => Some("sensor files changed"),
                _ => None,
            };
            if let Some(why) = why {
                reexec(&slots, &state_store, why);
            }
            last_reload_check = Instant::now();
        }
        let now = Instant::now();
        let next = queue.peek().map_or(now + WAKE_INTERVAL, |s| s.fire_at).min(now + WAKE_INTERVAL);
        if next > now {
            std::thread::sleep(next - now);
        }
        // A signal that came during the sleep ends the host before it polls
        // again, so it writes nothing more for a session that moved on.
        if STOP.load(Ordering::Relaxed) {
            emit::log("asked to end by a signal; the sensor host exits");
            return;
        }
        tick::tick_iteration(&mut TickState {
            slots: &mut slots,
            queue: &mut queue,
            governor: &mut governor,
            msg_governor: &mut msg_governor,
            last_checkpoint: &mut last_checkpoint,
            last_instance_touch: &mut last_instance_touch,
            last_cleanup: &mut last_cleanup,
            state_store: &state_store,
            instance_registry: &registry,
            instance_held: &mut instance_held,
            attachment: &mut attachment,
            focus: &focus,
            heartbeat_id: &session,
            cfg: &cfg,
            sink: &mut sink,
        });
        if sink.closed {
            emit::log("stdout is closed, so no one reads the cues; the sensor host exits");
            return;
        }
        if let Some(driver) = &mut scheduled {
            if !driver.tick(std::mem::take(&mut sink.cue)) {
                return;
            }
        }
    }
}

/// The parent process's id. A change means the process that started the
/// host, the attend mod's Claude Code, is gone and the host was adopted.
/// A re-exec keeps the parent.
fn parent_id() -> u32 {
    #[cfg(unix)]
    return std::os::unix::process::parent_id();
    #[cfg(not(unix))]
    return attend_presence::process::parent_pid(std::process::id()).unwrap_or(0);
}

/// Whether the process `--parent` names has exited. Without the flag the
/// parent's id alone answers.
fn is_gone(parent: Option<u32>) -> bool {
    parent.is_some_and(|pid| !attend_presence::process::is_running(pid))
}

/// Register session `session` in attend's registry as a new attachment of
/// its Claude Code session, end the attachment of the id it had before
/// `/clear`, which moved on, and register the other Claude Code sessions
/// already running, so the roster holds them after an upgrade. Returns the
/// generation the host renews every minute ([`renew`]); `None` when the
/// registry cannot hold the id.
///
/// References:
/// - ADR-420 item 2, Lifecycle: a registration takes a generation, and a
///   renewal from an older one renews nothing.
/// - ADR-420 item 4: reconciliation on sensor-host start.
fn attach(session: &str, cwd: &str, moved_from: Option<&str>) -> Option<u64> {
    use attend_presence::registry::Registry;
    use harness_api::HarnessKind;
    if let Some(old) = moved_from {
        let _ = Registry::user().end(HarnessKind::ClaudeCode, old, None);
    }
    let process = harness_claude::ClaudeSessions::user().process_of(session);
    let attached = Registry::user().register_in(HarnessKind::ClaudeCode, session, cwd, process.as_deref());
    attend_presence::presence::reconcile();
    match attached {
        Ok((_, generation)) => {
            emit::log(&format!("registered as attachment {generation}"));
            Some(generation)
        }
        Err(e) => {
            emit::log(&format!("not registered with attend ({e})"));
            None
        }
    }
}

/// Renew this host's attachment, so its session stays live while it
/// idles. A later attachment owns the session once it registers, and this
/// host renews nothing more; an attachment something ended is registered
/// again, since the host's session still runs.
pub(super) fn renew(session: &str, cwd: &str, attachment: &mut Option<u64>) {
    use attend_presence::registry::{Registry, Renew};
    use harness_api::HarnessKind;
    let Some(generation) = *attachment else { return };
    match Registry::user().renew(HarnessKind::ClaudeCode, session, generation) {
        Ok(Renew::Renewed) | Err(_) => {}
        Ok(Renew::Superseded { current }) => {
            emit::log(&format!("attachment {current} registered since; this host renews no more"));
            *attachment = None;
        }
        Ok(Renew::Ended) => {
            let process = harness_claude::ClaudeSessions::user().process_of(session);
            *attachment = Registry::user().register_in(HarnessKind::ClaudeCode, session, cwd, process.as_deref()).ok().map(|(_, g)| g);
        }
    }
}

/// Take or keep session `session`'s instance slot in `cwd`: the bare name
/// (`Chaucer`) for the first live session there, a suffix (`Chaucer-alpha`)
/// for one that joins it. After `/clear` the slot of the id the session had
/// before moves to the new id first, so the name does not change;
/// registering first would allocate the new id a slot of its own.
/// The tick loop refreshes it every minute ([`attend_instances::Registry::keep`])
/// with the name returned here, so a row another writer dropped comes back
/// under that name, and an alias row is left alone. Returns the name held.
fn register(registry: &attend_instances::Registry, cwd: &str, session: &str, moved_from: Option<&str>) -> Option<String> {
    if let Some(old) = moved_from {
        if let Err(e) = registry.rename(cwd, old, session) {
            emit::log(&format!("instance slot of {old} not moved ({e})"));
        }
    }
    match registry.register(cwd, session) {
        Ok(instance) => {
            emit::log(if instance == attend_instances::BARE { "instance: bare".to_string() } else { format!("instance: {instance}") }.as_str());
            Some(instance)
        }
        Err(e) => {
            emit::log(&format!("instance registry unavailable ({e}); the session's name has no suffix"));
            None
        }
    }
}

/// The session's checkpoint, with the session memory of the id it had
/// before `/clear` for each sensor that has none under the new id. The
/// mod's move of the old checkpoint may come before or after the host
/// starts, so the old one is read whichever way it went.
fn restored(store: &state::StateStore, moved_from: Option<&str>) -> Option<state::StateSnapshot> {
    let mut snapshot = store.restore();
    let old = moved_from.and_then(|old| state::StateStore::new(Some(old.to_string())).load());
    if let Some(old) = old.filter(|o| !o.sensor_memory.is_empty()) {
        let into = snapshot.get_or_insert_with(state::StateSnapshot::default);
        for (name, memo) in old.sensor_memory {
            into.sensor_memory.entry(name).or_insert(memo);
        }
    }
    snapshot
}

/// Checkpoint and re-execute in place because `why`, keeping the pid and
/// the pipes, so the mod reading this process does not notice. Returns
/// only when the exec failed, which is logged.
fn reexec(slots: &[sensors::SensorSlot], store: &state::StateStore, why: &str) {
    emit::log(&format!("{why}; checkpointing and re-executing"));
    store.checkpoint(&tick::collect_snapshot(slots));
    std::io::stdout().flush().ok();
    tick::reexec("ATTEND_RELOADED_FROM", &format!("v{} ({})", env!("CARGO_PKG_VERSION"), env!("ATTEND_COMMIT")));
}
