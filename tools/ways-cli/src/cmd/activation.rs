// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! External adapters return a versioned declaration. Only the shared
//! activation driver interprets and applies it.
//!
//! References:
//! - ADR-520 item 3

use crate::cmd::reconcile::Run;
use crate::config::{Config, Target};
use crate::paths;
use activation_core::{BaseStore, Context, HostProcesses, Mode, Plan, Runner, State, SystemRunner};
use anyhow::{anyhow, bail, Result};
use harness_api::{ActivationSpec, PROTOCOL_VERSION};
use std::path::{Path, PathBuf};

/// The installed host program of `t`'s harness.
pub fn binary(app: &Path, t: &Target) -> Option<PathBuf> {
    let host = t.harness_kind()?.registered().host?;
    Some(app.join("bin").join(format!("{host}{}", std::env::consts::EXE_SUFFIX)))
}

fn store(state: &Path, t: &Target) -> BaseStore {
    BaseStore::new(state.join("targets").join(ways_core::util::encode_project_key(&t.dir())))
}

pub fn available(app: &Path, state: &Path, t: &Target) -> bool {
    t.is_claude_code() || binary(app, t).is_some_and(|p| p.is_file() || store(state, t).dir().join("target.json").exists())
}

fn spec(app: &Path, t: &Target, runner: &dyn Runner) -> Result<ActivationSpec> {
    let host = binary(app, t).ok_or_else(|| anyhow!("no host for {}", t.harness_name()))?;
    let kind = t.harness_kind().unwrap();
    let var = kind.registered().home.var.ok_or_else(|| anyhow!("no home variable for {kind}"))?;
    let home = t.dir();
    let args = ["activation".into(), "spec".into(), "--protocol".into(), PROTOCOL_VERSION.to_string()];
    let env = [(var.to_owned(), home.display().to_string()), ("WAYS_ACTIVATION_APP".into(), app.display().to_string())];
    let out = runner.run(&host.to_string_lossy(), &args, &env).map_err(|e| anyhow!("{e}"))?;
    if !out.success {
        bail!("{} activation spec failed: {}", host.display(), out.stderr.trim());
    }
    let spec: ActivationSpec = serde_json::from_str(&out.stdout)?;
    if spec.protocol != PROTOCOL_VERSION || spec.harness != kind || Path::new(&spec.home) != home
        || Path::new(&spec.app) != app || Path::new(&spec.bin) != app.join("bin") {
        bail!("{} returned a mismatched activation spec for {kind} (expected protocol {PROTOCOL_VERSION})", host.display());
    }
    Ok(spec)
}

pub fn run(app: &Path, state: &Path, target: &Target, active: &[Target], how: Run) -> Result<Plan> {
    let runner = SystemRunner { timeout: std::time::Duration::from_secs(15) };
    let spec = spec(app, target, &runner)?;
    let base = store(state, target);
    let others: Vec<_> = active.iter().filter(|t| t.enabled && !t.matches_dir(&target.dir())).map(|t| store(state, t)).collect();
    let ctx = Context { base: &base, others: &others, processes: &HostProcesses, runner: &runner, force: how.force, asked: how.asked, support: None };
    let mode = if target.enabled { Mode::Converge } else { Mode::Withdraw };
    if how.dry_run {
        return Ok(activation_core::plan(&spec, mode, &ctx)?);
    }
    let result = activation_core::apply(&spec, mode, &ctx)?;
    if !result.failed.is_empty() {
        bail!("{}", result.failed.join("\n"));
    }
    if blocked(&result.plan) {
        let operation = if mode == Mode::Withdraw { "withdrawal" } else { "activation" };
        bail!("{operation} blocked for {}: {}", spec.home, report(&result.plan).join("\n"));
    }
    Ok(result.plan)
}

/// What a repair of every target would do in `t`.
pub fn preview(t: &Target) -> Result<Plan> {
    planned(t, Run::default())
}

fn planned(t: &Target, how: Run) -> Result<Plan> {
    run(&paths::data_root(), &paths::state_root(), t, &Config::listed_targets()?, Run { dry_run: true, ..how })
}

/// What `plan` does, a line per fact. Every command that activates or
/// withdraws prints it. Where an open harness blocks an install, it ends
/// with the one command that overrides that for this home alone, because
/// most of those commands take no `--force` and a forced repair reaches
/// every home. A blocked withdrawal has no such command: `add` would enable
/// the home.
pub fn report(plan: &Plan) -> Vec<String> {
    let mut lines = vec![format!("{} ({})", plan.home, plan.harness)];
    for s in &plan.steps {
        let label = if s.state == State::Blocked { "blocked: " } else { "" };
        lines.push(format!("  {label}{}: {}", s.subject, s.detail));
        lines.extend(s.notes.iter().map(|n| format!("  {n}")));
        lines.extend(s.review.iter().map(|n| format!("  {n}")));
    }
    if plan.steps.iter().any(|s| !s.review.is_empty()) {
        lines.push(format!("  Review in Ways with ways manage approvals --target {} --review", agent_tui::tree::quote(&plan.home)));
    }
    if plan.mode == Mode::Converge && plan.steps.iter().any(|s| s.forceable) {
        let name = plan.harness.registered().name;
        lines.push(format!("  To install while {name} is open, select this home in 4 Install and press F, or run"));
        lines.push(format!("    ways manage target add --force {} --harness {} --commit", agent_tui::tree::quote(&plan.home), plan.harness));
        lines.push(format!("  Open sessions may overwrite changes, and settings or approvals saved in {name} during the install can be lost."));
    }
    lines
}

pub fn blocked(plan: &Plan) -> bool {
    plan.steps.iter().any(|s| s.state == State::Blocked)
}

/// Print what `ways manage target add` would do in `t`, and say whether a
/// step is blocked.
pub fn print(t: &Target, force: bool, json: bool) -> Result<bool> {
    let plan = planned(t, Run { force, asked: true, ..Run::default() })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else {
        println!("{}", report(&plan).join("\n"));
    }
    Ok(blocked(&plan))
}

pub fn state(t: &Target) -> String {
    match preview(t) {
        Err(e) => format!("unreadable ({e})"),
        Ok(p) if p.steps.iter().any(|s| s.state == State::Blocked) => "blocked".into(),
        Ok(p) if p.changes() => if t.enabled { "pending" } else { "stale" }.into(),
        Ok(_) if !t.enabled => "withdrawn".into(),
        Ok(p) if p.steps.iter().any(|s| s.state == State::KeptForUser) => "partial".into(),
        Ok(_) => "active".into(),
    }
}
