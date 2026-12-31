// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways manage target`: the targets, the harness homes agent-ways is
//! active in. Each names its harness and the host which supplies its plan.
//!
//! Output is tables for people, one JSON document under `--json`, and a
//! debug rendering never.
//!
//! References:
//! - ADR-184: targets are the unit of activation.
//! - ADR-185: the output conventions.
//! - ADR-507: the command's place under `ways manage`.
//! - ADR-520 item 4: a target names its harness.

use crate::cmd::lifecycle::{self, Mark, Mode, Report};
use crate::cmd::activation;
use crate::cmd::reconcile::{self, Plan, Run};
use crate::config::{Config, Target};
use crate::paths;
use agent_fmt::{Align, Table};
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};

/// Exit code for a plan that would refuse or remove something the operator
/// owns (ADR-185 item 5): distinguishable from a failure.
pub const EXIT_BLOCKED: i32 = 3;

/// The converged state of one target, read from its directory.
pub fn state(t: &Target) -> String {
    if !t.is_claude_code() {
        if activation::available(&paths::data_root(), &paths::state_root(), t) {
            return activation::state(t);
        }
        return format!("unsupported (no activation for harness {} in this build)", t.harness_name());
    }
    let plan = match reconcile::plan_target(&t.dir()) {
        Ok(p) => p,
        Err(e) => return format!("unreadable ({e})"),
    };
    let linked = plan.roots.iter().filter(|r| r.state == "linked").count();
    let refused = plan.roots.iter().filter(|r| r.state == "refused").count();
    let total = plan.roots.len();
    if t.enabled {
        if refused > 0 {
            format!("refused ({refused} real paths)")
        } else if linked == total {
            "active".to_string()
        } else if linked == 0 {
            "pending".to_string()
        } else {
            format!("partial ({linked}/{total} linked)")
        }
    } else if linked > 0 {
        format!("stale ({linked} links remain)")
    } else {
        "withdrawn".to_string()
    }
}

pub fn list(json: bool) -> Result<()> {
    let cfg = Config::load(&crate::util::project_dir());
    let list = cfg.targets();
    if json {
        let rows: Vec<serde_json::Value> = list
            .iter()
            .map(|t| {
                serde_json::json!({
                    "path": t.path,
                    "dir": t.dir(),
                    "harness": t.harness_name(),
                    "enabled": t.enabled,
                    "observe": t.observes(),
                    "config": t.config_path(),
                    "config_present": t.config_path().is_file(),
                    "state": state(t),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "explicit": cfg.targets_explicit(),
                "targets": rows,
            }))?
        );
        return Ok(());
    }
    if list.is_empty() {
        println!("no targets: agent-ways is installed and inactive.");
        println!("  ways manage target plan <dir>   # what activating a harness home would do");
        println!("  ways manage target add <dir> --commit   # activate it (default dir: ~/.claude)");
        return Ok(());
    }
    let mut t = Table::new(&["Target", "Enabled", "Observe", "State", "Config"]);
    t.align(0, Align::Left);
    t.no_auto_fit();
    for target in &list {
        let cfg_path = target.config_path();
        t.add_owned(vec![
            target.path.clone(),
            target.enabled.to_string(),
            target.observes().to_string(),
            state(target),
            if cfg_path.is_file() { cfg_path.display().to_string() } else { "(user config)".to_string() },
        ]);
    }
    t.print();
    if !cfg.targets_explicit() {
        eprintln!("implicit: no `targets` key in {}; the default config dir is the one target", paths::user_config().display());
    }
    Ok(())
}

/// Resolve an operator-supplied directory for activation: it must exist and
/// be a directory. The stored form keeps `~` when the operator typed it and is
/// the canonical absolute path otherwise, so a relative path is never recorded.
fn resolve_dir(dir: &str) -> Result<(String, PathBuf)> {
    let expanded = Target::new(dir).dir();
    if !expanded.is_dir() {
        let examples = harness_api::REGISTRY.iter().filter_map(|d| d.home.default)
            .map(|home| format!("~/{home}")).collect::<Vec<_>>().join(" or ");
        bail!("{} is not a directory. A target is a harness home such as {examples}.", expanded.display());
    }
    let canonical = std::fs::canonicalize(&expanded).unwrap_or(expanded);
    let stored = if dir.starts_with('~') { dir.to_string() } else { canonical.to_string_lossy().to_string() };
    Ok((stored, canonical))
}

/// Match a recorded target to an operator-supplied directory, whether or not
/// the directory still exists: canonical paths when both resolve, the
/// expanded path otherwise. Disable and remove must work on a deleted dir.
fn find_target(list: &[Target], dir: &str) -> Option<usize> {
    let wanted = Target::new(dir).dir();
    list.iter().position(|t| t.matches_dir(&wanted) || t.path == dir)
}

/// One target's plan in the lifecycle report shape (ADR-511): a section of
/// projection roots, each marked by what activation does to it, gen1's
/// links into the app it removes or keeps among them, then the
/// settings.json merge, then what blocks it. `parse_plan` in the settings
/// screens reads this text back, so a change here changes it there too.
pub fn plan_sections(r: &mut Report, plan: &Plan) {
    r.section("Roots");
    let width = plan.roots.iter().chain(&plan.retired).map(|x| x.rel.chars().count()).max().unwrap_or(0).max(28);
    for root in &plan.roots {
        let mark = match root.state.as_str() {
            "linked" => Mark::Same,
            "link" => Mark::Add,
            "relink" => Mark::Up,
            "refused" => Mark::Warn,
            _ => Mark::Info,
        };
        r.item(mark, format!("{:<width$}  {:<8}{}", root.rel, root.state, root.detail));
    }
    for root in &plan.retired {
        let mark = if root.state == "kept" { Mark::Same } else { Mark::Remove };
        r.item(mark, format!("{:<width$}  {:<8}{}", root.rel, root.state, root.detail));
    }
    settings_section(r, "settings.json", &plan.settings);
    if plan.blocked {
        r.section("Blocked");
        r.item(Mark::Warn, "blocked: a real path sits at a projection root, or an entry of yours would be removed.");
        r.muted(4, "--force renames each real path to <name>.ways-backup-<seconds> and proceeds;");
        r.muted(4, "move a hook of yours listed under REMOVE or replace out of .claude/hooks/, .claude/bin/ and the app's hooks/ first.");
    }
}

/// The settings.json merge a plan computed, as a section named `heading`:
/// what of the operator's is kept, and each hook or permission entry the
/// merge adds, refreshes, replaces or removes. `ways manage repair`'s
/// what-if shows the same section for each target it converges.
pub fn settings_section(r: &mut Report, heading: &str, settings: &Option<reconcile::SettingsPlan>) {
    r.section(heading);
    match settings {
        None => {
            r.item(Mark::Info, "the source ships none; nothing merged");
        }
        Some(s) if s.unchanged => {
            r.item(Mark::Same, "already merged, nothing changes");
        }
        Some(s) => {
            r.item(Mark::Same, format!("kept      {} hook entr{} of yours", s.user_hooks_kept, if s.user_hooks_kept == 1 { "y" } else { "ies" }));
            for h in &s.hooks_added {
                r.item(Mark::Add, format!("add       {}: {}", h.event, h.command));
            }
            for h in &s.hooks_refreshed {
                r.item(Mark::Up, format!("refresh   {}: {}  (ours, from a prior version)", h.event, h.command));
            }
            for h in &s.hooks_replaced {
                r.item(Mark::Up, format!("replace   {}: {}  (reads as an agent-ways hook)", h.event, h.command));
            }
            for h in &s.hooks_removed {
                r.item(Mark::Remove, format!("REMOVE    {}: {}", h.event, h.command));
            }
            if !s.perms_added.is_empty() {
                r.item(Mark::Add, format!("allow     +{} entries", s.perms_added.len()));
            }
            if !s.deny_added.is_empty() {
                r.item(Mark::Add, format!("deny      +{} entries (secret paths, ADR-152)", s.deny_added.len()));
            }
            if let Some(t) = &s.theme {
                r.item(Mark::Up, format!("theme     {t}  (ways-theme, ADR-514)"));
            }
        }
    }
}

/// Print a plan under `title`, or the plan document under `--json`.
pub fn print_plan(title: String, plan: &Plan, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(plan)?);
        return Ok(());
    }
    let mut r = Report::new(title);
    plan_sections(&mut r, plan);
    r.print();
    Ok(())
}

pub fn plan(dir: &str, json: bool) -> Result<()> {
    let (stored, canonical) = resolve_dir(dir)?;
    let list = Config::listed_targets()?;
    let t = match find_target(&list, dir) {
        Some(i) => list[i].clone(),
        None => Target::of(stored, harness_for(&canonical, None)?),
    };
    if !t.is_claude_code() {
        return activation::print(&t, false, json).map(|_| ());
    }
    let plan = reconcile::plan_target(&canonical)?;
    // The title names the directory as given, as the `--commit` hint does;
    // the resolved path can differ (macOS resolves /var to /private/var).
    print_plan(format!("ways manage target plan: {dir}"), &plan, json)
}

/// The line that ends a target verb's what-if (ADR-511). Under `--json` the
/// plan document is the whole of stdout, so it goes to stderr.
fn whatif_footer(command: &str, json: bool) {
    let line = lifecycle::commit_hint(command);
    if json {
        eprintln!("{line}");
    } else {
        let mut r = Report::new("");
        r.footer(Mark::Info, line);
        r.print();
    }
}

/// The harness a target added at `dir` belongs to: `named` when given,
/// else the harness whose default home `dir` is, else Claude Code, as
/// every target was before targets named their harness.
///
/// References:
/// - ADR-520 item 4: a target names its harness.
fn harness_for(dir: &std::path::Path, named: Option<&str>) -> Result<harness_api::HarnessKind> {
    if let Some(n) = named {
        return n.parse().map_err(|e: harness_api::UnknownHarness| anyhow::anyhow!("{e}"));
    }
    let home = crate::util::home_dir();
    let by_home = harness_api::REGISTRY.iter().find(|d| d.home.default.is_some_and(|h| reconcile::same_path(&home.join(h), dir)));
    Ok(by_home.map(|d| d.harness).unwrap_or(crate::config::DEFAULT_HARNESS))
}

/// The refusal for adding `dir` as a `harness` target when the list
/// already holds it under another harness. Changing the harness in place
/// would leave what the old harness's activation wrote in the home, links
/// and hooks among them, with no verb able to withdraw it, because every
/// verb then reads the target as the new harness's.
///
/// References:
/// - ADR-520 item 4: a target names its harness.
fn harness_conflict(list: &[Target], dir: &str, harness: harness_api::HarnessKind) -> Option<String> {
    let t = &list[find_target(list, dir)?];
    (t.harness_name() != harness.as_str()).then(|| {
        let word = lifecycle::shell_word(dir);
        let flag = if harness == crate::config::DEFAULT_HARNESS { String::new() } else { format!(" --harness {harness}") };
        format!(
            "{} is already a {} target, and a target's harness does not change in place. \
             `ways manage target remove {word} --commit` withdraws it and drops it from the list; \
             `ways manage target add {word}{flag} --commit` then adds it as a {harness} target.",
            t.dir().display(),
            t.harness_name()
        )
    })
}

/// Refuse before anything is shown or written when the list holds `dir`
/// under another harness. The writers check again under the lock.
fn check_harness(dir: &str, harness: harness_api::HarnessKind) -> Result<()> {
    match harness_conflict(&Config::load(&crate::util::project_dir()).targets(), dir, harness) {
        Some(why) => bail!(why),
        None => Ok(()),
    }
}

/// `ways manage target add` for a harness this build cannot activate: the
/// target is recorded, so the release that ships its host activates it,
/// and nothing in the directory changes now.
///
/// References:
/// - ADR-520 card A2: a target whose harness has no spec in this build is
///   reported unsupported and left untouched.
fn add_unsupported(dir: &str, stored: String, harness: harness_api::HarnessKind, mode: Mode) -> Result<()> {
    let target = Target::of(stored, harness);
    if mode == Mode::WhatIf {
        let mut r = Report::new(format!("ways manage target add: what-if for {dir}"));
        r.section("Record").item(Mark::Act, format!("record {} as a {harness} target", target.dir().display()));
        r.item(Mark::Info, reconcile::unsupported_line(&target));
        r.print();
        whatif_footer(&format!("ways manage target add {} --harness {harness}", lifecycle::shell_word(dir)), false);
        return Ok(());
    }
    let implicit = Config::load(&crate::util::project_dir()).targets();
    let mut conflict = None;
    let (path, _) = Config::edit_user_targets(|current| {
        let mut list = current.unwrap_or(implicit);
        if let Some(why) = harness_conflict(&list, dir, harness) {
            conflict = Some(why);
            return None;
        }
        match find_target(&list, dir) {
            Some(i) => list[i].enabled = true,
            None => list.push(target.clone()),
        }
        Some(list)
    })?;
    if let Some(why) = conflict {
        bail!(why);
    }
    eprintln!("{}", reconcile::unsupported_line(&target));
    eprintln!("target recorded in {}", path.display());
    Ok(())
}

pub fn add(dir: &str, harness: Option<&str>, force: bool, mode: Mode, json: bool) -> Result<()> {
    let (stored, canonical) = resolve_dir(dir)?;
    let kind = harness_for(&canonical, harness)?;
    check_harness(dir, kind)?;
    let target = Target::of(stored.clone(), kind);
    let external = kind != reconcile::IN_PROCESS;
    if external && !activation::available(&paths::data_root(), &paths::state_root(), &target) {
        return add_unsupported(dir, stored, kind, mode);
    }
    let title = match mode {
        Mode::WhatIf => format!("ways manage target add: what-if for {dir}"),
        Mode::Commit => format!("ways manage target add: {dir}"),
    };
    let blocked = if external {
        activation::print(&target, force, json)?
    } else {
        let plan = reconcile::plan_target(&canonical)?;
        print_plan(title, &plan, json)?;
        plan.blocked
    };
    if mode == Mode::WhatIf {
        let force = if force { " --force" } else { "" };
        let flag = harness.map(|_| format!(" --harness {kind}")).unwrap_or_default();
        whatif_footer(&format!("ways manage target add {}{flag}{force}", lifecycle::shell_word(dir)), json);
        return Ok(());
    }
    if blocked && (external || !force) {
        std::process::exit(EXIT_BLOCKED);
    }
    let implicit = Config::load(&crate::util::project_dir()).targets();
    let mut chosen: Option<Target> = None;
    let mut conflict = None;
    let (path, _) = Config::edit_user_targets(|current| {
        // A file with no key starts from the implicit list, so the default
        // target is recorded alongside the new one.
        let mut list = current.unwrap_or(implicit);
        if let Some(why) = harness_conflict(&list, dir, kind) {
            conflict = Some(why);
            return None;
        }
        let t = match find_target(&list, dir) {
            Some(i) => {
                list[i].enabled = true;
                list[i].clone()
            }
            None => {
                let t = Target::of(stored.clone(), kind);
                list.push(t.clone());
                t
            }
        };
        chosen = Some(t);
        Some(list)
    })?;
    if let Some(why) = conflict {
        bail!(why);
    }
    let target = chosen.expect("set unless the harness conflicts");
    // Under --json the plan document is the whole of stdout; the apply logs
    // to stderr.
    let reconciled = reconcile::run_for_targets(&[target], Run { quiet: json, force, asked: true, ..Run::default() });
    say_starts(kind, &canonical);
    if let Err(e) = reconciled {
        eprintln!(
            "target recorded in {} but the reconcile failed; `ways manage repair --commit` retries it, \
             `ways manage target remove <dir> --commit` forgets it",
            path.display()
        );
        return Err(e);
    }
    eprintln!("target recorded in {}", path.display());
    Ok(())
}

/// Say on stderr, in one line, which values already let attend start turns
/// in the home `dir` of `harness`.
pub fn say_starts(harness: harness_api::HarnessKind, dir: &Path) {
    let set = ways_core::settings::starts_turns(harness, Some(dir), None, &[]);
    let set: Vec<String> = set.iter().map(|s| format!("{}: {} in {}", s.name, s.value, s.file.display())).collect();
    if !set.is_empty() {
        eprintln!("attend can start turns in {}, which are billed: {}; `ways settings unset <name>` takes a value out", dir.display(), set.join(", "));
    }
}

/// The recorded target `dir` names, read without a write.
fn recorded(dir: &str) -> Result<Target> {
    let list = Config::load(&crate::util::project_dir()).targets();
    match find_target(&list, dir) {
        Some(i) => Ok(list[i].clone()),
        None => bail!("{dir} is not a target; `ways manage target list` lists them, `ways manage target add <dir> --commit` adds one"),
    }
}

/// What enable, disable or remove would do, from a dry run of the
/// reconcile they run (ADR-511).
fn whatif(verb: &str, dir: &str, mut target: Target, enabled: bool, record: &str) -> Result<()> {
    let mut head = Report::new(format!("ways manage target {verb}: what-if"));
    head.section("Record").item(Mark::Act, record);
    target.enabled = enabled;
    if target.dir().is_dir() {
        head.section("Reconcile");
        head.print();
        use std::io::Write as _;
        let _ = std::io::stdout().flush();
        reconcile::run_for_targets(&[target], Run { dry_run: true, ..Run::default() })?;
    } else {
        head.print();
    }
    whatif_footer(&format!("ways manage target {verb} {}", lifecycle::shell_word(dir)), false);
    Ok(())
}

fn set_enabled(dir: &str, enabled: bool, mode: Mode) -> Result<()> {
    if mode == Mode::WhatIf {
        let target = recorded(dir)?;
        if enabled && !target.dir().is_dir() {
            bail!("{} does not exist; a target must be a directory to enable", target.dir().display());
        }
        let (verb, record) = if enabled {
            ("enable", format!("record {} as enabled and reconcile into it", target.dir().display()))
        } else {
            ("disable", format!("record {} as disabled and withdraw from it", target.dir().display()))
        };
        return whatif(verb, dir, target, enabled, &record);
    }
    let mut check = recorded(dir)?;
    check.enabled = enabled;
    if enabled && !check.dir().is_dir() {
        bail!("{} does not exist; a target must be a directory to enable", check.dir().display());
    }
    if !check.is_claude_code() && activation::available(&paths::data_root(), &paths::state_root(), &check) {
        let plan = activation::preview(&check)?;
        if activation::blocked(&plan) {
            bail!("{}", activation::report(&plan).join("\n"));
        }
    }
    let implicit = Config::load(&crate::util::project_dir()).targets();
    let mut chosen: Option<Target> = None;
    let mut missing = false;
    Config::edit_user_targets(|current| {
        let mut list = current.unwrap_or(implicit);
        let Some(i) = find_target(&list, dir) else {
            missing = true;
            return None;
        };
        list[i].enabled = enabled;
        chosen = Some(list[i].clone());
        Some(list)
    })?;
    if missing {
        bail!("{dir} is not a target; `ways manage target list` lists them, `ways manage target add <dir> --commit` adds one");
    }
    let target = chosen.expect("set when found");
    if enabled && !target.dir().is_dir() {
        bail!("{} does not exist; a target must be a directory to enable", target.dir().display());
    }
    let (kind, home) = (target.harness_kind(), target.dir());
    let reconciled = reconcile::run_for_targets(&[target], Run::default());
    if let Some(kind) = kind.filter(|_| enabled) {
        say_starts(kind, &home);
    }
    reconciled
}

pub fn enable(dir: &str, mode: Mode) -> Result<()> {
    set_enabled(dir, true, mode)
}

pub fn disable(dir: &str, mode: Mode) -> Result<()> {
    set_enabled(dir, false, mode)
}

pub fn remove(dir: &str, mode: Mode) -> Result<()> {
    if mode == Mode::WhatIf {
        let target = recorded(dir)?;
        let record = format!("withdraw from {} and drop it from the targets list", target.dir().display());
        return whatif("remove", dir, target, false, &record);
    }
    let implicit = Config::load(&crate::util::project_dir()).targets();
    let mut removed: Option<Target> = None;
    // Withdraw first, then forget: a removed target is a withdrawn one. The
    // record is dropped under the lock only after the withdrawal succeeded.
    let list = Config::edit_user_targets(|current| {
        let list = current.unwrap_or(implicit);
        removed = find_target(&list, dir).map(|i| list[i].clone());
        None
    })?
    .1;
    let Some(mut target) = removed else {
        bail!("{dir} is not a target");
    };
    let _ = list;
    target.enabled = false;
    if target.dir().is_dir() {
        reconcile::run_for_targets(&[target.clone()], Run::default())?;
    }
    let (path, _) = Config::edit_user_targets(|current| {
        let mut list = current.unwrap_or_default();
        list.retain(|t| t.path != target.path);
        Some(list)
    })?;
    eprintln!("target removed from {}", path.display());
    Ok(())
}
