// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The hook transport reaches offered at most. A later turn can retry a
//! signal once. A repeated Stop of the same turn never spends that retry.
//! The original inbox remains readable after both attempts (ADR-420 item 5).

use super::{mod_line, scan_pending, signals_base, MOD_CLOSE, MOD_DATA_NOTE, MOD_OPEN, SILENCE_FIRST};
use agent_settings::writer::{write_atomic, Lock};
use attend_presence::registry::{member_id, Registry};
use harness_api::{HookEventKind, Resolution};
use std::collections::BTreeMap;
use std::io::{self, BufRead, Read, Write};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Offers {
    last_turn: Option<String>,
    attempts: BTreeMap<String, u8>,
}

const ATTEMPTS: u8 = 2;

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
        HookEventKind::SessionStart { .. } => registry.register(harness, native, &event.cwd).map_err(|e| e.to_string())?,
        HookEventKind::Stop { .. } => {
            let (r, g, _) = registry.ensure(harness, native, &event.cwd, None).map_err(|e| e.to_string())?;
            (r, g)
        }
        _ => return Err("unexpected event".into()),
    };
    let ident = attend_presence::session::identity_of(&Resolution::Bound(record.session()), std::process::id());
    crate::verbs::session::registered(record, generation).map_err(|e| e.to_string())?;
    // An explicit listen off survives a resume and future turns.
    if fresh {
        crate::util::enroll_as(&ident, attend_presence::enrollment::Source::Listen, None)?;
    }
    if !matches!(event.kind, HookEventKind::Stop { stop_hook_active: false })
        || budget == 0 || !attend_presence::enrollment::is_enrolled(sid) {
        send(None)?;
        return Ok(());
    }
    let mut offers: Offers = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Offers::default(),
        Err(e) => return Err(e.into()),
    };
    if event.turn_id.is_some() && event.turn_id == offers.last_turn {
        send(None)?;
        return Ok(());
    }

    let store = attend_state::StateStore::new(Some(sid.into()));
    let snapshot = store.load().unwrap_or_default();
    let base = signals_base();
    let rooms = crate::groups::Groups::new(&base, sid).receive_dirs(&ident.origin_path);
    let ids = attend_presence::enrollment::reading_ids(&ident);
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    let mut scan = scan_pending(&rooms, &snapshot.seen_signals, &ids, !snapshot.baselined,
        &attend_groups::tombstones::Marks::load(&base), sensor_trait::epoch_secs());
    scan.delivered.sort_by_cached_key(|d| (d.mtime, agent_identity::signal_send_order(&d.id), d.id.clone()));
    // Hold back every pending key, including overflow, until it has used
    // its two offers. Retain the scanner's own backlog and self marks.
    let live: std::collections::HashSet<_> = scan.delivered.iter().map(|d| &d.id).collect();
    offers.attempts.retain(|id, _| live.contains(id));
    // Reserve space for new signals before retries. Keep the chronological
    // index so a retry cannot become the default reply target by going last.
    let mut candidates: Vec<_> = scan.delivered.iter().enumerate().collect();
    candidates.sort_by_key(|(_, d)| offers.attempts.contains_key(&d.id));
    let mut pending: std::collections::HashSet<_> = scan.delivered.iter().map(|d| &d.key).collect();
    let mut text = format!("{SILENCE_FIRST}\n{MOD_DATA_NOTE}\nIgnore duplicate signal IDs.\n{MOD_OPEN}\n");
    let end = format!("{MOD_CLOSE}\nUse attend message reply to answer the newest message.");
    let mut remaining = budget.saturating_sub(text.len() + end.len());
    let mut selected = Vec::new();
    for (index, d) in candidates {
        let tries = offers.attempts.get(&d.id).copied().unwrap_or(0);
        if tries >= ATTEMPTS {
            pending.remove(&d.key);
            continue;
        }
        let line = format!("{} [{}]\n", mod_line(d), super::defuse_fence(&super::one_line(&d.id)));
        if line.len() > remaining {
            continue;
        }
        remaining -= line.len();
        selected.push((index, line));
        offers.attempts.insert(d.id.clone(), tries + 1);
        if tries + 1 >= ATTEMPTS {
            pending.remove(&d.key);
        }
    }
    selected.sort_unstable_by_key(|(index, _)| *index);
    for (_, line) in &selected {
        text.push_str(line);
    }
    text.push_str(&end);
    if !send((!selected.is_empty()).then_some(&text))? {
        return Ok(());
    }
    let lease = registry.lease(&id);
    if lease.generation != generation || lease.ended {
        return Ok(());
    }
    if !selected.is_empty() {
        offers.last_turn = event.turn_id;
    }
    if !selected.is_empty() || path.exists() {
        write_atomic(&path, serde_json::to_vec(&offers)?)?;
    }
    scan.mark.retain(|k| !pending.contains(k));
    if !store.baseline(scan.mark) {
        return Err("could not save delivery checkpoint".into());
    }
    #[cfg(feature = "sensor-peers")]
    if let Some(d) = selected.iter().rev().map(|(i, _)| &scan.delivered[*i])
        .find(|d| d.kind != Some(agent_identity::signal::Kind::System)) {
        let sender = d.typed_sender.as_ref();
        let said = sensor_peers::last_inbound::Said::of_sender(&d.room, sender, &d.source_cwd);
        sensor_peers::last_inbound::record_sender(sid, &d.id, &said, &d.sender_id, sender);
    }
    Ok(())
}
