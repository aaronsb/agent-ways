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

    /// What the adapters' evidence says of `member_id`: the adapter of
    /// `harness`, or with none named, the first adapter that knows it.
    fn evidence(&self, harness: Option<HarnessKind>, member_id: &str) -> Evidence {
        self.adapters
            .iter()
            .filter(|a| harness.is_none_or(|h| a.harness() == h))
            .map(|a| a.evidence(member_id))
            .find(|e| *e != Evidence::Unknown)
            .unwrap_or(Evidence::Unknown)
    }

    /// Where registered session `record` stands: ended once its current
    /// attachment ended, live while its lease is fresh, and past that as
    /// its adapter sees it, offline where no adapter can tell.
    fn presence_of(&self, record: &crate::registry::Record) -> Presence {
        if self.registry.lease(&record.member_id).ended {
            return Presence::Ended;
        }
        if self.registry.is_fresh(record) {
            return Presence::Live;
        }
        match self.evidence(Some(record.harness), record.member_id.as_str()) {
            Evidence::Running => Presence::Live,
            Evidence::Exited => Presence::Ended,
            Evidence::Unknown => Presence::Offline,
        }
    }

    /// Where `member_id` stands; `None` when the registry does not hold it.
    pub fn presence(&self, member_id: &str) -> Option<Presence> {
        self.registry.read(member_id).map(|r| self.presence_of(&r))
    }

    /// Register each session an adapter sees running that attend does not
    /// hold, or whose attachment ended, and end each held session whose
    /// adapter saw it exit. Idempotent: a session already held keeps its
    /// generation. Returns the running sessions the registry cannot hold.
    ///
    /// References:
    /// - ADR-420 item 4: the Claude Code adapter registers the sessions
    ///   already running, so an upgrade without a restart loses no one.
    pub fn reconcile(&self) -> Vec<Member> {
        let mut unheld = Vec::new();
        for adapter in self.adapters {
            let harness = adapter.harness();
            for s in adapter.running() {
                if let Err(RegisterError::Id(_)) = self.registry.ensure(harness, s.native_id.as_str(), &s.origin) {
                    let origin = crate::session::normalize_origin(&s.origin);
                    unheld.push(Member { member_id: s.native_id.to_string(), harness, origin, presence: Presence::Live });
                }
            }
        }
        for r in self.registry.members() {
            let lease = self.registry.lease(&r.member_id);
            if !lease.ended && !self.registry.is_fresh(&r) && self.evidence(Some(r.harness), r.member_id.as_str()) == Evidence::Exited {
                let _ = self.registry.end(r.harness, r.native_id.as_str(), Some(lease.generation));
            }
        }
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
        self.evidence(None, member_id) == Evidence::Running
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
        match self.evidence(None, member_id) {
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
        if self.alive(member_id, &HashSet::new()) || self.evidence(None, member_id) == Evidence::Running {
            return false;
        }
        crate::heartbeat::last_seen(member_id)
            .is_none_or(|t| std::time::SystemTime::now().duration_since(t).unwrap_or_default() >= crate::UNJUDGED_HOLD)
    }

    /// Whether a registered session that has not ended works in the project
    /// whose tray is `tray`: such a tray outlives every other test of its
    /// project.
    ///
    /// References:
    /// - ADR-420 item 4: a tray lives while any adapter has a live or
    ///   offline session in its project.
    pub fn keeps_tray(&self, tray: &str) -> bool {
        self.registry.members().iter().any(|r| crate::key::attend_key(&r.origin) == tray && self.presence_of(r) != Presence::Ended)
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

/// [`Mesh::keeps_tray`] over attend's registry and the installed adapters.
pub fn keeps_tray(tray: &str) -> bool {
    Mesh::user().keeps_tray(tray)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::{NativeId, Sighting};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, SystemTime};

    type Shared<T> = Arc<Mutex<Vec<T>>>;
    /// A fake adapter and the handles that set its evidence and its running
    /// sessions.
    type Handles = (Box<dyn Lifecycle>, Shared<(String, Evidence)>, Shared<(String, String)>);

    /// An adapter whose evidence and running sessions a test sets through
    /// the handles [`fake`] returns.
    struct Fake {
        harness: HarnessKind,
        evidence: Shared<(String, Evidence)>,
        running: Shared<(String, String)>,
    }

    fn fake(harness: HarnessKind) -> Handles {
        let (evidence, running) = (Shared::default(), Shared::default());
        (Box::new(Fake { harness, evidence: evidence.clone(), running: running.clone() }), evidence, running)
    }

    impl Lifecycle for Fake {
        fn harness(&self) -> HarnessKind {
            self.harness
        }
        fn evidence(&self, member_id: &str) -> Evidence {
            self.evidence.lock().unwrap().iter().find(|(id, _)| id == member_id).map_or(Evidence::Unknown, |(_, e)| *e)
        }
        fn running(&self) -> Vec<Sighting> {
            self.running.lock().unwrap().iter().map(|(id, origin)| Sighting { native_id: NativeId::new(id.as_str()).unwrap(), origin: origin.clone() }).collect()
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

    /// A crash: the process died while the lease was fresh, so the session
    /// stays live until the lease lapses, then ends, since its adapter saw
    /// the exit. One whose adapter can tell nothing goes offline instead,
    /// and an end ends it. Both keep their member id and origin.
    #[test]
    fn a_crashed_session_ends_and_an_unjudged_one_goes_offline() {
        let (root, registry) = root("crash");
        let (claude, evidence, _) = fake(HarnessKind::ClaudeCode);
        let adapters = [claude];
        let mesh = Mesh::new(registry.clone(), &adapters);
        let (record, generation) = registry.register(HarnessKind::ClaudeCode, CLAUDE, "/w/proj").unwrap();
        let (codex, _) = registry.register(HarnessKind::Codex, "thread-c", "/w/proj").unwrap();
        *evidence.lock().unwrap() = vec![(CLAUDE.to_string(), Evidence::Running)];
        lapse(&root, CLAUDE, HOUR);
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Live), "the lease lapsed, and the process runs");

        *evidence.lock().unwrap() = vec![(CLAUDE.to_string(), Evidence::Exited)];
        registry.renew(HarnessKind::ClaudeCode, CLAUDE, generation).unwrap();
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Live), "the process died, and the lease is fresh");
        lapse(&root, CLAUDE, HOUR);
        assert_eq!(mesh.presence(CLAUDE), Some(Presence::Ended), "the lease lapsed, and the adapter saw the exit");
        assert!(mesh.gone(CLAUDE) && mesh.has_exited(CLAUDE));

        let codex_id = codex.member_id.as_str();
        lapse(&root, codex_id, HOUR);
        assert_eq!(mesh.presence(codex_id), Some(Presence::Offline), "no adapter speaks for it");
        assert!(!mesh.gone(codex_id) && !mesh.alive(codex_id, &HashSet::new()), "offline is neither live nor gone");
        registry.end(HarnessKind::Codex, "thread-c", None).unwrap();
        assert_eq!(mesh.presence(codex_id), Some(Presence::Ended));
        assert!(mesh.gone(codex_id));

        mesh.reconcile();
        assert!(registry.lease(&record.member_id).ended, "reconciliation records the end the adapter saw");
        for id in [CLAUDE, codex_id] {
            assert_eq!(registry.read(id).map(|r| r.origin), Some("/w/proj".to_string()), "{id} keeps its member id and origin");
        }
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
        let (claude, _, running) = fake(HarnessKind::ClaudeCode);
        *running.lock().unwrap() = vec![(CLAUDE.to_string(), "/w/proj/.claude/worktrees/x".to_string()), ("sess-fixture".to_string(), "/w/other".to_string())];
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
        assert!(!mesh.keeps_tray(&tray));
        let (record, _) = registry.register(HarnessKind::Codex, "thread-t", "/w/codex-only").unwrap();
        assert!(mesh.keeps_tray(&tray), "live");
        lapse(&root, record.member_id.as_str(), HOUR);
        assert!(mesh.keeps_tray(&tray), "offline");
        registry.end(HarnessKind::Codex, "thread-t", None).unwrap();
        assert!(!mesh.keeps_tray(&tray), "ended");
    }
}
