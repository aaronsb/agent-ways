// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The hook transport reaches offered at most. A later turn can retry a
//! signal once. A repeated Stop of the same turn never spends that retry.
//! The original inbox remains readable after both attempts.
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
    attempts: BTreeMap<String, u8>,
    // Keep only the last accepted batch. The shared seen-set holds history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    submitted: Vec<String>,
}

const ATTEMPTS: u8 = 2;

// Keep this conditional. The first Attend delivery can follow ordinary
// conversation in the terminal. See also plugins/attend/hooks/lib.ts.
const OPENER: &str = "\nIf this is your first turn, the message that woke you is likely the start of a conversation. A brief acknowledgment is useful. To reply, look up and call attend_reply on the agent-ways MCP server. The sender only sees replies sent through Attend.";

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
    let registry = Registry::user();
    let id = member_id(harness, &event.session_id)?;
    let sid = id.as_str();
    let path = attend_presence::cache::state_dir().join(format!("{sid}.offers"));
    let _lock = Lock::acquire(&path)?;
    let native = event.session_id.as_str();
    let fresh = registry.read(sid).is_none();
    let (record, generation) = match event.kind {
        HookEventKind::SessionStart { source } => {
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

type Submit<'a> = &'a mut dyn FnMut(&str) -> Result<bool>;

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
    scan.delivered.retain(|d| !offers.submitted.contains(&d.id));
    if idle {
        // A Stop offer alone cannot wake the user for a second delivery.
        // The retry belongs to a subsequent ordinary turn.
        let retries: std::collections::HashSet<_> =
            scan.delivered.iter().filter(|d| offers.attempts.contains_key(&d.id)).map(|d| d.key.clone()).collect();
        scan.mark.retain(|key| !retries.contains(key));
        scan.delivered.retain(|d| !retries.contains(&d.key));
        if !scan.delivered.iter().any(|d| d.wakes) {
            return Ok(());
        }
    }
    scan.delivered.sort_by_cached_key(|d| (d.mtime, agent_identity::signal_send_order(&d.id), d.id.clone()));
    // Hold back every pending key, including overflow, until it has used
    // its two offers. Retain the scanner's own backlog and self marks.
    let live: std::collections::HashSet<_> = scan.delivered.iter().map(|d| &d.id).collect();
    if !idle {
        offers.attempts.retain(|id, _| live.contains(id));
    }
    // Reserve space for new signals before retries. Keep the chronological
    // index so a retry cannot become the default reply target by going last.
    let mut candidates: Vec<_> = scan.delivered.iter().enumerate().collect();
    candidates.sort_by_key(|(_, d)| if idle { !d.wakes } else { offers.attempts.contains_key(&d.id) });
    let mut pending: std::collections::HashSet<_> = scan.delivered.iter().map(|d| &d.key).collect();
    let name = super::defuse_fence(&super::one_line(&crate::util::display_name(&ident)));
    let mut text = format!("{SILENCE_FIRST}\n{MOD_DATA_NOTE}\nYou are {name} on Attend. Ignore duplicate signal IDs.\n{MOD_OPEN}\n");
    // Keep the actual reply route visible even with cached MCP tool metadata.
    let end = format!(
        "{MOD_CLOSE}\nTo answer a peer, use the attend_reply MCP tool with message and optional re (the signal ID or ~handle). {} A terminal response does not reach the sender.",
        crate::describe::REPLY
    );
    let mut remaining = budget.saturating_sub(text.len() + end.len());
    let mut selected = Vec::new();
    for (index, d) in candidates {
        let tries = offers.attempts.get(&d.id).copied().unwrap_or(0);
        if tries >= ATTEMPTS {
            pending.remove(&d.key);
            continue;
        }
        // A new session can reuse its predecessor's display name. The
        // scheduler knows which IDs the author addressed, even when the
        // same @name appears in the two-minute conversation history.
        let label = if !d.wakes && matches!(d.room, attend_groups::Room::Open) {
            "[context only, no reply expected] "
        } else {
            ""
        };
        let line = format!("{label}{} [{}]\n", mod_line(d), super::defuse_fence(&super::one_line(&d.id)));
        if line.len() > remaining {
            continue;
        }
        remaining -= line.len();
        selected.push((index, line));
        if !idle {
            offers.attempts.insert(d.id.clone(), tries + 1);
        }
        if idle || tries + 1 >= ATTEMPTS {
            pending.remove(&d.key);
        }
    }
    selected.sort_unstable_by_key(|(index, _)| *index);
    for (_, line) in &selected {
        text.push_str(line);
    }
    text.push_str(&end);
    if idle && offers.submitted.is_empty() && offers.last_turn.is_none() && remaining >= OPENER.len() {
        text.push_str(OPENER);
    }
    if let Some(submit) = submit {
        if !selected.iter().any(|(i, _)| scan.delivered[*i].wakes) || !submit(&text)? {
            return Ok(());
        }
        offers.submitted = selected.iter().map(|(i, _)| scan.delivered[*i].id.clone()).collect();
    } else if !send((!selected.is_empty()).then_some(&text))? {
        return Ok(());
    }
    let lease = Registry::user().lease(&session.member_id);
    if lease.generation != generation || lease.ended {
        return Ok(());
    }
    if !idle && !selected.is_empty() {
        offers.last_turn = turn;
    }
    if !selected.is_empty() || path.exists() {
        write_atomic(&path, serde_json::to_vec(&offers)?)?;
    }
    scan.mark.retain(|k| !pending.contains(k));
    if !store.baseline(scan.mark) {
        return Err("could not save delivery checkpoint".into());
    }
    #[cfg(feature = "sensor-peers")]
    if let Some(d) =
        selected.iter().rev().map(|(i, _)| &scan.delivered[*i]).find(|d| d.kind != Some(agent_identity::signal::Kind::System))
    {
        let sender = d.typed_sender.as_ref();
        let said = sensor_peers::last_inbound::Said::of_sender(&d.room, sender, &d.source_cwd);
        sensor_peers::last_inbound::record_sender(sid, &d.id, &said, &d.sender_id, sender);
    }
    Ok(())
}
