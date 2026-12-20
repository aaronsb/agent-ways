// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Signal wire format, paths, and I/O for `attend-chat`.
//!
//! The TUI is a first-class endpoint on the signal bus — it reads and
//! writes the same `.signal` files the CLI does. The line parser and the
//! filename are shared through agent-identity; the paths and I/O around
//! them are duplicated here.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug)]
#[allow(dead_code)] // `id`/`cwd`/`reply_to` land when the sidebar and
                   // threading UI ship in follow-up ADR-120 PRs.
pub struct Signal {
    pub id: String,
    pub from: String,
    pub project: String,
    pub cwd: String,
    pub reply_to: Option<String>,
    pub message: String,
    pub ts: u64,
    /// Which channel this signal arrived on — derived from the inbox
    /// dir it was read from, never from the body (wire format
    /// unchanged). Drives the per-tab transcript filter (#393).
    pub channel: Channel,
    /// The tray it was read from, by its directory's name; empty for a
    /// local block. With `id`, which file it is.
    pub tray: String,
    /// A direct message the person sent beside a channel post of the same
    /// send (`@Name #channel`): the post shows it in the operator view, so
    /// this copy shows only in the DM views.
    pub beside_post: bool,
    /// The sender's kind and id as the line's `from_kind` and `from_id`
    /// tags give them, read when the file is parsed. `None` for a local
    /// block, and for a signal built without them, whose sender
    /// [`Signal::sender`] reads from `from`.
    pub sender: Option<agent_identity::Sender>,
}

impl Signal {
    /// Who sent this: the typed sender read from the line, else the one
    /// `from` names (`agent_identity::signal::legacy_sender`).
    ///
    /// References:
    /// - ADR-420 item 3: readers take the typed fields first.
    pub fn sender(&self) -> Option<agent_identity::Sender> {
        self.sender.clone().or_else(|| agent_identity::signal::legacy_sender(&self.from))
    }

    /// The sender's membership id: an agent session's member id, of any
    /// harness, or a person's sanitized username. `None` for a local notice
    /// and for attend's own reports.
    ///
    /// References:
    /// - ADR-170: membership ids.
    pub fn sender_member(&self) -> Option<String> {
        use agent_identity::signal::Kind;
        self.sender().filter(|s| matches!(s.kind, Kind::Agent | Kind::Human)).map(|s| s.id)
    }

    /// Whether this is a direct message between the person at the chat and
    /// `member`, either way: one `member` sent to the person's tray, or one
    /// the person sent with `member` among its recipients.
    pub fn is_dm_with(&self, member: &str) -> bool {
        match &self.channel {
            Channel::Person => self.sender_member().as_deref() == Some(member),
            Channel::Sent(to) => to.split(',').any(|t| t == member),
            _ => false,
        }
    }

    /// Whether this is a direct message `member` sent or received, with
    /// anyone: what the agent's own DM view holds (ADR-405, Review DMs).
    /// One to the person is sent by it; any other names its recipients in
    /// `to`.
    pub fn is_dm_of(&self, member: &str) -> bool {
        let to = match &self.channel {
            Channel::Person => "",
            Channel::Direct(to) | Channel::Sent(to) | Channel::Elsewhere(to) => to,
            Channel::Open | Channel::Group(_) | Channel::Info => return false,
        };
        self.sender_member().as_deref() == Some(member) || to.split(',').any(|t| t == member)
    }

    /// Whether this is the same file as `other`, read twice: once just
    /// after the chat wrote it, once through the watcher.
    pub fn same_file(&self, other: &Signal) -> bool {
        !self.tray.is_empty() && self.tray == other.tray && self.id == other.id
    }

    /// Whether this and `other` are copies of one send by the person, the
    /// one written together with the other (their times a second apart at
    /// most) to a different tray.
    fn copies(&self, other: &Signal) -> bool {
        !self.tray.is_empty() && !other.tray.is_empty() && self.tray != other.tray && self.from == other.from && self.message == other.message && self.ts.abs_diff(other.ts) <= 1
    }

    /// Whether this is the same send as `other`, read from another tray: a
    /// message the person addressed to agents in several projects is
    /// written once to each project's tray, every copy with the whole `to`.
    /// The same words sent again go to the same trays, so a copy in the
    /// same tray is another send.
    pub fn same_send(&self, other: &Signal) -> bool {
        matches!((&self.channel, &other.channel), (Channel::Sent(a), Channel::Sent(b)) if a == b) && self.copies(other)
    }

    /// Whether this direct message the person sent went beside `post`, the
    /// channel post of the same send (`@Name #channel`).
    pub fn is_beside(&self, post: &Signal) -> bool {
        matches!(self.channel, Channel::Sent(_)) && matches!(post.channel, Channel::Open | Channel::Group(_)) && self.copies(post)
    }
}

/// Provenance of a signal, at inbox-dir granularity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Channel {
    /// `_broadcast/` — the base `#open` channel.
    Open,
    /// `@<name>/` — a named channel.
    Group(String),
    /// A direct message to the chat's own project tray, from someone else:
    /// its `to`, the comma-separated session ids it went to (ADR-401, `to`),
    /// empty on a line with no envelope.
    Direct(String),
    /// A direct message the person at the chat sent, read back from the
    /// tray it went to, whichever project's: its `to`, as above.
    Sent(String),
    /// The person tray of the person at this chat, `_people/<member-id>/`:
    /// a reply or a direct message to them (ADR-401, `to`). Shown in every
    /// view.
    Person,
    /// A direct message between others, read from a tray that is not the
    /// chat's: another project's, or another person's. Its `to`, as above,
    /// or the person's member id. No view of the person's shows it.
    Elsewhere(String),
    /// Local-only status blocks (`/peers` output) — never on the bus,
    /// rendered in every tab so command feedback can't hide.
    Info,
}

pub fn signals_base() -> PathBuf {
    attend_presence::cache::signals_dir()
}

pub fn broadcast_dir() -> PathBuf {
    signals_base().join(attend_groups::BROADCAST_DIR)
}

/// Encode a cwd path into the signal directory name the peer sensor
/// scans: `attend_presence::key::attend_key`, the one name `attend` and the
/// sensor use too.
pub fn encode_cwd(path: &str) -> String {
    attend_presence::key::attend_key(path)
}

/// Directory that delivers signals to the claude session rooted at
/// `cwd`. The peer sensor scans `signals_base/<encoded>/` for
/// messages addressed specifically to it.
pub fn cwd_dir(cwd: &str) -> PathBuf {
    signals_base().join(encode_cwd(cwd))
}

/// The trays the chat reads as its own: its project's tray, by its encoded
/// name, and the person tray of the person at the chat, by member id.
/// Either is empty for none.
#[derive(Clone, Debug, Default)]
pub struct Own {
    pub tray: String,
    pub person: String,
}

impl Own {
    /// The chat's own trays here: the tray of the working directory, and
    /// the person tray of the person at the keyboard. `main` hands the
    /// watcher these, and a send reads back what it wrote against them.
    pub fn here() -> Own {
        let cwd = std::env::current_dir().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        Own { tray: encode_cwd(&cwd), person: human_member_id() }
    }
}

/// Parse a `.signal` file through the shared ADR-120 parser
/// (`agent_identity::parse_signal`), so a `re:` prefix that is not a signal
/// id reads as legacy prose here exactly as it does in the attend CLI, and
/// classify it by the tray it sits in against `own` ([`Channel`]).
/// Returns `None` for anything that doesn't look like a signal we can render,
/// and for a system signal on the event lane: that is a report attend wrote
/// for one session's model, and no view of the chat shows it. A system signal
/// on the message lane is shown.
pub fn parse_file(path: &Path, own: &Own) -> Option<Signal> {
    use agent_identity::signal::{Kind, Lane};
    if path.extension().and_then(|s| s.to_str()) != Some("signal") {
        return None;
    }
    let raw = agent_identity::signal::read_signal_file(path).ok()?;
    let parsed = agent_identity::parse_signal(agent_identity::wire_line(&raw))?;
    if parsed.sender_kind() == Some(Kind::System) && parsed.on_lane() == Lane::Event {
        return None;
    }

    let id = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("?")
        .to_string();
    let ts = path
        .metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // The person's own: a human envelope with their id, from a human
    // sender. A claude's line that claims a human envelope is not theirs.
    let mine = !own.person.is_empty() && parsed.from.starts_with("external:") && parsed.from_kind == Some("human") && parsed.from_id == Some(own.person.as_str());
    let tray = path.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()).unwrap_or("").to_string();
    Some(Signal {
        id,
        from: parsed.from.to_string(),
        project: parsed.project.to_string(),
        cwd: parsed.cwd.to_string(),
        reply_to: parsed.reply_to.map(str::to_string),
        message: parsed.message.to_string(),
        ts,
        channel: channel_for_path(path, own, mine, parsed.to.unwrap_or("")),
        tray,
        beside_post: false,
        sender: parsed.sender(),
    })
}

/// Classify a signal file's channel by the tray it sits in, the same
/// first-component logic `watcher::accept_path` admits by. `#open` and a
/// channel are what they are. A direct message is the person's own when
/// `mine`, read back from whichever tray it went to; else it reaches the
/// person (their person tray), the chat's project (its tray), or neither.
/// `to` is the envelope's.
fn channel_for_path(path: &Path, own: &Own, mine: bool, to: &str) -> Channel {
    let dir = path
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let tray_parent = path.parent().and_then(Path::parent).and_then(|d| d.file_name()).and_then(|n| n.to_str());
    if tray_parent == Some(attend_groups::PEOPLE_DIR) {
        if dir == own.person {
            Channel::Person
        } else if mine {
            Channel::Sent(to.to_string())
        } else {
            Channel::Elsewhere(if to.is_empty() { dir } else { to }.to_string())
        }
    } else if dir == attend_groups::BROADCAST_DIR {
        Channel::Open
    } else if let Some(g) = dir.strip_prefix('@') {
        Channel::Group(g.to_string())
    } else if mine {
        Channel::Sent(to.to_string())
    } else if !own.tray.is_empty() && dir == own.tray {
        Channel::Direct(to.to_string())
    } else {
        Channel::Elsewhere(to.to_string())
    }
}

/// Write a broadcast signal to `_broadcast/`, `to = *`. The line, the
/// sender identity and the atomic write are `agent_identity::signal`'s,
/// shared with `attend message send`. Threaded replies (`re:<id>`) are produced by
/// `attend message send` only; the TUI does not originate threaded sends yet.
pub fn write_broadcast(message: &str) -> io::Result<String> {
    write_signal(&broadcast_dir(), message, "*")
}

/// Write a signal into an arbitrary destination directory, addressed to
/// `to` (ADR-401): `*` for `#open`, `#<name>` for a channel, the session
/// ids of a direct message. The broadcast and directed (`@Nickname`)
/// paths both ride this — same wire format, same atomic tmp+rename, only
/// the target differs. attend-chat writes as the person at its keyboard,
/// `from_kind = human`.
pub fn write_signal(dest: &Path, message: &str, to: &str) -> io::Result<String> {
    // The same 64 KiB limit `attend message send` keeps (ADR-412); the compose box
    // shows the refusal and keeps the draft.
    agent_identity::signal::check_message_len(message)?;
    let (sender_id, from, project, cwd) = sender_identity();

    // Build the filename stem (== signal id that `re:<id>` replies
    // reference). `signal_filename` normalizes the sender id — the TUI's
    // sender is `$USER@<terminal>`, whose raw `@`/`.` would fail
    // `is_valid_signal_id` and break `attend message reply` auto-threading
    // (issue #368) — and makes the name collision-proof. `from` keeps the
    // raw id.
    let filename = agent_identity::signal_filename(&sender_id);
    let member = human_member_id();
    let envelope = agent_identity::Envelope { from_kind: Some("human"), from_id: Some(&member), on_behalf_of: None, to: Some(to) };
    let content = agent_identity::signal::format_tagged(&from, &project, &cwd, &envelope, None, message);
    agent_identity::signal::write_signal_file(dest, &filename, &content)?;
    Ok(filename)
}

/// Compose a local-only transcript status block (`/peers` output and
/// kin). Rendered like any message cell but never written to the bus.
/// `from` carries no wire prefix on purpose: `known_identities` skips
/// unknown prefixes, so a status block can't pollute the legend or
/// `@`-completion, and the chip falls through to the raw-value branch
/// (`attend` / `<kind>`) — visually distinct from every real sender.
pub fn compose_status_block(kind: &str, body: &str) -> Signal {
    let ts = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Signal {
        id: format!("local-status-{ts}"),
        from: "attend".to_string(),
        project: kind.to_string(),
        cwd: String::new(),
        reply_to: None,
        message: body.to_string(),
        ts,
        channel: Channel::Info,
        tray: String::new(),
        beside_post: false,
        sender: None,
    }
}

/// Derive this session's wire identity fields: `(sender_id, from,
/// project, cwd)`, as `write_signal` writes them.
///
/// The sender is `agent_identity::signal::identify_sender` with no
/// session: attend-chat is the human's coordination surface, so it is
/// `$USER@<terminal>`. `project` is `agent_identity::signal::project_label`.
fn sender_identity() -> (String, String, String, String) {
    let (sender_id, kind) = agent_identity::signal::identify_sender(None);
    let from = format!("{}:{}", kind, sender_id);
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let project = agent_identity::signal::project_label(&cwd);
    (sender_id, from, project, cwd)
}

/// The person at the keyboard as an actor in an add or an invitation
/// (attend-membership): recorded by member id, and the message that tells
/// the member sent as [`write_signal`] sends, `from_kind = human`.
pub fn actor() -> attend_membership::Actor {
    let (sender_id, from, project, cwd) = sender_identity();
    let member = human_member_id();
    attend_membership::Actor { member_id: member.clone(), kind: "human", name: member, sender_id, from, project, cwd }
}

/// Focus-group membership identity for the human at the keyboard: one
/// entry per human regardless of terminal or cwd, the same dedupe rule the
/// chip registry applies to external senders. This is the member id written
/// into `_groups.yaml` by `/join` and the heartbeat key the TUI touches
/// while running, and the id attend sends the operator's messages to.
///
/// References:
/// - ADR-170: a person is a channel member by their username alone.
pub use agent_identity::signal::human_member_id;

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    fn tmp_signal(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(format!("{}.signal", name));
        let mut f = fs::File::create(&p).unwrap();
        writeln!(f, "{}", body).unwrap();
        p
    }

    #[test]
    fn parses_legacy_format() {
        let d = tempdir_like();
        let p = tmp_signal(&d, "sig-1", "claude:abc|proj|/home/x|hello world");
        let s = parse_file(&p, &own()).unwrap();
        assert_eq!(s.from, "claude:abc");
        assert_eq!(s.project, "proj");
        assert_eq!(s.cwd, "/home/x");
        assert_eq!(s.message, "hello world");
        assert!(s.reply_to.is_none());
    }

    #[test]
    fn parses_threaded_format() {
        let d = tempdir_like();
        let p = tmp_signal(&d, "sig-2", "claude:abc|proj|/home/x|re:abc123|reply body");
        let s = parse_file(&p, &own()).unwrap();
        assert_eq!(s.reply_to.as_deref(), Some("abc123"));
        assert_eq!(s.message, "reply body");
    }

    #[test]
    fn preserves_pipes_in_legacy_body() {
        let d = tempdir_like();
        let p = tmp_signal(&d, "sig-3", "claude:abc|proj|/home/x|a | b");
        let s = parse_file(&p, &own()).unwrap();
        assert_eq!(s.message, "a | b");
        assert!(s.reply_to.is_none());
    }

    #[test]
    fn prose_starting_re_with_a_pipe_stays_legacy() {
        // `re: prose` is not a signal id (it has a space), so the attend CLI
        // reads this as a legacy message; the TUI must read it the same way.
        let d = tempdir_like();
        let p = tmp_signal(&d, "sig-4", "claude:abc|proj|/home/x|re: prose|x");
        let s = parse_file(&p, &own()).unwrap();
        assert!(s.reply_to.is_none());
        assert_eq!(s.message, "re: prose|x");
    }

    /// The chat's own trays, as the tests below name them.
    fn own() -> Own {
        Own { tray: "-home-me-proj".into(), person: human_member_id() }
    }

    #[test]
    fn parse_classifies_channel_by_inbox_dir() {
        // Provenance drives the per-tab filter (#393): broadcast → Open,
        // `@g/` → Group, the chat's own cwd tray → Direct, the person's own
        // tray → Person, any other tray → Elsewhere.
        let d = tempdir_like();
        let bdir = d.join("_broadcast");
        let gdir = d.join("@deploy");
        let cdir = d.join("-home-me-proj");
        let odir = d.join("-home-someone-else");
        let pdir = d.join("_people").join(human_member_id());
        let qdir = d.join("_people").join("bob");
        for dir in [&bdir, &gdir, &cdir, &odir, &pdir, &qdir] {
            fs::create_dir_all(dir).unwrap();
        }
        let body = "claude:abc|proj|/home/x|hi";
        let channel = |dir: &Path| parse_file(&tmp_signal(dir, "s", body), &own()).unwrap().channel;
        assert_eq!(channel(&bdir), Channel::Open);
        assert_eq!(channel(&gdir), Channel::Group("deploy".into()));
        assert_eq!(channel(&cdir), Channel::Direct(String::new()));
        assert_eq!(channel(&odir), Channel::Elsewhere(String::new()));
        assert_eq!(channel(&pdir), Channel::Person);
        assert_eq!(channel(&qdir), Channel::Elsewhere("bob".into()), "another person's tray, to that person");
        let none = Own::default();
        assert_eq!(parse_file(&tmp_signal(&cdir, "s", body), &none).unwrap().channel, Channel::Elsewhere(String::new()), "no tray of its own");
    }

    /// A direct message the person at this chat sent, read back from any
    /// tray, the chat's own or another project's or person's, is what it
    /// sent, to whom: the DM view of its recipient shows it. Anyone else's
    /// is direct in the chat's own tray and elsewhere in any other, with
    /// its `to`.
    #[test]
    fn a_dm_the_person_sent_reads_back_as_sent_from_any_tray() {
        let d = tempdir_like();
        let me = human_member_id();
        let line = |kind: &str, id: &str| {
            let env = agent_identity::Envelope { from_kind: Some(kind), from_id: Some(id), on_behalf_of: None, to: Some("s1") };
            agent_identity::signal::format_tagged("external:x@pts", "alpha", "/work/alpha", &env, None, "hello")
        };
        for (tray, theirs) in [("-home-me-proj", Channel::Direct("s1".into())), ("-work-alpha", Channel::Elsewhere("s1".into()))] {
            let dir = d.join(tray);
            fs::create_dir_all(&dir).unwrap();
            let channel = |name: &str, body: &str| parse_file(&tmp_signal(&dir, name, body), &own()).unwrap().channel;
            assert_eq!(channel("mine", &line("human", &me)), Channel::Sent("s1".into()), "{tray}");
            assert_eq!(channel("theirs", &line("human", "someone-else")), theirs, "{tray}");
            assert_eq!(channel("agent", &line("agent", &me)), theirs, "{tray}: an agent with the person's id is not the person");
        }
        let bob = d.join("_people").join("bob");
        fs::create_dir_all(&bob).unwrap();
        assert_eq!(parse_file(&tmp_signal(&bob, "mine", &line("human", &me)), &own()).unwrap().channel, Channel::Sent("s1".into()), "to another person");
    }

    #[test]
    fn write_then_parse_roundtrip() {
        // Point $HOME at a temp dir so broadcast_dir() resolves there
        // instead of the real cache, then assert the writer's output
        // is accepted by our own parser. Guards against silent wire-
        // format drift between the TUI's send path and its watcher.
        let _env = crate::test_dir::env_lock();
        let home = tempdir_like();
        // `set_var` is !Send on some platforms but this test is
        // single-threaded; Cargo isolates by default.
        std::env::set_var("HOME", &*home);
        // The message store follows XDG_STATE_HOME first: point it into
        // the temp home too, or a runner's own setting sends the write to
        // the real store.
        std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
        std::env::set_var("XDG_STATE_HOME", home.join(".local").join("state"));

        let filename = write_broadcast("round-trip body").unwrap();
        let path = broadcast_dir().join(&filename);
        assert!(path.starts_with(&home), "the write stays in the temp home: {}", path.display());
        let sig = parse_file(&path, &own()).expect("written signal must parse");
        assert_eq!(sig.message, "round-trip body");
        assert!(sig.from.starts_with("external:"));
        let raw = std::fs::read_to_string(&path).unwrap();
        let wire = agent_identity::parse_signal(agent_identity::wire_line(&raw)).unwrap();
        assert_eq!((wire.to, wire.from_kind), (Some("*"), Some("human")), "{raw}");
        assert!(sig.reply_to.is_none());
    }

    /// A direct message to the person from an agent of another harness is
    /// a DM with that agent: its sender comes from the line's typed tags,
    /// whatever `from`'s prefix. A line without the tags reads its sender
    /// from `from`, as before.
    ///
    /// References:
    /// - ADR-420 item 3: readers take the typed fields first.
    #[test]
    fn a_dm_from_an_agent_of_another_harness_is_a_dm_with_it() {
        const MEMBER: &str = "91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f";
        let d = tempdir_like();
        let me = human_member_id();
        let person = d.join(attend_groups::PEOPLE_DIR).join(&me);
        fs::create_dir_all(&person).unwrap();
        for (name, from) in [("codex", format!("codex:{MEMBER}")), ("later", format!("later:{MEMBER}"))] {
            let env = agent_identity::Envelope { from_kind: Some("agent"), from_id: Some(MEMBER), on_behalf_of: None, to: Some(&me) };
            let line = agent_identity::signal::format_tagged(&from, "codexproj", "/work/codexproj", &env, None, "hello");
            let sig = parse_file(&tmp_signal(&person, name, &line), &own()).unwrap();
            assert_eq!(sig.channel, Channel::Person, "{from}");
            assert_eq!(sig.sender_member().as_deref(), Some(MEMBER), "{from}");
            assert!(sig.is_dm_with(MEMBER), "{from}");
        }
        let untagged = parse_file(&tmp_signal(&person, "untagged", &format!("codex:{MEMBER}|codexproj|/work/codexproj|hi")), &own()).unwrap();
        assert!(untagged.is_dm_with(MEMBER));
        let claude = parse_file(&tmp_signal(&person, "claude", "claude:s1|p|/x|hi"), &own()).unwrap();
        assert!(claude.is_dm_with("s1"));
        let unknown = parse_file(&tmp_signal(&person, "unknown", &format!("later:{MEMBER}|p|/x|hi")), &own()).unwrap();
        assert_eq!(unknown.sender_member(), None, "an unknown prefix without the tags names no member");
    }

    /// An agent's own DMs: every direct message it sent or received, the
    /// person's among them, and no channel post.
    #[test]
    fn an_agents_dms_are_those_it_sent_or_received() {
        let on = |from: &str, channel: Channel| Signal { id: "s".into(), from: format!("claude:{from}"), project: String::new(), cwd: String::new(), reply_to: None, message: String::new(), ts: 0, channel, tray: String::new(), beside_post: false, sender: None };
        let me = |channel: Channel| Signal { from: "external:aaron@pts".into(), ..on("x", channel) };
        assert!(on("a1", Channel::Person).is_dm_of("a1"), "to the person");
        assert!(me(Channel::Sent("a2,a1".into())).is_dm_of("a1"), "from the person");
        assert!(on("a2", Channel::Direct("a1".into())).is_dm_of("a1"), "to it, in the chat's tray");
        assert!(on("a2", Channel::Elsewhere("a1".into())).is_dm_of("a1"), "to it, elsewhere");
        assert!(on("a1", Channel::Elsewhere("a2".into())).is_dm_of("a1"), "from it, elsewhere");
        assert!(on("a1", Channel::Elsewhere("bob".into())).is_dm_of("a1"), "from it, to another person");
        assert!(!on("a2", Channel::Elsewhere("a3".into())).is_dm_of("a1"), "between others");
        assert!(!on("a2", Channel::Person).is_dm_of("a1"));
        for c in [Channel::Open, Channel::Group("g".into()), Channel::Info] {
            assert!(!on("a1", c.clone()).is_dm_of("a1"), "{c:?}");
        }
    }

    /// The copies of one send, read from the trays it went to, are one
    /// send; the same words sent again later, or to others, or again to the
    /// same tray, are not. The same file read twice is one file. A copy
    /// beside a channel post of the same send is marked by the post.
    #[test]
    fn the_copies_of_one_send_are_one_send() {
        let sent = |tray: &str, to: &str, ts: u64| Signal { id: format!("{tray}-{ts}"), from: "external:aaron@pts".into(), project: String::new(), cwd: String::new(), reply_to: None, message: "hi".into(), ts, channel: Channel::Sent(to.into()), tray: tray.into(), beside_post: false, sender: None };
        assert!(sent("-a", "s1,s2", 100).same_send(&sent("-b", "s1,s2", 101)), "two trays, one send");
        assert!(!sent("-a", "s1,s2", 100).same_send(&sent("-a", "s1,s2", 101)), "the same tray again: a resend");
        assert!(!sent("-a", "s1,s2", 100).same_send(&sent("-b", "s1,s2", 160)), "sent again later");
        assert!(!sent("-a", "s1,s2", 100).same_send(&sent("-b", "s1", 100)), "to others");
        let mut direct = sent("-b", "s1,s2", 100);
        direct.channel = Channel::Direct("s1,s2".into());
        assert!(!direct.same_send(&sent("-a", "s1,s2", 100)), "only the person's own sends");
        assert!(sent("-a", "s1", 100).same_file(&sent("-a", "s1", 100)), "one file read twice");
        assert!(!sent("-a", "s1", 100).same_file(&sent("-a", "s1", 101)));
        let mut post = sent("@deploy", "#deploy", 100);
        post.channel = Channel::Group("deploy".into());
        assert!(sent("-a", "s1", 101).is_beside(&post) && !post.is_beside(&sent("-a", "s1", 101)), "the DM goes beside the post");
        assert!(!sent("-a", "s1", 130).is_beside(&post), "a later send");
    }

    /// A claude's line that claims a human envelope with the person's id is
    /// not the person's own send: the sender must be a human.
    #[test]
    fn a_claude_with_a_human_envelope_is_not_the_person() {
        let root = tempdir_like();
        let d = root.join("-work-alpha");
        fs::create_dir_all(&d).unwrap();
        let env = agent_identity::Envelope { from_kind: Some("human"), from_id: Some(&human_member_id()), on_behalf_of: None, to: Some("s1") };
        let line = agent_identity::signal::format_tagged("claude:abc", "alpha", "/work/alpha", &env, None, "hello");
        let sig = parse_file(&tmp_signal(&d, "forged", &line), &own()).unwrap();
        assert_eq!(sig.channel, Channel::Elsewhere("s1".into()));
        assert_eq!(sig.tray, "-work-alpha", "the tray it was read from");
    }

    /// The chat leaves a system signal on the event lane out of every view,
    /// shows one on the message lane without its tags, and reads a line
    /// from before the system sender as it did.
    #[test]
    fn an_event_lane_system_signal_is_left_out_of_the_chat() {
        let root = tempdir_like();
        let d = root.join("-home-me-proj");
        fs::create_dir_all(&d).unwrap();
        let event = "system:git|proj|/home/me/proj|from_kind:system|from_id:git|to:s1|lane:event|expires:1790003600|branch switched to main";
        assert!(parse_file(&tmp_signal(&d, "git-1-0", event), &own()).is_none());
        let untagged = "system:git|proj|/home/me/proj|from_kind:system|from_id:git|to:s1|a report with no lane tag";
        assert!(parse_file(&tmp_signal(&d, "git-2-0", untagged), &own()).is_none(), "a system signal with no lane rides the event lane");

        let notice = "system:ways-update|proj|/home/me/proj|from_kind:system|from_id:ways-update|to:s1|lane:message|agent-ways has a newer release";
        let sig = parse_file(&tmp_signal(&d, "ways-update-1-0", notice), &own()).expect("a message-lane system signal is shown");
        assert_eq!((sig.from.as_str(), sig.message.as_str()), ("system:ways-update", "agent-ways has a newer release"));
        assert_eq!(sig.channel, Channel::Direct("s1".into()));

        let older = "claude:abc|proj|/home/x|from_kind:agent|from_id:abc|to:s1|lane:event|still a peer's words";
        let sig = parse_file(&tmp_signal(&d, "abc-1-0", older), &own()).expect("an agent's line is shown");
        assert_eq!((sig.from.as_str(), sig.message.as_str()), ("claude:abc", "lane:event|still a peer's words"));
    }

    #[test]
    fn encode_cwd_is_the_attend_key() {
        // The name attend::util::encode_project and the peer sensor use
        // for a cwd's tray; drift here breaks direct routing silently.
        assert_eq!(encode_cwd("/srv/my proj"), "-srv-my-proj-bte5w6");
        assert_eq!(encode_cwd(""), "");
    }

    #[test]
    fn cwd_dir_is_under_signals_base() {
        // Point $HOME and the state home at a temp dir so signals_base
        // resolves there.
        let _env = crate::test_dir::env_lock();
        let home = tempdir_like();
        std::env::set_var("HOME", &*home);
        std::env::set_var("XDG_STATE_HOME", home.join(".local").join("state"));
        let d = cwd_dir("/home/aaron/proj");
        assert!(
            d.starts_with(signals_base()),
            "cwd_dir {d:?} should live under {:?}",
            signals_base()
        );
        assert_eq!(
            d.file_name().and_then(|s| s.to_str()),
            Some("-home-aaron-proj-wjpr18")
        );
    }

    fn tempdir_like() -> crate::test_dir::TestDir {
        crate::test_dir::unique("signal")
    }

    /// A body over the shared 64 KiB limit is refused and nothing is
    /// written; one at the limit goes out (ADR-412).
    #[test]
    fn a_body_over_the_limit_is_refused_and_nothing_is_written() {
        let dir = tempdir_like();
        let max = agent_identity::signal::MAX_MESSAGE_BYTES;
        let err = write_signal(&dir, &"x".repeat(max + 1), "*").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert!(err.to_string().contains("64 KiB"), "{err}");
        assert!(!dir.exists() || fs::read_dir(&dir).unwrap().next().is_none(), "nothing written");
        write_signal(&dir, &"x".repeat(max), "*").unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}
