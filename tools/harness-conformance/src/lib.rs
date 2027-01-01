// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The conformance suite every harness's activation runs, built and never
//! shipped.
//!
//! A [`Subject`] is one adapter under test: it builds its spec for a
//! scratch home and seeds that home with the user's own entries in every
//! document the spec touches. The suite runs the same checks against each
//! subject, in a scratch home, with a stub of the harness's program
//! (`conformance-stub`) that records each call and answers from a state
//! file. Card A has no adapter that builds a spec yet, so the subjects here
//! are test specs that use every item kind: one JSON settings file with
//! hook entries, strings, a scalar and a named entry registered through the
//! command line, and one TOML configuration with a protected pointer and an
//! extension whose hooks come in a rendered bundle. Cards B and C add the
//! Claude Code and Codex adapters as subjects.
//!
//! [`engine`] holds the other half: the scenarios the ways engine runs
//! against every adapter, and the stub adapter that answers unknown.
//!
//! References:
//! - ADR-520 item 9: the conformance suite and what it checks.
//! - ADR-520 item 8: the core crates, listed once in [`CORE`] for the
//!   dependency test and the literal test.

pub mod engine;

use activation_core::{BaseStore, Context, HostProcesses, Mode, Plan, State, SystemRunner};
use harness_api::activation::*;
use harness_api::{HarnessKind, PROTOCOL_VERSION};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// The crates every harness shares, listed once. The dependency test
/// checks that none reaches an adapter, and the literal test scans their
/// sources for harness names. Adding a core crate adds a row here.
///
/// References:
/// - ADR-520 item 8: one list of the core crates.
pub const CORE: &[&str] = &[
    "harness-api",
    "activation-core",
    "host-process",
    "hook-host",
    "ways-core",
    "ways-hooks",
    "attend-hooks",
    "judge-core",
    "agent-settings",
    "attend-presence",
    "attend-state",
    "attend-groups",
    "attend-membership",
    "attend-instances",
    "attend-config",
];

/// One scratch world: a user home, the target's home inside it, an app,
/// the target's base and the stub program.
#[derive(Clone, Debug)]
pub struct Env {
    pub root: PathBuf,
    pub user_home: PathBuf,
    pub home: PathBuf,
    pub app: PathBuf,
    pub stub: PathBuf,
}

impl Env {
    /// The world under `root`, with `stub` as the harness's program.
    pub fn at(root: &Path, stub: &Path) -> Env {
        Env { root: root.into(), user_home: root.join("user"), home: root.join("user/.harness"), app: root.join("app"), stub: stub.into() }
    }

    /// Create the folders, the app's shipped folders and the stub's state.
    pub fn create(&self) {
        for d in [&self.home, &self.app.join("skills"), &self.app.join("bin"), &self.stub_state()] {
            std::fs::create_dir_all(d).expect("create a scratch folder");
        }
    }

    pub fn store(&self) -> BaseStore {
        BaseStore::new(self.root.join("state/target"))
    }

    pub fn stub_state(&self) -> PathBuf {
        self.root.join("stub")
    }

    pub fn prefs(&self) -> PathBuf {
        self.home.join("prefs.json")
    }

    pub fn conf(&self) -> PathBuf {
        self.home.join("conf.toml")
    }

    /// The hook file the user keeps beside the harness's configuration,
    /// which no spec writes.
    pub fn user_hooks(&self) -> PathBuf {
        self.home.join("hooks.json")
    }

    pub fn shared_link(&self) -> PathBuf {
        self.user_home.join(".agents/skills")
    }

    /// The calls the stub recorded, one line each.
    pub fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.stub_state().join("calls.log")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// The calls that write: every one but a read.
    pub fn writing_calls(&self) -> Vec<String> {
        self.calls().into_iter().filter(|c| !(c.ends_with(" list") || c.starts_with("mcp get") || c == "--version")).collect()
    }
}

/// Which spec a subject builds: as shipped, or changed the ways the
/// position checks need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Base,
    /// A command of ours that sits before a user entry changes.
    RefreshChanged,
    /// One of ours that sits before a user entry is dropped.
    DropOne,
    /// One more entry of ours.
    AddOne,
}

/// One adapter under the suite.
pub trait Subject {
    fn name(&self) -> &'static str;
    fn spec(&self, env: &Env, v: Variant) -> ActivationSpec;
    /// Seed the home with the user's own entries in every document the spec
    /// touches, and an install of ours from before where the subject has
    /// one.
    fn seed(&self, env: &Env);
    /// Every event table of a document the spec merges hook entries into.
    fn hook_tables(&self, env: &Env) -> Vec<(PathBuf, Format, String)>;
    /// Whether an entry in such a table is the user's.
    fn is_user(&self, entry: &Value) -> bool;
    /// The documents whose user view the suite compares, with the pointers
    /// it leaves out of the comparison.
    fn documents(&self, env: &Env) -> Vec<(PathBuf, Format, Vec<String>)>;
    /// Documents the spec never writes, which must stay byte-identical.
    fn untouched(&self, env: &Env) -> Vec<PathBuf>;
    /// The pointers the spec protects, per document.
    fn protected(&self, env: &Env) -> Vec<(PathBuf, Format, String)>;
    /// Whether the spec has a step the running-harness rule governs.
    fn writes_while_running(&self) -> bool;
}

/// The subjects the suite runs: card A's test specs.
pub fn subjects() -> Vec<Box<dyn Subject>> {
    vec![Box::new(JsonSettings), Box::new(TomlPlugin)]
}

fn user_hook(name: &str) -> Value {
    json!({"matcher": "", "hooks": [{"type": "command", "command": format!("/usr/bin/user-{name}")}]})
}

fn hook(cmd: &str) -> Value {
    json!({"matcher": "", "hooks": [{"type": "command", "command": cmd}]})
}

fn stub_env(env: &Env) -> Vec<EnvVar> {
    vec![EnvVar { name: "STUB_STATE".into(), value: env.stub_state().display().to_string() }]
}

fn words(s: &str) -> Vec<String> {
    s.split(' ').map(str::to_string).collect()
}

/// A JSON settings file: hook entries, a string set, a scalar only ours, a
/// named entry through the command line, and two links, one of them a path
/// other targets share.
pub struct JsonSettings;

impl Subject for JsonSettings {
    fn name(&self) -> &'static str {
        "json-settings"
    }

    fn spec(&self, env: &Env, v: Variant) -> ActivationSpec {
        let doc = Document { path: env.prefs().display().to_string(), format: Format::Json };
        let stop = if v == Variant::RefreshChanged { "{bin}/host stop --v2" } else { "{bin}/host stop" };
        let mut events = vec![];
        if v != Variant::DropOne {
            events.push(EventEntries { event: "Stop".into(), entries: vec![hook(stop)] });
        }
        events.push(EventEntries { event: "Prompt".into(), entries: vec![hook("{bin}/host prompt")] });
        if v == Variant::AddOne {
            events.push(EventEntries { event: "Start".into(), entries: vec![hook("{bin}/host start")] });
        }
        ActivationSpec {
            protocol: PROTOCOL_VERSION,
            harness: HarnessKind::ClaudeCode,
            home: env.home.display().to_string(),
            app: env.app.display().to_string(),
            bin: env.app.join("bin").display().to_string(),
            items: vec![
                ItemKind::Link { path: env.home.join("skills").display().to_string(), folder: "skills".into() }.into(),
                ItemKind::Link { path: env.shared_link().display().to_string(), folder: "skills".into() }.into(),
                ItemKind::HookEntries(HookEntries {
                    document: doc.clone(),
                    pointer: "/hooks".into(),
                    events,
                    earlier: vec![EventEntries { event: "Stop".into(), entries: vec![hook("/opt/old-app/bin/host stop")] }],
                    source: None,
                    handlers: "/hooks".into(),
                    command: "command".into(),
                    owned: vec![Owned::Exact("{bin}/host".into())],
                })
                .into(),
                ItemKind::StringSet { document: doc.clone(), pointer: "/permissions/allow".into(), values: vec!["Run(host:*)".into(), "Read(shared)".into()] }.into(),
                ItemKind::Scalar { document: doc, pointer: "/theme".into(), value: json!("agent-theme"), only_ours: true }.into(),
                ItemKind::NamedEntry(NamedEntry {
                    name: "agent-ways".into(),
                    value: json!({"command": "{bin}/ways-mcp"}),
                    via: Registration::Command(CommandLine {
                        program: env.stub.display().to_string(),
                        env: stub_env(env),
                        read: Read::Command { args: words("mcp get {name}"), pointer: "/server".into() },
                        add: words("mcp add {name} {json}"),
                        remove: words("mcp remove {name}"),
                        writes: None,
                    }),
                    ours: Some(FileNameAt { pointer: "/command".into(), stem: "ways-mcp".into() }),
                })
                .into(),
            ],
            running: Running::default(),
            review: Some("/hooks".into()),
        }
    }

    fn seed(&self, env: &Env) {
        let ours = |e: &str| hook(&format!("\"{}/bin/host\" {e}", env.app.display()));
        let prefs = json!({
            "model": "m",
            "hooks": {
                "Stop": [user_hook("a"), ours("stop"), user_hook("b")],
                "Prompt": [user_hook("c"), ours("prompt"), user_hook("d")],
                "Other": [user_hook("e")]
            },
            "permissions": {"allow": ["Read(shared)", "Edit(x)"]},
            "theme": "dark"
        });
        std::fs::write(env.prefs(), serde_json::to_string_pretty(&prefs).expect("json")).expect("seed prefs.json");
    }

    fn hook_tables(&self, env: &Env) -> Vec<(PathBuf, Format, String)> {
        vec![(env.prefs(), Format::Json, "/hooks".into())]
    }

    fn is_user(&self, entry: &Value) -> bool {
        entry.to_string().contains("/usr/bin/user-")
    }

    fn documents(&self, env: &Env) -> Vec<(PathBuf, Format, Vec<String>)> {
        vec![(env.prefs(), Format::Json, vec![])]
    }

    fn untouched(&self, _env: &Env) -> Vec<PathBuf> {
        vec![]
    }

    fn protected(&self, _env: &Env) -> Vec<(PathBuf, Format, String)> {
        vec![]
    }

    fn writes_while_running(&self) -> bool {
        false
    }
}

/// A TOML configuration the harness writes while it runs, with a protected
/// pointer of approvals, an extension whose hooks come in a rendered
/// bundle, and the shared link. The user's own hook file is never written.
pub struct TomlPlugin;

impl TomlPlugin {
    fn bundle(env: &Env, v: Variant) -> Vec<BundleFile> {
        let stop = if v == Variant::RefreshChanged { "{bin}/host stop --v2" } else { "{bin}/host stop" };
        let _ = env;
        vec![
            BundleFile { path: "market.json".into(), content: "{\"name\": \"aw-local\", \"plugins\": [\"agent-ways\"]}".into() },
            BundleFile { path: "agent-ways/plugin.json".into(), content: "{\"name\": \"agent-ways\", \"version\": \"{version}\"}".into() },
            BundleFile { path: "agent-ways/hooks/hooks.json".into(), content: format!("{{\"hooks\": {{\"Stop\": [{{\"hooks\": [{{\"type\": \"command\", \"command\": \"{stop}\"}}]}}]}}}}") },
        ]
    }
}

const USER_CONF: &str = "# the user's configuration\nmodel = \"o\" # chosen by hand\n\n[mcp_servers.mine]\ncommand = \"/usr/bin/mine\" # the user's server\n\n[hooks.state.\"/user/hooks.json:Stop:0:0\"]\ntrusted_hash = \"user-approved\"\n";

impl Subject for TomlPlugin {
    fn name(&self) -> &'static str {
        "toml-plugin"
    }

    fn spec(&self, env: &Env, v: Variant) -> ActivationSpec {
        let conf = Document { path: env.conf().display().to_string(), format: Format::Toml };
        let stub = env.stub.display().to_string();
        let mut stub_env = stub_env(env);
        stub_env.push(EnvVar { name: "STUB_CONFIG".into(), value: env.conf().display().to_string() });
        ActivationSpec {
            protocol: PROTOCOL_VERSION,
            harness: HarnessKind::Codex,
            home: env.home.display().to_string(),
            app: env.app.display().to_string(),
            bin: env.app.join("bin").display().to_string(),
            items: vec![
                ItemKind::Link { path: env.shared_link().display().to_string(), folder: "skills".into() }.into(),
                ItemKind::Protect { document: conf.clone(), pointer: "/hooks/state".into() }.into(),
                ItemKind::Extension(Extension {
                    review_hooks: vec![],
                    id: "agent-ways".into(),
                    marketplace: "aw-local".into(),
                    bundle: Bundle::Rendered { files: Self::bundle(env, v), version: "1.0.0-{hash}".into() },
                    program: stub.clone(),
                    env: stub_env,
                    listed: "{id}@{marketplace}".into(),
                    list: Listing { args: words("ext list"), array: "/items".into(), key: "/id".into(), value: "/version".into() },
                    markets: Listing { args: words("market list"), array: "/items".into(), key: "/name".into(), value: "/path".into() },
                    add: words("ext add {listed}"),
                    remove: words("ext remove {listed}"),
                    update: None,
                    market_add: words("market add {dir}"),
                    market_remove: words("market remove {marketplace}"),
                    writes: Some(conf.path.clone()),
                    floor: Some(Floor { args: words("--version"), min: "9.0".into() }),
                })
                .into(),
            ],
            running: Running {
                programs: vec![Program { program: Path::new(&stub).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), package: String::new() }],
                writes: vec![conf.path],
                exclude: vec![],
            },
            review: Some("/hooks".into()),
        }
    }

    fn seed(&self, env: &Env) {
        std::fs::write(env.conf(), USER_CONF).expect("seed conf.toml");
        let hooks = json!({"hooks": {"Stop": [user_hook("a"), user_hook("b")]}});
        std::fs::write(env.user_hooks(), serde_json::to_string_pretty(&hooks).expect("json")).expect("seed hooks.json");
    }

    fn hook_tables(&self, _env: &Env) -> Vec<(PathBuf, Format, String)> {
        vec![]
    }

    fn is_user(&self, entry: &Value) -> bool {
        entry.to_string().contains("/usr/bin/user-")
    }

    fn documents(&self, env: &Env) -> Vec<(PathBuf, Format, Vec<String>)> {
        vec![(env.conf(), Format::Toml, vec!["/hooks/state".into()])]
    }

    fn untouched(&self, env: &Env) -> Vec<PathBuf> {
        vec![env.user_hooks()]
    }

    fn protected(&self, env: &Env) -> Vec<(PathBuf, Format, String)> {
        vec![(env.conf(), Format::Toml, "/hooks/state".into())]
    }

    fn writes_while_running(&self) -> bool {
        true
    }
}

/// The scratch world for one check: a fresh root, the stub copied to a name
/// of its own (so a stub process another check runs is never taken for
/// this one's harness), and the subject's seed.
pub fn world(name: &str, stub: &Path, subject: &dyn Subject) -> Env {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("hc-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let own = root.join("bin").join(format!("stubh{}x{n}", std::process::id()));
    std::fs::create_dir_all(own.parent().expect("a parent")).expect("create the stub's folder");
    link_program(stub, &own);
    let env = Env::at(&root, &own);
    env.create();
    subject.seed(&env);
    env
}

/// Make `name` run `stub`. A symlink, not a copy: a copy is open for
/// writing while it is made, and a process another test thread forks in
/// that moment holds it open, so running it fails with "text file busy".
/// A process run through the link carries the link's name in its command
/// line, which is how the running-harness rule tells one test's stub from
/// another's.
pub fn link_program(stub: &Path, name: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(stub, name).expect("link the stub");
    #[cfg(not(unix))]
    std::fs::copy(stub, name).map(|_| ()).expect("copy the stub");
}

/// Plan, apply and withdraw against one target, through the host's
/// processes and the real runner.
pub struct Driver<'a> {
    pub env: &'a Env,
    pub store: BaseStore,
    pub others: Vec<BaseStore>,
    pub force: bool,
}

impl<'a> Driver<'a> {
    pub fn new(env: &'a Env) -> Driver<'a> {
        Driver { env, store: env.store(), others: Vec::new(), force: false }
    }

    fn run<T>(&self, f: impl FnOnce(&Context) -> T) -> T {
        let runner = SystemRunner::default();
        let ctx = Context { base: &self.store, others: &self.others, processes: &HostProcesses, runner: &runner, force: self.force, asked: false, support: None };
        f(&ctx)
    }

    pub fn plan(&self, spec: &ActivationSpec, mode: Mode) -> Result<Plan, String> {
        self.run(|c| activation_core::plan(spec, mode, c)).map_err(|e| e.0)
    }

    pub fn apply(&self, spec: &ActivationSpec, mode: Mode) -> Result<Plan, String> {
        let applied = self.run(|c| activation_core::apply(spec, mode, c)).map_err(|e| e.0)?;
        if applied.failed.is_empty() {
            Ok(applied.plan)
        } else {
            Err(format!("apply failed: {:?}", applied.failed))
        }
    }
}

/// A document's JSON view, with the pointers in `leave_out` removed.
pub fn view(path: &Path, format: Format, leave_out: &[String]) -> Value {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut v = activation_core::codec::Doc::parse(format, &text, path).map(|d| d.view()).unwrap_or(Value::Null);
    for p in leave_out {
        activation_core::pointer::remove(&mut v, p);
    }
    v
}

/// The user's entries of each event in a table, with their index there.
pub fn user_entries(subject: &dyn Subject, table: &Map<String, Value>) -> Vec<(String, Value, usize)> {
    let mut out = Vec::new();
    for (event, entries) in table {
        for (i, e) in entries.as_array().into_iter().flatten().enumerate() {
            if subject.is_user(e) {
                out.push((event.clone(), e.clone(), i));
            }
        }
    }
    out
}

fn table(path: &Path, format: Format, ptr: &str) -> Map<String, Value> {
    activation_core::pointer::get(&view(path, format, &[]), ptr).and_then(Value::as_object).cloned().unwrap_or_default()
}

/// The seeded tables, read before any apply.
pub fn seeded_tables(subject: &dyn Subject, env: &Env) -> Vec<Map<String, Value>> {
    subject.hook_tables(env).iter().map(|(p, f, ptr)| table(p, *f, ptr)).collect()
}

/// In every hook table, the user's entries of each event are in their
/// seeded relative order, and none is lost.
pub fn check_relative_order(subject: &dyn Subject, env: &Env, seeded: &[Map<String, Value>]) -> Result<(), String> {
    for ((p, f, ptr), before) in subject.hook_tables(env).iter().zip(seeded) {
        let now = table(p, *f, ptr);
        for (event, entries) in before {
            let want: Vec<&Value> = entries.as_array().into_iter().flatten().filter(|e| subject.is_user(e)).collect();
            let got: Vec<&Value> = now.get(event).and_then(Value::as_array).into_iter().flatten().filter(|e| subject.is_user(e)).collect();
            if want != got {
                return Err(format!("{}: {event}: the user's entries were {want:?} and are {got:?}", p.display()));
            }
        }
    }
    Ok(())
}

/// In every hook table, each user entry's index is its seeded index less
/// the number of entries of ours removed before it.
pub fn check_positions(subject: &dyn Subject, env: &Env, seeded: &[Map<String, Value>]) -> Result<(), String> {
    for ((p, f, ptr), before) in subject.hook_tables(env).iter().zip(seeded) {
        let now = table(p, *f, ptr);
        for (event, entry, i) in user_entries(subject, before) {
            let entries = before[&event].as_array().cloned().unwrap_or_default();
            let after = now.get(&event).and_then(Value::as_array).cloned().unwrap_or_default();
            let removed_before = entries[..i].iter().filter(|e| !subject.is_user(e) && !after.contains(e)).count();
            let at = after.iter().position(|e| *e == entry);
            if at != Some(i - removed_before) {
                return Err(format!("{}: {event}: {entry} sits at {at:?}, not at {}", p.display(), i - removed_before));
            }
        }
    }
    Ok(())
}

/// The user's view of each document: the seeded document with every slice
/// of agent-ways' taken out, here read as the hook entries the subject
/// does not count as the user's.
pub fn user_view_of(subject: &dyn Subject, env: &Env) -> Vec<Value> {
    subject
        .documents(env)
        .iter()
        .map(|(p, f, leave)| {
            let mut v = view(p, *f, leave);
            for (tp, _, ptr) in subject.hook_tables(env) {
                if tp != *p {
                    continue;
                }
                if let Some(Value::Object(t)) = activation_core::pointer::get(&v, &ptr).cloned() {
                    let kept: Map<String, Value> = t
                        .into_iter()
                        .map(|(e, es)| (e, Value::Array(es.as_array().into_iter().flatten().filter(|x| subject.is_user(x)).cloned().collect())))
                        .filter(|(_, es)| es.as_array().is_some_and(|a| !a.is_empty()))
                        .collect();
                    activation_core::pointer::set(&mut v, &ptr, Value::Object(kept));
                }
            }
            v
        })
        .collect()
}

/// Whether a plan has any step that changes something.
pub fn has_step(plan: &Plan) -> bool {
    plan.steps.iter().any(|s| s.state.changes())
}

/// The steps of a plan in a given state.
pub fn steps_in(plan: &Plan, state: State) -> Vec<String> {
    plan.steps.iter().filter(|s| s.state == state).map(|s| format!("{} {}", s.kind, s.subject)).collect()
}
