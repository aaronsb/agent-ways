// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Who is on attend: the roster, and whether a member is live, offline or
//! ended.
//!
//! attend's registry ([`crate::registry`]) is the one record of every
//! session, of every harness. A registered session is:
//!
//! - **live** while its lease is fresh ([`Registry::is_fresh`]), or while
//!   its adapter sees its process run;
//! - **offline** when the lease has lapsed and nothing ended it: it keeps
//!   its member id, origin, enrollment, channels and mail;
//! - **ended** after an end of its current attachment, or once its adapter
//!   saw its process exit.
//!
//! An adapter ([`harness_api::Lifecycle`]) reads its harness's own files
//! and processes; this module reads none. A binary's composition root
//! installs the adapters it links ([`install`]). Without one, as in a
//! library's tests, a session is judged by its lease alone.
//!
//! Before the roster is read, each adapter's running sessions are
//! registered ([`Mesh::reconcile`]): a session started before an upgrade,
//! or one that never ran attend, is on the roster with the name it held. A
//! running session whose id the registry cannot hold (an id that is not
//! UUID-shaped, which only test fixtures write) is listed from its
//! adapter's sighting, live while it runs.
//!
//! An id the registry does not hold, such as a person in attend-chat or a
//! session on another host, keeps the rules it had: its heartbeat, the
//! process its enrollment names, and what an adapter saw.
//!
//! References:
//! - ADR-420 item 4: the registry is the one record; live, offline, ended;
//!   reconciliation before the cutover; a sweep removes ended members.

use crate::registry::{RegisterError, Registry};
use harness_api::{Evidence, HarnessKind, Lifecycle, Presence};
use std::collections::HashSet;
use std::sync::OnceLock;

static ADAPTERS: OnceLock<Vec<Box<dyn Lifecycle>>> = OnceLock::new();

pub use crate::registry::PRUNE_AFTER;
static RECONCILED: OnceLock<()> = OnceLock::new();

/// Install the adapters this binary links. Its composition root calls this
/// once, before any roster or liveness question; a later call changes
/// nothing.
///
/// References:
/// - ADR-420 item 1: only a binary's composition root chooses adapters.
pub fn install(adapters: Vec<Box<dyn Lifecycle>>) {
    let _ = ADAPTERS.set(adapters);
}

/// One session on the roster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub member_id: String,
    pub harness: HarnessKind,
    /// The origin recorded at its first registration.
    pub origin: String,
    pub presence: Presence,
}

/// The registry and the adapters, asked together.
pub struct Mesh<'a> {
    registry: Registry,
    adapters: &'a [Box<dyn Lifecycle>],
}

impl Mesh<'static> {
    /// attend's own registry and the installed adapters. The first call in
    /// a process with adapters reconciles once, so a liveness question
    /// asked before any roster build still finds the running sessions
    /// registered.
    pub fn user() -> Self {
        let mesh = Self::installed();
        if !mesh.adapters.is_empty() {
            RECONCILED.get_or_init(|| {
                mesh.reconcile();
            });
        }
        mesh
    }

    fn installed() -> Self {
        Mesh { registry: Registry::user(), adapters: ADAPTERS.get().map_or(&[], Vec::as_slice) }
    }
}

impl<'a> Mesh<'a> {
    pub fn new(registry: Registry, adapters: &'a [Box<dyn Lifecycle>]) -> Self {
        Mesh { registry, adapters }
    }

    /// The installed adapter of `harness`.
    fn adapter(&self, harness: HarnessKind) -> Option<&dyn Lifecycle> {
        self.adapters.iter().find(|a| a.harness() == harness).map(|a| a.as_ref())
    }

    /// What the adapters' evidence says of `member_id`, registered with
    /// `process`: the adapter of `harness`, or with none named, the first
    /// adapter that knows it.
    fn evidence(&self, harness: Option<HarnessKind>, member_id: &str, process: Option<&str>) -> Evidence {
        self.adapters
            .iter()
            .filter(|a| harness.is_none_or(|h| a.harness() == h))
            .map(|a| a.evidence(member_id, process))
            .find(|e| *e != Evidence::Unknown)
            .unwrap_or(Evidence::Unknown)
    }

    /// Where registered session `record` stands: ended once its current
    /// attachment ended, or once its adapter sees its process gone, which
    /// a fresh lease does not outweigh; live while its lease is fresh or
    /// its adapter sees it run; offline where no adapter can tell.
    fn presence_of(&self, record: &crate::registry::Record) -> Presence {
        let lease = self.registry.lease(&record.member_id);
        if lease.ended || record.ended.is_some() {
            return Presence::Ended;
        }
        match self.evidence(Some(record.harness), record.member_id.as_str(), lease.process.as_deref()) {
            Evidence::Exited => Presence::Ended,
            _ if self.registry.is_fresh(record) => Presence::Live,
            Evidence::Running => Presence::Live,
            Evidence::Unknown => Presence::Offline,
        }
    }

    /// Where `member_id` stands; `None` when the registry does not hold it.
    pub fn presence(&self, member_id: &str) -> Option<Presence> {
        self.registry.read(member_id).map(|r| self.presence_of(&r))
    }

    /// Register each session an adapter sees running that attend does not
    /// hold, or whose attachment ended, and end each held attachment whose
    /// recorded process its adapter sees gone, with nothing else of it
    /// running. An attachment is ended only from its own process: a
    /// judgement from other evidence holds for one read and is not written.
    /// Leases of attachments that ended over [`PRUNE_AFTER`] ago are pruned.
    /// Idempotent: a session already held keeps its generation. Returns the
    /// running sessions the registry cannot hold.
    ///
    /// References:
    /// - ADR-420 item 4: the Claude Code adapter registers the sessions
    ///   already running, so an upgrade without a restart loses no one.
    pub fn reconcile(&self) -> Vec<Member> {
        let mut unheld = Vec::new();
        for adapter in self.adapters {
            let harness = adapter.harness();
            for s in adapter.running() {
                if let Err(RegisterError::Id(_)) = self.registry.ensure(harness, s.native_id.as_str(), &s.origin, s.process.as_deref()) {
                    let origin = crate::session::normalize_origin(&s.origin);
                    unheld.push(Member { member_id: s.native_id.to_string(), harness, origin, presence: Presence::Live });
                }
            }
        }
        for r in self.registry.members() {
            let lease = self.registry.lease(&r.member_id);
            let Some(process) = lease.process.as_deref().filter(|_| !lease.ended && r.ended.is_none()) else { continue };
            let Some(adapter) = self.adapter(r.harness) else { continue };
            if adapter.exited(process) && adapter.evidence(r.member_id.as_str(), Some(process)) == Evidence::Exited {
                let _ = self.registry.end(r.harness, r.native_id.as_str(), Some(lease.generation));
            }
        }
        self.registry.prune(PRUNE_AFTER);
        unheld
    }

    /// Every session on attend that has not ended, after [`Self::reconcile`]:
    /// the registered ones, live or offline, and the running ones the
    /// registry cannot hold.
    pub fn roster(&self) -> Vec<Member> {
        let unheld = self.reconcile();
        let mut out: Vec<Member> = self
            .registry
            .members()
            .into_iter()
            .map(|r| Member { presence: self.presence_of(&r), member_id: r.member_id.to_string(), harness: r.harness, origin: r.origin })
            .filter(|m| m.presence != Presence::Ended)
            .collect();
        let held: HashSet<String> = out.iter().map(|m| m.member_id.clone()).collect();
        out.extend(unheld.into_iter().filter(|m| !held.contains(&m.member_id)));
        out
    }

    /// Whether `member_id` is live. A registered session is live as its
    /// presence says. Another id is live while it is in `running`, its
    /// heartbeat is within [`crate::heartbeat::DEFAULT_GRACE`] (a person in
    /// attend-chat, a session on another host), or it listens in a process
    /// that still runs.
    pub fn alive(&self, member_id: &str, running: &HashSet<String>) -> bool {
        if let Some(p) = self.presence(member_id) {
            return p == Presence::Live;
        }
        running.contains(member_id)
            || crate::heartbeat::is_fresh(member_id, crate::heartbeat::DEFAULT_GRACE)
            || crate::enrollment::process_is_live(member_id)
    }

    /// Whether an adapter sees `member_id`'s process run, registered or
    /// not.
    pub fn runs(&self, member_id: &str) -> bool {
        self.evidence(None, member_id, None) == Evidence::Running
    }

    /// Whether a membership sweep keeps `member_id`: a registered session
    /// until it ends, offline included, and another id while it is live.
    ///
    /// References:
    /// - ADR-420 item 4: a sweep removes a member whose session has ended,
    ///   not one that is offline.
    pub fn holds(&self, member_id: &str) -> bool {
        match self.presence(member_id) {
            Some(p) => p != Presence::Ended,
            None => self.alive(member_id, &HashSet::new()),
        }
    }

    /// Whether `member_id` is known to have exited: a registered session
    /// that ended, or another id that is not live and whose process this
    /// host saw exit.
    pub fn has_exited(&self, member_id: &str) -> bool {
        if let Some(p) = self.presence(member_id) {
            return p == Presence::Ended;
        }
        if self.alive(member_id, &HashSet::new()) {
            return false;
        }
        match self.evidence(None, member_id, None) {
            Evidence::Exited => true,
            Evidence::Running => false,
            Evidence::Unknown => crate::enrollment::process_has_exited(member_id),
        }
    }

    /// Whether `member_id` has gone for good: a registered session that
    /// ended (an offline one has not), or another id that exited, or that
    /// nothing here speaks for and whose heartbeat, if any, is past
    /// [`crate::UNJUDGED_HOLD`].
    pub fn gone(&self, member_id: &str) -> bool {
        if let Some(p) = self.presence(member_id) {
            return p == Presence::Ended;
        }
        if self.has_exited(member_id) {
            return true;
        }
        if self.alive(member_id, &HashSet::new()) || self.evidence(None, member_id, None) == Evidence::Running {
            return false;
        }
        crate::heartbeat::last_seen(member_id)
            .is_none_or(|t| std::time::SystemTime::now().duration_since(t).unwrap_or_default() >= crate::UNJUDGED_HOLD)
    }

    /// The trays of the projects where a registered session that has not
    /// ended works: such a tray outlives every other test of its project.
    ///
    /// References:
    /// - ADR-420 item 4: a tray lives while any adapter has a live or
    ///   offline session in its project.
    pub fn kept_trays(&self) -> HashSet<String> {
        self.registry.members().iter().filter(|r| self.presence_of(r) != Presence::Ended).map(|r| crate::key::attend_key(&r.origin)).collect()
    }
}

/// [`Mesh::roster`] over attend's registry and the installed adapters.
pub fn roster() -> Vec<Member> {
    Mesh::user().roster()
}

/// [`Mesh::reconcile`] over attend's registry and the installed adapters,
/// as a sensor host does when it starts.
pub fn reconcile() {
    let mesh = Mesh::installed();
    if !mesh.adapters.is_empty() {
        mesh.reconcile();
        let _ = RECONCILED.set(());
    }
}

/// [`Mesh::runs`] over the installed adapters.
pub fn runs(member_id: &str) -> bool {
    Mesh::user().runs(member_id)
}

/// [`Mesh::kept_trays`] over attend's registry and the installed adapters.
pub fn kept_trays() -> HashSet<String> {
    Mesh::user().kept_trays()
}

/// [`Mesh::holds`] over attend's registry and the installed adapters.
pub fn holds(member_id: &str) -> bool {
    Mesh::user().holds(member_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::{NativeId, Sighting};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    type Shared<T> = Arc<Mutex<Vec<T>>>;

    /// What a test sets on a [`Fake`]: the evidence per member id, the
    /// sessions running, and the recorded processes that are gone.
    #[derive(Clone, Default)]
    struct Set {
        evidence: Shared<(String, Evidence)>,
        running: Shared<(String, String)>,
        gone: Shared<String>,
    }

    /// An adapter whose evidence, running sessions and gone processes a
    /// test sets through the [`Set`] [`fake`] returns.
    struct Fake {
        harness: HarnessKind,
        set: Set,
    }

    fn fake(harness: HarnessKind) -> (Box<dyn Lifecycle>, Set) {
        let set = Set::default();
        (Box::new(Fake { harness, set: set.clone() }), set)
    }

    impl Lifecycle for Fake {
        fn harness(&self) -> HarnessKind {
            self.harness
        }
        fn evidence(&self, member_id: &str, _process: Option<&str>) -> Evidence {
            self.set.evidence.lock().unwrap().iter().find(|(id, _)| id == member_id).map_or(Evidence::Unknown, |(_, e)| *e)
        }
        fn exited(&self, process: &str) -> bool {
            self.set.gone.lock().unwrap().iter().any(|p| p == process)
        }
        fn running(&self) -> Vec<Sighting> {
            let sighting = |(id, origin): &(String, String)| Sighting { native_id: NativeId::new(id.as_str()).unwrap(), origin: origin.clone(), process: None };
            self.set.running.lock().unwrap().iter().map(sighting).collect()
        }
    }

    struct Root(PathBuf);

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn root(tag: &str) -> (Root, Registry) {
        let root = std::env::temp_dir().join(format!("attend-presence-mesh-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let registry = Registry::at(&root.join("state"), &root.join("cache"));
        (Root(root), registry)
    }

    /// Date member `id`'s lease and heartbeat `ago` back.
    fn lapse(root: &Root, id: &str, ago: Duration) {
        for dir in ["leases", "heartbeat"] {
            let path = root.0.join("cache").join(dir).join(id);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let f = std::fs::File::options().create(true).truncate(false).write(true).open(path).unwrap();
            f.set_modified(SystemTime::now() - ago).unwrap();
        }
    }

    const CLAUDE: &str = "0b6f3a52-91c4-4d0e-8f7a-2c5d1e9b7a60";
    const HOUR: Duration = Duration::from_secs(3600);

    /// A crash: the adapter sees the session's process gone, which ends
    /// it at once, fresh lease or not; reconciliation writes the end only
    /// once the attachment's own recorded process is gone. One whose
    /// adapter can tell nothing goes offline when its lease lapses, and an
    /// end ends it. Both keep their member id and origin.
    #[test]
    fn a_crashed_session_ends_and_an_unjudged_one_goes_offline() {
        let (root, registry) = root("crash");
        let (claude, set) = fake(HarnessKind::ClaudeCode);
        let adapters = [claude];
        let mesh = Mesh::new(registry.clone(), &adapters);
        let (record, _) = registry.register_in(HarnessKind::ClaudeCode, CLAUDE, "/w/proj", Some("p1")).unwrap();
        let (codex, _) = registry.register(HarnessKind::Codex, "thread-c", "/w/proj").unwrap();
        *set.evidence.lock().unwrap() = vec![(CLAUDE.to_string(), Evidence::Running)];
        lapse(&root, CLAUDE, HOUR);
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Live), "the lease lapsed, and the process runs");

        *set.evidence.lock().unwrap() = vec![(CLAUDE.to_string(), Evidence::Exited)];
        registry.ensure(HarnessKind::ClaudeCode, CLAUDE, "/w/proj", None).unwrap();
        assert!(registry.is_fresh(&record));
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Ended), "the adapter saw the exit, fresh lease or not");
        assert!(mesh.gone(CLAUDE) && mesh.has_exited(CLAUDE));
        mesh.reconcile();
        assert!(!registry.lease(&record.member_id).ended, "another reader's view is not written as an end");
        set.gone.lock().unwrap().push("p1".to_string());
        mesh.reconcile();
        assert!(registry.lease(&record.member_id).ended, "the attachment's own process is gone: the end is written");

        let codex_id = codex.member_id.as_str();
        lapse(&root, codex_id, HOUR);
        assert_eq!(mesh.presence(codex_id), Some(Presence::Offline), "no adapter speaks for it");
        assert!(!mesh.gone(codex_id) && !mesh.alive(codex_id, &HashSet::new()) && mesh.holds(codex_id), "offline is neither live nor gone, and a sweep keeps it");
        registry.end(HarnessKind::Codex, "thread-c", None).unwrap();
        assert_eq!(mesh.presence(codex_id), Some(Presence::Ended));
        assert!(mesh.gone(codex_id) && !mesh.holds(codex_id));
        for id in [CLAUDE, codex_id] {
            assert_eq!(registry.read(id).map(|r| r.origin), Some("/w/proj".to_string()), "{id} keeps its member id and origin");
        }
    }

    /// An ended session stays ended once its old lease is pruned: the end
    /// is kept in its durable record, so it is still gone and no sweep
    /// keeps it, and past the bound it leaves the member list. A later
    /// registration of the same session clears the end.
    #[test]
    fn a_pruned_session_stays_ended_until_it_registers_again() {
        let (root, registry) = root("prune");
        let mesh = Mesh::new(registry.clone(), &[]);
        let (record, _) = registry.register(HarnessKind::Codex, "thread-p", "/w").unwrap();
        let id = record.member_id.as_str();
        registry.end(HarnessKind::Codex, "thread-p", None).unwrap();
        let lease = root.0.join("cache/leases").join(id);
        std::fs::File::options().write(true).open(&lease).unwrap().set_modified(SystemTime::now() - PRUNE_AFTER - HOUR).unwrap();
        registry.prune(PRUNE_AFTER);
        assert!(!lease.exists(), "the old lease is pruned");
        assert_eq!(mesh.presence(id), Some(Presence::Ended), "still ended with no lease");
        assert!(mesh.gone(id) && !mesh.holds(id) && mesh.has_exited(id));
        assert_eq!(registry.members().len(), 1, "a recent end is still listed");

        let durable = root.0.join("state/members").join(id);
        let text = std::fs::read_to_string(&durable).unwrap();
        let old = (SystemTime::now() - PRUNE_AFTER - HOUR).duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let dated: String = text.lines().map(|l| if l.starts_with("ended ") { format!("ended {old}\n") } else { format!("{l}\n") }).collect();
        std::fs::write(&durable, dated).unwrap();
        assert!(registry.members().is_empty(), "past the bound it leaves the list");
        assert_eq!(registry.read(id).map(|r| r.origin), Some("/w".to_string()), "the binding stays");

        registry.register(HarnessKind::Codex, "thread-p", "/elsewhere").unwrap();
        assert_eq!(mesh.presence(id), Some(Presence::Live), "a resume clears the end");
        assert_eq!(registry.read(id).map(|r| (r.origin, r.ended)), Some(("/w".to_string(), None)));
    }

    /// A cleared cache drops no one: an offline Codex session is still a
    /// member, offline, and its project's tray is still kept.
    #[test]
    fn a_cleared_cache_keeps_an_offline_session_and_its_tray() {
        let (root, registry) = root("cleared");
        let mesh = Mesh::new(registry.clone(), &[]);
        let (record, _) = registry.register(HarnessKind::Codex, "thread-o", "/w/codex-only").unwrap();
        std::fs::remove_dir_all(root.0.join("cache")).unwrap();
        let roster: Vec<(String, Presence)> = mesh.roster().into_iter().map(|m| (m.member_id, m.presence)).collect();
        assert_eq!(roster, [(record.member_id.to_string(), Presence::Offline)]);
        assert!(mesh.kept_trays().contains(&crate::key::attend_key("/w/codex-only")));
    }

    /// A session whose lease is renewed while it idles stays live past the
    /// lease's time to live, with no adapter to speak for it.
    #[test]
    fn a_lease_renewed_while_idle_stays_live() {
        let (root, registry) = root("idle");
        let (record, generation) = registry.register(HarnessKind::Codex, "thread-i", "/w").unwrap();
        let id = record.member_id.to_string();
        let mesh = Mesh::new(registry.clone(), &[]);
        for _ in 0..3 {
            lapse(&root, &id, crate::registry::GRACE + Duration::from_secs(60));
            assert_eq!(mesh.presence(&id), Some(Presence::Offline));
            assert_eq!(registry.renew(HarnessKind::Codex, "thread-i", generation).unwrap(), crate::registry::Renew::Renewed);
            assert_eq!(mesh.presence(&id), Some(Presence::Live), "renewed while idle");
        }
    }

    /// A resume from another directory takes a new generation; a late exit
    /// from the old attachment then ends nothing, and the origin is the
    /// first one.
    #[test]
    fn a_late_exit_from_the_old_attachment_leaves_the_resume_live() {
        let (_root, registry) = root("resume");
        let mesh = Mesh::new(registry.clone(), &[]);
        registry.register(HarnessKind::ClaudeCode, CLAUDE, "/w/first").unwrap();
        let (resumed, g2) = registry.register(HarnessKind::ClaudeCode, CLAUDE, "/w/elsewhere").unwrap();
        assert_eq!(registry.end(HarnessKind::ClaudeCode, CLAUDE, Some(1)).unwrap(), crate::registry::End::Ignored { current: g2 });
        assert_eq!(registry.renew(HarnessKind::ClaudeCode, CLAUDE, 1).unwrap(), crate::registry::Renew::Superseded { current: g2 });
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Live));
        assert_eq!(resumed.origin, "/w/first");
        assert_eq!(mesh.roster().iter().map(|m| (m.member_id.as_str(), m.origin.as_str(), m.presence)).collect::<Vec<_>>(), [(CLAUDE, "/w/first", Presence::Live)]);
    }

    /// Reconciliation registers what an adapter sees running, once: a
    /// second pass keeps the generation. A running session whose id cannot
    /// be a member id is listed unregistered; an ended one is left out.
    #[test]
    fn reconciliation_registers_running_sessions_once() {
        let (_root, registry) = root("reconcile");
        let (claude, set) = fake(HarnessKind::ClaudeCode);
        *set.running.lock().unwrap() = vec![(CLAUDE.to_string(), "/w/proj/.claude/worktrees/x".to_string()), ("sess-fixture".to_string(), "/w/other".to_string())];
        let adapters = [claude];
        let mesh = Mesh::new(registry.clone(), &adapters);
        assert_eq!(mesh.presence(CLAUDE), None, "not registered before the pass");
        let roster = mesh.roster();
        let rows: Vec<(&str, &str, bool)> = roster.iter().map(|m| (m.member_id.as_str(), m.origin.as_str(), registry.read(&m.member_id).is_some())).collect();
        assert_eq!(rows, [(CLAUDE, "/w/proj", true), ("sess-fixture", "/w/other", false)]);
        mesh.reconcile();
        assert_eq!(registry.lease(&harness_api::MemberId::parse(CLAUDE).unwrap()).generation, 1, "a second pass keeps the attachment");
        registry.register(HarnessKind::Codex, "thread-e", "/w").unwrap();
        registry.end(HarnessKind::Codex, "thread-e", None).unwrap();
        assert!(!mesh.roster().iter().any(|m| m.harness == HarnessKind::Codex), "an ended session is off the roster");
    }

    /// A tray lives while a registered session that has not ended works in
    /// its project, live or offline.
    #[test]
    fn a_tray_lives_while_its_session_is_live_or_offline() {
        let (root, registry) = root("tray");
        let mesh = Mesh::new(registry.clone(), &[]);
        let tray = crate::key::attend_key("/w/codex-only");
        assert!(!mesh.kept_trays().contains(&tray));
        let (record, _) = registry.register(HarnessKind::Codex, "thread-t", "/w/codex-only").unwrap();
        assert!(mesh.kept_trays().contains(&tray), "live");
        lapse(&root, record.member_id.as_str(), HOUR);
        assert!(mesh.kept_trays().contains(&tray), "offline");
        registry.end(HarnessKind::Codex, "thread-t", None).unwrap();
        assert!(!mesh.kept_trays().contains(&tray), "ended");
    }
}
