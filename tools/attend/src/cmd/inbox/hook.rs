// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A flushed Stop response or an accepted idle submission checkpoints
//! its batch. Missing acknowledgments and overflow stay pending. The
//! original messages remain readable in the inbox.
//!
//! References:
//! - ADR-420 item 5

use super::{mod_line, scan_pending, signals_base, MOD_CLOSE, MOD_DATA_NOTE, MOD_OPEN, SILENCE_FIRST};
use agent_settings::writer::{write_atomic, Lock};
use attend_presence::registry::{member_id, Registry};
use harness_api::{HookEventKind, Resolution, SessionRef};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Offers {
    last_turn: Option<String>,
    // Older builds tracked acknowledged Stop batches for one retry.
    // Retire them once on upgrade instead of replaying them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    attempts: BTreeMap<String, u8>,
    // Protect the last batch if interrupted between saving this file and
    // updating the shared seen-set. An offer is not a submitted turn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    offered: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    submitted: Vec<String>,
    // A wake that went out and is not known to have arrived. Written before
    // the wake, so neither a lost answer nor the end of this process leaves
    // it to be delivered a second time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unanswered: Option<Unanswered>,
    // Messages of a wake nobody can say arrived. They wait for the end of a
    // turn, which delivers them with a word that they may be a repeat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    unsure: Vec<String>,
}

/// The id a batch went out under, when, in Unix seconds, and its messages.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Unanswered {
    id: String,
    #[serde(default)]
    at: Option<u64>,
    batch: Vec<String>,
}

// Keep this conditional. The first Attend delivery can follow ordinary
// conversation in the terminal. See also plugins/attend/hooks/lib.ts.
const OPENER: &str = "\nIf this is your first turn, the message that woke you is likely the start of a conversation. A brief acknowledgment is useful. To reply, look up and call attend_reply on the agent-ways MCP server. The sender only sees replies sent through Attend.";

/// Said above a batch of which some messages went out before, in a wake that
/// got no answer and cannot be asked about.
const REPEAT: &str = "Some of these messages may have reached you before. Act on each one once.\n";

fn send(reason: Option<&str>) -> Result<bool> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{}", serde_json::to_string(&reason)?)?;
    stdout.flush()?;
    drop(stdout);
    let mut ack = String::new();
    io::stdin().lock().take(16).read_line(&mut ack)?;
    Ok(ack == "offered\n")
}

pub(crate) fn hook() -> Result<()> {
    let mut line = String::new();
    io::stdin().lock().take(128 * 1024).read_line(&mut line)?;
    let attend_hooks::Request { harness, event, budget } = serde_json::from_str(&line)?;
    if !std::path::Path::new(&event.cwd).is_absolute() {
        return Err("relative session directory".into());
    }
    if let Some(off) = crate::util::switched_off(Some(harness), std::path::Path::new(&event.cwd)) {
        off.warn();
        send(None)?;
        return Ok(());
    }
    let registry = Registry::user();
    let id = member_id(harness, &event.session_id)?;
    let sid = id.as_str();
    let path = attend_presence::cache::state_dir().join(format!("{sid}.offers"));
    let _lock = Lock::acquire(&path)?;
    if matches!(event.kind, HookEventKind::Stop { .. }) {
        crate::cmd::run::wake::release(sid);
    }
    let native = event.session_id.as_str();
    let fresh = registry.read(sid).is_none();
    let (record, generation) = match event.kind {
        HookEventKind::SessionStart { source } => {
            if matches!(source, harness_api::StartSource::Compact | harness_api::StartSource::Clear) {
                let _ = std::fs::remove_file(super::Preamble::path(sid));
            }
            // The first turn supersedes discovery's scheduler but still
            // belongs to that terminal. A resume can be in another one.
            let process = if !fresh && source == harness_api::StartSource::Startup {
                let lease = registry.lease(&id);
                lease.process.filter(|_| !lease.ended)
            } else {
                None
            };
            registry.register_in(harness, native, &event.cwd, process.as_deref()).map_err(|e| e.to_string())?
        }
        HookEventKind::Stop { .. } => {
            let (r, g, _) = registry.ensure(harness, native, &event.cwd, None).map_err(|e| e.to_string())?;
            (r, g)
        }
        _ => return Err("unexpected event".into()),
    };
    let session = record.session();
    let ident = attend_presence::session::identity_of(&Resolution::Bound(session.clone()), std::process::id());
    crate::verbs::session::registered(record, generation).map_err(|e| e.to_string())?;
    // An explicit listen off survives a resume and future turns.
    if fresh {
        crate::util::enroll_as(&ident, attend_presence::enrollment::Source::Listen, None)?;
    }
    if matches!(event.kind, HookEventKind::SessionStart { .. }) {
        if send(None)? && attend_presence::enrollment::is_enrolled(sid) {
            crate::cmd::run::wake::start(&session, generation)?;
        }
        return Ok(());
    }
    if !matches!(event.kind, HookEventKind::Stop { stop_hook_active: false })
        || budget == 0
        || !attend_presence::enrollment::is_enrolled(sid)
    {
        send(None)?;
        return Ok(());
    }
    deliver(&session, generation, budget, event.turn_id, None)
}

/// Starts a turn with a framed batch, sent under an id of attend's. `false`
/// means the harness holds none of it, and an error that nobody knows.
type Submit<'a> = &'a mut dyn FnMut(&str, &str) -> Result<bool>;

/// The timer and Stop share one per-member lock, scan, frame and checkpoint.
pub(crate) fn wake(session: &SessionRef, generation: u64, submit: Submit<'_>) -> Result<()> {
    let path = attend_presence::cache::state_dir().join(format!("{}.offers", session.member_id));
    let Some(_lock) = Lock::try_acquire(&path)? else { return Ok(()) };
    let lease = Registry::user().lease(&session.member_id);
    let sid = session.member_id.as_str();
    if lease.generation != generation
        || lease.ended
        || !attend_presence::enrollment::is_enrolled(sid)
        || attend_presence::enrollment::is_finished(sid)
    {
        return Ok(());
    }
    deliver(session, generation, 32 * 1024, None, Some(submit))
}

fn deliver(session: &SessionRef, generation: u64, budget: usize, turn: Option<String>, submit: Option<Submit<'_>>) -> Result<()> {
    let sid = session.member_id.as_str();
    let ident = attend_presence::session::identity_of(&Resolution::Bound(session.clone()), std::process::id());
    let path = attend_presence::cache::state_dir().join(format!("{sid}.offers"));
    let idle = submit.is_some();
    let mut offers: Offers = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Offers::default(),
        Err(e) => return Err(e.into()),
    };
    if turn.is_some() && turn == offers.last_turn {
        send(None)?;
        return Ok(());
    }

    let store = attend_state::StateStore::new(Some(sid.into()));
    let snapshot = store.load().unwrap_or_default();
    let base = signals_base();
    let rooms = crate::groups::Groups::new(&base, sid).receive_dirs(&ident.origin_path);
    let ids = attend_presence::enrollment::reading_ids(&ident);
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    let mut scan = scan_pending(
        &rooms,
        &snapshot.seen_signals,
        &ids,
        !snapshot.baselined,
        &attend_groups::tombstones::Marks::load(&base),
        sensor_trait::epoch_secs(),
    );
    // Ask what became of a wake that got no answer, before anything goes out
    // again. One that cannot be reached is asked again at the next look; at the
    // end of a turn, or where it says it does not know, the batch is in doubt.
    if let Some(sent) = offers.unanswered.clone() {
        let arrived = match crate::cmd::run::wake::arrived(session, &sent.id, sent.at) {
            Err(e) if idle => return Err(e),
            Err(_) => None,
            Ok(arrived) => arrived,
        };
        offers.unanswered = None;
        if arrived.is_none() {
            crate::cmd::run::wake::note(session, &format!("{} may be a repeat: it cannot be known whether the wake that carried it arrived", sent.id));
            offers.unsure.extend(sent.batch.iter().cloned());
        }
        if arrived == Some(true) {
            let batch: Vec<_> = scan.delivered.iter().filter(|d| sent.batch.contains(&d.id)).collect();
            super::Preamble::read(Some(session.harness), sid, std::path::Path::new(&session.origin)).record();
            remember_sender(sid, batch.iter().copied());
            let keys: Vec<_> = batch.iter().map(|d| d.key.clone()).collect();
            offers.submitted = sent.batch;
            write_atomic(&path, serde_json::to_vec(&offers)?)?;
            // A cold start still has to hold back what came before it.
            if snapshot.baselined && !keys.is_empty() && !store.baseline(keys) {
                return Err("could not save delivery checkpoint".into());
            }
        } else {
            write_atomic(&path, serde_json::to_vec(&offers)?)?;
        }
    }
    scan.delivered.retain(|d| {
        !offers.submitted.contains(&d.id) && !offers.offered.contains(&d.id) && !offers.attempts.contains_key(&d.id)
    });
    // A message in doubt waits for the end of a turn, unread.
    let mut waiting = std::collections::HashSet::new();
    if idle {
        scan.delivered.retain(|d| !offers.unsure.contains(&d.id) || !waiting.insert(d.key.clone()));
    } else {
        offers.unsure.retain(|id| scan.delivered.iter().any(|d| d.id == *id));
    }
    if idle && !scan.delivered.iter().any(|d| d.wakes) {
        return Ok(());
    }
    if scan.delivered.is_empty() {
        // Empty stops still settle a cold baseline and pre-upgrade offers.
        if send(None)? && (!snapshot.baselined || !scan.mark.is_empty()) && !store.baseline(scan.mark) {
            return Err("could not save delivery checkpoint".into());
        }
        return Ok(());
    }
    offers.attempts.clear();
    scan.delivered.sort_by_cached_key(|d| (d.mtime, agent_identity::signal_send_order(&d.id), d.id.clone()));
    // Reserve room for the wake before ambient context. Restore
    // chronological order for rendering and the implicit reply target.
    let mut candidates: Vec<_> = scan.delivered.iter().enumerate().collect();
    if idle {
        candidates.sort_by_key(|(_, d)| !d.wakes);
    }
    let mut pending: std::collections::HashSet<_> = scan.delivered.iter().map(|d| &d.key).collect();
    let cadence = super::Preamble::read(Some(session.harness), sid, std::path::Path::new(&session.origin));
    let (mut text, end) = if cadence.full {
        let name = super::defuse_fence(&super::one_line(&crate::util::display_name(&ident)));
        (
            format!("{SILENCE_FIRST}\n{MOD_DATA_NOTE}\nYou are {name} on Attend.\n{MOD_OPEN}\n"),
            format!("{MOD_CLOSE}\nTo answer a peer, use the attend_reply MCP tool with message and optional re (~handle). {} A terminal response does not reach the sender.", crate::describe::REPLY),
        )
    } else {
        (format!("{}\n{MOD_OPEN}\n", super::BRIEF), MOD_CLOSE.to_string())
    };
    if scan.delivered.iter().any(|d| offers.unsure.contains(&d.id)) {
        text.insert_str(text.len() - MOD_OPEN.len() - 1, REPEAT);
    }
    let mut remaining = budget.saturating_sub(text.len() + end.len());
    let mut selected = Vec::new();
    for (index, d) in candidates {
        // A new session can reuse its predecessor's display name. The
        // scheduler knows which IDs the author addressed, even when the
        // same @name appears in the two-minute conversation history.
        let label = if d.kind == Some(agent_identity::signal::Kind::System) {
            "[event] "
        } else if !d.wakes && matches!(d.room, attend_groups::Room::Open) {
            "[context only, no reply expected] "
        } else {
            ""
        };
        let line = format!("{label}{}\n", mod_line(d));
        if line.len() > remaining {
            continue;
        }
        remaining -= line.len();
        selected.push((index, line));
        pending.remove(&d.key);
    }
    selected.sort_unstable_by_key(|(index, _)| *index);
    for (_, line) in &selected {
        text.push_str(line);
    }
    text.push_str(&end);
    if idle && offers.submitted.is_empty() && offers.offered.is_empty() && offers.last_turn.is_none() && remaining >= OPENER.len() {
        text.push_str(OPENER);
    }
    let mut commit = None;
    let batch: Vec<String> = selected.iter().map(|(i, _)| scan.delivered[*i].id.clone()).collect();
    if let Some(submit) = submit {
        if !selected.iter().any(|(i, _)| scan.delivered[*i].wakes) {
            return Ok(());
        }
        // The newest message names its batch.
        let id = format!("attend:{}", batch.last().expect("a batch that wakes"));
        offers.unanswered = Some(Unanswered { id: id.clone(), at: Some(sensor_trait::epoch_secs()), batch: batch.clone() });
        write_atomic(&path, serde_json::to_vec(&offers)?)?;
        let taken = submit(&text, &id)?;
        if !taken {
            offers.unanswered = None;
            return Ok(write_atomic(&path, serde_json::to_vec(&offers)?)?);
        }
    } else {
        if !selected.is_empty() {
            commit = super::add_guidance(&mut text, selected.iter().map(|(i, _)| &scan.delivered[*i]),
                session.harness, session.native_id.as_str(), &session.origin, budget);
        }
        if !send((!selected.is_empty()).then_some(&text))? {
            return Ok(());
        }
    }
    let lease = Registry::user().lease(&session.member_id);
    if lease.generation != generation || lease.ended {
        return Ok(());
    }
    if !selected.is_empty() {
        if idle {
            offers.unanswered = None;
            offers.submitted = batch;
        } else {
            offers.last_turn = turn;
            offers.unsure.retain(|id| !batch.contains(id));
            offers.offered = batch;
        }
        write_atomic(&path, serde_json::to_vec(&offers)?)?;
        cadence.record();
    }
    scan.mark.retain(|k| !pending.contains(k) && !waiting.contains(k));
    if !store.baseline(scan.mark) {
        return Err("could not save delivery checkpoint".into());
    }
    if let Some(commit) = commit { commit(); }
    remember_sender(sid, selected.iter().map(|(i, _)| &scan.delivered[*i]));
    Ok(())
}

/// Keep who wrote the newest of `batch`, for a reply that names no parent.
fn remember_sender<'a>(sid: &str, batch: impl DoubleEndedIterator<Item = &'a super::Drained>) {
    #[cfg(feature = "sensor-peers")]
    if let Some(d) = batch.rev().find(|d| d.kind != Some(agent_identity::signal::Kind::System)) {
        let sender = d.typed_sender.as_ref();
        let said = sensor_peers::last_inbound::Said::of_sender(&d.room, sender, &d.source_cwd);
        sensor_peers::last_inbound::record_sender(sid, &d.id, &said, &d.sender_id, sender);
    }
    #[cfg(not(feature = "sensor-peers"))]
    let _ = (sid, batch);
}
