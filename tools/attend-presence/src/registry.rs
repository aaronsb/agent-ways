// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! attend's registry of sessions, for every harness.
//!
//! A session registers with its harness, its native id and the directory
//! it works in. attend gives it a member id ([`member_id`]) and keeps a
//! record of the binding: harness, native id, the origin fixed at the first
//! registration, and when attend first saw it. The record is the reverse
//! index and the collision check, and it lives under attend's durable root
//! ([`crate::cache::durable_dir`]) so a cleared cache keeps every session's
//! id and origin. The spike wrote the same record under `<cache>/harness`;
//! it is read where no durable record stands, and adopted at the next
//! registration.
//!
//! Each registration takes the next connection generation of its member,
//! kept in a lease under the cache, which is disposable. A renewal and an
//! end name the generation they act for, and one from an older attachment
//! is ignored, so a late exit cannot end a session that was resumed in the
//! meantime. The lease is fresh while it or the member's heartbeat is
//! within the harness's [`lease_ttl`]; [`crate::presence`] turns the lease
//! and the adapters' evidence into live, offline or ended.
//!
//! [`Registered`] is the generic resolver: it reads each harness's
//! [`harness_api::Descriptor`], the variable a tool shell names its session
//! by, and binds the shell through this registry. It never reads the
//! working directory.
//!
//! References:
//! - ADR-420 item 2: Discover's answers, the descriptor, the generation.
//! - ADR-420 item 3: member ids, the mapping record and the collision check.
//! - ADR-420 item 4: the binding under the state directory; leases under
//!   the cache.
//! - ADR-420 item 8: the spike branch, whose records stay readable.

use harness_api::{Discover, HarnessKind, IdError, MemberId, NativeId, Resolution, SessionRef};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a registered session of a harness other than Claude Code stays
/// live after its last heartbeat or renewal. Its hooks run only while it
/// works, so a session waiting for its operator touches nothing; 30 minutes
/// holds its name through an ordinary pause.
pub const GRACE: Duration = Duration::from_secs(30 * 60);

/// How long after its end a session's lease is kept, and the session is
/// listed among the members: as long as the instance registry keeps an
/// idle name.
pub const PRUNE_AFTER: Duration = Duration::from_secs(7 * 86_400);

/// How long a lease of `harness` stays fresh after its last renewal or
/// heartbeat: [`GRACE`], or for Claude Code the sensor host's
/// [`crate::heartbeat::DEFAULT_GRACE`], since its adapter corroborates a
/// quiet session by its process, so its liveness does not change.
///
/// References:
/// - ADR-420 item 4: the Claude Code adapter derives its lease from the
///   heartbeat and the process check.
pub fn lease_ttl(harness: HarnessKind) -> Duration {
    match harness {
        HarnessKind::ClaudeCode => crate::heartbeat::DEFAULT_GRACE,
        _ => GRACE,
    }
}

/// The member id of session `native_id` of `harness`: a Claude Code
/// session's own id, which must be UUID-shaped, or [`MemberId::derive`] for
/// any other harness.
///
/// References:
/// - ADR-420 item 3: Claude Code ids are unchanged.
pub fn member_id(harness: HarnessKind, native_id: &NativeId) -> Result<MemberId, IdError> {
    match harness {
        HarnessKind::ClaudeCode => MemberId::parse(native_id.as_str()),
        _ => Ok(MemberId::derive(harness, native_id)),
    }
}

/// What attend records for a registered session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub member_id: MemberId,
    pub harness: HarnessKind,
    pub native_id: NativeId,
    /// The normalized origin, fixed at the first registration.
    pub origin: String,
    /// When attend first saw the session, in seconds since the epoch.
    pub first_seen: u64,
    /// When its last attachment ended, in seconds since the epoch; `None`
    /// while one stands. Kept here, beside the binding, so an ended session
    /// stays ended once its disposable lease is gone.
    pub ended: Option<u64>,
}

impl Record {
    fn render(&self) -> String {
        let ended = self.ended.map(|t| format!("ended {t}\n")).unwrap_or_default();
        format!("harness {}\nnative {}\norigin {}\nfirst_seen {}\n{ended}", self.harness, self.native_id, self.origin, self.first_seen)
    }

    /// The record for `member_id` in `text`, in the spike's line format,
    /// which this keeps.
    fn parse(member_id: &MemberId, text: &str) -> Option<Self> {
        let field = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' '));
        Some(Record {
            member_id: member_id.clone(),
            harness: field("harness")?.parse().ok()?,
            native_id: NativeId::new(field("native")?).ok()?,
            origin: field("origin")?.to_string(),
            first_seen: field("first_seen")?.parse().ok()?,
            ended: field("ended").and_then(|t| t.parse().ok()),
        })
    }

    fn names(&self, harness: HarnessKind, native_id: &NativeId) -> bool {
        self.harness == harness && &self.native_id == native_id
    }

    pub fn session(&self) -> SessionRef {
        SessionRef { harness: self.harness, native_id: self.native_id.clone(), member_id: self.member_id.clone(), origin: self.origin.clone() }
    }
}

/// Why a registration or an end was refused.
#[derive(Debug)]
pub enum RegisterError {
    Id(IdError),
    /// The working directory is empty or holds a control character.
    BadOrigin,
    /// The member id is already mapped to another (harness, native id).
    Collision(Record),
    /// An end names a session that never registered.
    NotRegistered,
    /// The durable record of the member id does not parse. It is left as it
    /// is: rewriting it could lose the first origin it holds.
    Corrupt(PathBuf),
    Io(io::Error),
}

impl std::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Id(e) => write!(f, "{e}"),
            Self::BadOrigin => f.write_str("the working directory is empty or holds a control character"),
            Self::Collision(r) => write!(f, "member id {} already maps to {} session {}; refusing to map it to another", r.member_id, r.harness, r.native_id),
            Self::NotRegistered => f.write_str("no such session has registered"),
            Self::Corrupt(path) => write!(f, "the registry record {} does not parse; fix or remove it, then register again", path.display()),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for RegisterError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<IdError> for RegisterError {
    fn from(e: IdError) -> Self {
        Self::Id(e)
    }
}

/// A member's presence lease: the generation of its latest registration,
/// whether that attachment has ended, and the process its adapter saw run
/// it, as the adapter wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lease {
    pub generation: u64,
    pub ended: bool,
    /// The attachment's process, in a form only its adapter reads (for
    /// Claude Code, its pid and start). `None` where no adapter saw one.
    pub process: Option<String>,
}

impl Lease {
    fn parse(text: &str) -> Lease {
        let generation = text.lines().find_map(|l| l.strip_prefix("generation ")?.parse().ok()).unwrap_or(0);
        let process = text.lines().find_map(|l| l.strip_prefix("process ")).map(str::to_string);
        Lease { generation, ended: text.lines().any(|l| l == "ended"), process }
    }

    fn render(&self) -> String {
        let process = self.process.as_ref().map(|p| format!("process {p}\n")).unwrap_or_default();
        format!("generation {}\n{process}{}", self.generation, if self.ended { "ended\n" } else { "" })
    }
}

/// What a renewal did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renew {
    /// The lease of this generation is fresh again.
    Renewed,
    /// A later attachment registered since; this one renews nothing.
    Superseded { current: u64 },
    /// The attachment has ended; a renewal does not undo an end.
    Ended,
}

/// What an end did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The attachment of this generation ended.
    Ended(u64),
    /// The end named an older attachment than the current one, and was
    /// ignored.
    Ignored { current: u64 },
}

/// Where the registry lives: the durable records, the leases, and the
/// spike's records.
#[derive(Clone, Debug)]
pub struct Registry {
    members: PathBuf,
    leases: PathBuf,
    spike: PathBuf,
    heartbeats: PathBuf,
}

impl Registry {
    /// The registry under attend's durable and cache roots.
    pub fn user() -> Self {
        Self::at(&crate::cache::durable_dir(), &crate::cache::dir())
    }

    /// The registry with its durable root at `durable` and its cache root
    /// at `cache`.
    pub fn at(durable: &Path, cache: &Path) -> Self {
        Self { members: durable.join("members"), leases: cache.join("leases"), spike: cache.join("harness"), heartbeats: cache.join("heartbeat") }
    }

    /// The record of `member_id`: the durable one, else, where no durable
    /// file stands, the spike's. A durable file that does not parse gives
    /// none ([`Self::corrupt`]).
    pub fn read(&self, member_id: &str) -> Option<Record> {
        let id = MemberId::parse(member_id).ok()?;
        let read = |dir: &Path| Record::parse(&id, &std::fs::read_to_string(dir.join(id.as_str())).ok()?);
        match self.members.join(id.as_str()).exists() {
            true => read(&self.members),
            false => read(&self.spike),
        }
    }

    /// The durable file of `member_id`, when it stands and does not parse.
    pub fn corrupt(&self, member_id: &MemberId) -> Option<PathBuf> {
        let path = self.members.join(member_id.as_str());
        (path.exists() && self.read(member_id.as_str()).is_none()).then_some(path)
    }

    /// The lease of `member_id`; the default when none is kept.
    pub fn lease(&self, member_id: &MemberId) -> Lease {
        std::fs::read_to_string(self.leases.join(member_id.as_str())).map(|t| Lease::parse(&t)).unwrap_or_default()
    }

    /// Register session `native_id` of `harness`, working at `cwd`: record
    /// the binding unless one stands, and take the next generation. A
    /// resume finds its record and keeps the origin and first sighting
    /// recorded then; a record only the spike wrote is copied to the
    /// durable root as it is. A member id mapped to another pair is
    /// refused.
    pub fn register(&self, harness: HarnessKind, native_id: &str, cwd: &str) -> Result<(Record, u64), RegisterError> {
        self.attach(harness, native_id, cwd, None, false).map(|(record, generation, _)| (record, generation))
    }

    /// [`Self::register`] as a new attachment run by `process`, which its
    /// adapter judges once the session's record is gone.
    pub fn register_in(&self, harness: HarnessKind, native_id: &str, cwd: &str, process: Option<&str>) -> Result<(Record, u64), RegisterError> {
        self.attach(harness, native_id, cwd, process, false).map(|(record, generation, _)| (record, generation))
    }

    /// Register session `native_id` of `harness` unless its current
    /// attachment stands, which is renewed instead: a caller that runs
    /// often, such as each attend command of a session or a roster build,
    /// keeps the generation a sensor host or a hook registered. The check
    /// and the registration hold the registry's lock together, so two
    /// callers that find no attachment register one. Returns the record,
    /// the generation, and whether this call registered.
    ///
    /// `process` is the session's process as its adapter sees it now; an
    /// attachment that names another process is a new one. A standing
    /// attachment renewed within half its [`lease_ttl`] is left as it is,
    /// with no lock taken and nothing written.
    pub fn ensure(&self, harness: HarnessKind, native_id: &str, cwd: &str, process: Option<&str>) -> Result<(Record, u64, bool), RegisterError> {
        if let Ok(id) = NativeId::new(native_id).map_err(RegisterError::from).and_then(|n| member_id(harness, &n).map_err(RegisterError::from)) {
            let lease = self.lease(&id);
            let renewed = std::fs::metadata(self.leases.join(id.as_str())).and_then(|m| m.modified()).ok();
            let recent = renewed.and_then(|t| std::time::SystemTime::now().duration_since(t).ok()).is_some_and(|age| age < lease_ttl(harness) / 2);
            let same = process.is_none() || lease.process.as_deref() == process;
            if recent && same && lease.generation > 0 && !lease.ended {
                if let Some(record) = self.read(id.as_str()).filter(|r| r.harness == harness && r.native_id.as_str() == native_id && r.ended.is_none()) {
                    return Ok((record, lease.generation, false));
                }
            }
        }
        self.attach(harness, native_id, cwd, process, true)
    }

    /// [`Self::register`], or with `keep` [`Self::ensure`], under the lock.
    fn attach(&self, harness: HarnessKind, native_id: &str, cwd: &str, process: Option<&str>, keep: bool) -> Result<(Record, u64, bool), RegisterError> {
        let native_id = NativeId::new(native_id)?;
        if cwd.trim().is_empty() || cwd.chars().any(char::is_control) {
            return Err(RegisterError::BadOrigin);
        }
        let id = member_id(harness, &native_id)?;
        std::fs::create_dir_all(&self.members)?;
        std::fs::create_dir_all(&self.leases)?;
        let _lock = agent_settings::writer::Lock::acquire(&self.members.join(".edit"))?;
        let durable = self.members.join(id.as_str());
        if let Some(path) = self.corrupt(&id) {
            return Err(RegisterError::Corrupt(path));
        }
        let record = match self.read(id.as_str()) {
            Some(r) if !r.names(harness, &native_id) => return Err(RegisterError::Collision(r)),
            Some(r) => r,
            None => Record { member_id: id.clone(), harness, native_id, origin: crate::session::normalize_origin(cwd), first_seen: now_secs(), ended: None },
        };
        let standing = self.lease(&id);
        let path = self.leases.join(id.as_str());
        // A standing attachment of the same process is renewed; one that
        // named no process learns it. An attachment the durable record
        // says ended does not stand, whatever the lease says.
        let same = process.is_none() || standing.process.is_none() || standing.process.as_deref() == process;
        if keep && standing.generation > 0 && !standing.ended && same && record.ended.is_none() {
            if standing.process.is_none() && process.is_some() {
                let learned = Lease { process: process.map(str::to_string), ..standing.clone() };
                agent_settings::writer::write_atomic(&path, learned.render())?;
            } else {
                std::fs::File::options().write(true).open(&path)?.set_modified(std::time::SystemTime::now())?;
            }
            return Ok((record, standing.generation, false));
        }
        // A new attachment: the session is not ended any more.
        if !durable.exists() || record.ended.is_some() {
            let record = Record { ended: None, ..record.clone() };
            agent_settings::writer::write_atomic(&durable, record.render())?;
        }
        let record = Record { ended: None, ..record };
        let lease = Lease { generation: standing.generation + 1, ended: false, process: process.map(str::to_string) };
        agent_settings::writer::write_atomic(&path, lease.render())?;
        Ok((record, lease.generation, true))
    }

    /// Renew the lease of `native_id`'s attachment `generation`: it is
    /// fresh from now. An older generation, or an ended attachment, renews
    /// nothing.
    pub fn renew(&self, harness: HarnessKind, native_id: &str, generation: u64) -> Result<Renew, RegisterError> {
        let id = member_id(harness, &NativeId::new(native_id)?)?;
        let lease = self.lease(&id);
        if lease.generation != generation {
            return Ok(Renew::Superseded { current: lease.generation });
        }
        if lease.ended {
            return Ok(Renew::Ended);
        }
        let file = std::fs::File::options().write(true).open(self.leases.join(id.as_str()))?;
        file.set_modified(std::time::SystemTime::now())?;
        Ok(Renew::Renewed)
    }

    /// End session `native_id` of `harness`: the attachment of
    /// `generation`, or the current one when none is named. An end for
    /// another generation than the current one is ignored. A session of a
    /// harness other than Claude Code loses its heartbeat, so it is no
    /// longer live; a Claude Code session's liveness stays with its process.
    pub fn end(&self, harness: HarnessKind, native_id: &str, generation: Option<u64>) -> Result<End, RegisterError> {
        let native_id = NativeId::new(native_id)?;
        let id = member_id(harness, &native_id)?;
        std::fs::create_dir_all(&self.members)?;
        let _lock = agent_settings::writer::Lock::acquire(&self.members.join(".edit"))?;
        if !self.read(id.as_str()).is_some_and(|r| r.names(harness, &native_id)) {
            return Err(RegisterError::NotRegistered);
        }
        let lease = self.lease(&id);
        let generation = generation.unwrap_or(lease.generation);
        if generation != lease.generation {
            return Ok(End::Ignored { current: lease.generation });
        }
        std::fs::create_dir_all(&self.leases)?;
        agent_settings::writer::write_atomic(&self.leases.join(id.as_str()), Lease { generation, ended: true, process: lease.process }.render())?;
        if let Some(record) = self.read(id.as_str()) {
            agent_settings::writer::write_atomic(&self.members.join(id.as_str()), Record { ended: Some(now_secs()), ..record }.render())?;
        }
        if harness != HarnessKind::ClaudeCode {
            crate::heartbeat::clear_in(&self.heartbeats, id.as_str())?;
        }
        Ok(End::Ended(generation))
    }

    /// Every registered session, durable and spike records alike, each
    /// once, except those whose last attachment ended over [`PRUNE_AFTER`]
    /// ago. A cleared cache drops no one: the records are under the state
    /// directory.
    pub fn members(&self) -> Vec<Record> {
        let mut ids: Vec<String> = [&self.members, &self.spike]
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(|entries| entries.flatten().filter_map(|e| e.file_name().into_string().ok()))
            .filter(|id| harness_api::is_member_id_shape(id))
            .collect();
        ids.sort();
        ids.dedup();
        let bound = now_secs().saturating_sub(PRUNE_AFTER.as_secs());
        ids.iter().filter_map(|id| self.read(id)).filter(|r| r.ended.is_none_or(|t| t > bound)).collect()
    }

    /// Remove the leases of attachments that ended longer ago than `age`.
    /// Their durable records stay, marked ended: the member id keeps its
    /// origin and stays ended, and a channel or an enrollment that names it
    /// still resolves.
    pub fn prune(&self, age: Duration) {
        let Ok(entries) = std::fs::read_dir(&self.leases) else { return };
        let now = std::time::SystemTime::now();
        for e in entries.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|a| a >= age);
            if old && std::fs::read_to_string(e.path()).is_ok_and(|t| Lease::parse(&t).ended) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Whether `record`'s lease is fresh: renewed, or its heartbeat
    /// touched, within [`lease_ttl`] of its harness.
    pub fn is_fresh(&self, record: &Record) -> bool {
        let ttl = lease_ttl(record.harness);
        let lease = std::fs::metadata(self.leases.join(record.member_id.as_str())).and_then(|m| m.modified()).ok();
        lease.is_some_and(|t| std::time::SystemTime::now().duration_since(t).map_or(true, |age| age < ttl))
            || crate::heartbeat::is_fresh_in(&self.heartbeats, record.member_id.as_str(), ttl)
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The generic resolver: binds this process's tool shell to a registered
/// session through each harness's descriptor. Only this process's own
/// environment can be read, so any other pid finds no harness here.
pub struct Registered {
    registry: Registry,
    env: fn(&str) -> Option<String>,
    sensor_started: fn(u32) -> bool,
}

impl Registered {
    /// Over attend's registry and this process's environment.
    pub fn user() -> Self {
        Self { registry: Registry::user(), env: |var| std::env::var(var).ok(), sensor_started: crate::session::started_by_sensor_command }
    }

    /// Over `registry`, reading variables through `env`, with no sensor
    /// command above.
    pub fn with(registry: Registry, env: fn(&str) -> Option<String>) -> Self {
        Self { registry, env, sensor_started: |_| false }
    }

    /// With `sensor_started` saying whether a sensor command started a pid.
    pub fn with_sensor_check(self, sensor_started: fn(u32) -> bool) -> Self {
        Self { sensor_started, ..self }
    }

    /// Resolve an MCP call against the same records as a tool shell.
    /// Missing or malformed metadata must never borrow a parent session.
    pub fn resolve_mcp(&self, harness: HarnessKind, native: Option<&str>) -> Resolution {
        self.bind(harness, "MCP metadata", native.unwrap_or_default())
    }

    /// Resolve a native id from a shell variable or MCP metadata.
    fn bind(&self, harness: HarnessKind, var: &str, native: &str) -> Resolution {
        let unbound = |reason: String| Resolution::Unbound { harness, reason };
        let Ok(native_id) = NativeId::new(native) else { return unbound(format!("{var} holds no session id")) };
        let Ok(id) = member_id(harness, &native_id) else { return unbound(format!("{var} holds no session id")) };
        if let Some(path) = self.registry.corrupt(&id) {
            return Resolution::Stale { harness, reason: format!("the registry record {} of {harness} session {native_id} does not parse", path.display()) };
        }
        match self.registry.read(id.as_str()) {
            None => unbound(format!(
                "this is {harness} session {native_id} ({var}), which has not registered with attend; run `attend session register --harness {harness} --session {native_id} --cwd <dir>` first"
            )),
            Some(r) if !r.names(harness, &native_id) => Resolution::Stale { harness, reason: format!("member id {id} is mapped to {} session {}", r.harness, r.native_id) },
            Some(r) if r.ended.is_some() || self.registry.lease(&id).ended => Resolution::Stale {
                harness,
                reason: format!("{harness} session {native_id} has ended; register it again with `attend session register` to send as it"),
            },
            Some(r) => Resolution::Bound(r.session()),
        }
    }
}

impl Discover for Registered {
    /// The session the first set descriptor variable names. A process a
    /// sensor command started finds no harness here, as the Claude Code
    /// walk finds none for it. Claude Code's resolver is asked first, so a
    /// Claude Code session's shell that inherited the variable stays the
    /// Claude Code session's.
    fn resolve(&self, pid: u32) -> Resolution {
        if pid != std::process::id() || (self.sensor_started)(pid) {
            return Resolution::NoHarness;
        }
        harness_api::DESCRIPTORS
            .iter()
            .find_map(|d| (self.env)(d.session_var).filter(|v| !v.trim().is_empty()).map(|v| self.bind(d.harness, d.session_var, &v)))
            .unwrap_or(Resolution::NoHarness)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The member the live Codex session took under the spike, and its
    /// thread.
    const SPIKE_MEMBER: &str = "6a6c93a6-4e04-5393-8b21-fc6fadddd562";
    const SPIKE_THREAD: &str = "01a276ed-7985-7fd3-949a-40ceeb61a9d6";

    struct Dirs(PathBuf);

    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp(tag: &str) -> (Dirs, Registry) {
        let root = std::env::temp_dir().join(format!("attend-registry-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let registry = Registry::at(&root.join("state"), &root.join("cache"));
        (Dirs(root), registry)
    }

    fn codex(id: &str) -> MemberId {
        MemberId::derive(HarnessKind::Codex, &NativeId::new(id).unwrap())
    }

    /// The id a Codex thread is known by is the one the spike gave it, and
    /// a Claude Code session keeps its own id.
    #[test]
    fn member_ids_match_the_spike_and_keep_claude_code_ids() {
        let native = NativeId::new("019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f").unwrap();
        assert_eq!(member_id(HarnessKind::Codex, &native).unwrap().as_str(), "91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f");
        assert_eq!(codex("t").as_str(), "274ec726-2eac-5e41-9527-1c12a18e508c", "the spike's own pinned id");
        assert_eq!(codex(SPIKE_THREAD).as_str(), SPIKE_MEMBER, "the live Codex session's id under the spike");
        let claude = NativeId::new("0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60").unwrap();
        assert_eq!(member_id(HarnessKind::ClaudeCode, &claude).unwrap().as_str(), claude.as_str());
        assert!(member_id(HarnessKind::ClaudeCode, &NativeId::new("sess-1").unwrap()).is_err());
    }

    /// A resume from another directory keeps the id, the origin and the
    /// first sighting, and takes the next generation.
    #[test]
    fn a_resume_from_another_directory_keeps_the_first_origin() {
        let (_d, reg) = temp("resume");
        let (first, g1) = reg.register(HarnessKind::Codex, "thread-1", "/w/proj/.claude/worktrees/x").unwrap();
        assert_eq!(first.origin, "/w/proj", "normalized like a Claude Code origin");
        let (again, g2) = reg.register(HarnessKind::Codex, "thread-1", "/elsewhere").unwrap();
        assert_eq!(again, first);
        assert_eq!((g1, g2), (1, 2));
    }

    /// The durable record outlives the cache: leases go, the binding stays.
    #[test]
    fn the_binding_survives_a_cleared_cache() {
        let (d, reg) = temp("cleared");
        let (first, _) = reg.register(HarnessKind::Codex, "thread-1", "/w/proj").unwrap();
        std::fs::remove_dir_all(d.0.join("cache")).unwrap();
        let (again, generation) = reg.register(HarnessKind::Codex, "thread-1", "/elsewhere").unwrap();
        assert_eq!(again.origin, "/w/proj");
        assert_eq!(again.first_seen, first.first_seen);
        assert_eq!(generation, 1, "the generation starts again with the lease");
    }

    /// A record only the spike wrote, under `<cache>/harness`, is read, and
    /// a registration copies it to the durable root with its origin.
    #[test]
    fn a_spike_record_is_read_and_adopted() {
        let (d, reg) = temp("spike");
        let spike = d.0.join("cache/harness");
        std::fs::create_dir_all(&spike).unwrap();
        std::fs::write(spike.join(SPIKE_MEMBER), format!("harness codex\nnative {SPIKE_THREAD}\norigin /w/spiked\nfirst_seen 7\n")).unwrap();
        assert_eq!(reg.read(SPIKE_MEMBER).map(|r| r.origin), Some("/w/spiked".to_string()));
        let (r, _) = reg.register(HarnessKind::Codex, SPIKE_THREAD, "/elsewhere").unwrap();
        assert_eq!((r.member_id.as_str(), r.origin.as_str(), r.first_seen), (SPIKE_MEMBER, "/w/spiked", 7));
        std::fs::remove_dir_all(&spike).unwrap();
        assert_eq!(reg.read(SPIKE_MEMBER).map(|r| r.origin), Some("/w/spiked".to_string()), "now durable");
    }

    #[test]
    fn a_collision_and_bad_fields_are_refused() {
        let (d, reg) = temp("collide");
        let members = d.0.join("state/members");
        std::fs::create_dir_all(&members).unwrap();
        std::fs::write(members.join(codex("thread-2").as_str()), "harness codex\nnative someone-else\norigin /w\nfirst_seen 1\n").unwrap();
        assert!(matches!(reg.register(HarnessKind::Codex, "thread-2", "/w"), Err(RegisterError::Collision(r)) if r.native_id.as_str() == "someone-else"));
        assert!(matches!(reg.register(HarnessKind::Codex, "", "/w"), Err(RegisterError::Id(_))));
        assert!(matches!(reg.register(HarnessKind::Codex, "t", ""), Err(RegisterError::BadOrigin)));
        assert!(matches!(reg.register(HarnessKind::ClaudeCode, "sess-1", "/w"), Err(RegisterError::Id(IdError::NotUuidShaped(_)))));
    }

    /// A late end from an older attachment does not end the session a
    /// resume registered since; an end of the current one does.
    #[test]
    fn a_late_end_from_an_older_generation_is_ignored() {
        let (_d, reg) = temp("late-end");
        let id = codex("thread-3");
        reg.register(HarnessKind::Codex, "thread-3", "/w").unwrap();
        reg.register(HarnessKind::Codex, "thread-3", "/w").unwrap();
        assert_eq!(reg.end(HarnessKind::Codex, "thread-3", Some(1)).unwrap(), End::Ignored { current: 2 });
        assert!(!reg.lease(&id).ended);
        assert_eq!(reg.end(HarnessKind::Codex, "thread-3", None).unwrap(), End::Ended(2));
        assert!(reg.lease(&id).ended);
        assert!(matches!(reg.end(HarnessKind::Codex, "never", None), Err(RegisterError::NotRegistered)));
        let (_, g3) = reg.register(HarnessKind::Codex, "thread-3", "/w").unwrap();
        assert_eq!((g3, reg.lease(&id).ended), (3, false), "a registration after an end starts a new attachment");
    }

    /// A Codex lease stays fresh through a quiet stretch longer than the
    /// sensor host's grace, up to [`GRACE`], by its heartbeat or its
    /// renewal; a Claude Code lease keeps the sensor host's grace.
    #[test]
    fn a_lease_is_fresh_within_its_harnesss_ttl() {
        let (d, reg) = temp("fresh");
        let (record, generation) = reg.register(HarnessKind::Codex, "thread-l", "/w").unwrap();
        let id = record.member_id.clone();
        let age = |dir: &str, ago: Duration| {
            let path = d.0.join("cache").join(dir).join(id.as_str());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let f = std::fs::File::options().create(true).truncate(false).write(true).open(path).unwrap();
            f.set_modified(std::time::SystemTime::now() - ago).unwrap();
        };
        age("leases", GRACE + Duration::from_secs(60));
        age("heartbeat", Duration::from_secs(600));
        assert!(reg.is_fresh(&record), "ten quiet minutes since the heartbeat");
        age("heartbeat", GRACE + Duration::from_secs(60));
        assert!(!reg.is_fresh(&record), "past the grace, both");
        assert_eq!(reg.renew(HarnessKind::Codex, "thread-l", generation).unwrap(), Renew::Renewed);
        assert!(reg.is_fresh(&record), "a renewal while idle");
        let claude = "0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60";
        let (claude, _) = reg.register(HarnessKind::ClaudeCode, claude, "/w").unwrap();
        let path = d.0.join("cache/leases").join(claude.member_id.as_str());
        std::fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(600)).unwrap();
        assert!(!reg.is_fresh(&claude), "a Claude Code lease keeps the sensor host's grace");
        assert_eq!(reg.members().iter().map(|r| r.harness).collect::<Vec<_>>().len(), 2);
    }

    /// A renewal names its attachment: an older one, or an ended one,
    /// renews nothing; `ensure` renews the standing attachment and
    /// registers only when none stands.
    #[test]
    fn a_renewal_from_an_older_attachment_renews_nothing() {
        let (_d, reg) = temp("renew");
        let (_, g1, fresh) = reg.ensure(HarnessKind::Codex, "thread-r", "/w/a", None).unwrap();
        assert_eq!((g1, fresh), (1, true));
        assert_eq!(reg.ensure(HarnessKind::Codex, "thread-r", "/w/b", None).unwrap().1, 1, "the standing attachment is kept");
        let (record, g2) = reg.register(HarnessKind::Codex, "thread-r", "/w/b").unwrap();
        assert_eq!((g2, record.origin.as_str()), (2, "/w/a"));
        assert_eq!(reg.renew(HarnessKind::Codex, "thread-r", 1).unwrap(), Renew::Superseded { current: 2 });
        reg.end(HarnessKind::Codex, "thread-r", Some(2)).unwrap();
        assert_eq!(reg.renew(HarnessKind::Codex, "thread-r", 2).unwrap(), Renew::Ended);
        let (_, g3, fresh) = reg.ensure(HarnessKind::Codex, "thread-r", "/w/c", None).unwrap();
        assert_eq!((g3, fresh), (3, true), "an ended attachment is registered again");
    }

    /// A durable record that does not parse refuses a registration, naming
    /// the file, and leaves it as it is; a shell naming it is stale, not
    /// bound to the spike's record behind it.
    #[test]
    fn a_corrupt_record_is_refused_and_kept() {
        let (d, reg) = temp("corrupt");
        let id = codex("thread-k");
        for dir in ["state/members", "cache/harness"] {
            std::fs::create_dir_all(d.0.join(dir)).unwrap();
        }
        let durable = d.0.join("state/members").join(id.as_str());
        std::fs::write(&durable, "harness codex\nnative thread-k\n").unwrap();
        std::fs::write(d.0.join("cache/harness").join(id.as_str()), "harness codex\nnative thread-k\norigin /w\nfirst_seen 1\n").unwrap();
        assert!(matches!(reg.register(HarnessKind::Codex, "thread-k", "/w"), Err(RegisterError::Corrupt(p)) if p == durable));
        assert_eq!(std::fs::read_to_string(&durable).unwrap(), "harness codex\nnative thread-k\n", "left as it was");
        assert_eq!(reg.read(id.as_str()), None);
        let shell = Registered::with(reg, |v| (v == "CODEX_THREAD_ID").then(|| "thread-k".to_string())).resolve(std::process::id());
        assert!(matches!(shell, Resolution::Stale { reason, .. } if reason.contains("does not parse")));
    }

    /// A process a sensor command started is not bound to the registered
    /// thread its variable names; the same shell without the sensor binds.
    #[test]
    fn a_sensor_commands_process_binds_no_thread() {
        let (d, reg) = temp("sensor");
        reg.register(HarnessKind::Codex, "thread-n", "/w").unwrap();
        let at = |sensor: fn(u32) -> bool| {
            Registered::with(Registry::at(&d.0.join("state"), &d.0.join("cache")), |v| (v == "CODEX_THREAD_ID").then(|| "thread-n".to_string()))
                .with_sensor_check(sensor)
                .resolve(std::process::id())
        };
        assert!(matches!(at(|_| false), Resolution::Bound(_)), "the positive control");
        assert_eq!(at(|_| true), Resolution::NoHarness);
    }

    /// A shell with no descriptor's variable finds no harness; one naming an
    /// unregistered session is unbound; a registered one binds to its
    /// member and origin; an ended one is stale; another pid is not read.
    #[test]
    fn the_descriptor_resolver_gives_each_answer() {
        let (d, reg) = temp("resolve");
        let at = |env: fn(&str) -> Option<String>| Registered::with(Registry::at(&d.0.join("state"), &d.0.join("cache")), env).resolve(std::process::id());
        assert_eq!(at(|_| None), Resolution::NoHarness);
        assert_eq!(at(|v| (v == "CODEX_THREAD_ID").then(|| " ".to_string())), Resolution::NoHarness, "an empty variable is unset");
        assert!(matches!(at(|v| (v == "CODEX_THREAD_ID").then(|| "thread-4".to_string())), Resolution::Unbound { harness: HarnessKind::Codex, reason } if reason.contains("has not registered")));
        reg.register(HarnessKind::Codex, "thread-4", "/w/codex-proj").unwrap();
        let bound = at(|v| (v == "CODEX_THREAD_ID").then(|| "thread-4".to_string()));
        assert_eq!(bound.session().map(|s| (s.member_id.clone(), s.origin.as_str())), Some((codex("thread-4"), "/w/codex-proj")));
        reg.end(HarnessKind::Codex, "thread-4", None).ok();
        assert!(matches!(at(|v| (v == "CODEX_THREAD_ID").then(|| "thread-4".to_string())), Resolution::Stale { .. }));
        let other = Registered::with(reg, |_| Some("thread-4".to_string())).resolve(1);
        assert_eq!(other, Resolution::NoHarness, "another process's environment is not ours to read");
    }
}
