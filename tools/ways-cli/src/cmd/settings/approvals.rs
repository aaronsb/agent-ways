// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Per-tool approvals live in the harness user's own document. Project
//! settings, object imports, repair and updates cannot grant permissions.
use super::{fail, tui, Out};
use activation_core::codec::Doc;
use agent_settings::{
    exit,
    writer::{write_atomic, Lock},
};
use agent_tui::tree::{Action, Kind, Node, Setting};
use harness_api::{ToolPolicy, MCP_TOOLS};
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

pub const HELP: &str = "Codex MCP approvals apply across projects for this user. Approve allows the tool to run without asking. Prompt asks each time. Writes asks for writes. Auto lets Codex decide. Inherit removes the per-tool choice. Review changes before applying, then restart Codex. Hook review and shell permissions are separate.";
const COMMAND: &str = "ways settings approvals --approve-missing";
const PREFIX: &str = "approvals.";

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("operation").args(["list","approve_missing","set","setup"]).multiple(false)))]
pub struct Args {
    /// Print the user-level choices without opening the screens
    #[arg(long)]
    list: bool,
    /// Approve the eight shipped tools wherever no per-tool choice exists
    #[arg(long)]
    approve_missing: bool,
    /// Change one tool to approve, prompt, writes, auto or inherit
    #[arg(long, num_args=2, value_names=["TOOL","MODE"])]
    set: Option<Vec<String>>,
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
}

pub(super) struct Change<'a> {
    pub tool: &'a str,
    pub mode: &'a str,
    pub loaded: Option<&'a str>,
}

impl Target {
    pub fn current(home: &Path) -> Option<Self> {
        let d = harness_api::HarnessKind::Codex.registered();
        let policy = d.approvals?;
        let path = d.home_dir(home, |v| std::env::var(v).ok())?.join(policy.file);
        path.is_absolute().then_some(Self { path, policy })
    }

    fn load(&self) -> Result<(String, Doc), String> {
        let path = &self.path;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        // A parser diagnostic can include an entire credential-bearing line.
        let doc = Doc::parse(self.policy.format, &text, path).map_err(|_| format!("Cannot parse {}", path.display()))?;
        if doc.get(self.policy.enabled) != Some(Value::Bool(true)) {
            return Err(format!("Enable agent-ways@agent-ways in {} first", path.display()));
        }
        Ok((text, doc))
    }

    pub fn active(&self) -> bool {
        self.load().is_ok()
    }

    fn pointer(&self, tool: &str) -> String {
        format!("{}/{tool}/{}", self.policy.tools, self.policy.field)
    }

    fn read(&self, doc: &Doc, tool: &str) -> Result<String, String> {
        if !MCP_TOOLS.iter().any(|(name, _)| *name == tool) {
            return Err(format!("Unknown tool {tool}. Run ways settings approvals --list"));
        }
        let pointer = self.pointer(tool);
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
            let pointer = self.pointer(tool);
            if mode == "inherit" {
                doc.remove(&pointer);
            } else if self.policy.modes.contains(&mode) {
                doc.set(&pointer, Value::String(mode.into()));
            } else {
                return Err(format!("Unknown mode {mode}. Choose approve, prompt, auto, writes or inherit."));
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
            write_atomic(path, rendered).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(changed)
    }

    pub fn tab(&self, home: &Path) -> Node {
        let mut tab = Node::group("approvals", HELP, vec![]).opened();
        let (_, doc) = match self.load() {
            Ok(pair) => pair,
            Err(e) => return tab.with_finding(e),
        };
        let shown = tui::build::tilde(&self.path, home);
        let options: Vec<_> = std::iter::once("inherit").chain(self.policy.modes.iter().copied()).map(str::to_owned).collect();
        let mut rows = Vec::new();
        let mut missing = false;
        for &(tool, description) in MCP_TOOLS {
            let mode = match self.read(&doc, tool) {
                Ok(mode) => mode,
                Err(e) => return tab.with_finding(e),
            };
            missing |= mode == "inherit";
            let setting = Setting::new(Kind::Choice { options: options.clone(), multi: false }, mode, format!("user · {shown}"))
                .default("inherit")
                .store("user", self.path.clone(), format!("{PREFIX}{tool}"))
                .shown_as(shown.clone());
            rows.push(Node::leaf(tool, format!("{description}\n\n{HELP}"), setting));
        }
        let mut group = Node::group("Codex", HELP, rows).opened();
        if missing {
            let action = Action::new("approve inherited tools", COMMAND).confirm()
                .doc("Allow every inherited Ways and Attend tool across projects, including sending messages. Keep explicit choices.")
                .touches(shown);
            group.actions.push(action.clone());
            tab.actions.push(action);
        }
        tab.children.push(group);
        tab
    }

    pub fn write(&self, file: &Path, values: &[agent_tui::Write]) -> Result<(), String> {
        if file != self.path {
            return Err("Wrong approval target".into());
        }
        let edits: Vec<_> = values
            .iter()
            .map(|w| Change { tool: w.store.key.strip_prefix(PREFIX).unwrap_or_default(), mode: w.value, loaded: Some(w.loaded) })
            .collect();
        self.edit(&edits).map(|_| ())
    }
}

pub fn run(args: Args) -> Out {
    let target = Target::current(&claude_sessions::home_dir())
        .ok_or_else(|| fail(exit::USAGE, "Codex needs an absolute home directory"))?;
    if args.setup && !target.active() {
        return Ok(());
    }
    let (_, doc) = target.load().map_err(|e| fail(exit::REJECTED, e))?;
    let choices = target.choices(&doc).map_err(|e| fail(exit::REJECTED, e))?;
    let edits = if args.approve_missing || args.setup {
        let edits: Vec<_> = choices
            .iter()
            .filter(|(_, v)| v == "inherit")
            .map(|(tool, _)| Change { tool, mode: "approve", loaded: Some("inherit") })
            .collect();
        if edits.is_empty() {
            return Ok(());
        }
        if args.setup {
            println!("Codex can run these tools across projects without asking, including any listed message sends and replies.");
            println!("  {}", edits.iter().map(|c| c.tool).collect::<Vec<_>>().join(", "));
            println!("  Existing choices stay in place. Review anytime with ways settings approvals.");
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                println!("  To opt in later, run {COMMAND}");
                return Ok(());
            }
            print!("  Allow these tools for this user? [y/N] ");
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_err() || !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
                return Ok(());
            }
        }
        edits
    } else if let Some(pair) = args.set.as_ref() {
        if !MCP_TOOLS.iter().any(|(name, _)| *name == pair[0]) {
            return Err(fail(exit::USAGE, "Unknown tool. Run ways settings approvals --list"));
        }
        if pair[1] != "inherit" && !target.policy.modes.contains(&pair[1].as_str()) {
            return Err(fail(exit::REJECTED, "Choose approve, prompt, auto, writes or inherit."));
        }
        vec![Change { tool: &pair[0], mode: &pair[1], loaded: None }]
    } else if args.list || (args.snap.is_none() && args.keys.is_empty() && !std::io::stdout().is_terminal()) {
        for (tool, mode) in choices {
            println!("{tool}={mode}");
        }
        return Ok(());
    } else {
        return tui::open(&tui::Open {
            tab: Some("approvals".into()),
            keys: args.keys,
            snap: args.snap,
            depth: args.depth,
            ..Default::default()
        });
    };
    let n = target.edit(&edits).map_err(|e| fail(exit::WRITE_FAILED, e))?;
    if n > 0 {
        let label = if n == 1 { "tool approval" } else { "tool approvals" };
        eprintln!("Updated {n} {label} in {}. Restart Codex to load changes.", target.path.display());
    }
    Ok(())
}
