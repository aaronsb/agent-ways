// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The driver over synthetic documents: every item kind's plan, apply and
//! withdraw, a TOML file whose comments survive, a rendered extension
//! bundle, and the running-harness rule over a fake list of processes.
//!
//! References:
//! - ADR-520 card A: the driver's acceptance.

use activation_core::{apply, plan, BaseStore, Blocker, Context, Mode, Output, Proc, Processes, Runner, State};
use harness_api::activation::*;
use harness_api::{Facility, HarnessKind, Support, PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("ac-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Fixture {
    root: PathBuf,
    home: PathBuf,
    app: PathBuf,
    store: BaseStore,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = scratch(name);
        let home = root.join("home/.h");
        let app = root.join("app");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(app.join("skills")).unwrap();
        let store = BaseStore::new(root.join("state/target"));
        Fixture { root, home, app, store }
    }

    fn spec(&self, items: Vec<Item>) -> ActivationSpec {
        ActivationSpec {
            protocol: PROTOCOL_VERSION,
            harness: HarnessKind::ClaudeCode,
            home: self.home.display().to_string(),
            app: self.app.display().to_string(),
            bin: self.app.join("bin").display().to_string(),
            items,
            running: Running::default(),
            review: None,
        }
    }

    fn json_doc(&self) -> Document {
        Document { path: self.home.join("prefs.json").display().to_string(), format: Format::Json }
    }

    fn toml_doc(&self) -> Document {
        Document { path: self.home.join("conf.toml").display().to_string(), format: Format::Toml }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Procs {
    list: Result<Vec<Proc>, String>,
    ancestors: Vec<u32>,
}

impl Processes for Procs {
    fn list(&self) -> Result<Vec<Proc>, String> {
        self.list.clone()
    }
    fn ancestors(&self) -> Vec<u32> {
        self.ancestors.clone()
    }
}

fn no_procs() -> Procs {
    Procs { list: Ok(Vec::new()), ancestors: vec![1] }
}

/// A harness command line held in memory: marketplaces, extensions and
/// named entries, and every call.
#[derive(Default)]
struct Cli {
    markets: RefCell<BTreeMap<String, String>>,
    exts: RefCell<BTreeMap<String, String>>,
    named: RefCell<BTreeMap<String, Value>>,
    calls: RefCell<Vec<Vec<String>>>,
}

impl Cli {
    fn writes(&self) -> Vec<Vec<String>> {
        self.calls.borrow().iter().filter(|c| !c.iter().any(|a| a == "list" || a == "get" || a == "--version")).cloned().collect()
    }
}

impl Runner for Cli {
    fn run(&self, _program: &str, args: &[String], _env: &[(String, String)]) -> Result<Output, String> {
        self.calls.borrow_mut().push(args.to_vec());
        let ok = |s: String| Ok(Output { success: true, stdout: s, stderr: String::new() });
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        match a.as_slice() {
            ["--version"] => ok("tool 2.4.1".into()),
            ["market", "list"] => ok(json!({"markets": self.markets.borrow().iter().map(|(n, p)| json!({"name": n, "path": p})).collect::<Vec<_>>()}).to_string()),
            ["market", "add", dir] => {
                let manifest: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(dir).join("market.json")).map_err(|e| e.to_string())?).unwrap();
                self.markets.borrow_mut().insert(manifest["name"].as_str().unwrap().into(), dir.to_string());
                ok(String::new())
            }
            ["market", "remove", name] => {
                self.markets.borrow_mut().remove(*name);
                ok(String::new())
            }
            ["ext", "list"] => ok(json!({"items": self.exts.borrow().iter().map(|(n, v)| json!({"id": n, "version": v})).collect::<Vec<_>>()}).to_string()),
            ["ext", "add" | "update", listed] => {
                let (id, market) = listed.split_once('@').unwrap();
                let dir = self.markets.borrow().get(market).cloned().ok_or("no marketplace")?;
                let manifest: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&dir).join(id).join("plugin.json")).unwrap()).unwrap();
                self.exts.borrow_mut().insert(listed.to_string(), manifest["version"].as_str().unwrap().into());
                ok(String::new())
            }
            ["ext", "remove", listed] => {
                self.exts.borrow_mut().remove(*listed);
                ok(String::new())
            }
            ["mcp", "get", name] => match self.named.borrow().get(*name) {
                Some(v) => ok(json!({ "server": v }).to_string()),
                None => Ok(Output { success: false, stdout: String::new(), stderr: "not found".into() }),
            },
            ["mcp", "add", name, value] => {
                self.named.borrow_mut().insert(name.to_string(), serde_json::from_str(value).unwrap());
                ok(String::new())
            }
            ["mcp", "remove", name] => {
                self.named.borrow_mut().remove(*name);
                ok(String::new())
            }
            other => Err(format!("unexpected call {other:?}")),
        }
    }
}

fn ctx<'a>(f: &'a Fixture, procs: &'a dyn Processes, cli: &'a dyn Runner) -> Context<'a> {
    Context { base: &f.store, others: &[], processes: procs, runner: cli, force: false, asked: false, support: None }
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn hook(cmd: &str) -> Value {
    json!({"matcher": "", "hooks": [{"type": "command", "command": cmd}]})
}

fn hooks_item(f: &Fixture, events: &[(&str, &[&str])]) -> Item {
    ItemKind::HookEntries(HookEntries {
        document: f.json_doc(),
        pointer: "/hooks".into(),
        events: events.iter().map(|(e, cmds)| EventEntries { event: e.to_string(), entries: cmds.iter().map(|c| hook(c)).collect() }).collect(),
        earlier: vec![],
        source: None,
        handlers: "/hooks".into(),
        command: "command".into(),
        owned: vec![Owned::Exact("{bin}/tool".into())],
    })
    .into()
}

fn states(p: &activation_core::Plan) -> Vec<(&'static str, State)> {
    p.steps.iter().map(|s| (s.kind, s.state)).collect()
}

#[test]
fn hook_entries_plan_apply_and_withdraw_keep_the_user_s_entries() {
    let f = Fixture::new("hooks");
    let user = json!({
        "model": "m",
        "hooks": {"Stop": [hook("/usr/bin/before"), hook("/usr/bin/after")], "Other": [hook("/usr/bin/mine")]}
    });
    std::fs::write(f.home.join("prefs.json"), serde_json::to_string_pretty(&user).unwrap()).unwrap();
    let spec = f.spec(vec![hooks_item(&f, &[("Stop", &["{bin}/tool stop"]), ("Prompt", &["{bin}/tool prompt"])])]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);

    let p = plan(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&p), [("hook-entries", State::Add)]);
    assert_eq!(p, plan(&spec, Mode::Converge, &c).unwrap(), "two plans with no apply between them are the same");
    let applied = apply(&spec, Mode::Converge, &c).unwrap();
    assert!(applied.failed.is_empty(), "{:?}", applied.failed);
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    let ours = format!("\"{}/bin/tool\" stop", f.app.display());
    assert_eq!(live["model"], "m");
    assert_eq!(live["hooks"]["Stop"], json!([hook("/usr/bin/before"), hook("/usr/bin/after"), hook(&ours)]));
    assert_eq!(live["hooks"]["Other"], json!([hook("/usr/bin/mine")]));
    assert!(f.home.join("prefs.json.bak").is_file(), "a backup is kept");
    assert!(!plan(&spec, Mode::Converge, &c).unwrap().changes(), "a second plan has no step");

    // A changed command of ours is refreshed, the old one goes.
    let spec2 = f.spec(vec![hooks_item(&f, &[("Stop", &["{bin}/tool stop --v2"])])]);
    assert_eq!(states(&plan(&spec2, Mode::Converge, &c).unwrap()), [("hook-entries", State::Refresh)]);
    apply(&spec2, Mode::Converge, &c).unwrap();
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    assert_eq!(live["hooks"]["Stop"].as_array().unwrap().len(), 3);
    assert!(live["hooks"].get("Prompt").is_none(), "an event the spec dropped goes");

    let w = apply(&spec2, Mode::Withdraw, &c).unwrap();
    assert_eq!(states(&w.plan), [("hook-entries", State::Remove)]);
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    assert_eq!(live, user, "withdrawal returns the user's view");
    assert!(!plan(&spec2, Mode::Withdraw, &c).unwrap().changes());
}

#[test]
fn withdrawal_with_no_base_removes_only_exact_shipped_entries() {
    let f = Fixture::new("nobase");
    let ours = format!("\"{}/bin/tool\" stop", f.app.display());
    let other_root = f.root.join("checkout");
    let theirs_root = format!("\"{}/bin/tool\" stop", other_root.display());
    let user_like = format!("\"{}/bin/tool\" stop --mine", f.app.display());
    let user = json!({"hooks": {"Stop": [hook(&ours), hook(&theirs_root), hook(&user_like), hook("/usr/bin/x")]}});
    std::fs::write(f.home.join("prefs.json"), user.to_string()).unwrap();
    let spec = f.spec(vec![hooks_item(&f, &[("Stop", &["{bin}/tool stop"])])]);
    let (procs, cli) = (no_procs(), Cli::default());
    apply(&spec, Mode::Withdraw, &ctx(&f, &procs, &cli)).unwrap();
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    assert_eq!(live["hooks"]["Stop"], json!([hook(&user_like), hook("/usr/bin/x")]), "the guessed root's entry goes; a user's entry the predicate would claim stays");
}

#[test]
fn strings_and_scalars_are_added_and_given_back() {
    let f = Fixture::new("strings");
    std::fs::write(f.home.join("prefs.json"), json!({"permissions": {"allow": ["A", "B"]}, "theme": "dark"}).to_string()).unwrap();
    let items = vec![
        ItemKind::StringSet { document: f.json_doc(), pointer: "/permissions/allow".into(), values: vec!["B".into(), "C".into()] }.into(),
        ItemKind::Scalar { document: f.json_doc(), pointer: "/theme".into(), value: json!("ours"), only_ours: true }.into(),
    ];
    let spec = f.spec(items);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("string-set", State::Refresh), ("scalar", State::Add)]);
    apply(&spec, Mode::Converge, &c).unwrap();
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    assert_eq!(live, json!({"permissions": {"allow": ["A", "B", "C"]}, "theme": "ours"}));
    assert!(!plan(&spec, Mode::Converge, &c).unwrap().changes());

    apply(&spec, Mode::Withdraw, &c).unwrap();
    let live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    assert_eq!(live, json!({"permissions": {"allow": ["A", "B"]}, "theme": "dark"}), "B was the user's before; C and the theme go back");

    // A value the user sets after ours is theirs; with no base, a value
    // only ours is removed.
    apply(&spec, Mode::Converge, &c).unwrap();
    let mut live: Value = serde_json::from_str(&read(f.home.join("prefs.json"))).unwrap();
    live["theme"] = json!("light");
    std::fs::write(f.home.join("prefs.json"), live.to_string()).unwrap();
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap())[1], ("scalar", State::KeptForUser));
    std::fs::remove_dir_all(f.store.dir()).unwrap();
    std::fs::write(f.home.join("prefs.json"), json!({"theme": "ours"}).to_string()).unwrap();
    apply(&spec, Mode::Withdraw, &c).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&read(f.home.join("prefs.json"))).unwrap(), json!({}));
}

const USER_TOML: &str = "# the user's config\nmodel = \"o\" # chosen by hand\n\n[mcp_servers.mine]\ncommand = \"/usr/bin/mine\" # mine\n";

fn named_in_toml(f: &Fixture) -> Item {
    ItemKind::NamedEntry(NamedEntry {
        name: "agent-ways".into(),
        value: json!({"command": "{bin}/ways-mcp"}),
        via: Registration::Document { document: f.toml_doc(), pointer: "/mcp_servers".into() },
        ours: Some(FileNameAt { pointer: "/command".into(), stem: "ways-mcp".into() }),
    })
    .into()
}

#[test]
fn a_toml_document_keeps_its_comments_through_apply_and_withdrawal() {
    let f = Fixture::new("toml");
    std::fs::write(f.home.join("conf.toml"), USER_TOML).unwrap();
    let spec = f.spec(vec![named_in_toml(&f), ItemKind::Protect { document: f.toml_doc(), pointer: "/hooks/state".into() }.into()]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("named-entry", State::Add)]);
    apply(&spec, Mode::Converge, &c).unwrap();
    let text = read(f.home.join("conf.toml"));
    assert!(text.starts_with(USER_TOML), "the user's lines and comments stay:\n{text}");
    assert!(text.contains(&format!("[mcp_servers.agent-ways]\ncommand = \"{}/bin/ways-mcp\"", f.app.display())), "{text}");
    assert!(!plan(&spec, Mode::Converge, &c).unwrap().changes());
    apply(&spec, Mode::Withdraw, &c).unwrap();
    assert_eq!(read(f.home.join("conf.toml")), USER_TOML, "byte-identical after withdrawal");
}

#[test]
fn a_named_entry_of_another_s_is_kept_and_one_of_ours_is_replaced() {
    let f = Fixture::new("named");
    std::fs::write(f.home.join("conf.toml"), "[mcp_servers.agent-ways]\ncommand = \"/opt/old/bin/ways-mcp\"\n").unwrap();
    let spec = f.spec(vec![named_in_toml(&f)]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("named-entry", State::Replace)]);
    std::fs::write(f.home.join("conf.toml"), "[mcp_servers.agent-ways]\ncommand = \"/usr/bin/someone-else\"\n").unwrap();
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("named-entry", State::KeptForUser)]);
    assert_eq!(states(&plan(&spec, Mode::Withdraw, &c).unwrap()), [("named-entry", State::KeptForUser)]);
}

#[test]
fn a_protected_value_the_harness_changes_after_the_plan_survives_the_apply() {
    let f = Fixture::new("protect");
    std::fs::write(f.home.join("conf.toml"), USER_TOML).unwrap();
    let spec = f.spec(vec![named_in_toml(&f), ItemKind::Protect { document: f.toml_doc(), pointer: "/hooks/state".into() }.into()]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    let p = plan(&spec, Mode::Converge, &c).unwrap();
    assert!(p.changes());
    // The harness records an approval between the plan and the apply.
    let approved = format!("{USER_TOML}\n[hooks.state.\"x:Stop:0:0\"]\ntrusted_hash = \"abc\"\n");
    std::fs::write(f.home.join("conf.toml"), &approved).unwrap();
    apply(&spec, Mode::Converge, &c).unwrap();
    let text = read(f.home.join("conf.toml"));
    assert!(text.contains("trusted_hash = \"abc\""), "{text}");
    assert!(text.contains("agent-ways"), "{text}");
    apply(&spec, Mode::Withdraw, &c).unwrap();
    assert!(read(f.home.join("conf.toml")).contains("trusted_hash = \"abc\""), "withdrawal never reverts it");

    let bad = f.spec(vec![
        ItemKind::Scalar { document: f.toml_doc(), pointer: "/hooks/state/x".into(), value: json!(1), only_ours: false }.into(),
        ItemKind::Protect { document: f.toml_doc(), pointer: "/hooks/state".into() }.into(),
    ]);
    assert!(plan(&bad, Mode::Converge, &c).unwrap_err().0.contains("protects"), "a write under a protected pointer fails to plan");
}

#[cfg(unix)]
#[test]
fn links_are_made_kept_for_the_user_and_shared_between_targets() {
    let f = Fixture::new("links");
    let link_path = f.root.join("home/.agents/skills");
    let spec = f.spec(vec![ItemKind::Link { path: link_path.display().to_string(), folder: "skills".into() }.into()]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("link", State::Add)]);
    apply(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(std::fs::read_link(&link_path).unwrap(), f.app.join("skills"));
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("link", State::Keep)]);

    // A second target records the same path: withdrawing the first keeps it,
    // and the last to withdraw removes it.
    let other = BaseStore::new(f.root.join("state/other"));
    let c2 = Context { base: &other, others: std::slice::from_ref(&f.store), ..ctx(&f, &procs, &cli) };
    apply(&spec, Mode::Converge, &c2).unwrap();
    let c1 = Context { others: std::slice::from_ref(&other), ..ctx(&f, &procs, &cli) };
    assert_eq!(states(&apply(&spec, Mode::Withdraw, &c1).unwrap().plan), [("link", State::Keep)]);
    assert!(std::fs::read_link(&link_path).is_ok(), "the other target keeps it");
    let alone = Context { base: &other, ..ctx(&f, &procs, &cli) };
    assert_eq!(states(&apply(&spec, Mode::Withdraw, &alone).unwrap().plan), [("link", State::Remove)]);
    assert!(std::fs::symlink_metadata(&link_path).is_err());

    // A user's link and a real folder are left alone.
    std::os::unix::fs::symlink("/usr", &link_path).unwrap();
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("link", State::KeptForUser)]);
    std::fs::remove_file(&link_path).unwrap();
    std::fs::create_dir_all(&link_path).unwrap();
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("link", State::Blocked)]);
}

fn mcp_command(f: &Fixture) -> Item {
    ItemKind::NamedEntry(NamedEntry {
        name: "agent-ways".into(),
        value: json!({"command": "{bin}/ways-mcp"}),
        via: Registration::Command(CommandLine {
            program: "tool".into(),
            env: vec![EnvVar { name: "TOOL_HOME".into(), value: f.home.display().to_string() }],
            read: Read::Command { args: vec!["mcp".into(), "get".into(), "{name}".into()], pointer: "/server".into() },
            add: vec!["mcp".into(), "add".into(), "{name}".into(), "{json}".into()],
            remove: vec!["mcp".into(), "remove".into(), "{name}".into()],
            writes: Some(f.toml_doc().path),
        }),
        ours: Some(FileNameAt { pointer: "/command".into(), stem: "ways-mcp".into() }),
    })
    .into()
}

#[test]
fn a_named_entry_through_the_command_line_is_read_first_and_written_only_on_change() {
    let f = Fixture::new("namedcmd");
    let spec = f.spec(vec![mcp_command(&f)]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("named-entry", State::Add)]);
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert!(a.failed.is_empty(), "{:?}", a.failed);
    assert_eq!(cli.named.borrow()["agent-ways"], json!({"command": format!("{}/bin/ways-mcp", f.app.display())}));
    cli.calls.borrow_mut().clear();
    apply(&spec, Mode::Converge, &c).unwrap();
    assert!(cli.writes().is_empty(), "a second apply runs no command that writes: {:?}", cli.writes());
    cli.named.borrow_mut().insert("agent-ways".into(), json!({"command": "/opt/old/ways-mcp"}));
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("named-entry", State::Replace)]);
    apply(&spec, Mode::Withdraw, &c).unwrap();
    assert!(cli.named.borrow().is_empty());
}

fn extension(f: &Fixture, hook_cmd: &str) -> Item {
    let a = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
    ItemKind::Extension(Extension {
        review_hooks: vec![],
        id: "agent-ways".into(),
        marketplace: "agent-ways-local".into(),
        bundle: Bundle::Rendered {
            files: vec![
                BundleFile { path: "market.json".into(), content: "{\"name\": \"agent-ways-local\", \"plugins\": [\"agent-ways\"]}".into() },
                BundleFile { path: "agent-ways/plugin.json".into(), content: "{\"name\": \"agent-ways\", \"version\": \"{version}\"}".into() },
                BundleFile { path: "agent-ways/hooks.json".into(), content: format!("{{\"Stop\": [{{\"command\": \"{hook_cmd}\"}}]}}") },
            ],
            version: "1.0.0-{hash}".into(),
        },
        program: "tool".into(),
        env: vec![],
        listed: "{id}@{marketplace}".into(),
        list: Listing { args: a("ext list"), array: "/items".into(), key: "/id".into(), value: "/version".into() },
        markets: Listing { args: a("market list"), array: "/markets".into(), key: "/name".into(), value: "/path".into() },
        add: a("ext add {listed}"),
        remove: a("ext remove {listed}"),
        update: Some(a("ext update {listed}")),
        market_add: a("market add {dir}"),
        market_remove: a("market remove {marketplace}"),
        writes: Some(f.toml_doc().path),
        floor: Some(Floor { args: a("--version"), min: "2.0".into() }),
    })
    .into()
}

#[test]
fn a_rendered_extension_bundle_is_versioned_by_its_content() {
    let f = Fixture::new("ext");
    let mut spec = f.spec(vec![extension(&f, "{bin}/tool-host stop")]);
    spec.review = Some("/hooks".into());
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    let p = plan(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&p), [("extension", State::Add)]);
    assert_eq!(p.steps[0].review, ["every hook of agent-ways@agent-ways-local awaits review in /hooks"]);
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert!(a.failed.is_empty(), "{:?}", a.failed);
    let dir = f.store.bundle_dir("agent-ways-local");
    let hooks = read(dir.join("agent-ways/hooks.json"));
    assert!(hooks.contains(&format!("{}/bin/tool-host stop", f.app.display())), "{hooks}");
    let version = cli.exts.borrow()["agent-ways@agent-ways-local"].clone();
    assert!(version.starts_with("1.0.0-") && version.len() == 22, "{version}");
    assert!(read(dir.join("agent-ways/plugin.json")).contains(&version));

    cli.calls.borrow_mut().clear();
    assert_eq!(states(&apply(&spec, Mode::Converge, &c).unwrap().plan), [("extension", State::Keep)]);
    assert!(cli.writes().is_empty(), "an unchanged bundle runs no command that writes: {:?}", cli.writes());

    // A changed file changes the version, and the extension is updated.
    let mut changed = f.spec(vec![extension(&f, "{bin}/tool-host stop --v2")]);
    changed.review = Some("/hooks".into());
    let a = apply(&changed, Mode::Converge, &c).unwrap();
    assert_eq!(states(&a.plan), [("extension", State::Refresh)]);
    assert_ne!(cli.exts.borrow()["agent-ways@agent-ways-local"], version);

    // Removed by hand: not installed again.
    cli.exts.borrow_mut().clear();
    assert_eq!(states(&plan(&changed, Mode::Converge, &c).unwrap()), [("extension", State::KeptForUser)]);

    // Asked for, it is, whether or not its marketplace went with it.
    let asked = Context { asked: true, ..ctx(&f, &procs, &cli) };
    for market_gone in [false, true] {
        cli.exts.borrow_mut().clear();
        if market_gone {
            cli.markets.borrow_mut().clear();
        }
        assert_eq!(states(&apply(&changed, Mode::Converge, &c).unwrap().plan), [("extension", State::KeptForUser)], "marketplace gone: {market_gone}");
        let a = apply(&changed, Mode::Converge, &asked).unwrap();
        assert!(a.failed.is_empty(), "{:?}", a.failed);
        assert_eq!(states(&a.plan), [("extension", State::Add)]);
        assert_eq!((cli.markets.borrow().len(), cli.exts.borrow().len()), (1, 1));
    }
    assert_eq!(states(&plan(&changed, Mode::Converge, &asked).unwrap()), [("extension", State::Keep)], "asking changes nothing that is in place");

    let w = apply(&changed, Mode::Withdraw, &c).unwrap();
    assert!(w.failed.is_empty(), "{:?}", w.failed);
    assert!(cli.markets.borrow().is_empty() && cli.exts.borrow().is_empty());
    assert!(!dir.exists(), "the rendered bundle goes with it");
}

#[test]
fn an_extension_below_its_floor_is_pending() {
    let f = Fixture::new("floor");
    let mut spec = f.spec(vec![extension(&f, "{bin}/h")]);
    if let ItemKind::Extension(e) = &mut spec.items[0].kind {
        e.floor = Some(Floor { args: vec!["--version".into()], min: "3.0".into() });
    }
    let (procs, cli) = (no_procs(), Cli::default());
    let p = plan(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    assert_eq!(states(&p), [("extension", State::Blocked)]);
    assert!(p.steps[0].detail.contains("older than 3.0"), "{}", p.steps[0].detail);
    assert!(!p.steps[0].forceable, "force does not raise a version");
}

fn running_spec(f: &Fixture) -> ActivationSpec {
    let mut spec = f.spec(vec![named_in_toml(f), extension(f, "{bin}/h")]);
    spec.running = Running { programs: vec![Program { program: "tool".into(), package: "@acme/tool".into() }], writes: vec![f.toml_doc().path], exclude: vec!["tool-helper".into()] };
    spec
}

fn tool(pid: u32) -> Proc {
    Proc { pid, argv: vec!["/usr/local/bin/tool".into(), "resume".into()] }
}

#[test]
fn a_running_harness_blocks_the_steps_that_write_its_config() {
    let f = Fixture::new("running");
    std::fs::write(f.home.join("conf.toml"), USER_TOML).unwrap();
    let spec = running_spec(&f);
    let cli = Cli::default();
    let procs = Procs { list: Ok(vec![tool(4242), Proc { pid: 7, argv: vec!["/usr/bin/tool-helper".into()] }]), ancestors: vec![99, 1] };
    let c = ctx(&f, &procs, &cli);
    let p = plan(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&p), [("named-entry", State::Blocked), ("extension", State::Blocked)]);
    assert_eq!(p.steps[0].blocked_by, Some(Blocker::Process { pid: 4242, argv: tool(4242).argv }));
    // Which command takes --force is the caller's to say.
    let detail = &p.steps[0].detail;
    assert!(detail.contains("run this again") && !detail.contains("--force"), "{detail}");
    assert!(p.steps.iter().all(|s| s.forceable));
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(read(f.home.join("conf.toml")), USER_TOML, "nothing written while it runs");
    assert!(cli.writes().is_empty() && a.done.is_empty());

    let forced = Context { force: true, ..ctx(&f, &procs, &cli) };
    let a = apply(&spec, Mode::Converge, &forced).unwrap();
    assert_eq!(states(&a.plan), [("named-entry", State::Add), ("extension", State::Add)]);
    assert!(a.plan.steps[0].notes.iter().any(|n| n.contains("--force") && n.contains("4242")), "{:?}", a.plan.steps[0].notes);
    assert!(read(f.home.join("conf.toml")).contains("agent-ways"));
}

#[cfg(unix)]
#[test]
fn a_forced_command_backs_up_the_document_it_rewrites() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new("backup");
    let (doc, bak) = (f.home.join("conf.toml"), f.home.join("conf.toml.bak"));
    let spec = f.spec(vec![extension(&f, "{bin}/h")]);
    let cli = Cli::default();
    let procs = no_procs();
    let c = ctx(&f, &procs, &cli);
    let forced = Context { force: true, asked: true, ..ctx(&f, &procs, &cli) };

    // With no document there is nothing to copy, and the install runs.
    let a = apply(&spec, Mode::Converge, &forced).unwrap();
    assert!(a.failed.is_empty() && !bak.exists(), "{:?}", a.failed);

    std::fs::write(&doc, USER_TOML).unwrap();
    std::fs::set_permissions(&doc, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(plan(&spec, Mode::Converge, &forced).unwrap().steps[0].notes.is_empty(), "nothing runs, so nothing is copied");
    cli.exts.borrow_mut().clear();
    plan(&spec, Mode::Converge, &forced).unwrap();
    assert!(!bak.exists(), "a plan copies nothing");
    let a = apply(&spec, Mode::Converge, &forced).unwrap();
    assert_eq!(read(&bak), USER_TOML);
    assert_eq!(std::fs::metadata(&bak).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(a.plan.steps[0].notes.iter().any(|n| n.contains(&bak.display().to_string())), "{:?}", a.plan.steps[0].notes);

    // A write cut short leaves an empty document. Forcing again keeps the
    // copy that still holds the user's settings.
    std::fs::write(&doc, "").unwrap();
    cli.exts.borrow_mut().clear();
    apply(&spec, Mode::Converge, &forced).unwrap();
    assert_eq!(read(&bak), USER_TOML);

    // A command that fails names the copy.
    std::fs::write(&doc, "model = \"new\"\n").unwrap();
    cli.exts.borrow_mut().clear();
    let broken = Broken(&cli);
    let a = apply(&spec, Mode::Converge, &Context { runner: &broken, ..forced }).unwrap();
    assert!(a.failed.len() == 1 && a.failed[0].contains(&bak.display().to_string()), "{:?}", a.failed);
    assert_eq!(read(&bak), "model = \"new\"\n");

    // A run without force keeps no copy.
    std::fs::remove_file(&bak).unwrap();
    apply(&spec, Mode::Withdraw, &c).unwrap();
    assert!(!bak.exists());
}

/// A command line that lists and then fails to install.
struct Broken<'a>(&'a Cli);

impl Runner for Broken<'_> {
    fn run(&self, program: &str, args: &[String], env: &[(String, String)]) -> Result<Output, String> {
        if args.starts_with(&["ext".into(), "add".into()]) {
            return Ok(Output { success: false, stdout: String::new(), stderr: "cut short".into() });
        }
        self.0.run(program, args, env)
    }
}

#[test]
fn a_harness_process_that_started_the_run_does_not_block_it() {
    let f = Fixture::new("ancestor");
    let spec = running_spec(&f);
    let cli = Cli::default();
    let procs = Procs { list: Ok(vec![tool(500)]), ancestors: vec![600, 500, 1] };
    let p = plan(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    assert_eq!(states(&p), [("named-entry", State::Add), ("extension", State::Add)]);
    assert!(p.steps[0].notes.iter().any(|n| n.contains("pid 500") && n.contains("can still write")), "{:?}", p.steps[0].notes);
}

#[test]
fn a_host_that_cannot_list_processes_blocks_the_step() {
    let f = Fixture::new("nolist");
    let spec = running_spec(&f);
    let cli = Cli::default();
    let procs = Procs { list: Err("no listing here".into()), ancestors: vec![] };
    let p = plan(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    assert_eq!(states(&p)[0], ("named-entry", State::Blocked));
    assert!(matches!(&p.steps[0].blocked_by, Some(Blocker::Reason(r)) if r.contains("no listing here")));
    assert!(p.steps[0].forceable);
    // A document the harness does not write is not blocked.
    let mut other = spec.clone();
    other.running.writes = vec![f.json_doc().path];
    assert_eq!(states(&plan(&other, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap())[0], ("named-entry", State::Add));
}

#[test]
fn an_item_whose_facility_is_unsupported_is_listed_and_not_applied() {
    let f = Fixture::new("unsupported");
    let mut item = hooks_item(&f, &[("Stop", &["{bin}/tool stop"])]);
    item.needs = Some(Facility::HookStop);
    let spec = f.spec(vec![item]);
    let (procs, cli) = (no_procs(), Cli::default());
    let support = |fac: Facility| if fac == Facility::HookStop { Support::Unsupported("no turn-end hook") } else { Support::Supported };
    let c = Context { support: Some(&support), ..ctx(&f, &procs, &cli) };
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&a.plan), [("hook-entries", State::Unsupported)]);
    assert!(a.plan.steps[0].detail.contains("no turn-end hook"));
    assert!(!f.home.join("prefs.json").exists(), "nothing written");
}

#[test]
fn a_spec_of_another_protocol_version_fails_to_plan() {
    let f = Fixture::new("protocol");
    let mut spec = f.spec(vec![]);
    spec.protocol = 2;
    let (procs, cli) = (no_procs(), Cli::default());
    assert!(plan(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap_err().0.contains("protocol 2"));
}

fn read_json(p: impl AsRef<Path>) -> Value {
    serde_json::from_str(&read(p)).unwrap()
}

fn strings_item(doc: Document, values: &[&str]) -> Item {
    ItemKind::StringSet { document: doc, pointer: "/allow".into(), values: values.iter().map(|v| v.to_string()).collect() }.into()
}

/// A named entry through the command line with no ownership predicate, so
/// only the record says it is agent-ways'.
fn mcp_unowned(f: &Fixture) -> Item {
    let mut item = mcp_command(f);
    if let ItemKind::NamedEntry(e) = &mut item.kind {
        e.ours = None;
    }
    item
}

fn running(spec: &mut ActivationSpec, writes: &[String]) {
    spec.running = Running { programs: vec![Program { program: "tool".into(), package: "@acme/tool".into() }], writes: writes.to_vec(), exclude: vec![] };
}

#[test]
fn a_blocked_withdrawal_keeps_the_record_and_a_later_one_removes_the_entry() {
    let f = Fixture::new("blockedwd");
    let mut spec = f.spec(vec![mcp_unowned(&f), extension(&f, "{bin}/h")]);
    running(&mut spec, &[f.toml_doc().path]);
    let cli = Cli::default();
    let idle = no_procs();
    let a = apply(&spec, Mode::Converge, &ctx(&f, &idle, &cli)).unwrap();
    assert!(a.failed.is_empty(), "{:?}", a.failed);
    assert!(cli.named.borrow().contains_key("agent-ways") && !cli.exts.borrow().is_empty());

    // The harness runs: the withdrawal is blocked, and the record keeps both.
    let busy = Procs { list: Ok(vec![tool(4242)]), ancestors: vec![1] };
    let w = apply(&spec, Mode::Withdraw, &ctx(&f, &busy, &cli)).unwrap();
    assert_eq!(states(&w.plan), [("named-entry", State::Blocked), ("extension", State::Blocked)]);
    let record = f.store.read_record().unwrap().unwrap();
    assert!(record.named.contains_key("agent-ways") && record.extensions.contains_key("agent-ways"), "{record:?}");

    // Closed: the next withdrawal removes both, and the record empties.
    let w = apply(&spec, Mode::Withdraw, &ctx(&f, &idle, &cli)).unwrap();
    assert_eq!(states(&w.plan), [("named-entry", State::Remove), ("extension", State::Remove)]);
    assert!(w.failed.is_empty(), "{:?}", w.failed);
    assert!(cli.named.borrow().is_empty() && cli.exts.borrow().is_empty() && cli.markets.borrow().is_empty());
    assert!(f.store.read_record().unwrap().unwrap().is_empty());
}

#[cfg(unix)]
#[test]
fn an_unreadable_record_of_another_target_keeps_a_link() {
    let f = Fixture::new("unread");
    let link_path = f.root.join("home/.agents/skills");
    let spec = f.spec(vec![ItemKind::Link { path: link_path.display().to_string(), folder: "skills".into() }.into()]);
    let (procs, cli) = (no_procs(), Cli::default());
    apply(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    let other = BaseStore::new(f.root.join("state/other"));
    std::fs::create_dir_all(other.dir()).unwrap();
    std::fs::write(other.dir().join("target.json"), "{ not json").unwrap();
    let c = Context { others: std::slice::from_ref(&other), ..ctx(&f, &procs, &cli) };
    let w = apply(&spec, Mode::Withdraw, &c).unwrap();
    assert_eq!(states(&w.plan), [("link", State::Blocked)]);
    assert!(std::fs::symlink_metadata(&link_path).is_ok(), "the link stays");
    assert!(f.store.read_record().unwrap().unwrap().links.contains_key(&link_path.display().to_string()), "and the record keeps it");
    std::fs::write(other.dir().join("target.json"), "{}").unwrap();
    assert_eq!(states(&apply(&spec, Mode::Withdraw, &c).unwrap().plan), [("link", State::Remove)]);
    assert!(std::fs::symlink_metadata(&link_path).is_err());
}

#[test]
fn a_blocked_converge_after_a_move_keeps_the_old_roots_for_the_withdrawal() {
    let f = Fixture::new("moved");
    // The binaries live outside the app, so a root of `app/bin` would not
    // name them.
    let mut v1 = f.spec(vec![hooks_item(&f, &[("Stop", &["{bin}/tool stop"])])]);
    v1.bin = f.root.join("bin-a").display().to_string();
    running(&mut v1, &[f.json_doc().path]);
    let cli = Cli::default();
    let idle = no_procs();
    apply(&v1, Mode::Converge, &ctx(&f, &idle, &cli)).unwrap();
    let old = format!("\"{}/tool\" stop", f.root.join("bin-a").display());
    assert_eq!(read_json(f.home.join("prefs.json"))["hooks"]["Stop"], json!([hook(&old)]));

    // The app and its binaries move, and the converge is blocked.
    let mut v2 = v1.clone();
    v2.app = f.root.join("app-b").display().to_string();
    v2.bin = f.root.join("bin-b").display().to_string();
    let busy = Procs { list: Ok(vec![tool(4242)]), ancestors: vec![1] };
    let a = apply(&v2, Mode::Converge, &ctx(&f, &busy, &cli)).unwrap();
    assert_eq!(states(&a.plan), [("hook-entries", State::Blocked)]);
    let roots = f.store.read_record().unwrap().unwrap().roots;
    assert_eq!(roots.len(), 2, "both roots are kept: {roots:?}");
    assert_eq!(roots[1].bin, f.root.join("bin-a").display().to_string());

    let w = apply(&v2, Mode::Withdraw, &ctx(&f, &idle, &cli)).unwrap();
    assert_eq!(states(&w.plan), [("hook-entries", State::Remove)]);
    assert!(read_json(f.home.join("prefs.json")).get("hooks").is_none(), "the old root's hook goes: {}", read(f.home.join("prefs.json")));
}

fn s_doc(f: &Fixture) -> Document {
    Document { path: f.home.join("s.json").display().to_string(), format: Format::Json }
}

#[test]
fn what_a_later_spec_drops_is_removed_by_converge_and_by_withdrawal() {
    let f = Fixture::new("dropped");
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    std::fs::write(f.home.join("s.json"), json!({"allow": ["mine"]}).to_string()).unwrap();
    let v1 = f.spec(vec![strings_item(s_doc(&f), &["ours"]), mcp_unowned(&f), extension(&f, "{bin}/h")]);
    let v2 = f.spec(vec![]);

    // Converging with v2 removes the string and the named entry.
    apply(&v1, Mode::Converge, &c).unwrap();
    assert_eq!(read_json(f.home.join("s.json")), json!({"allow": ["mine", "ours"]}));
    let a = apply(&v2, Mode::Converge, &c).unwrap();
    assert!(a.failed.is_empty(), "{:?}", a.failed);
    assert_eq!(read_json(f.home.join("s.json")), json!({"allow": ["mine"]}));
    assert!(cli.named.borrow().is_empty(), "the dropped entry is unregistered");
    assert!(cli.exts.borrow().is_empty() && cli.markets.borrow().is_empty(), "the dropped extension is removed");
    assert!(f.store.read_record().unwrap().unwrap().is_empty());

    // Withdrawing with v2 after a v1 converge removes them too.
    apply(&v1, Mode::Converge, &c).unwrap();
    let w = apply(&v2, Mode::Withdraw, &c).unwrap();
    assert!(w.failed.is_empty(), "{:?}", w.failed);
    assert_eq!(states(&w.plan), [("string-set", State::Remove), ("named-entry", State::Remove), ("extension", State::Remove)]);
    assert_eq!(read_json(f.home.join("s.json")), json!({"allow": ["mine"]}));
    assert!(cli.named.borrow().is_empty() && cli.exts.borrow().is_empty() && cli.markets.borrow().is_empty());
    assert!(!plan(&v2, Mode::Withdraw, &c).unwrap().changes());
}

#[test]
fn a_withdrawal_removes_an_item_whose_facility_is_now_unsupported() {
    let f = Fixture::new("unsupwd");
    std::fs::write(f.home.join("s.json"), json!({"allow": ["mine"]}).to_string()).unwrap();
    let mut item = strings_item(s_doc(&f), &["ours"]);
    item.needs = Some(Facility::HookStop);
    let spec = f.spec(vec![item]);
    let (procs, cli) = (no_procs(), Cli::default());
    apply(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    assert_eq!(read_json(f.home.join("s.json")), json!({"allow": ["mine", "ours"]}));
    let gone = |fac: Facility| if fac == Facility::HookStop { Support::Unsupported("withdrawn") } else { Support::Supported };
    let c = Context { support: Some(&gone), ..ctx(&f, &procs, &cli) };
    let w = apply(&spec, Mode::Withdraw, &c).unwrap();
    assert_eq!(states(&w.plan), [("string-set", State::Remove)]);
    assert_eq!(read_json(f.home.join("s.json")), json!({"allow": ["mine"]}));
}

fn toml_hooks(f: &Fixture) -> Item {
    let mut item = hooks_item(f, &[("Stop", &["{bin}/tool stop"])]);
    if let ItemKind::HookEntries(h) = &mut item.kind {
        h.document = f.toml_doc();
    }
    item
}

const USER_TOML_HOOKS: &str = "# the user's config\nmodel = \"o\"\n\n[[hooks.Stop]]\n# my own stop hook\nmatcher = \"\" # any\nwhen = 1979-05-27T07:32:00Z\n\n[[hooks.Stop.hooks]]\ntype = \"command\" # run it\ncommand = \"/usr/bin/mine\"\n";

#[test]
fn toml_hook_entries_keep_the_user_s_comments_and_datetimes() {
    let f = Fixture::new("tomlhooks");
    std::fs::write(f.home.join("conf.toml"), USER_TOML_HOOKS).unwrap();
    let spec = f.spec(vec![toml_hooks(&f)]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert!(a.failed.is_empty(), "{:?}", a.failed);
    let text = read(f.home.join("conf.toml"));
    assert!(text.starts_with(USER_TOML_HOOKS), "the user's entry, its comments and its datetime stay as written:\n{text}");
    assert!(text.contains(&format!("\"{}/bin/tool\" stop", f.app.display())), "ours is appended:\n{text}");
    assert!(!plan(&spec, Mode::Converge, &c).unwrap().changes());
    let w = apply(&spec, Mode::Withdraw, &c).unwrap();
    assert!(w.failed.is_empty(), "{:?}", w.failed);
    assert_eq!(read(f.home.join("conf.toml")), USER_TOML_HOOKS, "byte-identical after withdrawal");
}

#[test]
fn a_withdrawal_removes_a_table_agent_ways_created_and_keeps_one_the_user_wrote() {
    let f = Fixture::new("tomlheader");
    let spec = f.spec(vec![toml_hooks(&f)]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    for seed in ["model = \"o\"\n", "model = \"o\"\n\n[hooks] # the user's\n"] {
        std::fs::write(f.home.join("conf.toml"), seed).unwrap();
        let _ = std::fs::remove_dir_all(f.store.dir());
        apply(&spec, Mode::Converge, &c).unwrap();
        assert!(read(f.home.join("conf.toml")).contains("[[hooks.Stop]]"));
        apply(&spec, Mode::Withdraw, &c).unwrap();
        assert_eq!(read(f.home.join("conf.toml")), seed, "the seed comes back as it was");
    }
}

#[test]
fn a_withdrawal_with_no_base_keeps_a_table_the_user_wrote() {
    let f = Fixture::new("tomlnobase");
    let spec = f.spec(vec![toml_hooks(&f)]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    let seed = "model = \"o\"\n\n# my hooks live here\n[hooks]\n";
    std::fs::write(f.home.join("conf.toml"), seed).unwrap();
    apply(&spec, Mode::Converge, &c).unwrap();
    let held = read(f.home.join("conf.toml"));
    assert!(held.contains("[[hooks.Stop]]"), "{held}");
    // The file holds an exact copy of our entry, and no base is on disk.
    std::fs::remove_dir_all(f.store.dir()).unwrap();
    let w = apply(&spec, Mode::Withdraw, &c).unwrap();
    assert!(w.failed.is_empty(), "{:?}", w.failed);
    assert_eq!(states(&w.plan), [("hook-entries", State::Remove)]);
    let text = read(f.home.join("conf.toml"));
    assert!(text.contains("# my hooks live here\n[hooks]"), "the user's comment and header stay:\n{text}");
    assert!(text.contains("model = \"o\""), "{text}");
    assert!(!text.contains("[[hooks.Stop]]"), "our entry goes:\n{text}");
}

#[test]
fn an_unsupported_item_s_removal_names_the_reason() {
    let f = Fixture::new("unsupreason");
    let mut item = hooks_item(&f, &[("Stop", &["{bin}/tool stop"])]);
    item.needs = Some(Facility::HookStop);
    let spec = f.spec(vec![item]);
    let (procs, cli) = (no_procs(), Cli::default());
    apply(&spec, Mode::Converge, &ctx(&f, &procs, &cli)).unwrap();
    let gone = |fac: Facility| if fac == Facility::HookStop { Support::Unsupported("no turn-end hook") } else { Support::Supported };
    let c = Context { support: Some(&gone), ..ctx(&f, &procs, &cli) };
    let p = plan(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&p), [("hook-entries", State::Unsupported), ("hook-entries", State::Remove)]);
    let detail = &p.steps[1].detail;
    assert!(detail.contains("no turn-end hook"), "{detail}");
    assert!(!detail.contains("no longer ships"), "{detail}");
}

#[test]
fn a_bundle_file_deleted_at_the_same_version_is_written_again_without_a_command() {
    let f = Fixture::new("rewrite");
    let spec = f.spec(vec![extension(&f, "{bin}/h")]);
    let (procs, cli) = (no_procs(), Cli::default());
    let c = ctx(&f, &procs, &cli);
    apply(&spec, Mode::Converge, &c).unwrap();
    let hooks = f.store.bundle_dir("agent-ways-local").join("agent-ways/hooks.json");
    std::fs::remove_file(&hooks).unwrap();
    cli.calls.borrow_mut().clear();
    let a = apply(&spec, Mode::Converge, &c).unwrap();
    assert_eq!(states(&a.plan), [("extension", State::Refresh)]);
    assert!(hooks.is_file(), "the file is written again");
    assert!(cli.writes().is_empty(), "no command of the harness runs: {:?}", cli.writes());
    assert_eq!(states(&plan(&spec, Mode::Converge, &c).unwrap()), [("extension", State::Keep)]);
}

#[test]
fn opting_out_of_a_string_set_restores_the_original_list_or_its_absence() {
    for user in [json!({}), json!({"allow":[]}), json!({"allow":["personal"]})] {
        let f = Fixture::new("empty-strings");
        let doc = f.json_doc();
        std::fs::write(&doc.path, user.to_string()).unwrap();
        let (procs, cli) = (no_procs(), Cli::default());
        let c = ctx(&f, &procs, &cli);
        for wanted in [&["suite"][..], &[]] {
            let spec = f.spec(vec![strings_item(doc.clone(), wanted)]);
            let applied = apply(&spec, Mode::Converge, &c).unwrap();
            assert!(applied.failed.is_empty(), "{:?}", applied.failed);
            assert!(!plan(&spec, Mode::Converge, &c).unwrap().changes());
        }
        assert_eq!(read_json(&doc.path), user);
    }
}
