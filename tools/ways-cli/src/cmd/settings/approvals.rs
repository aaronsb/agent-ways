// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Reviewer choices and per-tool approvals live in the harness user's own
//! document. Project settings, object imports, repair and updates cannot
//! grant permissions.
use super::{fail, tui, Out};
use activation_core::codec::Doc;
use agent_settings::{
    exit,
    writer::{write_atomic, Lock},
};
use agent_tui::tree::{Action, Kind, Node, Setting};
use harness_api::{HarnessKind, HookReview, ToolPolicy, ToolRegistration, ToolStorage, MCP_TOOLS};
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

use crate::config::{Config, Target as HomeTarget};

pub const HELP: &str = "Approvals apply to future sessions across projects in this harness home. Approve allows a tool, prompt asks, inherit removes the exact choice. Some harnesses also support auto and writes. Deny rules and managed policy still apply. Restart the harness after changes. Select a home and press R to review its hooks and tools.";
const PREFIX: &str = "approvals.";
/// What stands for a saved reviewer that Ways does not know.
const UNRECOGNIZED: &str = "unrecognized";

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("operation").args(["list","approve_missing","set","set_reviewer","setup","review","hooks","review_hooks"]).multiple(false)))]
pub struct Args {
    /// Restrict to this harness, e.g. codex or claude-code
    #[arg(long)]
    harness: Option<HarnessKind>,
    /// Select an enabled harness configuration directory from ways manage target list
    #[arg(long, value_name = "DIR")]
    target: Option<String>,
    /// Review this home's hooks and MCP tools interactively
    #[arg(long)]
    review: bool,
    /// Review just the native hooks in this user home on a terminal
    #[arg(long)]
    review_hooks: bool,
    /// Inspect native hook trust without changing it
    #[arg(long)]
    hooks: bool,
    /// Print the user-level choices without opening the screens
    #[arg(long)]
    list: bool,
    /// Approve the eight shipped tools wherever no per-tool choice exists
    #[arg(long)]
    approve_missing: bool,
    /// Change one tool to approve, prompt, writes, auto or inherit
    #[arg(long, num_args=2, value_names=["TOOL","MODE"])]
    set: Option<Vec<String>>,
    /// Set the default reviewer of eligible requests in one Codex home: user, auto_review or inherit
    #[arg(long, value_name = "MODE")]
    set_reviewer: Option<String>,
    /// Offer the initial opt-in on a terminal, otherwise just print the command
    #[arg(long, hide = true)]
    setup: bool,
    #[arg(long, hide = true, conflicts_with = "operation")]
    snap: Option<String>,
    #[arg(long, hide = true, conflicts_with = "operation")]
    depth: Option<String>,
    #[arg(long, hide=true, conflicts_with="operation", action=clap::ArgAction::Append, allow_hyphen_values=true)]
    keys: Vec<String>,
}

pub(super) struct Target {
    pub path: PathBuf,
    policy: ToolPolicy,
    pub(super) kind: HarnessKind,
    dir: PathBuf,
}

pub(super) struct Change<'a> {
    pub tool: &'a str,
    pub mode: &'a str,
    pub loaded: Option<&'a str>,
}

pub(super) fn targets() -> Result<Vec<Target>, String> {
    fn resolve(home: &HomeTarget) -> Option<Target> {
        let kind = home.harness_kind()?;
        let policy = kind.registered().approvals?;
        let dir = home.dir();
        Some(Target { kind, path: dir.join(policy.file), dir, policy })
    }
    let homes = Config::user_homes(|h| resolve(h).is_some_and(|t| t.active())).map_err(|e| e.to_string())?;
    Ok(homes.iter().filter_map(resolve).collect())
}

/// Whether the harness this process serves a hook of is known to offer its
/// sessions the MCP tool `tool`: the home's own settings register the
/// server, and no rule there takes the tool away. The descriptor says where
/// each harness keeps that. False for anything missing or unreadable, so
/// text that tells an agent to call the tool is left out when in doubt. A
/// server that is registered and fails to start is not seen here, nor is a
/// rule in a project's settings.
///
/// References:
/// - ADR-521 item 2: the engine asks for a reported fact, and unknown is an
///   answer that means the quieter choice.
pub(crate) fn offered(tool: &str) -> bool {
    let Some(kind) = crate::session::hook_harness() else { return false };
    let Some((policy, dir)) = kind.registered().approvals.zip(crate::config::current_home(kind)) else { return false };
    let home = Target { kind, path: dir.join(policy.file), dir, policy };
    let Ok((_, doc)) = home.read_doc() else { return false };
    let registered = match policy.registration {
        ToolRegistration::Enabled(enabled) => doc.get(enabled) == Some(Value::Bool(true)),
        // Any `ways-mcp`, such as a checkout's: a grant asks for the
        // installed one, and this only asks whether the tools are there.
        ToolRegistration::UserServer => crate::config::default_home(kind).is_some_and(|d| crate::cmd::mcp_register::runs_ways_mcp(&home.dir, &d)),
    };
    registered && home.offers(&doc, tool)
}

/// Whether a permission rule covers the tool `name`: by its name, by its
/// server's, or by a glob.
fn covers(rule: &str, name: &str, prefix: &str) -> bool {
    rule == name || rule == prefix.trim_end_matches("__") || (rule.contains('*') && glob::Pattern::new(rule).is_ok_and(|p| p.matches(name)))
}

impl Target {
    /// Whether nothing in `doc` keeps `tool` from the harness's sessions.
    fn offers(&self, doc: &Doc, tool: &str) -> bool {
        match self.policy.storage {
            ToolStorage::Fields { server, .. } => {
                let names = |key: &str| doc.get(&format!("{server}/{key}")).map(|v| v.as_array().is_some_and(|a| a.iter().any(|t| t == tool)));
                doc.get(&format!("{server}/enabled")) != Some(Value::Bool(false))
                    && names("enabled_tools") != Some(false)
                    && names("disabled_tools") != Some(true)
            }
            ToolStorage::Rules { prefix, deny, .. } => {
                let name = format!("{prefix}{tool}");
                self.rules(doc, deny).is_ok_and(|rules| !rules.iter().filter_map(Value::as_str).any(|r| covers(r, &name, prefix)))
            }
        }
    }

    fn selected(&self) -> Result<(), String> {
        if !targets()?.iter().any(|t| t.kind == self.kind && t.dir == self.dir) {
            return Err(format!("{} is no longer enabled", self.dir.display()));
        }
        Ok(())
    }

    pub(super) fn home_target(&self) -> HomeTarget {
        HomeTarget::of(self.dir.display().to_string(), self.kind)
    }

    pub(super) fn matches(&self, kind: HarnessKind, path: &Path) -> bool {
        self.kind == kind && activation_core::same_path(&self.dir, path)
    }

    pub(super) fn review_action(&self) -> Action {
        Action::new("review permissions", format!("ways manage approvals {} --review", self.selector()))
            .arg(agent_tui::tree::Arg::Interactive).key('R')
            .doc("Review native hooks and inherited tool permissions for this home. Press Enter to skip a choice.")
    }

    fn selector(&self) -> String {
        format!("--harness {} --target {}", self.kind, agent_tui::tree::quote(&self.dir.display().to_string()))
    }

    fn read_doc(&self) -> Result<(String, Doc), String> {
        let path = &self.path;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc = Doc::parse(self.policy.format, &text, path).map_err(|_| format!("Cannot parse {}", path.display()))?;
        Ok((text, doc))
    }

    /// The home's settings, once they show the installed server registered.
    fn load(&self) -> Result<(String, Doc), String> {
        let path = &self.path;
        let (text, doc) = self.read_doc()?;
        match self.policy.registration {
            ToolRegistration::Enabled(enabled) if doc.get(enabled) != Some(Value::Bool(true)) => {
                return Err(format!("Enable agent-ways in {} first", path.display()))
            }
            ToolRegistration::UserServer => {
                let default = crate::config::default_home(self.kind).ok_or("Missing default home")?;
                let registered = crate::cmd::mcp_register::status(&self.dir, &default);
                let expected = crate::paths::bin_root().join(format!("ways-mcp{}", std::env::consts::EXE_SUFFIX));
                if registered.as_deref().map(Path::new) != Some(expected.as_path()) {
                    return Err(format!("Missing or different agent-ways server in {}", self.dir.display()));
                }
            }
            _ => {}
        }
        Ok((text, doc))
    }

    pub fn active(&self) -> bool {
        self.load().is_ok()
    }

    fn rules(&self, doc: &Doc, pointer: &str) -> Result<Vec<Value>, String> {
        for (end, _) in pointer.match_indices('/').skip(1) {
            if doc.get(&pointer[..end]).is_some_and(|v| !v.is_object()) {
                return Err(format!("Invalid permissions object for {pointer}"));
            }
        }
        match doc.get(pointer) {
            None => Ok(vec![]),
            Some(Value::Array(a)) if a.iter().all(Value::is_string) => Ok(a),
            _ => Err(format!("Invalid permissions list {pointer}")),
        }
    }

    fn read(&self, doc: &Doc, tool: &str) -> Result<String, String> {
        if let Some(reviewer) = self.policy.reviewer.filter(|r| r.key == tool) {
            let Some(value) = doc.get(&format!("/{}", reviewer.key)) else { return Ok("inherit".into()) };
            let name = value.as_str().unwrap_or_default();
            let name = reviewer.aliases.iter().find(|(alias, _)| *alias == name).map_or(name, |(_, mode)| mode);
            if !reviewer.modes.contains(&name) {
                return Err(format!(
                    "Unrecognized {} in {}. Ways leaves it as it is. Edit the file to change it.",
                    reviewer.key,
                    self.path.display()
                ));
            }
            return Ok(name.into());
        }
        if !MCP_TOOLS.iter().any(|(name, _)| *name == tool) {
            return Err(format!("Unknown tool {tool}. Run ways settings approvals --list"));
        }
        let pointer = match self.policy.storage {
            ToolStorage::Fields { tools, field, .. } => format!("{tools}/{tool}/{field}"),
            ToolStorage::Rules { prefix, allow, ask, deny } => {
                let name = format!("{prefix}{tool}");
                let mut mode = "inherit";
                for (pointer, choice) in [(allow, "approve"), (ask, "prompt"), (deny, "deny")] {
                    for rule in self.rules(doc, pointer)? {
                        let pattern = rule.as_str().unwrap();
                        if pattern == name {
                            mode = choice;
                        } else if covers(pattern, &name, prefix) {
                            return Ok("covered".into());
                        }
                    }
                }
                return Ok(mode.into());
            }
        };
        // A malformed parent must never be replaced by a new table.
        for (end, _) in pointer.match_indices('/').skip(1) {
            if doc.get(&pointer[..end]).is_some_and(|v| !v.is_object()) {
                return Err(format!("Invalid approval table for {tool}"));
            }
        }
        match doc.get(&pointer) {
            None => Ok("inherit".into()),
            Some(Value::String(mode)) if self.policy.modes.contains(&mode.as_str()) => Ok(mode),
            _ => Err(format!("Unrecognized approval for {tool} in {}", self.path.display())),
        }
    }

    fn choices(&self, doc: &Doc) -> Result<Vec<(&'static str, String)>, String> {
        MCP_TOOLS.iter().map(|&(tool, _)| self.read(doc, tool).map(|v| (tool, v))).collect()
    }

    pub fn edit(&self, edits: &[Change]) -> Result<usize, String> {
        self.selected()?;
        let path = &self.path;
        if path.is_symlink() {
            return Err(format!("Refusing to replace a symlink at {}", path.display()));
        }
        let _lock = Lock::acquire_within(path, std::time::Duration::from_secs(2))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{} is locked", path.display()))?;
        let (before, mut doc) = self.load()?;
        let mut changed = 0;
        for &Change { tool, mode, loaded } in edits {
            let current = self.read(&doc, tool)?;
            if loaded.is_some_and(|old| old != current) {
                return Err(format!("{tool} changed on disk. Review the current choice first."));
            }
            if current == mode {
                continue;
            }
            if let Some(reviewer) = self.policy.reviewer.filter(|r| r.key == tool) {
                let pointer = format!("/{}", reviewer.key);
                if mode == "inherit" {
                    doc.remove_keeping_comments(&pointer);
                } else if reviewer.modes.contains(&mode) {
                    doc.set(&pointer, Value::String(mode.into()));
                } else {
                    return Err(format!("Choose inherit or {}", reviewer.modes.join(", ")));
                }
                changed += 1;
                continue;
            }
            if mode != "inherit" && !self.policy.modes.contains(&mode) {
                return Err(format!("Unknown mode {mode}. Choose inherit or {}", self.policy.modes.join(", ")));
            }
            match self.policy.storage {
                ToolStorage::Fields { tools, field, .. } => {
                    let pointer = format!("{tools}/{tool}/{field}");
                    if mode == "inherit" {
                        doc.remove_keeping_comments(&pointer);
                    } else {
                        doc.set(&pointer, Value::String(mode.into()));
                    }
                }
                ToolStorage::Rules { prefix, allow, ask, .. } => {
                    if matches!(current.as_str(), "deny" | "covered") {
                        return Err(format!("Existing policy covers {tool}. Review {}", path.display()));
                    }
                    let name = Value::String(format!("{prefix}{tool}"));
                    for (ptr, choice) in [(allow, "approve"), (ask, "prompt")] {
                        let mut rules = self.rules(&doc, ptr)?;
                        if rules.contains(&name) || mode == choice {
                            rules.retain(|v| v != &name);
                            if mode == choice {
                                rules.push(name.clone());
                            }
                            doc.set(ptr, Value::Array(rules));
                        }
                    }
                }
            }
            changed += 1;
        }
        if changed > 0 {
            let rendered = doc.render();
            let checked = Doc::parse(self.policy.format, &rendered, path).map_err(|_| "Invalid approval edit")?;
            if checked.view() != doc.view() {
                return Err("Approval edit did not round-trip".into());
            }
            if std::fs::read_to_string(path).map_err(|e| e.to_string())? != before {
                return Err(format!("{} changed during the edit. Try again.", path.display()));
            }
            self.selected()?;
            write_atomic(path, rendered).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(changed)
    }

    fn group(&self, home: &Path) -> Node {
        let label = format!("{} · {}", self.kind.registered().name, tui::build::tilde(&self.dir, home));
        let help = format!("{HELP}\n\nways manage approvals --review {}", self.selector());
        let mut tab = Node::group(label, help, vec![]).opened();
        let (_, doc) = match self.load() {
            Ok(pair) => pair,
            Err(e) => return tab.with_finding(e),
        };
        let shown = tui::build::tilde(&self.path, home);
        let options: Vec<_> =
            std::iter::once("inherit").chain(self.policy.modes.iter().copied()).map(str::to_owned).collect();
        let mut rows = Vec::new();
        let mut missing = false;
        for &(tool, description) in MCP_TOOLS {
            let mode = match self.read(&doc, tool) {
                Ok(mode) => mode,
                Err(e) => return tab.with_finding(e),
            };
            if matches!(mode.as_str(), "deny" | "covered") {
                rows.push(Node::group(format!("{tool} · {mode}"), "Managed by an existing rule in this home.", vec![]));
                continue;
            }
            missing |= mode == "inherit";
            let setting =
                Setting::new(Kind::Choice { options: options.clone(), multi: false }, mode, format!("user · {shown}"))
                    .default("inherit")
                    .store("user", self.path.clone(), format!("{PREFIX}{tool}"))
                    .shown_as(shown.clone());
            rows.push(Node::leaf(tool, format!("{description}\n\n{HELP}"), setting));
        }
        if let Some(reviewer) = self.policy.reviewer {
            match self.read(&doc, reviewer.key) {
                Ok(current) => {
                    let options =
                        std::iter::once("inherit").chain(reviewer.modes.iter().copied()).map(str::to_owned).collect();
                    let setting =
                        Setting::new(Kind::Choice { options, multi: false }, current, format!("user · {shown}"))
                            .default("inherit")
                            .store("user", self.path.clone(), format!("{PREFIX}{}", reviewer.key))
                            .shown_as(shown.clone());
                    rows.push(Node::leaf(reviewer.key, reviewer.help, setting));
                }
                // The row offers no choice, since a write is refused.
                Err(e) => {
                    rows.push(Node::group(format!("{} · {UNRECOGNIZED}", reviewer.key), e.clone(), vec![]));
                    tab = tab.with_finding(e);
                }
            }
        }
        tab.children = rows;
        if matches!(self.policy.hooks, HookReview::Host { .. }) {
            tab.actions.push(
                Action::new("inspect hooks", format!("ways manage approvals {} --hooks", self.selector()))
                    .reads()
                    .reports()
                    .doc(format!(
                        "Inspect hook trust. Press R for review or run ways manage approvals {} --review-hooks",
                        self.selector()
                    )),
            );
        }
        if missing {
            let action = Action::new("approve inherited tools", format!("ways settings approvals {} --approve-missing", self.selector())).confirm()
                .doc("Allow every inherited Ways and Attend tool across projects, including sending messages. Keep explicit choices.")
                .touches(shown);
            tab.actions.push(action);
        }
        tab.actions.push(self.review_action());
        tab
    }

    pub fn write(&self, file: &Path, values: &[agent_tui::Write]) -> Result<(), String> {
        if file != self.path {
            return Err("Wrong approval target".into());
        }
        let edits: Vec<_> = values
            .iter()
            .map(|w| Change {
                tool: w.store.key.strip_prefix(PREFIX).unwrap_or_default(),
                mode: w.value,
                loaded: Some(w.loaded),
            })
            .collect();
        self.edit(&edits).map(|_| ())
    }
}

pub(super) fn tab(targets: &[Target], home: &Path) -> Option<Node> {
    if targets.is_empty() {
        return None;
    }
    let groups: Vec<_> = targets.iter().map(|t| t.group(home)).collect();
    let mut tab = Node::group("approvals", HELP, groups).opened();
    if targets.len() == 1 {
        tab.actions = tab.children[0].actions.clone();
    }
    Some(tab)
}

fn hooks(t: &Target, review: bool) -> Out {
    let HookReview::Host { fallback } = t.policy.hooks else {
        println!("Hooks are configured by activation. This harness has no separate Ways hook review.");
        return Ok(());
    };
    t.selected().map_err(|e| fail(exit::REJECTED, e))?;
    let d = t.kind.registered();
    let host = d.host.ok_or_else(|| fail(exit::REJECTED, "Missing review host"))?;
    let (var, value) = d.home.binding(&t.dir).ok_or_else(|| fail(exit::REJECTED, "Cannot select this harness home"))?;
    let status =
        std::process::Command::new(crate::paths::bin_root().join(format!("{host}{}", std::env::consts::EXE_SUFFIX)))
            .args(["approvals", if review { "review" } else { "list" }])
            .env(var, value)
            .current_dir(&t.dir)
            .status();
    if !status.is_ok_and(|s| s.success()) {
        return Err(fail(
            exit::REJECTED,
            format!("Hook review unavailable for {}. Review in {} {fallback}.", t.dir.display(), d.name),
        ));
    }
    Ok(())
}

pub fn run(args: Args) -> Out {
    let review = args.review || args.review_hooks;
    let dir = args.target.as_ref().map(HomeTarget::new);
    let mut found = targets().map_err(|e| fail(exit::REJECTED, e))?;
    found.retain(|t| args.harness.is_none_or(|h| h == t.kind) && dir.as_ref().is_none_or(|d| d.matches_dir(&t.dir)));
    // Only installed integrations can offer approvals. A selector never
    // redirects to another target, including a disabled or unlisted one.
    if args.setup {
        found.retain(Target::active);
    }
    if found.is_empty() {
        if args.setup {
            return Ok(());
        }
        return Err(fail(exit::REJECTED, "No matching enabled home with Ways installed. Run ways manage target list."));
    }
    let setting = args.set.is_some() || args.set_reviewer.is_some();
    if (args.approve_missing || setting || review) && found.len() != 1 {
        for t in &found {
            eprintln!("  {}", t.selector());
        }
        return Err(fail(exit::USAGE, "Choose one enabled home with --target DIR or --harness NAME."));
    }
    let list = args.list || (args.snap.is_none() && args.keys.is_empty() && !std::io::stdout().is_terminal());
    if !list && !review && !args.hooks && !args.approve_missing && !args.setup && !setting {
        return tui::open_approvals(
            &tui::Open {
                tab: Some("approvals".into()),
                keys: args.keys,
                snap: args.snap,
                depth: args.depth,
                ..Default::default()
            },
            found,
        );
    }
    if review && !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        return Err(fail(exit::USAGE, "Review requires an interactive terminal."));
    }
    for t in found {
        println!("{} · user scope · {}", t.kind.registered().name, t.dir.display());
        let (_, doc) = t.load().map_err(|e| fail(exit::REJECTED, e))?;
        if let Some(mode) = args.set_reviewer.as_deref() {
            let reviewer = t.policy.reviewer.ok_or_else(|| fail(exit::USAGE, "This harness has no reviewer setting."))?;
            if mode != "inherit" && !reviewer.modes.contains(&mode) {
                return Err(fail(exit::USAGE, format!("Choose inherit or {}", reviewer.modes.join(", "))));
            }
            let current = t.read(&doc, reviewer.key).map_err(|e| fail(exit::REJECTED, e))?;
            let edit = Change { tool: reviewer.key, mode, loaded: Some(&current) };
            if t.edit(&[edit]).map_err(|e| fail(exit::WRITE_FAILED, e))? > 0 {
                eprintln!("Updated {} in {}. Restart {} to load changes.", reviewer.key, t.path.display(), t.kind.registered().name);
            }
            println!("{}={mode}", reviewer.key);
            continue;
        }
        let choices = t.choices(&doc).map_err(|e| fail(exit::REJECTED, e))?;
        if args.hooks || review {
            hooks(&t, review)?;
            if !args.review {
                continue;
            }
        }
        if args.setup {
            println!("  Review hooks and tools with ways manage approvals --review {}", t.selector());
            if matches!(t.policy.hooks, HookReview::Host { .. })
                && std::io::stdin().is_terminal()
                && std::io::stdout().is_terminal()
            {
                if let Err(e) = hooks(&t, true) {
                    eprintln!("{}", e.message);
                    continue;
                }
            }
        }
        let edits = if args.approve_missing || args.setup || args.review {
            let edits: Vec<_> = choices
                .iter()
                .filter(|(_, v)| v == "inherit")
                .map(|(tool, _)| Change { tool, mode: "approve", loaded: Some("inherit") })
                .collect();
            if edits.is_empty() {
                println!("No inherited tool permissions to review.");
                continue;
            }
            if args.setup || args.review {
                println!("  Allow these tools across projects in this home? Existing choices stay in place.");
                for &(tool, description) in MCP_TOOLS {
                    if edits.iter().any(|e| e.tool == tool) {
                        println!("  {tool}  {description}");
                    }
                }
                if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                    println!("  To opt in later, run ways settings approvals --approve-missing {}", t.selector());
                    continue;
                }
                print!("  Allow the listed MCP tools for {}? [y/N] ", t.dir.display());
                std::io::stdout().flush().map_err(|e| fail(exit::WRITE_FAILED, e.to_string()))?;
                let mut line = String::new();
                if std::io::stdin().read_line(&mut line).is_err()
                    || !matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
                {
                    continue;
                }
            }
            edits
        } else if let Some(pair) = args.set.as_ref() {
            let (_, current) = choices
                .iter()
                .find(|(k, _)| *k == pair[0])
                .ok_or_else(|| fail(exit::USAGE, "Unknown tool. Run ways settings approvals --list"))?;
            if pair[1] != "inherit" && !t.policy.modes.contains(&pair[1].as_str()) {
                return Err(fail(exit::REJECTED, format!("Choose inherit or {}", t.policy.modes.join(", "))));
            }
            vec![Change { tool: &pair[0], mode: &pair[1], loaded: Some(current) }]
        } else {
            if let Some(reviewer) = t.policy.reviewer {
                // A reviewer Ways does not know hides none of the tools.
                let current = t.read(&doc, reviewer.key).unwrap_or_else(|e| {
                    eprintln!("{e}");
                    UNRECOGNIZED.into()
                });
                println!("{}={current}", reviewer.key);
            }
            for (tool, mode) in choices {
                println!("{tool}={mode}");
            }
            continue;
        };
        let n = t.edit(&edits).map_err(|e| fail(exit::WRITE_FAILED, e))?;
        if n > 0 {
            eprintln!(
                "Updated {n} tool approval{} in {}. Restart {} to load changes.",
                if n == 1 { "" } else { "s" },
                t.path.display(),
                t.kind.registered().name
            );
        }
    }
    Ok(())
}
