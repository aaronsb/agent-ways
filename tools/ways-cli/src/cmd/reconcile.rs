// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The reconciler (ADR-144 §2): converge `~/.claude` toward the manifest.
//!
//! One idempotent engine drives a Claude Code config directory toward the
//! desired state [`ClaudeCode`] gathers. This module implements the **symlink
//! materialization**, the default: each projection root (`skills`, `agents`,
//! `commands`) becomes a symlink into the source checkout, so a `git pull` in
//! `$XDG_DATA` is live with no further step and no drift. The shipped ways,
//! the hook scripts and the binaries stay in the app: the hook commands the
//! settings.json merge writes name them there, and a gen1 link of ours left
//! at one of their old places is removed.
//!
//! Reporting follows the framework's escalation convention: **silent when
//! nothing changed**, a short list of what was (re)linked otherwise.
//!
//! Safety: this is the *update/repair* posture only (silent, autonomous, low
//! blast radius). It refuses to run against a live in-place clone, because
//! clobbering a clone's tree with symlinks would strand the user's checkout.
//! That case routes to the pre-1.0 migrator, which shipped through
//! `ways-v1.8.3` and was removed in 1.9.0 (ADR-179). It also refuses to
//! replace a real directory or file it finds at a projection root: only a
//! symlink is ever removed, and `--force` moves a real path aside rather than
//! deleting it.
//!
//! References:
//! - ADR-142: symlink materialization is the default.
//! - ADR-519 item 1: `~/.claude` holds only what Claude Code itself manages.

use crate::cmd::hook_command::HookPaths;
use crate::cmd::manifest::{projection_roots, ProjectionRoot, RETIRED_ROOTS};
use crate::paths;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// What activation puts in a Claude Code config directory: the links, the
/// settings.json merge, the MCP registration and the mods, from one app.
///
/// References:
/// - ADR-519 item 1: `~/.claude` holds only what Claude Code itself manages.
#[derive(Debug, Clone)]
pub struct ClaudeCode {
    /// The app the links point into, whose settings.json and mods ship.
    pub source: PathBuf,
    /// The skills, agents and commands links.
    pub roots: Vec<ProjectionRoot>,
    /// What the hook commands and the MCP registration name: `source`'s
    /// `bin/` and scripts.
    pub hooks: HookPaths,
}

impl ClaudeCode {
    /// The app's settings.json, whose hooks block the merge renders.
    fn settings(&self) -> PathBuf {
        self.source.join("settings.json")
    }

    /// The MCP server the registration runs.
    fn mcp_server(&self) -> PathBuf {
        self.hooks.bin.join("ways-mcp")
    }

    /// Whether `dst`, a gen1 projection path, is a link into the app: into
    /// `source` or into the installed app. Each path resolves through its
    /// nearest folder that exists, so a link to a binary the app no longer
    /// has still counts.
    fn links_into_app(&self, dst: &Path, rel: &str) -> bool {
        let Ok(target) = std::fs::read_link(dst) else { return false };
        let resolved = if target.is_absolute() { target } else { dst.parent().unwrap_or(dst).join(target) };
        [self.source.clone(), paths::data_root()].iter().any(|app| resolve_existing(&resolved) == resolve_existing(&app.join(rel)))
    }
}

/// `p` with its longest leading part that exists resolved, links and all,
/// and the rest appended as written.
fn resolve_existing(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut head = p;
    loop {
        if let Ok(real) = std::fs::canonicalize(head) {
            return rest.iter().rev().fold(real, |acc, part| acc.join(part));
        }
        match (head.parent(), head.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                head = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// The Claude Code plan for the app at `source`. For the installed app, the
/// production case, the hook commands name [`paths::bin_root`] and the
/// app's scripts; `ways manage repair --source <checkout>` points them at
/// the checkout's instead.
pub fn claude_code(source: &Path) -> ClaudeCode {
    ClaudeCode { source: source.to_path_buf(), roots: projection_roots(source), hooks: HookPaths::of_app(source) }
}

/// Materialization strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Symlink,
    Copy,
}

/// What reconciliation did to one root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// Already correct — no change (the idempotent common case).
    Ok,
    /// Created a link/copy that was absent.
    Created,
    /// Replaced a wrong/stale link or path.
    Replaced,
    /// Would change, but `--dry-run`.
    Would,
    /// A real (non-symlink) path sits at the root and `--force` was not
    /// given. Nothing was touched.
    Refused,
    /// Withdrawal removed our symlink (ADR-184).
    Unlinked,
    /// Withdrawal left a path alone: a real path, or a symlink that is not ours.
    Kept,
}

struct Outcome {
    rel: String,
    action: Action,
    detail: String,
}

/// `ways manage repair`, and the hidden `reconcile` (ADR-509 §4): with
/// `Commit`, [`run`]; with `WhatIf`, the same run as a dry run between a
/// title and a closing section that names each target's settings.json merge
/// and how to apply. The previous release's updater and the installer call
/// `reconcile` with no flag, so main.rs hands it `Commit` unless `--what-if`
/// is given.
///
/// References:
/// - ADR-511: a what-if by default, and `--commit` to apply.
pub fn repair(source: Option<String>, dest: Option<String>, mode: Option<String>, apply: crate::cmd::lifecycle::Mode, quiet: bool, force: bool) -> Result<()> {
    use crate::cmd::lifecycle::{self, Mark, Report};
    if apply == lifecycle::Mode::Commit {
        return run(source, dest, mode, false, quiet, force);
    }
    let app: PathBuf = source.clone().map(PathBuf::from).unwrap_or_else(paths::data_root);
    // The targets the repair converges: --dest alone, else every enabled
    // Claude Code target of the list the repair reads.
    let converging: Vec<PathBuf> = match &dest {
        Some(d) => {
            check_dest(&Env::from_process(), Path::new(d))?;
            vec![PathBuf::from(d)]
        }
        None => match repair_list(&Env::from_process()) {
            Ok((list, _)) => list.into_iter().filter(crate::config::Target::is_active_claude_code).map(|t| t.dir()).collect(),
            Err(e) => bail!(stopped(&e)),
        },
    };
    let p = lifecycle::stdout_painter();
    let mut head = Report::new("ways manage repair: what-if");
    head.subtitle(format!("source {}", app.display()));
    print!("{}", head.render(&p));
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    run(source, dest, mode, true, quiet, force)?;
    let mut tail = Report::new("");
    // The settings.json merge each converging target would take, computed as
    // `ways manage target plan` computes it; the dry run above does not run
    // the merge.
    let cc = claude_code(&app);
    for d in converging.iter().filter(|d| d.is_dir()) {
        match plan_for(&paths::state_root(), &cc, d) {
            Ok(plan) => crate::cmd::target::settings_section(&mut tail, &format!("settings.json — {}", d.display()), &plan.settings),
            Err(e) => {
                tail.section(format!("settings.json — {}", d.display()));
                tail.item(Mark::Warn, format!("the merge could not be previewed: {e:#}"));
            }
        }
    }
    tail.footer(Mark::Info, lifecycle::commit_hint("ways manage repair"));
    print!("{}", tail.render(&p));
    Ok(())
}

/// The apply path of `ways manage repair`.
///
/// The real-path guard: a projection root that is already a real directory or
/// file (a user's own `~/.claude/skills`, a pre-1.0 in-place clone's tree) is
/// never deleted. Without
/// `force` the run stops before touching any root and names the paths; with
/// `force` each such path is renamed to a timestamped sibling first.
pub fn run(
    source: Option<String>,
    dest: Option<String>,
    mode: Option<String>,
    dry_run: bool,
    quiet: bool,
    force: bool,
) -> Result<()> {
    let source_root: PathBuf = source.map(PathBuf::from).unwrap_or_else(paths::data_root);

    let mode = match mode.as_deref() {
        None | Some("symlink") => Mode::Symlink,
        Some("copy") => Mode::Copy,
        Some(other) => bail!("unknown mode {other:?} (expected 'symlink' or 'copy')"),
    };

    if !source_root.is_dir() {
        bail!("source checkout not found: {}", source_root.display());
    }

    if mode == Mode::Copy {
        // Copy materialization + per-file orphan prune is the fallback path
        // (ADR-142 §2); not ported from the removed sync-to-home.sh.
        bail!("copy mode not yet implemented; symlink mode is the default");
    }

    let cc = claude_code(&source_root);
    if cc.roots.is_empty() {
        bail!("no projection roots found under {}", source_root.display());
    }

    // An explicit --dest is a single-target run against that directory, with
    // the base that directory has always used. The targets list is read
    // only to refuse a directory it records under another harness, and is
    // not changed.
    if let Some(d) = dest {
        let dest_root = PathBuf::from(d);
        check_dest(&Env::from_process(), &dest_root)?;
        let base = base_path_for(&paths::state_root(), &dest_root);
        return converge_one(&cc, &dest_root, &base, dry_run, quiet, force);
    }

    run_list_in(&Env::from_process(), &cc, dry_run, quiet, force).map(|_| ())
}

/// Refuse a `--dest` run into `dest` when the target list records `dest`
/// under a harness other than [`IN_PROCESS`]: the run is Claude Code's
/// activation, and that home is another harness's. A list that does not
/// parse stops the run, as it stops the repair.
///
/// References:
/// - ADR-520 item 4: a target names its harness.
pub(crate) fn check_dest(env: &Env, dest: &Path) -> Result<()> {
    let list = crate::config::Config::targets_at(&env.user_config).map_err(|e| anyhow::anyhow!(stopped(&e)))?.unwrap_or_default();
    if let Some(t) = list.iter().find(|t| same_path(&t.dir(), dest) && t.harness_kind() != Some(IN_PROCESS)) {
        bail!(
            "{} is recorded in {} as a {} target, so a {} repair does not run there; nothing was changed. \
             `ways manage target remove {} --commit` drops the record if the directory is not that harness's home.",
            dest.display(),
            env.user_config.display(),
            t.harness_name(),
            IN_PROCESS,
            crate::cmd::lifecycle::shell_word(&dest.display().to_string())
        );
    }
    Ok(())
}

/// Reads an environment variable by name.
pub(crate) type VarReader<'a> = Box<dyn Fn(&str) -> Option<String> + 'a>;

/// What a repair reads and detects: the state root its bases live under,
/// the user file its `targets` key is in, the harness registry, and the
/// host's `PATH`, home folder and environment. The process's own in
/// production; a test's sandbox otherwise, so a test changes no process
/// environment.
pub(crate) struct Env<'a> {
    pub state_root: PathBuf,
    pub user_config: PathBuf,
    pub registry: &'a [harness_api::Descriptor],
    pub path: Option<std::ffi::OsString>,
    pub user_home: PathBuf,
    pub var: VarReader<'a>,
}

impl Env<'static> {
    pub(crate) fn from_process() -> Env<'static> {
        Env {
            state_root: paths::state_root(),
            user_config: paths::user_config(),
            registry: harness_api::REGISTRY,
            path: std::env::var_os("PATH"),
            user_home: crate::util::home_dir(),
            var: Box::new(|name: &str| std::env::var(name).ok()),
        }
    }
}

/// The harness whose activation `ways` runs in process: `ways` is Claude
/// Code's host, so its spec is the one this build has. Every other harness
/// reaches activation through its own host, which card C adds for Codex.
///
/// References:
/// - ADR-520 item 3: `ways manage` links the Claude Code adapter and asks
///   any other harness's host for its spec.
pub(crate) const IN_PROCESS: harness_api::HarnessKind = harness_api::HarnessKind::ClaudeCode;

/// How a run goes over its targets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Run {
    pub dry_run: bool,
    pub quiet: bool,
    pub force: bool,
    /// The operator named this one home with `ways manage target add`, so an
    /// extension they removed by hand is installed again. A repair of every
    /// target and an update leave it off. It reaches the homes an external
    /// host activates. Claude Code's mods do not read it: repair has written
    /// `mods.<name>.install: false` for one removed by hand, and `ways manage
    /// mod install` is the request that turns it on again.
    ///
    /// References:
    /// - ADR-512 item 3: a mod removed by hand and its way back.
    pub asked: bool,
}

/// What one repair did beyond its targets' own reports.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Ran {
    /// The bootstrap ran: no `targets` key was written, so the repair
    /// built the default list.
    pub bootstrapped: bool,
    /// The targets left untouched because this build has no activation
    /// for their harness.
    pub unsupported: Vec<PathBuf>,
}

/// The default target list and what the bootstrap can only guess.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Defaults {
    /// The default home of each harness whose host the suite ships and
    /// which this host has, each enabled, in the registry's order. Claude
    /// Code's is always there, whether or not `claude` is on `PATH`.
    pub list: Vec<crate::config::Target>,
    /// A home a harness's variable names that is not its default home:
    /// the bootstrap names it with the command that adds it and activates
    /// nothing there unasked.
    pub guesses: Vec<(harness_api::HarnessKind, PathBuf)>,
}

/// The default target list, from the registry rows that name a host the
/// suite ships. A harness joins when its program is on `PATH` or its
/// default home exists; [`IN_PROCESS`] always does, as the single default
/// directory before it did.
///
/// References:
/// - ADR-184 item 2: the single default directory.
/// - ADR-520 item 2: the default list replaces it, and a harness joins it
///   in the release that ships its host.
pub(crate) fn default_list(env: &Env) -> Defaults {
    homes(env, true)
}

/// The default home of each harness whose host the suite ships and which
/// this host has: its program on `PATH`, found without running it, or its
/// default home present. With `always`, [`IN_PROCESS`]'s home is there
/// whether or not the host has it. Each home a harness's variable names
/// that is not its default home is a guess.
fn homes(env: &Env, always: bool) -> Defaults {
    let mut out = Defaults::default();
    for d in env.registry.iter().filter(|d| d.host.is_some()) {
        let Some(home) = d.home.default.map(|h| env.user_home.join(h)) else { continue };
        let found = (always && d.harness == IN_PROCESS)
            || activation_core::detect::find_program(d.program, env.path.as_deref()).is_some()
            || home.is_dir();
        if !found {
            continue;
        }
        out.list.push(crate::config::Target::of(home.to_string_lossy().to_string(), d.harness));
        if let Some(named) = d.home_dir(&env.user_home, &*env.var).filter(|h| !same_path(h, &home)) {
            out.guesses.push((d.harness, named));
        }
    }
    out
}

/// The list a repair runs over: the user file's `targets` as written, or,
/// with no key, the default list and what the bootstrap guessed. A key or
/// a file that does not parse is an error, and nothing runs.
pub(crate) fn repair_list(env: &Env) -> std::result::Result<(Vec<crate::config::Target>, Option<Defaults>), crate::config::TargetsUnreadable> {
    match crate::config::Config::targets_at(&env.user_config)? {
        Some(list) => Ok((list, None)),
        None => {
            let defaults = default_list(env);
            Ok((defaults.list.clone(), Some(defaults)))
        }
    }
}

/// The error a repair stops with when the `targets` key does not parse.
fn stopped(e: &crate::config::TargetsUnreadable) -> String {
    format!(
        "{e}\nthe repair stopped before any target: nothing was converged or withdrawn, and the file was not written. \
         Fix the targets key by hand, then run the repair again."
    )
}

/// The error a command other than the repair stops with when the
/// `targets` key does not parse: it acts on no target, as the repair acts
/// on none, rather than fall back to the default directory.
///
/// References:
/// - ADR-520 item 2: a `targets` key that does not parse counts as
///   present.
pub(crate) fn unreadable(e: &crate::config::TargetsUnreadable) -> anyhow::Error {
    anyhow::anyhow!("{e}\nthe targets key does not parse, so no target was read or changed. Fix the key by hand, then run this again.")
}

/// The command that adds a home of `harness` as a target.
fn add_command(harness: harness_api::HarnessKind, home: &Path) -> String {
    let flag = if harness == crate::config::DEFAULT_HARNESS { String::new() } else { format!(" --harness {harness}") };
    format!("ways manage target add {}{flag} --commit", home.display())
}

/// The repair over the target list.
///
/// With no `targets` key, the bootstrap runs: it builds the default list,
/// names each guessed home with the command that adds it, converges the
/// list and then writes it, so it runs once, in the first repair of an
/// install. A key that does not parse stops the repair before any target,
/// and nothing writes over it. A later repair converges the list as
/// written and names each detected home the list lacks.
///
/// References:
/// - ADR-184 item 2: the migration that records the default target.
/// - ADR-520 item 2: the bootstrap runs only while no `targets` key exists,
///   and an unparseable key counts as present.
pub(crate) fn run_list_in(env: &Env, cc: &ClaudeCode, dry_run: bool, quiet: bool, force: bool) -> Result<Ran> {
    let (targets, defaults) = repair_list(env).map_err(|e| anyhow::anyhow!(stopped(&e)))?;
    let mut ran = Ran { bootstrapped: defaults.is_some(), ..Ran::default() };
    if let Some(d) = &defaults {
        if !quiet {
            eprintln!(
                "bootstrap: no targets list yet; the default list is {}",
                d.list.iter().map(|t| format!("{} ({})", t.path, t.harness_name())).collect::<Vec<_>>().join(", ")
            );
        }
        for (h, home) in &d.guesses {
            eprintln!("bootstrap: {h} also names {}, which is not added unasked; `{}` adds it", home.display(), add_command(*h, home));
        }
    }
    ran.unsupported = run_targets_in(&env.state_root, cc, &targets, dry_run, quiet, force)?;

    match defaults {
        // Record the list, so the install is explicit from here and `ways
        // manage target list` reads the truth. Under the lock, and only if
        // the key is still absent: an operator's `target add` that landed
        // meanwhile wins.
        Some(_) if !dry_run => {
            let list = targets.clone();
            match crate::config::Config::edit_targets_at(&env.user_config, |current| if current.is_none() { Some(list) } else { None }) {
                Ok(_) if !quiet => eprintln!(
                    "recorded {} as the target list in {}",
                    targets.iter().map(|t| t.path.as_str()).collect::<Vec<_>>().join(", "),
                    env.user_config.display()
                ),
                Ok(_) => {}
                Err(e) => eprintln!("could not record the target list in the user config: {e}"),
            }
        }
        Some(_) => {}
        None if !quiet => {
            for line in unlisted(env, &targets) {
                eprintln!("{line}");
            }
        }
        None => {}
    }
    Ok(ran)
}

/// A line for each home of a harness the suite activates that this host
/// has and the list lacks, with the command that adds it. Nothing
/// activates it unasked.
pub(crate) fn unlisted(env: &Env, targets: &[crate::config::Target]) -> Vec<String> {
    let d = homes(env, false);
    let listed = |h: &Path| targets.iter().any(|t| same_path(&t.dir(), h));
    let homes = d.list.iter().map(|t| (t.harness_kind().unwrap_or(crate::config::DEFAULT_HARNESS), t.dir())).chain(d.guesses);
    homes
        .filter(|(_, h)| !listed(h))
        .map(|(k, h)| format!("{k} at {} is not a target; `{}` activates it", h.display(), add_command(k, &h)))
        .collect()
}

/// The fixed name the installer's clobber mode runs before it removes the
/// app: withdraw from every target in the list and leave none active, as
/// `ways manage target disable` withdraws one, without editing the list,
/// so the install that follows activates the same targets again. A target
/// whose harness this build cannot activate is reported and left as it is.
/// A key that does not parse is an error, and nothing is withdrawn.
///
/// References:
/// - ADR-520 card A2: the clobber mode withdraws through the installed
///   app's `ways` under a fixed name, and moves no harness home aside.
pub fn withdraw_all(quiet: bool) -> Result<()> {
    let env = Env::from_process();
    let source = paths::data_root();
    if !source.is_dir() {
        bail!("source checkout not found: {}", source.display());
    }
    let cc = claude_code(&source);
    withdraw_all_in(&env, &cc, quiet).map(|_| ())
}

/// [`withdraw_all`] over `env`. With no `targets` key the list is the one
/// the hooks read, the implicit default directory: no default list was
/// ever written, so nothing else can hold agent-ways.
pub(crate) fn withdraw_all_in(env: &Env, cc: &ClaudeCode, quiet: bool) -> Result<Vec<PathBuf>> {
    let list = match crate::config::Config::listed_targets_at(&env.user_config) {
        Ok(list) => list,
        Err(e) => bail!("{e}\nnothing was withdrawn. Fix the targets key by hand, then run this again."),
    };
    let withdrawn: Vec<crate::config::Target> = list.into_iter().map(|t| crate::config::Target { enabled: false, ..t }).collect();
    run_targets_in(&env.state_root, cc, &withdrawn, false, quiet, false)
}

/// Converge every enabled target and withdraw from every disabled one
/// (ADR-184). Each target is attempted; the first error is returned after the
/// rest have run, so one refused directory never blocks the others.
pub(crate) fn run_targets(cc: &ClaudeCode, targets: &[crate::config::Target], how: Run) -> Result<()> {
    // A single-target command must still account for links shared by
    // enabled targets outside this run.
    let mut active = crate::config::Config::listed_targets()?;
    active.retain(|t| !targets.iter().any(|changed| changed.matches_dir(&t.dir())));
    active.extend_from_slice(targets);
    run_selected(&paths::state_root(), cc, targets, &active, how).map(|_| ())
}

/// `run_targets` with the state root explicit, so tests keep their merge
/// bases in a sandbox without touching the process environment. Returns
/// the targets it left untouched because this build has no activation for
/// their harness.
///
/// References:
/// - ADR-520 item 3: external hosts supply their activation spec through
///   the versioned protocol. The driver accounts for shared links.
pub(crate) fn run_targets_in(
    state_root: &Path,
    cc: &ClaudeCode,
    targets: &[crate::config::Target],
    dry_run: bool,
    quiet: bool,
    force: bool,
) -> Result<Vec<PathBuf>> {
    run_selected(state_root, cc, targets, targets, Run { dry_run, quiet, force, asked: false })
}

fn run_selected(
    state_root: &Path,
    cc: &ClaudeCode,
    targets: &[crate::config::Target],
    active: &[crate::config::Target],
    how: Run,
) -> Result<Vec<PathBuf>> {
    let Run { dry_run, quiet, force, .. } = how;
    if targets.is_empty() {
        if !quiet {
            eprintln!(
                "no targets: agent-ways is installed and inactive. \
                 `ways manage target add <dir> --commit` activates a Claude Code config directory; \
                 `ways manage target list` lists them."
            );
        }
        return Ok(Vec::new());
    }
    let mut first_err: Option<anyhow::Error> = None;
    let mut unsupported = Vec::new();
    for t in targets {
        let dest_root = t.dir();
        if !crate::cmd::activation::available(&cc.source, state_root, t) {
            eprintln!("{}", unsupported_line(t));
            unsupported.push(dest_root);
            continue;
        }
        let base = base_path_for(state_root, &dest_root);
        let result = if !t.is_claude_code() {
            crate::cmd::activation::run(&cc.source, state_root, t, active, how).map(|plan| {
                if !quiet {
                    eprintln!("{}", crate::cmd::activation::report(&plan).join("\n"));
                }
            })
        } else if t.enabled {
            converge_one(cc, &dest_root, &base, dry_run, quiet, force)
        } else {
            withdraw_one(cc, &dest_root, &base, dry_run, quiet)
        };
        if let Err(e) = result {
            eprintln!("target {}: {e:#}", dest_root.display());
            if first_err.is_none() {
                first_err = Some(e);
            }
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(unsupported),
    }
}

/// The report of a target this build cannot activate.
pub(crate) fn unsupported_line(t: &crate::config::Target) -> String {
    format!(
        "target {}: unsupported: this build has no activation for harness {}; nothing was converged or withdrawn there",
        t.dir().display(),
        t.harness_name()
    )
}

/// Resolve the source and roots once and run the given targets. The config
/// verbs (`ways manage target …`) reach reconcile through here.
pub fn run_for_targets(targets: &[crate::config::Target], how: Run) -> Result<()> {
    let source_root = paths::data_root();
    if !source_root.is_dir() {
        bail!("source checkout not found: {}", source_root.display());
    }
    let cc = claude_code(&source_root);
    if cc.roots.is_empty() {
        bail!("no projection roots found under {}", source_root.display());
    }
    run_targets(&cc, targets, how)
}

/// The plan for one target against the installed source.
pub fn plan_target(dest_root: &Path) -> Result<Plan> {
    plan_for(&paths::state_root(), &claude_code(&paths::data_root()), dest_root)
}

/// The settings merge base for one target. The default projection root keeps
/// the path every install before ADR-184 wrote, so an existing base is honored;
/// every other target gets its own under `state/targets/<key>/`.
pub(crate) fn base_path_for(state_root: &Path, dest_root: &Path) -> PathBuf {
    if same_path(dest_root, &harness_claude::projection_root()) {
        state_root.join("settings-applied.json")
    } else {
        let key = ways_core::util::encode_project_key(dest_root);
        state_root.join("targets").join(key).join("settings-applied.json")
    }
}

// ── Preflight (ADR-184 item 3) ─────────────────────────────────

/// What activating a target would do, computed without touching it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Plan {
    pub dest: String,
    pub roots: Vec<RootPlan>,
    /// gen1 links into the app: each `unlink`, or `kept` while a hook or
    /// the MCP registration activation leaves still runs it.
    pub retired: Vec<RootPlan>,
    /// `None` when the source ships no settings.json.
    pub settings: Option<SettingsPlan>,
    /// True when something the operator owns would be refused or removed.
    pub blocked: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct RootPlan {
    pub rel: String,
    /// `linked`, `link`, `relink`, or `refused`; for a gen1 link, `unlink`
    /// or `kept`.
    pub state: String,
    pub detail: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SettingsPlan {
    pub hooks_added: Vec<HookRef>,
    /// Entries the ownership predicate claims that the base never recorded:
    /// a hook the user wrote under `.claude/hooks/` or `.claude/bin/`, or one
    /// that runs the app's `bin/ways` or a script under its `hooks/`. These
    /// block.
    pub hooks_replaced: Vec<HookRef>,
    /// Entries the base recorded as ours that the merge refreshes, after a
    /// source upgrade changed a command. These do not block.
    pub hooks_refreshed: Vec<HookRef>,
    /// Entries that are not structurally ours and would still be dropped.
    pub hooks_removed: Vec<HookRef>,
    pub user_hooks_kept: usize,
    pub perms_added: Vec<String>,
    pub deny_added: Vec<String>,
    /// The `theme` key's change, as `ways-theme` claims or gives it back.
    pub theme: Option<String>,
    pub unchanged: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HookRef {
    pub event: String,
    pub command: String,
}

/// Classify every root and dry-run the settings merge in memory.
pub fn plan_for(state_root: &Path, cc: &ClaudeCode, dest_root: &Path) -> Result<Plan> {
    plan_with(state_root, cc, dest_root, theme_wanted(dest_root))
}

/// The plan, with whether the ways-theme mod is wanted given, so a test does
/// not read the host's own config. A plan writes nothing and runs no command.
fn plan_with(state_root: &Path, cc: &ClaudeCode, dest_root: &Path, want_theme: bool) -> Result<Plan> {
    let mut root_plans = Vec::new();
    for root in &cc.roots {
        let src = cc.source.join(&root.rel);
        let dst = dest_root.join(&root.rel);
        let (state, detail) = match std::fs::read_link(&dst) {
            Ok(target) => {
                let resolved =
                    if target.is_absolute() { target } else { dst.parent().unwrap_or(dest_root).join(&target) };
                if same_path(&resolved, &src) {
                    ("linked", "already ours".to_string())
                } else {
                    ("relink", format!("symlink to {}", resolved.display()))
                }
            }
            Err(_) if is_foreign(&dst) => ("refused", describe_real_path(&dst)),
            Err(_) => ("link", "absent".to_string()),
        };
        root_plans.push(RootPlan { rel: root.rel.clone(), state: state.to_string(), detail });
    }

    use crate::cmd::settings_merge as sm;
    let src_settings = cc.settings();
    let dest_settings = dest_root.join("settings.json");
    let base_path = base_path_for(state_root, dest_root);
    let prepared = if src_settings.exists() {
        Some(sm::prepare_merge(&src_settings, &cc.hooks, &dest_settings, &base_path, claim_ahead(want_theme, dest_root))?)
    } else {
        None
    };
    let left = Left {
        settings: match &prepared {
            Some(p) => p.merged.settings.clone(),
            None => sm::read_json_or_empty(&dest_settings)?,
        },
        mcp: crate::cmd::mcp_register::registered_after(Some(&cc.mcp_server()), dest_root, &harness_claude::projection_root()),
    };
    let retired = gen1_links(cc, dest_root, &left)
        .into_iter()
        .map(|(rel, kept)| match kept {
            None => RootPlan { rel: rel.to_string(), state: "unlink".into(), detail: "gen1 link into the app".into() },
            Some(why) => RootPlan { rel: rel.to_string(), state: "kept".into(), detail: format!("gen1 link: {why}") },
        })
        .collect();

    // Classify against the base as it exists on disk. A first apply's
    // seeded base claims entries, and the plan must show those as claimed
    // rather than as ours from a prior version.
    let settings = prepared.map(|p| {
        let recorded = if base_path.exists() { p.base.clone() } else { sm::Owned::default() };
        diff_settings(&p.live, &p.merged.settings, &recorded, &p.base)
    });

    // A replaced entry blocks too: the merge would claim a hook the user wrote
    // at a path the ownership predicate claims, and withdrawal would later
    // leave it alone only because it is not shipped, so the operator should
    // see it now.
    let blocked = root_plans.iter().any(|r| r.state == "refused")
        || settings.as_ref().map(|s| !s.hooks_removed.is_empty() || !s.hooks_replaced.is_empty()).unwrap_or(false);
    Ok(Plan { dest: dest_root.to_string_lossy().to_string(), roots: root_plans, retired, settings, blocked })
}

fn describe_real_path(p: &Path) -> String {
    match std::fs::read_dir(p) {
        Ok(rd) => format!("real directory, {} entries", rd.count()),
        Err(_) => "real file".to_string(),
    }
}

fn hook_refs(event: &str, entry: &serde_json::Value) -> HookRef {
    let command = entry
        .get("hooks")
        .and_then(|h| h.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|h| h.get("command").and_then(|c| c.as_str()))
                .collect::<Vec<_>>()
                .join(" && ")
        })
        .unwrap_or_default();
    HookRef { event: event.to_string(), command }
}

/// The merge's change to the hooks and permissions, classified: `base` is
/// the merge base on disk (empty on a first apply), `claimed` the base the
/// merge ran with, whose entries and roots say which live hooks are ours.
fn diff_settings(
    live: &serde_json::Value,
    merged: &serde_json::Value,
    base: &crate::cmd::settings_merge::Owned,
    claimed: &crate::cmd::settings_merge::Owned,
) -> SettingsPlan {
    use crate::cmd::settings_merge::entry_is_ours;
    let empty = serde_json::Map::new();
    let live_hooks = live.get("hooks").and_then(|h| h.as_object()).unwrap_or(&empty);
    let merged_hooks = merged.get("hooks").and_then(|h| h.as_object()).unwrap_or(&empty);
    let mut events: Vec<&String> = live_hooks.keys().collect();
    for k in merged_hooks.keys() {
        if !events.contains(&k) {
            events.push(k);
        }
    }
    let (mut added, mut replaced, mut refreshed, mut removed, mut kept) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0usize);
    for event in events {
        let l = live_hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let m = merged_hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let recorded = base.hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let seeded = claimed.hooks.get(event).and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let ours = |e: &serde_json::Value| seeded.contains(e) || entry_is_ours(e, &claimed.roots);
        for e in &m {
            if !l.contains(e) {
                added.push(hook_refs(event, e));
            }
        }
        for e in &l {
            if m.contains(e) {
                if !ours(e) {
                    kept += 1;
                }
            } else if recorded.contains(e) {
                refreshed.push(hook_refs(event, e));
            } else if ours(e) {
                replaced.push(hook_refs(event, e));
            } else {
                removed.push(hook_refs(event, e));
            }
        }
    }
    let strings = |v: &serde_json::Value, key: &str| -> Vec<String> {
        v.get("permissions")
            .and_then(|p| p.get(key))
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default()
    };
    let live_allow = strings(live, "allow");
    let live_deny = strings(live, "deny");
    let perms_added = strings(merged, "allow").into_iter().filter(|p| !live_allow.contains(p)).collect();
    let deny_added = strings(merged, "deny").into_iter().filter(|p| !live_deny.contains(p)).collect();
    SettingsPlan {
        hooks_added: added,
        hooks_replaced: replaced,
        hooks_refreshed: refreshed,
        hooks_removed: removed,
        user_hooks_kept: kept,
        perms_added,
        deny_added,
        theme: crate::cmd::settings_merge::theme_change(live, merged),
        unchanged: live == merged,
    }
}

/// Project every root into `dest_root`, merge the hooks block into its
/// `settings.json`, then remove gen1's links into the app: what `run` did on
/// its one target before targets.
///
/// References:
/// - ADR-184: targets as the unit of activation.
fn converge_one(
    cc: &ClaudeCode,
    dest_root: &Path,
    base_path: &Path,
    dry_run: bool,
    quiet: bool,
    force: bool,
) -> Result<()> {
    // Pre-check, then act. Classify every root before any of them is touched,
    // so a refusal leaves the destination exactly as it was: no partial
    // projection, no settings merge.
    let foreign: Vec<PathBuf> =
        cc.roots.iter().map(|r| dest_root.join(&r.rel)).filter(|dst| is_foreign(dst)).collect();
    if !foreign.is_empty() && !force && !dry_run {
        let list = foreign.iter().map(|p| format!("  {}", p.display())).collect::<Vec<_>>().join("\n");
        bail!(
            "{} projection root(s) under {} are real paths, not ways symlinks:\n{}\n\
             reconcile will not delete them. Move them aside yourself, or run \
             `ways manage repair --commit --force` to rename each to a timestamped sibling (<name>.ways-backup-<seconds>). \
             If {} is itself a git clone of agent-ways (pre-1.0), do not use --force; \
             see https://github.com/aaronsb/agent-ways/blob/ways-v1.8.3/docs/migration-1.0.md.",
            foreign.len(),
            dest_root.display(),
            list,
            dest_root.display()
        );
    }

    let mut outcomes = Vec::new();
    for root in &cc.roots {
        outcomes.push(reconcile_symlink(&cc.source, dest_root, root, dry_run, force)?);
    }

    report(&outcomes, &cc.source, dest_root, dry_run, quiet, false);

    // The settings.json three-way merge — the one shared-write seam (ADR-142).
    // A dry run names only the theme change it would make; the write is
    // backed up + self-audited inside apply_to_files.
    let src_settings = cc.settings();
    let default_root = harness_claude::projection_root();
    if dry_run && !quiet && src_settings.exists() {
        for line in theme_plan(&src_settings, &cc.hooks, dest_root, base_path, theme_claim_ahead(dest_root))? {
            eprintln!("{line}");
        }
    }
    let claimed = theme_claimed(dest_root);
    if !dry_run && src_settings.exists() {
        let summary = merge_settings(&src_settings, &cc.hooks, dest_root, base_path)?;
        if !quiet {
            eprintln!("{summary}");
        }
    }

    // The MCP server registration, before gen1's links go: a registration
    // still naming gen1's `bin/ways-mcp` keeps that link.
    //
    // References:
    // - ADR-501: the agent-ways MCP server and its registration.
    if let (Some(line), false) = (crate::cmd::mcp_register::converge(&cc.mcp_server(), dest_root, &default_root, dry_run), quiet) {
        eprintln!("{line}");
    }

    // gen1's links into the app go once no hook and no MCP registration
    // runs them.
    report_retired(&retire(cc, dest_root, base_path, true, dry_run)?, quiet);

    // The mods, last, through Claude Code's plugin CLI: each converged to
    // its wanted state, mods.<name>.install resolved over the user config
    // and this target's (ADR-512 item 3).
    let config = target_config_path(dest_root);
    let target = crate::cmd::attend_mod::Target { dest_root, default_root: &default_root, config: &config };
    let mut lines = crate::cmd::attend_mod::align_judge(dry_run);
    lines.extend(crate::cmd::attend_mod::converge_target(&cc.source, &target, None, dry_run));
    for line in lines {
        if !quiet {
            eprintln!("{line}");
        }
    }

    // The theme claim follows the mod's install, which the mods stage has
    // just moved: the merge runs again for the `theme` key alone.
    if !dry_run && src_settings.exists() && theme_claimed(dest_root) != claimed {
        let summary = merge_settings(&src_settings, &cc.hooks, dest_root, base_path)?;
        if !quiet {
            eprintln!("{summary}");
        }
    }

    Ok(())
}

/// Whether the ways-theme mod is wanted in the target at `dest_root`, or
/// held there installed, so the claim stays with the mod repair keeps.
pub(crate) fn theme_wanted(dest_root: &Path) -> bool {
    use crate::cmd::attend_mod::{listed_in, wants_in, THEME};
    let config = target_config_path(dest_root);
    wants_in(&THEME, &config)
        || (listed_in(&THEME, dest_root) && ways_core::settings::mod_entry_ignored(THEME.name, &config).is_some())
}

/// Whether the settings merge holds the `theme` key in the target at
/// `dest_root` (ADR-514 item 5): the ways-theme mod is wanted there and
/// Claude Code lists it installed. A wanted mod still pending, on a Claude
/// Code below its floor or with no `claude` on PATH, claims nothing.
pub(crate) fn theme_claimed(dest_root: &Path) -> bool {
    claims_theme(theme_wanted(dest_root), dest_root)
}

fn claims_theme(wanted: bool, dest_root: &Path) -> bool {
    wanted && crate::cmd::attend_mod::listed_in(&crate::cmd::attend_mod::THEME, dest_root)
}

/// The claim a what-if reports: the one the merge will hold once the mods
/// stage has run, with a wanted mod not yet installed counted in when
/// `claude` is on PATH. A what-if runs no `claude` (ADR-511): the CLI rewrites
/// the target's settings.json as it starts, so the version floor and the
/// install are checked when the mods stage runs.
pub(crate) fn theme_claim_ahead(dest_root: &Path) -> bool {
    claim_ahead(theme_wanted(dest_root), dest_root)
}

fn claim_ahead(wanted: bool, dest_root: &Path) -> bool {
    use crate::cmd::attend_mod::{Record, THEME};
    claims_theme(wanted, dest_root) || (wanted && !Record::read(dest_root).has(THEME.id) && crate::cmd::mcp_register::claude_bin().is_some())
}

/// The settings merge for the target at `dest_root`. While the ways-theme mod
/// holds the `theme` key, the theme file the merge selects is laid down
/// first, a default one when none is there yet, so Claude Code's watch on
/// its themes folder holds from the first session and the mod's later writes
/// apply live.
pub(crate) fn merge_settings(src_settings: &Path, hooks: &HookPaths, dest_root: &Path, base_path: &Path) -> Result<String> {
    merge_settings_for(src_settings, hooks, dest_root, base_path, theme_wanted(dest_root))
}

fn merge_settings_for(src_settings: &Path, hooks: &HookPaths, dest_root: &Path, base_path: &Path, want_theme: bool) -> Result<String> {
    let claim = claims_theme(want_theme, dest_root);
    let file = theme_file(dest_root);
    if claim && !file.exists() {
        std::fs::create_dir_all(dest_root.join("themes")).with_context(|| format!("creating {}", dest_root.join("themes").display()))?;
        std::fs::write(&file, harness_claude::activation::DEFAULT_THEME_FILE).with_context(|| format!("writing {}", file.display()))?;
    }
    let owned = holds_theme(base_path, &dest_root.join("settings.json"));
    let summary = crate::cmd::settings_merge::apply_to_files(src_settings, hooks, &dest_root.join("settings.json"), base_path, claim)?;
    if owned && !claim {
        remove_theme_file(dest_root)?;
    }
    Ok(summary)
}

/// Whether the theme file is ours to remove once the key is given back: the
/// merge base records the claim, or settings.json selects `custom:ways`
/// with the record lost.
fn holds_theme(base_path: &Path, dest_settings: &Path) -> bool {
    crate::cmd::settings_merge::owns_theme(base_path) || crate::cmd::settings_merge::selects_ways_theme(dest_settings)
}

/// The one Claude Code theme file the ways-theme mod keeps.
fn theme_file(dest_root: &Path) -> PathBuf {
    dest_root.join("themes").join("ways.json")
}

/// Removes the theme file once the merge has given the `theme` key back;
/// nothing else in the themes folder is touched.
fn remove_theme_file(dest_root: &Path) -> Result<()> {
    let file = theme_file(dest_root);
    if file.exists() {
        std::fs::remove_file(&file).with_context(|| format!("removing {}", file.display()))?;
    }
    Ok(())
}

/// What the merge would do with the theme once its claim is `claim`, a line
/// each: the `theme` key's change, with its value before and after, and the
/// theme file written or removed.
pub(crate) fn theme_plan(src_settings: &Path, paths: &HookPaths, dest_root: &Path, base_path: &Path, claim: bool) -> Result<Vec<String>> {
    use crate::cmd::settings_merge as sm;
    let dest_settings = dest_root.join("settings.json");
    let p = sm::prepare_merge(src_settings, paths, &dest_settings, base_path, claim)?;
    let mut out: Vec<String> = sm::theme_change(&p.live, &p.merged.settings).map(|c| format!("would change {c}")).into_iter().collect();
    let file = theme_file(dest_root);
    if claim && !file.exists() {
        out.push(format!("would write {}", file.display()));
    } else if !claim && file.exists() && holds_theme(base_path, &dest_settings) {
        out.push(format!("would remove {}", file.display()));
    }
    Ok(out)
}

/// The config file of the target at `dest_root`: its own `config:` when the
/// targets list names one, else the default under the target config root.
pub(crate) fn target_config_path(dest_root: &Path) -> PathBuf {
    crate::config::global()
        .targets()
        .into_iter()
        .find(|t| t.matches_dir(dest_root))
        .map(|t| t.config_path())
        .unwrap_or_else(|| paths::target_config_root(dest_root).join("config.yaml"))
}

/// Withdraw from a disabled target (ADR-184 item 4): remove every symlink of
/// ours, gen1's into the app among them, remove our hooks block through the
/// merge base, touch nothing else. A link of ours points into our source or
/// into a root the merge base records, such as the checkout `ways manage
/// repair --source` projected. A real path at a root is left where it is,
/// and so is a symlink that points anywhere else.
fn withdraw_one(
    cc: &ClaudeCode,
    dest_root: &Path,
    base_path: &Path,
    dry_run: bool,
    quiet: bool,
) -> Result<()> {
    // Read before the withdrawal empties the base.
    let roots: Vec<PathBuf> =
        crate::cmd::settings_merge::recorded_roots(base_path).into_iter().map(PathBuf::from).collect();
    // Settings first: if the withdrawal's self-audit reverts, the links are
    // still in place and no hook entry points at a removed path.
    let mut settings_summary = None;
    if !dry_run {
        let dest_settings = dest_root.join("settings.json");
        if dest_settings.exists() {
            let owned = holds_theme(base_path, &dest_settings);
            settings_summary = Some(crate::cmd::settings_merge::withdraw_from_files(&cc.settings(), &cc.hooks, &dest_settings, base_path)?);
            if owned {
                remove_theme_file(dest_root)?;
            }
        }
    }
    // The MCP registration and the mods go before the links, so none names a
    // removed path. Every mod goes, whatever its setting (ADR-512 item 3).
    let mcp_line = crate::cmd::mcp_register::withdraw(dest_root, &harness_claude::projection_root(), dry_run);
    let mod_lines = crate::cmd::attend_mod::withdraw_target(&cc.source, dest_root, &harness_claude::projection_root(), dry_run);
    let mut outcomes = Vec::new();
    for root in &cc.roots {
        let src = cc.source.join(&root.rel);
        let dst = dest_root.join(&root.rel);
        let outcome = match std::fs::read_link(&dst) {
            Ok(target) => {
                let resolved =
                    if target.is_absolute() { target } else { dst.parent().unwrap_or(dest_root).join(&target) };
                if same_path(&resolved, &src) || roots.iter().any(|r| same_path(&resolved, &r.join(&root.rel))) {
                    if dry_run {
                        Outcome { rel: root.rel.clone(), action: Action::Would, detail: "unlink".into() }
                    } else {
                        remove_symlink(&dst)?;
                        Outcome { rel: root.rel.clone(), action: Action::Unlinked, detail: "unlinked".into() }
                    }
                } else {
                    Outcome { rel: root.rel.clone(), action: Action::Kept, detail: "symlink elsewhere".into() }
                }
            }
            Err(_) if std::fs::symlink_metadata(&dst).is_ok() => {
                Outcome { rel: root.rel.clone(), action: Action::Kept, detail: "real path".into() }
            }
            Err(_) => Outcome { rel: root.rel.clone(), action: Action::Ok, detail: "absent".into() },
        };
        outcomes.push(outcome);
    }
    let (kept, retired): (Vec<Outcome>, Vec<Outcome>) =
        retire(cc, dest_root, base_path, false, dry_run)?.into_iter().partition(|o| o.action == Action::Kept);
    outcomes.extend(retired);

    report(&outcomes, &cc.source, dest_root, dry_run, quiet, true);
    report_retired(&kept, quiet);
    if let (Some(summary), false) = (settings_summary, quiet) {
        eprintln!("{summary}");
    }
    if let (Some(line), false) = (mcp_line, quiet) {
        eprintln!("{line}");
    }
    for line in mod_lines.into_iter().filter(|_| !quiet) {
        eprintln!("{line}");
    }
    Ok(())
}

/// The settings.json and MCP registration a run leaves in a target: what
/// gen1's links are kept for.
struct Left {
    settings: serde_json::Value,
    mcp: Option<String>,
}

impl Left {
    /// What the target holds now; after a committed run, what it left.
    fn now(dest_root: &Path) -> Left {
        Left {
            settings: crate::cmd::settings_merge::read_json_or_empty(&dest_root.join("settings.json")).unwrap_or_default(),
            mcp: crate::cmd::mcp_register::status(dest_root, &harness_claude::projection_root()),
        }
    }

    /// What a committed converge would leave: the merged settings, and the
    /// registration converged to the app's server. The theme claim is left
    /// out: it moves the `theme` key, never a hook.
    fn after_converge(cc: &ClaudeCode, dest_root: &Path, base_path: &Path) -> Result<Left> {
        let dest_settings = dest_root.join("settings.json");
        let settings = if cc.settings().exists() {
            crate::cmd::settings_merge::prepare_merge(&cc.settings(), &cc.hooks, &dest_settings, base_path, false)?.merged.settings
        } else {
            crate::cmd::settings_merge::read_json_or_empty(&dest_settings)?
        };
        let mcp = crate::cmd::mcp_register::registered_after(Some(&cc.mcp_server()), dest_root, &harness_claude::projection_root());
        Ok(Left { settings, mcp })
    }

    /// What a committed withdrawal would leave: the withdrawn settings, and
    /// the registration withdrawn.
    fn after_withdrawal(cc: &ClaudeCode, dest_root: &Path, base_path: &Path) -> Result<Left> {
        let dest_settings = dest_root.join("settings.json");
        let settings = if dest_settings.exists() {
            crate::cmd::settings_merge::prepare_withdrawal(&cc.settings(), &cc.hooks, &dest_settings, base_path)?.merged.settings
        } else {
            serde_json::Value::Object(serde_json::Map::new())
        };
        let mcp = crate::cmd::mcp_register::registered_after(None, dest_root, &harness_claude::projection_root());
        Ok(Left { settings, mcp })
    }
}

/// gen1's links of ours at the [`RETIRED_ROOTS`] paths, ones that point into
/// the app, each with why it stays once a run has left `left`: a hook in
/// its settings.json still runs it, or its MCP registration names it.
/// [`plan_with`] and [`retire`] both read this, so a plan, a what-if and
/// the commit agree, except where a `claude` that is present fails: the
/// prediction assumes it succeeds, and a failed call leaves the
/// registration, so the commit keeps a `bin/ways-mcp` the what-if said it
/// would unlink.
fn gen1_links(cc: &ClaudeCode, dest_root: &Path, left: &Left) -> Vec<(&'static str, Option<&'static str>)> {
    let run = crate::cmd::settings_merge::hook_executables(&left.settings);
    RETIRED_ROOTS
        .iter()
        .filter(|rel| cc.links_into_app(&dest_root.join(rel), rel))
        .map(|rel| {
            let dst = dest_root.join(rel);
            let at = |p: &Path| p.file_name() == dst.file_name() && link_key(p) == link_key(&dst);
            let kept = if run.iter().any(|exe| exe.ancestors().any(at)) {
                Some("a hook in settings.json still runs it")
            } else if left.mcp.as_deref().is_some_and(|cmd| at(Path::new(cmd))) {
                Some("the MCP registration still names it")
            } else {
                None
            };
            (*rel, kept)
        })
        .collect()
}

/// `p` itself rather than what it links to: its folder resolved, links and
/// all, and its name as written. Two spellings of one link compare equal
/// this way, as a target given through a symlinked folder (macOS's
/// `/var`, `/private/var`) and a registration or a hook naming it the
/// other way.
fn link_key(p: &Path) -> PathBuf {
    match (p.parent().and_then(|d| std::fs::canonicalize(d).ok()), p.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => p.to_path_buf(),
    }
}

/// Remove each gen1 link of ours at a [`RETIRED_ROOTS`] path: one that points
/// into the app. A real path there, or a link anywhere else, is the
/// operator's and stays. A link a hook in the settings the run leaves still
/// runs, or the registration it leaves still names ([`gen1_links`]), stays
/// too, so neither fails on a removed path. A committed run has already
/// left them; a dry run reads what a converge (`enabling`) or a withdrawal
/// would leave. A `hooks/` or `bin/` directory the removal empties goes too.
fn retire(cc: &ClaudeCode, dest_root: &Path, base_path: &Path, enabling: bool, dry_run: bool) -> Result<Vec<Outcome>> {
    let left = match (dry_run, enabling) {
        (false, _) => Left::now(dest_root),
        (true, true) => Left::after_converge(cc, dest_root, base_path)?,
        (true, false) => Left::after_withdrawal(cc, dest_root, base_path)?,
    };
    let mut outcomes = Vec::new();
    for (rel, kept) in gen1_links(cc, dest_root, &left) {
        let dst = dest_root.join(rel);
        if let Some(why) = kept {
            outcomes.push(Outcome { rel: rel.to_string(), action: Action::Kept, detail: format!("gen1 link kept: {why}") });
            continue;
        }
        let action = if dry_run {
            Action::Would
        } else {
            remove_symlink(&dst)?;
            if let Some(parent) = dst.parent().filter(|p| *p != dest_root) {
                let _ = std::fs::remove_dir(parent);
            }
            Action::Unlinked
        };
        outcomes.push(Outcome { rel: rel.to_string(), action, detail: "gen1 link into the app".into() });
    }
    Ok(outcomes)
}

/// The gen1 links [`retire`] removed, or would, one line each.
fn report_retired(outcomes: &[Outcome], quiet: bool) {
    for o in outcomes {
        let verb = match o.action {
            Action::Would => "would unlink",
            Action::Kept => "kept",
            _ => "unlinked",
        };
        if quiet {
            eprintln!("{verb} {} ({})", o.rel, o.detail);
        } else {
            println!("{verb} {} ({})", o.rel, o.detail);
        }
    }
}

/// Symlink one projection root: `dest/rel -> source/rel`, idempotently.
fn reconcile_symlink(
    source_root: &Path,
    dest_root: &Path,
    root: &ProjectionRoot,
    dry_run: bool,
    force: bool,
) -> Result<Outcome> {
    let src = source_root.join(&root.rel);
    let dst = dest_root.join(&root.rel);

    // Already a symlink resolving to src → nothing to do.
    if let Ok(target) = std::fs::read_link(&dst) {
        let resolved = if target.is_absolute() {
            target
        } else {
            dst.parent().unwrap_or(dest_root).join(&target)
        };
        if same_path(&resolved, &src) {
            return Ok(Outcome { rel: root.rel.clone(), action: Action::Ok, detail: "linked".into() });
        }
    }

    // symlink_metadata succeeds for a dangling link too, which `exists()` misses.
    let existed = std::fs::symlink_metadata(&dst).is_ok();
    let foreign = is_foreign(&dst);
    if dry_run {
        if foreign && !force {
            return Ok(Outcome {
                rel: root.rel.clone(),
                action: Action::Refused,
                detail: "real path, not a ways symlink; --force moves it aside".into(),
            });
        }
        return Ok(Outcome {
            rel: root.rel.clone(),
            action: Action::Would,
            detail: if existed { "replace".into() } else { "create".into() },
        });
    }

    // `run()` pre-checks every root, so this is the guard for direct callers.
    if foreign && !force {
        bail!(
            "{} is a real path, not a ways symlink; refusing to replace it (use --force to move it aside)",
            dst.display()
        );
    }

    // Only a symlink is removed here. A real path was either refused above or
    // is moved aside under --force; it is never deleted.
    let mut detail = String::from("linked");
    if existed {
        if foreign {
            let aside = move_aside(&dst)?;
            detail = format!("linked; moved aside to {}", aside.display());
        } else {
            remove_path(&dst)?;
        }
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    make_symlink(&src, &dst, true)?;

    Ok(Outcome {
        rel: root.rel.clone(),
        action: if existed { Action::Replaced } else { Action::Created },
        detail,
    })
}

/// True if something real (not a symlink) sits at `dst`: a directory or a
/// file the user or a prior copy-style install put there.
fn is_foreign(dst: &Path) -> bool {
    matches!(std::fs::symlink_metadata(dst), Ok(m) if !m.file_type().is_symlink())
}

/// Rename `p` to `<name>.ways-backup-<unix-seconds>` in the same parent
/// (`-1`, `-2`, ... on collision) and return the new path. A rename within one
/// directory is atomic and never crosses filesystems, so nothing is copied and
/// nothing is deleted.
fn move_aside(p: &Path) -> Result<PathBuf> {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "root".to_string());
    let secs = agent_fmt::when::now_secs();
    let stem = format!("{name}.ways-backup-{secs}");
    let mut candidate = p.with_file_name(&stem);
    let mut n = 0u32;
    while std::fs::symlink_metadata(&candidate).is_ok() {
        n += 1;
        candidate = p.with_file_name(format!("{stem}-{n}"));
    }
    std::fs::rename(p, &candidate)?;
    Ok(candidate)
}

/// Best-effort path equality: canonicalize both, fall back to lexical compare
/// (the link may resolve to a path that doesn't exist during a dry run).
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

/// Only reached for symlinks (wrong target or dangling) after the foreign
/// check; a real directory never gets here.
fn remove_path(p: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(p)?;
    if meta.file_type().is_symlink() {
        return remove_symlink(p);
    }
    if meta.file_type().is_dir() {
        std::fs::remove_dir_all(p)?;
    } else {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

/// Remove a symlink and only the symlink. On Windows a directory symlink is a
/// directory entry and `remove_file` is refused with "access is denied"; a
/// dangling one has no target to inspect, so try the directory call first.
fn remove_symlink(p: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        if std::fs::remove_dir(p).is_ok() {
            return Ok(());
        }
    }
    std::fs::remove_file(p)?;
    Ok(())
}

#[cfg(unix)]
fn make_symlink(src: &Path, dst: &Path, _is_dir: bool) -> Result<()> {
    std::os::unix::fs::symlink(src, dst)?;
    Ok(())
}

#[cfg(windows)]
fn make_symlink(src: &Path, dst: &Path, is_dir: bool) -> Result<()> {
    if is_dir {
        std::os::windows::fs::symlink_dir(src, dst)?;
    } else {
        std::os::windows::fs::symlink_file(src, dst)?;
    }
    Ok(())
}

/// One line for each root a withdrawal leaves in place, with why.
fn kept_lines(outcomes: &[Outcome]) -> Vec<String> {
    outcomes.iter().filter(|o| o.action == Action::Kept).map(|o| format!("kept {} ({})", o.rel, o.detail)).collect()
}

fn report(outcomes: &[Outcome], source: &Path, dest: &Path, dry_run: bool, quiet: bool, withdrawing: bool) {
    let changed: Vec<&Outcome> =
        outcomes.iter().filter(|o| o.action != Action::Ok && o.action != Action::Kept).collect();
    // A withdrawal names each root it leaves in place, such as a link into a
    // checkout it has no record of, so its summary never claims a root it
    // did not withdraw.
    let kept = if withdrawing { kept_lines(outcomes) } else { Vec::new() };
    for line in &kept {
        if quiet {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }

    if changed.is_empty() {
        // Silent-on-success: nothing to say unless explicitly asked.
        if !quiet {
            if withdrawing && !kept.is_empty() {
                eprintln!("withdrew 0 of {} roots, kept {} — {}", outcomes.len(), kept.len(), dest.display());
            } else if withdrawing {
                eprintln!("withdrawn ({} roots) — {}", outcomes.len(), dest.display());
            } else {
                eprintln!("projection up to date ({} roots) — {}", outcomes.len(), dest.display());
            }
        }
        return;
    }

    for o in &changed {
        let verb = match o.action {
            Action::Created => "linked",
            Action::Replaced => "relinked",
            Action::Would if withdrawing => "would unlink",
            Action::Would => "would link",
            Action::Refused => "refused",
            Action::Unlinked => "unlinked",
            Action::Ok | Action::Kept => unreachable!(),
        };
        if quiet {
            eprintln!("{verb} {} ({})", o.rel, o.detail);
        } else {
            println!("{verb} {} ({})", o.rel, o.detail);
        }
    }
    if !quiet {
        let what = match (dry_run, withdrawing) {
            (true, true) => "would withdraw",
            (false, true) => "withdrew",
            (true, false) => "would reconcile",
            (false, false) => "reconciled",
        };
        let kept_note = if kept.is_empty() { String::new() } else { format!(", kept {}", kept.len()) };
        eprintln!(
            "{} {} of {} roots{} — {} → {}",
            what,
            changed.len(),
            outcomes.len(),
            kept_note,
            source.display(),
            dest.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd::hook_command::RenderHooks;
    use activation_core::template::portable;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// A unique sandbox dir under the OS temp root (no Date/random available).
    fn sandbox(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("ways-reconcile-{}-{}-{}", std::process::id(), tag, n));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// Build a minimal fake source checkout with a couple projection roots.
    fn fake_source(root: &Path) {
        std::fs::create_dir_all(root.join("skills/wrap")).unwrap();
        std::fs::write(root.join("skills/wrap/SKILL.md"), "---\nx\n").unwrap();
        std::fs::create_dir_all(root.join("hooks/ways/meta")).unwrap();
        std::fs::write(root.join("hooks/ways/meta/a.md"), "---\nx\n").unwrap();
        std::fs::write(root.join("hooks/check-config-updates.sh"), "#!/bin/sh\n").unwrap();
    }

    /// A source settings.json with one hook of ours, in the shape the app ships.
    fn fake_settings(root: &Path) {
        std::fs::write(
            root.join("settings.json"),
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"{app}/hooks/ways/check-setup.sh"}]}]}}"#,
        )
        .unwrap();
    }

    fn user_settings() -> &'static str {
        r#"{"model":"opus","hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo user-start"}]}],"Stop":[{"hooks":[{"type":"command","command":"echo user-stop"}]}]},"permissions":{"allow":["Bash(make:*)"]}}"#
    }

    fn target(dst: &Path, enabled: bool) -> crate::config::Target {
        crate::config::Target { path: dst.to_string_lossy().to_string(), enabled, harness: None, observe: None, config: None }
    }

    fn hook_commands(settings: &serde_json::Value, event: &str) -> Vec<String> {
        settings["hooks"][event]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|e| e["hooks"][0]["command"].as_str().map(|c| c.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn enabled_target_converges_and_disabled_target_withdraws() {
        let base = sandbox("targets");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let cc = claude_code(&src);
        // The base for a non-default dest lives under the state root; point it
        // into the sandbox so the test never touches real state.
        let state = base.join("state");

        run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();
        assert!(std::fs::symlink_metadata(dst.join("skills")).unwrap().file_type().is_symlink());
        let live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        let start = hook_commands(&live, "SessionStart");
        assert!(start.iter().any(|c| c.contains("check-setup.sh")), "ours added: {start:?}");
        assert!(start.iter().any(|c| c == "echo user-start"), "user kept: {start:?}");
        assert_eq!(live["model"], "opus");

        run_targets_in(&state, &cc, &[target(&dst, false)], false, true, false).unwrap();
        assert!(std::fs::symlink_metadata(dst.join("skills")).is_err(), "our link removed");
        assert!(std::fs::symlink_metadata(dst.join("hooks/check-config-updates.sh")).is_err());
        let live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        assert_eq!(hook_commands(&live, "SessionStart"), vec!["echo user-start".to_string()]);
        assert_eq!(hook_commands(&live, "Stop"), vec!["echo user-stop".to_string()]);
        assert_eq!(live["model"], "opus");
        let allow: Vec<&str> = live["permissions"]["allow"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(allow, vec!["Bash(make:*)"], "user permission kept, ours gone");
        assert!(live["permissions"].get("deny").is_none(), "our deny baseline gone");

        // Withdrawing again changes nothing.
        run_targets_in(&state, &cc, &[target(&dst, false)], false, true, false).unwrap();
        let again = std::fs::read_to_string(dst.join("settings.json")).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&again).unwrap(), live);

        // Re-enabling after withdrawal starts from the empty base and converges.
        run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();
        let live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        assert_eq!(hook_commands(&live, "SessionStart").len(), 2);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn withdrawal_keeps_a_user_hook_the_predicate_claims_and_an_over_recorded_base_entry() {
        // Two hooks withdrawal must not touch: one the user added under
        // .claude/hooks/ after activation (the ownership predicate claims it),
        // and one a base seeded before #502 recorded as ours (it is the
        // user's). Withdrawal removes only what the app ships.
        let base = sandbox("withdraw-claimed");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let cc = claude_code(&src);
        let state = base.join("state");
        run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();

        // After activation the user adds a hook under .claude/hooks/, and an
        // old base is rewritten to claim the user's Stop hook as ours.
        let mut live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        live["hooks"]["PreToolUse"] = serde_json::json!([{"hooks":[{"type":"command","command":"${HOME}/.claude/hooks/my-own.sh"}]}]);
        std::fs::write(dst.join("settings.json"), serde_json::to_string_pretty(&live).unwrap()).unwrap();
        let base_path = base_path_for(&state, &dst);
        let mut recorded: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&base_path).unwrap()).unwrap();
        recorded["hooks"]["Stop"] = serde_json::json!([{"hooks":[{"type":"command","command":"echo user-stop"}]}]);
        std::fs::write(&base_path, serde_json::to_string_pretty(&recorded).unwrap()).unwrap();

        run_targets_in(&state, &cc, &[target(&dst, false)], false, true, false).unwrap();
        let live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        assert!(hook_commands(&live, "PreToolUse").iter().any(|c| c.contains("my-own.sh")), "claimed user hook kept: {live}");
        assert_eq!(hook_commands(&live, "Stop"), vec!["echo user-stop".to_string()], "over-recorded user hook kept: {live}");
        assert!(!hook_commands(&live, "SessionStart").iter().any(|c| c.contains("check-setup.sh")), "shipped hook removed");
        assert_eq!(hook_commands(&live, "SessionStart"), vec!["echo user-start".to_string()]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_source_upgrade_refreshes_our_entries_without_blocking() {
        let base = sandbox("upgrade");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let cc = claude_code(&src);
        let state = base.join("state");
        run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();
        // The next version ships a changed command.
        std::fs::write(
            src.join("settings.json"),
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"{app}/hooks/ways/check-setup.sh --v2"}]}]}}"#,
        )
        .unwrap();
        let plan = plan_with(&state, &cc, &dst, false).unwrap();
        let s = plan.settings.as_ref().unwrap();
        assert_eq!(s.hooks_refreshed.len(), 1, "{s:?}");
        assert!(s.hooks_replaced.is_empty(), "{s:?}");
        assert!(!plan.blocked, "an upgrade of our own entry must not block");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_permission_the_user_already_had_survives_withdrawal() {
        let base = sandbox("perm-kept");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(
            dst.join("settings.json"),
            r#"{"permissions":{"allow":["Bash(ways:*)","Bash(make:*)"],"deny":["Read(~/.ssh/**)"]}}"#,
        )
        .unwrap();
        let cc = claude_code(&src);
        let state = base.join("state");
        run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();
        run_targets_in(&state, &cc, &[target(&dst, false)], false, true, false).unwrap();
        let live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        let allow: Vec<&str> = live["permissions"]["allow"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(allow, vec!["Bash(ways:*)", "Bash(make:*)"], "{live}");
        let deny: Vec<&str> = live["permissions"]["deny"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(deny, vec!["Read(~/.ssh/**)"], "{live}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn withdrawal_names_a_shipped_hook_the_user_edited_by_hand() {
        // The installed app's paths, so the edited entry reads as ours by
        // shape; the merge only writes them as strings.
        let base = sandbox("survivor");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let hooks = HookPaths::installed();
        let base_path = base_path_for(&base.join("state"), &dst);
        crate::cmd::settings_merge::apply_to_files(&src.join("settings.json"), &hooks, &dst.join("settings.json"), &base_path, false).unwrap();
        // The operator adds a timeout to our entry; it is no longer byte-equal to what ships.
        let mut live: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        for e in live["hooks"]["SessionStart"].as_array_mut().unwrap() {
            if e["hooks"][0]["command"].as_str().unwrap_or("").contains("check-setup.sh") {
                e["hooks"][0]["timeout"] = serde_json::json!(5);
            }
        }
        std::fs::write(dst.join("settings.json"), serde_json::to_string_pretty(&live).unwrap()).unwrap();
        let summary =
            crate::cmd::settings_merge::withdraw_from_files(&src.join("settings.json"), &hooks, &dst.join("settings.json"), &base_path)
                .unwrap();
        assert!(summary.contains("left in place"), "{summary}");
        assert!(summary.contains("check-setup.sh"), "{summary}");
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dst.join("settings.json")).unwrap()).unwrap();
        assert!(hook_commands(&after, "SessionStart").iter().any(|c| c.contains("check-setup.sh")), "edited entry kept");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn withdraw_leaves_real_paths_and_foreign_symlinks() {
        let base = sandbox("withdraw-keep");
        let src = base.join("data");
        let dst = base.join("proj");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(dst.join("skills")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(dst.join("skills/mine.md"), "mine").unwrap();
        std::fs::create_dir_all(dst.join("hooks")).unwrap();
        make_symlink(&elsewhere, &dst.join("hooks/ways"), true).unwrap();
        fake_source(&src);
        let cc = claude_code(&src);
        let state = base.join("state");
        run_targets_in(&state, &cc, &[target(&dst, false)], false, true, false).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("skills/mine.md")).unwrap(), "mine");
        assert!(std::fs::read_link(dst.join("hooks/ways")).is_ok(), "foreign symlink kept");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn empty_target_list_touches_nothing() {
        let base = sandbox("no-targets");
        let src = base.join("data");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        let cc = claude_code(&src);
        run_targets_in(&base.join("state"), &cc, &[], false, true, false).unwrap();
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_plan_with_the_theme_mod_wanted_writes_nothing_and_runs_no_claude() {
        let base = sandbox("plan-theme");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let cc = claude_code(&src);
        let plan = plan_with(&base.join("state"), &cc, &dst, true).unwrap();
        // Claude Code's CLI rewrites the settings it starts under, so this
        // holds only while the plan runs no `claude`.
        assert_eq!(std::fs::read_to_string(dst.join("settings.json")).unwrap(), user_settings());
        assert!(!dst.join("themes").exists());
        // The claim is reported ahead wherever `claude` is on PATH.
        let claims = plan.settings.as_ref().unwrap().theme.is_some();
        assert_eq!(claims, crate::cmd::mcp_register::claude_bin().is_some());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn plan_names_refused_roots_kept_user_hooks_and_added_entries() {
        let base = sandbox("plan");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(dst.join("skills/own")).unwrap();
        std::fs::write(dst.join("skills/own/SKILL.md"), "mine").unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        let cc = claude_code(&src);
        let state = base.join("state");
        let plan = plan_with(&state, &cc, &dst, false).unwrap();
        let skills = plan.roots.iter().find(|r| r.rel == "skills").unwrap();
        assert_eq!(skills.state, "refused");
        assert!(skills.detail.starts_with("real directory, 1 entries"));
        assert!(plan.roots.iter().all(|r| r.rel != "hooks/ways"), "the shipped ways stay in the app");
        assert!(plan.retired.is_empty(), "no gen1 link to remove");
        let s = plan.settings.as_ref().unwrap();
        assert_eq!(s.user_hooks_kept, 2);
        assert_eq!(s.hooks_added.len(), 1);
        assert!(s.hooks_added[0].command.contains("check-setup.sh"));
        assert!(s.hooks_removed.is_empty());
        assert!(s.perms_added.iter().any(|p| p.starts_with("Bash(")));
        assert!(plan.blocked, "a refused root blocks");
        // Nothing was touched by planning.
        assert!(std::fs::symlink_metadata(dst.join("hooks/ways")).is_err());
        assert_eq!(std::fs::read_to_string(dst.join("settings.json")).unwrap(), user_settings());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn plan_flags_a_user_hook_the_predicate_would_claim() {
        // The documented trade-off: a user hook under .claude/hooks/ reads as ours
        // and would be replaced. The plan must say so, and block.
        let base = sandbox("plan-claim");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);
        fake_settings(&src);
        std::fs::write(
            dst.join("settings.json"),
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"${HOME}/.claude/hooks/my-own.sh"}]}]}}"#,
        )
        .unwrap();
        let cc = claude_code(&src);
        let state = base.join("state");
        let plan = plan_with(&state, &cc, &dst, false).unwrap();
        let s = plan.settings.as_ref().unwrap();
        assert_eq!(s.hooks_replaced.len(), 1, "claimed as ours: {s:?}");
        assert!(s.hooks_replaced[0].command.contains("my-own.sh"));
        assert!(plan.blocked, "a claimed user hook blocks activation");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_wanted_theme_mod_claims_the_theme_only_once_installed() {
        let dir = std::env::temp_dir().join(format!("ways-theme-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (src, settings, base) = (dir.join("src.json"), dir.join("settings.json"), dir.join("base.json"));
        std::fs::write(&src, "{}").unwrap();
        let theme = || crate::cmd::settings_merge::read_json_or_empty(&settings).unwrap().get("theme").cloned();
        let with_plugin = |listed: bool| {
            let mut v = crate::cmd::settings_merge::read_json_or_empty(&settings).unwrap();
            v["enabledPlugins"] = if listed { serde_json::json!({ "ways-theme@agent-ways": true }) } else { serde_json::json!({}) };
            crate::cmd::settings_merge::save_json(&settings, &v).unwrap();
        };
        std::fs::write(&settings, r#"{"theme":"light"}"#).unwrap();
        // Wanted, and pending: Claude Code below the floor, or no `claude`,
        // installed nothing.
        merge_settings_for(&src, &HookPaths::of_app(&dir), &dir, &base, true).unwrap();
        assert_eq!(theme(), Some(serde_json::json!("light")));
        assert!(!theme_file(&dir).exists(), "a pending mod writes no theme file");
        // Installed: claimed, and the default file laid down.
        with_plugin(true);
        merge_settings_for(&src, &HookPaths::of_app(&dir), &dir, &base, true).unwrap();
        assert_eq!(theme(), Some(serde_json::json!(harness_claude::activation::WAYS_THEME)));
        assert!(theme_file(&dir).exists());
        // Gone from Claude Code while still wanted: given back.
        with_plugin(false);
        merge_settings_for(&src, &HookPaths::of_app(&dir), &dir, &base, true).unwrap();
        assert_eq!(theme(), Some(serde_json::json!("light")));
        assert!(!theme_file(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn giving_the_theme_back_removes_only_ways_json() {
        let dir = std::env::temp_dir().join(format!("ways-theme-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("themes")).unwrap();
        std::fs::write(dir.join("themes/ways.json"), "{}").unwrap();
        std::fs::write(dir.join("themes/mine.json"), "{}").unwrap();
        remove_theme_file(&dir).unwrap();
        assert!(!dir.join("themes/ways.json").exists());
        assert!(dir.join("themes/mine.json").exists(), "the person's own theme stays");
        remove_theme_file(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_root_keeps_the_legacy_base_path() {
        let state = Path::new("/tmp/ways-state-test");
        let legacy = state.join("settings-applied.json");
        assert_eq!(base_path_for(state, &harness_claude::projection_root()), legacy);
        let other = base_path_for(state, Path::new("/tmp/some-other-claude"));
        assert_ne!(other, legacy);
        assert!(other.to_string_lossy().contains("targets"));
    }

    #[test]
    fn symlink_projection_resolves_to_source() {
        let base = sandbox("resolve");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);

        run(Some(src.to_string_lossy().into()), Some(dst.to_string_lossy().into()), None, false, true, false).unwrap();

        // A file reached through the projection must be the source file.
        let via_projection = std::fs::read_to_string(dst.join("skills/wrap/SKILL.md")).unwrap();
        assert_eq!(via_projection, "---\nx\n");
        assert!(std::fs::symlink_metadata(dst.join("skills")).unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn reconcile_is_idempotent() {
        let base = sandbox("idem");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        fake_source(&src);

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        // First run creates; second run must find everything already correct.
        run(s(&src), s(&dst), None, false, true, false).unwrap();

        // Re-run in dry-run: zero roots should want changing.
        let cc = claude_code(&src);
        for r in &cc.roots {
            let o = reconcile_symlink(&src, &dst, r, true, false).unwrap();
            assert_eq!(o.action, Action::Ok, "root {} drifted on second run", r.rel);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_in_place_clone_is_never_clobbered() {
        // The pre-1.0 in-place clone has no dedicated guard; its real
        // directories at the projection roots are what stop a reconcile.
        let base = sandbox("inplace");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        std::fs::create_dir_all(dst.join(".git")).unwrap();
        std::fs::create_dir_all(dst.join("tools")).unwrap();
        std::fs::create_dir_all(dst.join("docs")).unwrap();
        std::fs::create_dir_all(dst.join("skills/mine")).unwrap();
        std::fs::write(dst.join("skills/mine/SKILL.md"), "mine\n").unwrap();
        std::fs::create_dir_all(dst.join("hooks/ways")).unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        let err = run(s(&src), s(&dst), None, false, true, false).unwrap_err();
        assert!(err.to_string().contains("real paths"), "should refuse: {err}");
        assert!(err.to_string().contains("do not use --force"), "should warn off --force: {err}");
        assert_eq!(
            std::fs::read_to_string(dst.join("skills/mine/SKILL.md")).unwrap(),
            "mine\n",
            "the clone's own files stay put"
        );
        assert!(!std::fs::symlink_metadata(dst.join("skills")).unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Names of `dst`'s siblings that look like a moved-aside root.
    fn backups_of(dst_parent: &Path, name: &str) -> Vec<PathBuf> {
        let prefix = format!("{name}.ways-backup-");
        let mut v: Vec<PathBuf> = std::fs::read_dir(dst_parent)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with(&prefix)).unwrap_or(false))
            .collect();
        v.sort();
        v
    }

    fn is_real_dir(p: &Path) -> bool {
        let m = std::fs::symlink_metadata(p).unwrap();
        m.file_type().is_dir() && !m.file_type().is_symlink()
    }

    #[test]
    fn refuses_real_dir_at_projection_root_without_force() {
        let base = sandbox("refuse-dir");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        // The user's own skills live at the projected root path.
        std::fs::create_dir_all(dst.join("skills/mine")).unwrap();
        std::fs::write(dst.join("skills/mine/SKILL.md"), "mine\n").unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        let err = run(s(&src), s(&dst), None, false, true, false).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("real paths"), "should refuse: {msg}");
        assert!(msg.contains(&dst.join("skills").display().to_string()), "names the path: {msg}");

        // Untouched: still a real dir, the file is still there, byte for byte.
        assert!(is_real_dir(&dst.join("skills")));
        assert_eq!(std::fs::read_to_string(dst.join("skills/mine/SKILL.md")).unwrap(), "mine\n");
        // The pre-check stopped everything: no other root was linked, no sibling made.
        assert!(!dst.join("hooks/ways").exists(), "no root may be linked after a refusal");
        assert!(!dst.join("hooks/check-config-updates.sh").exists());
        assert!(backups_of(&dst, "skills").is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_real_file_at_a_retired_root_is_the_operator_s_and_stays() {
        let base = sandbox("retired-real");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        std::fs::create_dir_all(src.join("bin")).unwrap();
        std::fs::write(src.join("bin/ways"), "#!/bin/sh\n").unwrap();
        // Real files where gen1 linked the update check and a binary.
        std::fs::create_dir_all(dst.join("hooks")).unwrap();
        std::fs::create_dir_all(dst.join("bin")).unwrap();
        std::fs::write(dst.join("hooks/check-config-updates.sh"), "mine-hook\n").unwrap();
        std::fs::write(dst.join("bin/ways"), "mine-bin\n").unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        run(s(&src), s(&dst), None, false, true, false).unwrap();
        for (rel, body) in [("hooks/check-config-updates.sh", "mine-hook\n"), ("bin/ways", "mine-bin\n")] {
            let p = dst.join(rel);
            assert!(!std::fs::symlink_metadata(&p).unwrap().file_type().is_symlink(), "{rel} replaced");
            assert_eq!(std::fs::read_to_string(&p).unwrap(), body, "{rel} content changed");
        }
        assert!(std::fs::symlink_metadata(dst.join("skills")).unwrap().file_type().is_symlink());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `cmd` with its first word double-quoted, as gen1's merge wrote it.
    fn gen1_quoted(cmd: &str) -> String {
        match cmd.split_once(' ') {
            Some((exe, args)) => format!("\"{exe}\" {args}"),
            None => format!("\"{cmd}\""),
        }
    }

    /// gen1's hooks as its merge wrote them, two of its shipped entries
    /// whole: quoted, through the `${HOME}` projection, with a user hook
    /// among them.
    fn gen1_settings() -> String {
        let shipped: serde_json::Value = harness_claude::activation::gen1_hooks();
        let quoted = |entry: &serde_json::Value| {
            let mut e = entry.clone();
            for h in e["hooks"].as_array_mut().unwrap() {
                h["command"] = serde_json::Value::String(gen1_quoted(h["command"].as_str().unwrap()));
            }
            e
        };
        serde_json::json!({ "model": "opus", "hooks": {
            "SessionStart": [quoted(&shipped["SessionStart"][0]), {"hooks":[{"type":"command","command":"echo user-start"}]}],
            "Stop": [quoted(&shipped["Stop"][0])],
        }})
        .to_string()
    }

    /// gen2's settings.json for the same events.
    const GEN2_SOURCE: &str = r#"{"hooks":{
        "SessionStart":[{"matcher":"startup","hooks":[
            {"type":"command","command":"{app}/hooks/ways/check-setup.sh","timeout":30},
            {"type":"command","command":"{bin}/ways init","timeout":10}]}],
        "Stop":[{"hooks":[{"type":"command","command":"{bin}/ways hook stop","timeout":10}]}]}}"#;

    /// A gen1 host: its settings, its projection links into the app, a link
    /// of the operator's own in `bin/`, and, when `with_base`, gen1's merge
    /// base. Returns (sandbox, app, target, state).
    fn gen1_host(tag: &str, with_base: bool) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let base = sandbox(tag);
        let src = base.join("data");
        let dst = base.join("proj");
        let state = base.join("state");
        fake_source(&src);
        std::fs::create_dir_all(src.join("bin")).unwrap();
        std::fs::write(src.join("bin/ways"), "#!/bin/sh\n").unwrap();
        std::fs::write(src.join("settings.json"), GEN2_SOURCE).unwrap();
        std::fs::create_dir_all(dst.join("hooks")).unwrap();
        std::fs::create_dir_all(dst.join("bin")).unwrap();
        std::fs::write(dst.join("settings.json"), gen1_settings()).unwrap();
        make_symlink(&src.join("hooks/ways"), &dst.join("hooks/ways"), true).unwrap();
        make_symlink(&src.join("hooks/check-config-updates.sh"), &dst.join("hooks/check-config-updates.sh"), false).unwrap();
        make_symlink(&src.join("bin/ways"), &dst.join("bin/ways"), false).unwrap();
        // The operator's own `attend`, built elsewhere.
        std::fs::write(base.join("my-attend"), "#!/bin/sh\n").unwrap();
        make_symlink(&base.join("my-attend"), &dst.join("bin/attend"), false).unwrap();
        if with_base {
            let live: serde_json::Value = serde_json::from_str(&gen1_settings()).unwrap();
            let mut hooks = live["hooks"].clone();
            hooks["SessionStart"].as_array_mut().unwrap().truncate(1);
            let recorded = serde_json::json!({ "hooks": hooks, "perms": ["Bash(ways:*)"], "deny": [] });
            let path = base_path_for(&state, &dst);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, recorded.to_string()).unwrap();
        }
        (base, src, dst, state)
    }

    fn every_command(settings: &serde_json::Value) -> Vec<String> {
        settings["hooks"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|v| v.as_array().unwrap().iter())
            .flat_map(|e| e["hooks"].as_array().unwrap().iter())
            .filter_map(|h| h["command"].as_str().map(String::from))
            .collect()
    }

    #[test]
    fn a_gen1_host_has_its_hooks_replaced_not_duplicated_and_its_links_into_the_app_removed() {
        for with_base in [true, false] {
            let (base, src, dst, state) = gen1_host(&format!("gen1-{with_base}"), with_base);
            let cc = claude_code(&src);
            run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();

            let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
            let commands = every_command(&live);
            assert!(commands.iter().all(|c| !c.contains(".claude/")), "a gen1 hook survived (base {with_base}): {commands:?}");
            let ways = portable(&src.join("bin/ways"));
            let setup = portable(&src.join("hooks/ways/check-setup.sh"));
            let mut want = vec![
                "echo user-start".to_string(),
                format!("\"{setup}\""),
                format!("\"{ways}\" init"),
                format!("\"{ways}\" hook stop"),
            ];
            let mut got = commands.clone();
            want.sort();
            got.sort();
            assert_eq!(got, want, "each hook once, by its absolute path (base {with_base})");
            assert_eq!(live["model"], "opus");

            for rel in ["hooks/ways", "hooks/check-config-updates.sh", "bin/ways"] {
                assert!(std::fs::symlink_metadata(dst.join(rel)).is_err(), "{rel}: our gen1 link stays (base {with_base})");
            }
            assert!(std::fs::read_link(dst.join("bin/attend")).is_ok(), "the operator's own link is kept");
            assert!(src.join("bin/ways").exists() && src.join("hooks/ways").is_dir(), "the app is untouched");
            assert!(!dst.join("hooks").exists(), "the emptied hooks/ goes");
            assert!(dst.join("bin").is_dir(), "a bin/ holding the operator's link stays");

            // A second run changes nothing: not the file, not the base, and
            // the plan has nothing left to do.
            let before = std::fs::read(dst.join("settings.json")).unwrap();
            let base_before = std::fs::read(base_path_for(&state, &dst)).unwrap();
            run_targets_in(&state, &cc, &[target(&dst, true)], false, true, false).unwrap();
            assert_eq!(std::fs::read(dst.join("settings.json")).unwrap(), before, "second run rewrote settings.json");
            assert_eq!(std::fs::read(base_path_for(&state, &dst)).unwrap(), base_before, "second run moved the base");
            let plan = plan_with(&state, &cc, &dst, false).unwrap();
            assert!(plan.settings.as_ref().unwrap().unchanged, "{plan:?}");
            assert!(plan.retired.is_empty(), "{plan:?}");
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn a_plan_on_a_gen1_host_names_the_links_it_removes_and_refreshes_gen1_s_hooks() {
        let (base, src, dst, state) = gen1_host("gen1-plan", true);
        let plan = plan_with(&state, &claude_code(&src), &dst, false).unwrap();
        let retired: Vec<&str> = plan.retired.iter().map(|r| r.rel.as_str()).collect();
        assert_eq!(retired, ["hooks/ways", "hooks/check-config-updates.sh", "bin/ways"]);
        assert!(plan.retired.iter().all(|r| r.state == "unlink"));
        let s = plan.settings.as_ref().unwrap();
        assert_eq!(s.hooks_refreshed.len(), 2, "gen1's recorded entries refresh: {s:?}");
        assert!(s.hooks_replaced.is_empty() && s.hooks_removed.is_empty(), "{s:?}");
        assert!(!plan.blocked, "a gen1 host's own hooks do not block");
        // Planning touched nothing.
        assert!(std::fs::read_link(dst.join("hooks/ways")).is_ok());
        assert_eq!(std::fs::read_to_string(dst.join("settings.json")).unwrap(), gen1_settings());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn withdrawal_removes_gen1_s_links_into_the_app_and_keeps_the_operator_s() {
        for with_base in [true, false] {
            let (base, src, dst, state) = gen1_host(&format!("gen1-withdraw-{with_base}"), with_base);
            run_targets_in(&state, &claude_code(&src), &[target(&dst, false)], false, true, false).unwrap();
            for rel in ["hooks/ways", "hooks/check-config-updates.sh", "bin/ways"] {
                assert!(std::fs::symlink_metadata(dst.join(rel)).is_err(), "{rel} stays (base {with_base})");
            }
            assert!(std::fs::read_link(dst.join("bin/attend")).is_ok());
            // gen1's shipped hooks go with the links they ran; the user's stays.
            let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
            assert_eq!(every_command(&live), ["echo user-start"], "base {with_base}");
            assert_eq!(live["model"], "opus");
            let _ = std::fs::remove_dir_all(&base);
        }
    }

    #[test]
    fn a_gen1_link_a_surviving_hook_runs_is_kept() {
        // A gen1 hook edited by hand is not gen1's shipped entry, so
        // withdrawal leaves it; the link it runs stays with it.
        let (base, src, dst, state) = gen1_host("gen1-survivor", true);
        let mut live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        let edited = format!("\"{}\"", dst.join("hooks/ways/check-response.sh").display());
        live["hooks"]["Stop"] = serde_json::json!([{"hooks":[{"type":"command","command": edited,"timeout":99}]}]);
        std::fs::write(dst.join("settings.json"), live.to_string()).unwrap();
        run_targets_in(&state, &claude_code(&src), &[target(&dst, false)], false, true, false).unwrap();
        let after = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        assert!(every_command(&after).contains(&edited), "{after}");
        assert!(std::fs::read_link(dst.join("hooks/ways")).is_ok(), "a link a hook still runs is kept");
        for rel in ["hooks/check-config-updates.sh", "bin/ways"] {
            assert!(std::fs::symlink_metadata(dst.join(rel)).is_err(), "{rel} stays");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn gen1_s_ways_mcp_link_stays_while_the_registration_names_it() {
        // The app has no ways-mcp built, so the registration cannot move to
        // it; the gen1 link it names stays until it does.
        let (base, src, dst, state) = gen1_host("gen1-mcp", true);
        let link = dst.join("bin/ways-mcp");
        make_symlink(&src.join("bin/ways-mcp"), &link, false).unwrap();
        let registered = serde_json::json!({"mcpServers":{"agent-ways":{"type":"stdio","command": link.display().to_string(),"args":[]}}});
        std::fs::write(dst.join(".claude.json"), registered.to_string()).unwrap();
        run_targets_in(&state, &claude_code(&src), &[target(&dst, true)], false, true, false).unwrap();
        assert!(std::fs::read_link(&link).is_ok(), "the registered link is kept");
        assert!(std::fs::symlink_metadata(dst.join("bin/ways")).is_err(), "an unregistered gen1 link goes");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_gen1_link_named_through_a_symlinked_folder_is_kept() {
        // macOS's /var is a link to /private/var: the registration and a
        // hook name the target one way, the plan reads it the other.
        let (base, src, dst, state) = gen1_host("gen1-via", true);
        let via = base.with_file_name(format!("{}-via", base.file_name().unwrap().to_string_lossy()));
        make_symlink(&base, &via, true).unwrap();
        let named = via.join("proj");
        make_symlink(&src.join("bin/ways-mcp"), &dst.join("bin/ways-mcp"), false).unwrap();
        let registered = serde_json::json!({"mcpServers":{"agent-ways":{"type":"stdio","command": named.join("bin/ways-mcp"),"args":[]}}});
        std::fs::write(dst.join(".claude.json"), registered.to_string()).unwrap();
        let mut live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        let edited = format!("\"{}\"", portable(&named.join("hooks/ways/check-response.sh")));
        live["hooks"]["Stop"] = serde_json::json!([{"hooks":[{"type":"command","command": edited}]}]);
        std::fs::write(dst.join("settings.json"), live.to_string()).unwrap();
        let plan = plan_with(&state, &claude_code(&src), &dst, false).unwrap();
        let states: Vec<(&str, &str)> = plan.retired.iter().map(|r| (r.rel.as_str(), r.state.as_str())).collect();
        assert_eq!(
            states,
            [("hooks/ways", "kept"), ("hooks/check-config-updates.sh", "unlink"), ("bin/ways", "unlink"), ("bin/ways-mcp", "kept")],
            "{plan:?}"
        );
        let _ = std::fs::remove_file(&via);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// An app at `<sandbox>/app` and a checkout at `<sandbox>/checkout`,
    /// both shipping [`GEN2_SOURCE`], and a target holding a user hook.
    /// Returns (sandbox, app, checkout, target, state).
    fn app_and_checkout(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
        let base = sandbox(tag);
        let (app, checkout, dst, state) = (base.join("app"), base.join("checkout"), base.join("proj"), base.join("state"));
        for root in [&app, &checkout] {
            fake_source(root);
            std::fs::write(root.join("settings.json"), GEN2_SOURCE).unwrap();
        }
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("settings.json"), user_settings()).unwrap();
        (base, app, checkout, dst, state)
    }

    #[test]
    fn a_checkout_s_hooks_go_when_the_target_is_disabled() {
        // `ways manage repair --source <checkout>`, then `ways manage target
        // disable`, which withdraws for the installed app.
        let (base, app, checkout, dst, state) = app_and_checkout("source-disable");
        run_targets_in(&state, &claude_code(&checkout), &[target(&dst, true)], false, true, false).unwrap();
        let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        assert!(every_command(&live).iter().any(|c| c.contains(&portable(&checkout))), "{live}");
        let roots = claude_code(&checkout).roots;
        assert!(!roots.is_empty() && roots.iter().all(|r| same_path(&dst.join(&r.rel), &checkout.join(&r.rel))), "the checkout is projected");
        run_targets_in(&state, &claude_code(&app), &[target(&dst, false)], false, true, false).unwrap();
        let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        let mut got = every_command(&live);
        got.sort();
        assert_eq!(got, ["echo user-start", "echo user-stop"], "{live}");
        for root in &roots {
            assert!(std::fs::symlink_metadata(dst.join(&root.rel)).is_err(), "{}: the link into the checkout goes", root.rel);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_withdrawal_with_the_base_lost_names_the_links_it_keeps() {
        // `--source <checkout>`, the base lost, then a disable: the hooks
        // go, the links into a checkout it has no record of stay, and the
        // withdrawal says so for each one.
        let (base, app, checkout, dst, state) = app_and_checkout("source-base-lost-disable");
        run_targets_in(&state, &claude_code(&checkout), &[target(&dst, true)], false, true, false).unwrap();
        std::fs::remove_file(base_path_for(&state, &dst)).unwrap();
        run_targets_in(&state, &claude_code(&app), &[target(&dst, false)], false, true, false).unwrap();
        let roots = claude_code(&checkout).roots;
        let outcomes: Vec<Outcome> = roots
            .iter()
            .map(|r| {
                assert!(same_path(&dst.join(&r.rel), &checkout.join(&r.rel)), "{}: kept", r.rel);
                Outcome { rel: r.rel.clone(), action: Action::Kept, detail: "symlink elsewhere".into() }
            })
            .collect();
        let lines = kept_lines(&outcomes);
        assert_eq!(lines.len(), roots.len());
        assert!(lines.iter().all(|l| l.starts_with("kept ") && l.ends_with("(symlink elsewhere)")), "{lines:?}");
        assert!(kept_lines(&[Outcome { rel: "skills".into(), action: Action::Unlinked, detail: String::new() }]).is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_checkout_s_hooks_with_the_base_lost_are_replaced_not_duplicated() {
        let (base, app, checkout, dst, state) = app_and_checkout("source-base-lost");
        run_targets_in(&state, &claude_code(&checkout), &[target(&dst, true)], false, true, false).unwrap();
        std::fs::remove_file(base_path_for(&state, &dst)).unwrap();
        run_targets_in(&state, &claude_code(&app), &[target(&dst, true)], false, true, false).unwrap();
        let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        let (ways, setup) = (portable(&app.join("bin/ways")), portable(&app.join("hooks/ways/check-setup.sh")));
        let mut want = vec![
            "echo user-start".to_string(),
            "echo user-stop".to_string(),
            format!("\"{setup}\""),
            format!("\"{ways}\" init"),
            format!("\"{ways}\" hook stop"),
        ];
        let mut got = every_command(&live);
        want.sort();
        got.sort();
        assert_eq!(got, want, "each hook once, by the app's path");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_guessed_root_claims_only_the_hooks_rendered_for_it() {
        // With no base, the checkout is guessed from its shipped hooks. A
        // hook of the user's that runs the checkout's ways with arguments
        // of its own, in an event agent-ways does not ship, is the user's.
        let (base, app, checkout, dst, state) = app_and_checkout("guessed-root");
        run_targets_in(&state, &claude_code(&checkout), &[target(&dst, true)], false, true, false).unwrap();
        std::fs::remove_file(base_path_for(&state, &dst)).unwrap();
        let mine = format!("\"{}\" corpus --my-own-flag", portable(&checkout.join("bin/ways")));
        let mut live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        live["hooks"]["Notification"] = serde_json::json!([{"hooks":[{"type":"command","command": mine}]}]);
        std::fs::write(dst.join("settings.json"), live.to_string()).unwrap();
        let plan = plan_with(&state, &claude_code(&app), &dst, false).unwrap();
        let s = plan.settings.as_ref().unwrap();
        assert!(s.hooks_removed.iter().all(|h| h.command != mine), "{s:?}");
        assert_eq!(s.hooks_replaced.len(), 2, "the checkout's hooks show as claimed: {s:?}");
        run_targets_in(&state, &claude_code(&app), &[target(&dst, true)], false, true, false).unwrap();
        let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        assert_eq!(hook_commands(&live, "Notification"), std::slice::from_ref(&mine), "{live}");
        assert!(
            every_command(&live).iter().all(|c| c == &mine || !c.contains(&portable(&checkout))),
            "the checkout's shipped hooks are replaced: {live}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_withdrawal_with_no_base_removes_a_guessed_root_s_hooks_only() {
        let (base, app, checkout, dst, state) = app_and_checkout("guessed-withdraw");
        run_targets_in(&state, &claude_code(&checkout), &[target(&dst, true)], false, true, false).unwrap();
        std::fs::remove_file(base_path_for(&state, &dst)).unwrap();
        let mine = format!("\"{}\" corpus --my-own-flag", portable(&checkout.join("bin/ways")));
        let mut live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        live["hooks"]["Notification"] = serde_json::json!([{"hooks":[{"type":"command","command": mine}]}]);
        std::fs::write(dst.join("settings.json"), live.to_string()).unwrap();
        run_targets_in(&state, &claude_code(&app), &[target(&dst, false)], false, true, false).unwrap();
        let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        let mut got = every_command(&live);
        got.sort();
        let mut want = vec!["echo user-start".to_string(), "echo user-stop".to_string(), mine];
        want.sort();
        assert_eq!(got, want, "{live}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_user_hook_running_another_binary_of_the_app_survives_repair() {
        let (base, app, _, dst, state) = app_and_checkout("user-app-hook");
        let mine = format!("\"{}\" notify --quiet", portable(&app.join("bin/attend")));
        let mut live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
        live["hooks"]["Notification"] = serde_json::json!([{"hooks":[{"type":"command","command": mine}]}]);
        std::fs::write(dst.join("settings.json"), live.to_string()).unwrap();
        // The first run records the app's root; the second, an update's
        // reprojection, reads it back.
        for run in 0..2 {
            run_targets_in(&state, &claude_code(&app), &[target(&dst, true)], false, true, false).unwrap();
            let live = crate::cmd::settings_merge::read_json_or_empty(&dst.join("settings.json")).unwrap();
            assert_eq!(hook_commands(&live, "Notification"), std::slice::from_ref(&mine), "run {run}: {live}");
        }
        let plan = plan_with(&state, &claude_code(&app), &dst, false).unwrap();
        assert!(plan.settings.as_ref().unwrap().unchanged, "{plan:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_gen1_link_to_a_binary_the_app_no_longer_has_is_still_ours() {
        let (base, src, dst, state) = gen1_host("gen1-dangling", true);
        make_symlink(&src.join("bin/ways-agent"), &dst.join("bin/ways-agent"), false).unwrap();
        // An app with no bin/ at all, reached through a link to it.
        let app = base.join("app-link");
        make_symlink(&src, &app, true).unwrap();
        std::fs::remove_file(src.join("bin/ways")).unwrap();
        std::fs::remove_dir(src.join("bin")).unwrap();
        run_targets_in(&state, &claude_code(&app), &[target(&dst, true)], false, true, false).unwrap();
        assert!(std::fs::symlink_metadata(dst.join("bin/ways-agent")).is_err(), "the dangling link into the app stays");
        assert!(std::fs::symlink_metadata(dst.join("bin/ways")).is_err(), "a link into a missing bin/ stays");
        assert!(std::fs::read_link(dst.join("bin/attend")).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn subset_of_source_is_still_refused() {
        // A real dir holding only a byte-identical copy of shipped files (a
        // pre-1.0 copy install) is refused too: symlink mode has no way to
        // tell app files from a user's edited copy, so it does not guess.
        let base = sandbox("refuse-subset");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        std::fs::create_dir_all(dst.join("skills/wrap")).unwrap();
        std::fs::write(dst.join("skills/wrap/SKILL.md"), "---\nx\n").unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        let err = run(s(&src), s(&dst), None, false, true, false).unwrap_err();
        assert!(err.to_string().contains("real paths"), "{err}");
        assert!(is_real_dir(&dst.join("skills")));
        assert_eq!(std::fs::read_to_string(dst.join("skills/wrap/SKILL.md")).unwrap(), "---\nx\n");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn force_moves_real_dir_aside_and_links() {
        let base = sandbox("force");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        std::fs::create_dir_all(dst.join("skills/mine")).unwrap();
        std::fs::write(dst.join("skills/mine/SKILL.md"), "mine\n").unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        run(s(&src), s(&dst), None, false, true, true).unwrap();

        // The root is now the projection.
        assert!(std::fs::symlink_metadata(dst.join("skills")).unwrap().file_type().is_symlink());
        assert!(same_path(&dst.join("skills"), &src.join("skills")));
        assert_eq!(std::fs::read_to_string(dst.join("skills/wrap/SKILL.md")).unwrap(), "---\nx\n");
        // The user's dir was renamed, not deleted, and not merged into the source.
        let backups = backups_of(&dst, "skills");
        assert_eq!(backups.len(), 1, "exactly one moved-aside sibling: {backups:?}");
        assert!(is_real_dir(&backups[0]));
        assert_eq!(std::fs::read_to_string(backups[0].join("mine/SKILL.md")).unwrap(), "mine\n");
        assert!(!src.join("skills/mine").exists(), "user content must not leak into the source");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn wrong_symlink_is_relinked_without_force() {
        let base = sandbox("wrong-link");
        let src = base.join("data");
        let dst = base.join("proj");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("marker"), "keep\n").unwrap();
        fake_source(&src);
        make_symlink(&elsewhere, &dst.join("skills"), true).unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        run(s(&src), s(&dst), None, false, true, false).unwrap();

        assert!(same_path(&dst.join("skills"), &src.join("skills")), "stale link must be repointed");
        // Only the link was removed; what it pointed at is intact.
        assert_eq!(std::fs::read_to_string(elsewhere.join("marker")).unwrap(), "keep\n");
        assert!(backups_of(&dst, "skills").is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn dry_run_reports_refusal_and_touches_nothing() {
        let base = sandbox("dry-refuse");
        let src = base.join("data");
        let dst = base.join("proj");
        std::fs::create_dir_all(&src).unwrap();
        fake_source(&src);
        std::fs::create_dir_all(dst.join("skills/mine")).unwrap();
        std::fs::write(dst.join("skills/mine/SKILL.md"), "mine\n").unwrap();

        let s = |p: &Path| Some(p.to_string_lossy().into_owned());
        // Dry run is a preview, so it succeeds and reports rather than bails.
        run(s(&src), s(&dst), None, true, true, false).unwrap();

        let cc = claude_code(&src);
        let skills = cc.roots.iter().find(|r| r.rel == "skills").unwrap();
        let o = reconcile_symlink(&src, &dst, skills, true, false).unwrap();
        assert_eq!(o.action, Action::Refused);
        assert!(o.detail.contains("--force"), "detail should point at the way forward: {}", o.detail);
        // Under --force the preview says it would replace.
        let o = reconcile_symlink(&src, &dst, skills, true, true).unwrap();
        assert_eq!(o.action, Action::Would);
        assert_eq!(o.detail, "replace");

        assert!(is_real_dir(&dst.join("skills")));
        assert_eq!(std::fs::read_to_string(dst.join("skills/mine/SKILL.md")).unwrap(), "mine\n");
        assert!(!dst.join("hooks/ways").exists());
        assert!(backups_of(&dst, "skills").is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── The target list ─────────────────────────────────────────

    /// A stub program in `bin` that prints `version` for any argument.
    fn stub(bin: &Path, name: &str, version: &str) {
        std::fs::create_dir_all(bin).unwrap();
        let p = bin.join(name);
        std::fs::write(&p, format!("#!/bin/sh\necho '{version}'\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    const WITHOUT_HOST: &[harness_api::Descriptor] = &[harness_api::REGISTRY[0], harness_api::Descriptor { host: None, ..harness_api::REGISTRY[1] }];
    const TEST_REGISTRY: &[harness_api::Descriptor] = harness_api::REGISTRY;

    /// A repair environment in `base`: home, user config and state in the
    /// sandbox, `PATH` the sandbox's `bin`, and no variable set.
    fn env_in(base: &Path, registry: &'static [harness_api::Descriptor]) -> Env<'static> {
        Env {
            state_root: base.join("state"),
            user_config: base.join("config/agent-ways/config.yaml"),
            registry,
            path: Some(base.join("bin").into_os_string()),
            user_home: base.join("home"),
            var: Box::new(|_| None),
        }
    }

    /// The names in `dir`, sorted; empty when it is absent.
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        v.sort();
        v
    }

    fn is_link(p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
    }

    #[test]
    fn the_default_list_holds_codex_only_under_a_descriptor_that_names_a_host() {
        let base = sandbox("defaults");
        stub(&base.join("bin"), "claude", "2.1.300 (Claude Code)");
        stub(&base.join("bin"), "codex", "codex-cli 0.178.0");
        let home = base.join("home");
        let claude = home.join(".claude").to_string_lossy().to_string();
        let codex = home.join(".codex").to_string_lossy().to_string();

        // A registry where Codex declares its home but names no host,
        // so it joins no list and no repair names it, whether or not its
        // program and its home are there.
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        assert_eq!(harness_api::REGISTRY[1].home.default, Some(".codex"));
        let d = default_list(&env_in(&base, WITHOUT_HOST));
        assert_eq!(d.list, vec![crate::config::Target::of(claude.clone(), harness_api::HarnessKind::ClaudeCode)]);
        assert!(d.guesses.is_empty());
        let lines = unlisted(&env_in(&base, WITHOUT_HOST), &[]);
        assert!(!lines.is_empty() && lines.iter().all(|l| !l.contains("codex")), "{lines:?}");

        let d = default_list(&env_in(&base, TEST_REGISTRY));
        assert_eq!(
            d.list,
            vec![
                crate::config::Target::of(claude.clone(), harness_api::HarnessKind::ClaudeCode),
                crate::config::Target::of(codex, harness_api::HarnessKind::Codex),
            ]
        );
        assert!(d.guesses.is_empty());

        // Neither program on PATH and no home: Claude Code's home stays,
        // as the single default directory did; Codex's does not join.
        let bare = sandbox("defaults-bare");
        let d = default_list(&env_in(&bare, TEST_REGISTRY));
        assert_eq!(d.list, vec![crate::config::Target::of(bare.join("home").join(".claude").to_string_lossy().to_string(), harness_api::HarnessKind::ClaudeCode)]);

        // A home a variable names is a guess, never added unasked.
        let mut env = env_in(&base, TEST_REGISTRY);
        env.var = Box::new(|v| (v == "CODEX_HOME").then(|| "/srv/codex-work".to_string()));
        let d = default_list(&env);
        assert_eq!(d.list.len(), 2);
        assert_eq!(d.guesses, vec![(harness_api::HarnessKind::Codex, PathBuf::from("/srv/codex-work"))]);
        assert_eq!(add_command(harness_api::HarnessKind::Codex, Path::new("/srv/codex-work")), "ways manage target add /srv/codex-work --harness codex --commit");
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&bare);
    }

    #[test]
    fn the_first_repair_bootstraps_and_leaves_a_target_of_another_harness_untouched() {
        let base = sandbox("bootstrap");
        let src = base.join("data");
        fake_source(&src);
        fake_settings(&src);
        let cc = claude_code(&src);
        stub(&base.join("bin"), "claude", "2.1.300 (Claude Code)");
        stub(&base.join("bin"), "codex", "codex-cli 0.178.0");
        let env = env_in(&base, TEST_REGISTRY);
        let claude = env.user_home.join(".claude");
        let codex = env.user_home.join(".codex");
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::write(codex.join("config.toml"), "# mine\nmodel = \"o5\"\n").unwrap();
        std::fs::create_dir_all(env.user_config.parent().unwrap()).unwrap();
        std::fs::write(&env.user_config, "# mine\nlanguage: es\n").unwrap();

        let ran = run_list_in(&env, &cc, false, true, false).unwrap();
        assert!(ran.bootstrapped, "no targets key: the bootstrap runs");
        assert_eq!(ran.unsupported, vec![codex.clone()], "Codex has no spec in this build");
        // A fresh home is created with its links.
        assert!(is_link(&claude.join("skills")), "Claude Code's home is activated");
        // The Codex home is as the user left it.
        assert_eq!(names(&codex), ["config.toml"]);
        assert_eq!(std::fs::read_to_string(codex.join("config.toml")).unwrap(), "# mine\nmodel = \"o5\"\n");
        // The list is written after the file's own keys, each target naming
        // its harness.
        let written = std::fs::read_to_string(&env.user_config).unwrap();
        assert!(written.starts_with("# mine\nlanguage: es\n"), "{written}");
        let list = crate::config::Config::targets_at(&env.user_config).unwrap().unwrap();
        assert_eq!(list.iter().map(|t| (t.dir(), t.harness_name().to_string())).collect::<Vec<_>>(), vec![
            (claude.clone(), "claude-code".to_string()),
            (codex.clone(), "codex".to_string()),
        ]);

        // The second repair reads the list it wrote: no bootstrap, the
        // file as it was, the Codex home still untouched.
        let ran = run_list_in(&env, &cc, false, true, false).unwrap();
        assert!(!ran.bootstrapped, "the bootstrap runs once");
        assert_eq!(ran.unsupported, vec![codex.clone()]);
        assert_eq!(std::fs::read_to_string(&env.user_config).unwrap(), written);
        assert_eq!(names(&codex), ["config.toml"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_configuration_from_before_the_card_reads_every_target_as_claude_code_and_is_not_rewritten() {
        let base = sandbox("pre-card");
        let src = base.join("data");
        fake_source(&src);
        fake_settings(&src);
        let cc = claude_code(&src);
        let env = env_in(&base, TEST_REGISTRY);
        let work = base.join("work/.claude-work");
        std::fs::create_dir_all(&work).unwrap();
        let text = format!("# mine\nlanguage: es\ntargets:\n  - path: {}\n    enabled: true\n", work.display());
        std::fs::create_dir_all(env.user_config.parent().unwrap()).unwrap();
        std::fs::write(&env.user_config, &text).unwrap();

        let list = crate::config::Config::targets_at(&env.user_config).unwrap().unwrap();
        assert!(list.iter().all(|t| t.harness.is_none() && t.is_claude_code()), "{list:?}");
        let ran = run_list_in(&env, &cc, false, true, false).unwrap();
        assert_eq!(ran, Ran::default(), "no bootstrap, nothing unsupported");
        assert!(is_link(&work.join("skills")), "the target converged as Claude Code's");
        assert_eq!(std::fs::read_to_string(&env.user_config).unwrap(), text, "the file is byte-identical");
        // A later repair names a home the host has and the list lacks, and
        // adds nothing; a home the host lacks is not named.
        assert!(unlisted(&env, &list).is_empty(), "no ~/.claude, no claude on PATH: nothing to name");
        std::fs::create_dir_all(env.user_home.join(".codex")).unwrap();
        let claude = env.user_home.join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        assert_eq!(
            unlisted(&env, &list),
            vec![
                format!("claude-code at {} is not a target; `ways manage target add {} --commit` activates it", claude.display(), claude.display()),
                format!("codex at {0} is not a target; `ways manage target add {0} --harness codex --commit` activates it", env.user_home.join(".codex").display()),
            ]
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_targets_key_that_does_not_parse_stops_the_repair_and_is_never_written() {
        let base = sandbox("unparseable");
        let src = base.join("data");
        fake_source(&src);
        fake_settings(&src);
        let cc = claude_code(&src);
        let env = env_in(&base, TEST_REGISTRY);
        let claude = env.user_home.join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::create_dir_all(env.user_config.parent().unwrap()).unwrap();
        for text in ["language: es\ntargets: not-a-list\n", "targets:\n  - path: /x\n    enabled: maybe\n", "targets: [\n"] {
            std::fs::write(&env.user_config, text).unwrap();
            let err = run_list_in(&env, &cc, false, true, false).unwrap_err().to_string();
            assert!(err.contains(&env.user_config.display().to_string()), "names the file: {err}");
            assert!(err.contains("nothing was converged or withdrawn"), "{err}");
            assert_eq!(std::fs::read_to_string(&env.user_config).unwrap(), text, "the file is byte-identical");
            assert!(names(&claude).is_empty(), "no target is touched");
            // The what-if stops the same way, and so do the withdrawal and
            // the writer every target verb goes through.
            assert!(run_list_in(&env, &cc, true, true, false).is_err());
            assert!(withdraw_all_in(&env, &cc, true).is_err());
            assert!(crate::config::Config::edit_targets_at(&env.user_config, |_| Some(Vec::new())).is_err());
            assert_eq!(std::fs::read_to_string(&env.user_config).unwrap(), text);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn withdrawing_every_target_leaves_none_active_and_the_list_as_written() {
        let base = sandbox("withdraw-all");
        let src = base.join("data");
        fake_source(&src);
        fake_settings(&src);
        let cc = claude_code(&src);
        let env = env_in(&base, TEST_REGISTRY);
        let (a, b, codex) = (base.join("a/.claude"), base.join("b/.claude"), env.user_home.join(".codex"));
        for d in [&a, &b, &codex] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(a.join("settings.json"), user_settings()).unwrap();
        let text = format!(
            "targets:\n  - path: {}\n    enabled: true\n  - path: {}\n    enabled: false\n    harness: claude-code\n  - path: {}\n    enabled: true\n    harness: codex\n",
            a.display(),
            b.display(),
            codex.display()
        );
        std::fs::create_dir_all(env.user_config.parent().unwrap()).unwrap();
        std::fs::write(&env.user_config, &text).unwrap();
        run_list_in(&env, &cc, false, true, false).unwrap();
        assert!(is_link(&a.join("skills")));
        // A disabled target that still holds a link of ours, as one disabled
        // by hand in the file does, is withdrawn too.
        run_targets_in(&env.state_root, &cc, &[target(&b, true)], false, true, false).unwrap();
        assert!(is_link(&b.join("skills")));

        let unsupported = withdraw_all_in(&env, &cc, true).unwrap();
        assert_eq!(unsupported, vec![codex.clone()]);
        for d in [&a, &b] {
            assert!(!is_link(&d.join("skills")), "{} withdrawn", d.display());
        }
        let live: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(a.join("settings.json")).unwrap()).unwrap();
        assert_eq!(hook_commands(&live, "SessionStart"), vec!["echo user-start".to_string()], "no hook of ours is left");
        assert!(names(&codex).is_empty(), "the Codex home is untouched");
        assert_eq!(std::fs::read_to_string(&env.user_config).unwrap(), text, "the list stays as written");
        let _ = std::fs::remove_dir_all(&base);
    }
}
