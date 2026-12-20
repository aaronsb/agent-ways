// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `join`, `add`, `remove`, `prune`, `leave` and `channels`: channel
//! membership, the chat-idiom verbs.
//!
//! Storage is untouched by the vocabulary: channels are still `@name/`
//! signal namespaces with membership in `_groups.yaml` (attend-groups).
//! A leading `#` on a name is tolerated everywhere.
//!
//! References:
//! - ADR-173: the chat-idiom channel verbs.

use crate::util::{current_session, groups_for};
use crate::verbs::peers::JoinedChannel;
use crate::verbs::send::SendError;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Joined {
    pub name: String,
    pub pinned: bool,
    /// What the join did with the channel's history, as one parenthesized
    /// clause; empty when there was none to speak of.
    pub note: String,
    /// The name peers see this session by, which the join tells the
    /// session as `you are <name>`; `None` for an unresolved session.
    pub you_are: Option<String>,
}

/// Why a join did not take.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JoinError {
    /// The name is not a valid channel name. Nothing was written.
    InvalidName { message: String },
    /// Writing the membership or the channel's directory failed.
    WriteFailed { message: String },
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidName { message } | Self::WriteFailed { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for JoinError {}

/// Join channel `name`, creating it if absent, and enroll this session for
/// delivery (#720). Joining marks the channel's older history seen, so a late
/// join does not deliver it; a join that answers an invitation keeps the
/// recent history to read.
pub fn join(name: &str, pin: bool) -> Result<Joined, JoinError> {
    let name = name.trim_start_matches('#');
    attend_groups::validate_group_name(name).map_err(|message| JoinError::InvalidName { message })?;
    let me = current_session();
    let r = groups_for(&me);
    // Enrolled first, so a crash between the two never leaves a member
    // that is not enrolled; a failed join takes the enrollment back.
    crate::util::enroll_by_join(&me);
    // The backlog is marked before the membership is written, so no
    // conduit scans the room while its history is still unseen. A join
    // that answers an invitation keeps the room's recent history to read;
    // one that does not, holds back what is older than the fresh window.
    let note = if r.take_invite(name) {
        crate::util::brief_invited_room(&me, &r, name)
    } else {
        crate::util::backlog_note(crate::util::baseline_joined_room(&me, &r, name))
    };
    match r.join(name, pin) {
        Ok(()) => Ok(Joined { name: name.to_string(), pinned: pin, note, you_are: crate::util::you_are(&me) }),
        Err(message) => {
            crate::util::settle_channel_enrollment(&me);
            Err(JoinError::WriteFailed { message })
        }
    }
}

/// A member added to a channel (ADR-404 D1).
#[derive(Debug, Clone, Serialize)]
pub struct Added {
    /// The channel, without its `#`.
    pub name: String,
    /// The member by the name peers see it by.
    pub member: String,
    pub session_id: String,
    /// How many of the channel's messages it has to read.
    pub to_read: usize,
    /// How many older ones it was not handed.
    pub held: usize,
    /// Why the message that tells the member was not written; `None` when
    /// it was.
    pub not_told: Option<String>,
}

/// Why an add did not take. Nothing was written.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AddError {
    /// The member names no single live session.
    NoSession { message: String },
    /// No channel was named, and this session is not in exactly one.
    NoChannel { joined: Vec<String> },
    /// `#open`, an unknown channel, a member already in it, or a failed write.
    Refused { message: String },
}

impl std::fmt::Display for AddError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSession { message } | Self::Refused { message } => f.write_str(message),
            Self::NoChannel { joined } if joined.is_empty() => f.write_str("name the channel: this session is in none"),
            Self::NoChannel { joined } => {
                let names: Vec<String> = joined.iter().map(|n| format!("#{n}")).collect();
                write!(f, "name the channel: this session is in {}", names.join(", "))
            }
        }
    }
}

impl std::error::Error for AddError {}

/// Add the session `member` names to `channel` (ADR-404 D1), or to the one
/// channel this session is in when none is named. It is enrolled with no
/// answer from it, told by a direct message, and handed the channel's
/// recent history to read, as a join answering an invitation is.
pub fn add(member: &str, channel: Option<&str>) -> Result<Added, AddError> {
    let me = current_session();
    let (session_id, name, root) =
        crate::verbs::send::resolve_session(&me, member).map_err(|e| AddError::NoSession { message: e.to_string() })?;
    let channel = match channel {
        Some(c) => c.trim_start_matches('#').to_string(),
        None => match groups_for(&me).joined_group_names().as_slice() {
            [one] => one.clone(),
            joined => return Err(AddError::NoChannel { joined: joined.to_vec() }),
        },
    };
    let target = attend_membership::Target { session_id: &session_id, root: &root };
    let actor = crate::verbs::send::actor(&me).map_err(|message| AddError::Refused { message })?;
    match attend_membership::add(&attend_membership::Bus::here(), &actor, &channel, target) {
        Ok(added) => Ok(Added {
            name: channel,
            member: name,
            session_id: session_id.clone(),
            to_read: added.to_read,
            held: added.held,
            not_told: added.told.err(),
        }),
        Err(attend_membership::Refused::AlreadyMember(c)) => {
            Err(AddError::Refused { message: format!("{name} is already in #{c}") })
        }
        Err(e) => Err(AddError::Refused { message: e.to_string() }),
    }
}

/// A member removed from a channel: the operator's `/kick`, open to agents
/// (#406), which may never remove a human.
#[derive(Debug, Clone, Serialize)]
pub struct Removed {
    /// The channel, without its `#`.
    pub name: String,
    /// The member by the name peers see it by, or `session <id prefix>`
    /// for one that is not live.
    pub member: String,
    /// Its membership id.
    pub member_id: String,
    /// False when its release found the channels lock busy: it may still
    /// be listening by the channel until its next turn.
    pub settled: bool,
    /// Why the message that tells a live member was not written; `None`
    /// when it was, or when the member is not live and nothing was sent.
    pub not_told: Option<String>,
}

/// Why a remove or a prune did not start. Nothing was written. A prune that
/// starts reports each member it could not remove in
/// [`PrunedChannel::failed`].
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoveError {
    /// No channel was named, and this session is not in exactly one.
    NoChannel { joined: Vec<String> },
    /// The member names no single member of the channel.
    NoMember { message: String },
    /// `#open`, an unknown channel, this session itself, a human, or a
    /// failed write.
    Refused { message: String },
}

impl std::fmt::Display for RemoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoMember { message } | Self::Refused { message } => f.write_str(message),
            Self::NoChannel { joined } => AddError::NoChannel { joined: joined.clone() }.fmt(f),
        }
    }
}

impl std::error::Error for RemoveError {}

/// The channel a remove or a prune acts on: the one named, else the one
/// this session is in.
fn named_or_joined(me: &crate::util::Session, channel: Option<&str>) -> Result<String, RemoveError> {
    let name = match channel {
        Some(c) => c.trim_start_matches('#').to_string(),
        None => match groups_for(me).joined_group_names().as_slice() {
            [one] => one.clone(),
            joined => return Err(RemoveError::NoChannel { joined: joined.to_vec() }),
        },
    };
    if name == "open" {
        return Err(RemoveError::Refused { message: "#open is the base channel: every session is in it".into() });
    }
    Ok(name)
}

/// The members of `channel`, as its membership records them.
fn members_of(channel: &str) -> Result<Vec<String>, RemoveError> {
    attend_groups::load_groups(&crate::util::signals_base())
        .remove(channel)
        .map(|e| e.members)
        .ok_or_else(|| RemoveError::Refused { message: format!("#{channel}: no such channel") })
}

/// The member of `members` that `who` names: its membership id, whole or a
/// prefix of at least four characters (`session 6607d598` as the listing
/// shows one that is not live), or the name of a live session in it.
fn member_named(me: &crate::util::Session, members: &[String], who: &str, channel: &str) -> Result<String, RemoveError> {
    let who = who.trim().trim_start_matches('@');
    let who = who.strip_prefix("session ").unwrap_or(who).trim();
    if members.iter().any(|m| m == who) {
        return Ok(who.to_string());
    }
    if who.len() >= 4 {
        let by_prefix: Vec<&String> = members.iter().filter(|m| m.starts_with(who)).collect();
        match by_prefix.as_slice() {
            [one] => return Ok((*one).clone()),
            [] => {}
            many => {
                let ids: Vec<&str> = many.iter().map(|m| m.as_str()).collect();
                return Err(RemoveError::NoMember { message: format!("{who} names {} members of #{channel}: {}", many.len(), ids.join(", ")) });
            }
        }
    }
    match crate::verbs::send::resolve_session(me, who) {
        Ok((id, _, _)) if members.contains(&id) => Ok(id),
        Ok((_, name, _)) => Err(RemoveError::NoMember { message: format!("{name} is not in #{channel}") }),
        Err(SendError::ToSelf { .. }) => Err(leave_instead(channel)),
        Err(SendError::AmbiguousRecipient { candidates, .. }) => Err(RemoveError::NoMember {
            message: format!("{who} names {} sessions: {}; name one by its id", candidates.len(), candidates.join(", ")),
        }),
        Err(_) => Err(RemoveError::NoMember { message: format!("no member of #{channel} is named {who}; attend channel lists its members") }),
    }
}

/// The refusal for a session that names itself: it leaves instead.
fn leave_instead(channel: &str) -> RemoveError {
    RemoveError::Refused { message: format!("that is this session: leave with attend channel leave {channel}") }
}

/// The name a member is shown by, and the project root of a live session,
/// where the message that tells it goes.
fn label_of(me: &crate::util::Session, member: &str) -> (String, Option<String>) {
    if !attend_groups::is_agent_member(member) {
        return (member.to_string(), None);
    }
    match crate::verbs::send::resolve_session(me, member) {
        Ok((_, name, root)) => (name, Some(root)),
        Err(_) => (format!("session {}", member.chars().take(8).collect::<String>()), None),
    }
}

/// Take `member` out of `channel` as this session, telling it when it is a
/// live session.
fn remove_member(me: &crate::util::Session, channel: &str, member: &str) -> Result<Removed, RemoveError> {
    let actor = crate::verbs::send::actor(me).map_err(|message| RemoveError::Refused { message })?;
    let bus = attend_membership::Bus::here();
    let (label, root) = label_of(me, member);
    let removed = attend_membership::remove(&bus, &actor.member_id, channel, member).map_err(|message| RemoveError::Refused { message })?;
    let not_told = root.and_then(|root| attend_membership::tell_removed(&bus, &actor, channel, attend_membership::Target { session_id: member, root: &root }).err());
    Ok(Removed { name: channel.to_string(), member: label, member_id: member.to_string(), settled: removed.settled, not_told })
}

/// Remove the member `member` names from `channel`, or from the one channel
/// this session is in when none is named. It is named as [`member_named`]
/// reads it, so a session that ended and was swept, still in the
/// membership, is removed by its id. An agent may not remove a human, and
/// this session leaves with [`leave`] instead. A live member is told.
pub fn remove(member: &str, channel: Option<&str>) -> Result<Removed, RemoveError> {
    let me = current_session();
    let channel = named_or_joined(&me, channel)?;
    let members = members_of(&channel)?;
    let id = member_named(&me, &members, member, &channel)?;
    if me.session_resolved && id == me.session_id {
        return Err(leave_instead(&channel));
    }
    remove_member(&me, &channel, &id)
}

/// The members a prune removed, or would remove, channel by channel.
#[derive(Debug, Clone, Serialize)]
pub struct Pruned {
    pub dry_run: bool,
    pub channels: Vec<PrunedChannel>,
}

/// One channel's ended sessions.
#[derive(Debug, Clone, Serialize)]
pub struct PrunedChannel {
    pub name: String,
    /// The members removed, or that a dry run would remove.
    pub members: Vec<Removed>,
    /// The members a removal failed for, each with why. A member that left
    /// the channel by another hand between the listing and its removal is
    /// in neither list.
    pub failed: Vec<PruneFailed>,
}

/// A member a prune could not remove.
#[derive(Debug, Clone, Serialize)]
pub struct PruneFailed {
    pub member_id: String,
    pub message: String,
}

/// Remove from `channel`, or from every channel when none is named, each
/// agent member whose session has gone ([`attend_presence::gone`], the
/// test attend's tombstone uses): one that exited, or that no session
/// record here names and no recent heartbeat speaks for. A quiet session
/// that still runs stays, and so does every human. `dry_run` removes
/// nothing and reports what it would.
pub fn prune(channel: Option<&str>, dry_run: bool) -> Result<Pruned, RemoveError> {
    let me = current_session();
    let named = match channel {
        Some(c) => Some(named_or_joined(&me, Some(c))?),
        None => None,
    };
    let mut groups: Vec<(String, Vec<String>)> = attend_groups::load_groups(&crate::util::signals_base())
        .into_iter()
        .filter(|(n, _)| named.as_ref().is_none_or(|c| c == n))
        .map(|(n, e)| (n, e.members))
        .collect();
    if let (Some(c), true) = (&named, groups.is_empty()) {
        return Err(RemoveError::Refused { message: format!("#{c}: no such channel") });
    }
    groups.sort();
    let mut channels = Vec::new();
    for (name, members) in groups {
        let ended: Vec<String> = members.into_iter().filter(|m| attend_groups::is_agent_member(m) && *m != me.session_id && attend_presence::gone(m)).collect();
        if ended.is_empty() {
            continue;
        }
        let mut out = Vec::new();
        let mut failed = Vec::new();
        for m in ended {
            if dry_run {
                let (member, _) = label_of(&me, &m);
                out.push(Removed { name: name.clone(), member, member_id: m, settled: true, not_told: None });
                continue;
            }
            match remove_member(&me, &name, &m) {
                Ok(r) => out.push(r),
                // Another prune, or attend's own sweep, took it out first.
                Err(_) if !members_of(&name).is_ok_and(|now| now.contains(&m)) => {}
                Err(e) => failed.push(PruneFailed { member_id: m, message: e.to_string() }),
            }
        }
        if !out.is_empty() || !failed.is_empty() {
            channels.push(PrunedChannel { name, members: out, failed });
        }
    }
    Ok(Pruned { dry_run, channels })
}

#[derive(Debug, Clone, Serialize)]
pub struct Left {
    pub name: String,
    /// False when this session was not in the channel, so nothing changed.
    pub was_member: bool,
}

/// Leave channel `name`. A session left in no channel withdraws its join
/// enrollment.
pub fn leave(name: &str) -> Left {
    let name = name.trim_start_matches('#');
    let me = current_session();
    let r = groups_for(&me);
    if !r.my_groups().iter().any(|(n, _)| n == name) {
        return Left { name: name.to_string(), was_member: false };
    }
    r.leave(name).ok();
    crate::util::settle_channel_enrollment(&me);
    Left { name: name.to_string(), was_member: true }
}

/// A named channel. The base channel `#open` is implicit and not listed:
/// every session is in it.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    pub name: String,
    pub members: usize,
    /// The members by name ([`crate::verbs::peers::member_names`]), for a
    /// channel this session is in; empty for any other, which shows only
    /// its count.
    pub member_names: Vec<String>,
    pub joined: bool,
    pub pinned: bool,
    pub description: Option<String>,
}

/// Every named channel, sorted by name. Listing first drops members whose
/// sessions are gone, as the CLI listing always has.
pub fn list() -> Vec<Channel> {
    let r = groups_for(&current_session());
    r.cleanup_stale();
    let joined: std::collections::HashSet<String> = r.my_groups().into_iter().map(|(n, _)| n).collect();
    // Single read of the whole file (PR #407 nit): a second read for
    // descriptions could misalign against a concurrent write.
    // Members/pinned/description all come from this one snapshot.
    let state = attend_groups::load_groups(&crate::util::signals_base());
    let roster = crate::verbs::peers::peers();
    let mut names: Vec<&String> = state.keys().collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let entry = &state[name];
            Channel {
                name: name.clone(),
                members: entry.members.len(),
                member_names: if joined.contains(name) {
                    crate::verbs::peers::member_names(&entry.members, &roster.me, &roster.peers)
                } else {
                    Vec::new()
                },
                joined: joined.contains(name),
                pinned: entry.pinned,
                description: entry.description.clone(),
            }
        })
        .collect()
}

/// The channels this session is in. Read-only, so a hook macro can call it
/// on every fire without [`list`]'s cleanup rewriting shared state.
pub fn joined() -> Vec<JoinedChannel> {
    groups_for(&current_session()).my_groups().into_iter().map(|(name, pinned)| JoinedChannel { name, pinned }).collect()
}
