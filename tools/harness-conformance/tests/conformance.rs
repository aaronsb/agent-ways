// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The conformance suite, run against every subject in a scratch home with
//! the stub harness program.
//!
//! The position checks (each user entry keeps its seeded index less the
//! entries of ours removed before it) wait for card B2, which replaces
//! today's filter-and-append merge; until then they are ignored, and the
//! relative-order checks run.
//!
//! References:
//! - ADR-520 item 9: the conformance suite.
//! - ADR-520 card A: the suite runs against test specs.

#![cfg(unix)]

use activation_core::{BaseStore, Blocker, Mode, State};
use harness_api::activation::{Format, ItemKind};
use harness_api::{Facility, Support, REGISTRY};
use harness_conformance::*;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn stub() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_conformance-stub"))
}

fn each(name: &str, check: impl Fn(&dyn Subject, &Env) -> Result<(), String>) {
    let mut failures = Vec::new();
    for s in subjects() {
        let env = world(name, &stub(), s.as_ref());
        if let Err(e) = check(s.as_ref(), &env) {
            failures.push(format!("{}: {e}", s.name()));
        }
        let _ = std::fs::remove_dir_all(&env.root);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn bytes(p: &Path) -> Option<Vec<u8>> {
    std::fs::read(p).ok()
}

#[test]
fn a_plan_applies_and_a_second_plan_has_no_step() {
    each("converge", |s, env| {
        let d = Driver::new(env);
        let spec = s.spec(env, Variant::Base);
        let first = d.plan(&spec, Mode::Converge)?;
        if !has_step(&first) {
            return Err("the first plan has no step".into());
        }
        if d.plan(&spec, Mode::Converge)? != first {
            return Err("two plans with no apply between them differ".into());
        }
        d.apply(&spec, Mode::Converge)?;
        let second = d.plan(&spec, Mode::Converge)?;
        if has_step(&second) {
            return Err(format!("a second plan has steps: {:?}", second.steps.iter().filter(|s| s.state.changes()).collect::<Vec<_>>()));
        }
        Ok(())
    });
}

fn through_variants(s: &dyn Subject, env: &Env, check: impl Fn(&dyn Subject, &Env, &[serde_json::Map<String, Value>]) -> Result<(), String>) -> Result<(), String> {
    let d = Driver::new(env);
    let seeded = seeded_tables(s, env);
    for (i, v) in [Variant::Base, Variant::Base, Variant::RefreshChanged, Variant::DropOne, Variant::AddOne].into_iter().enumerate() {
        d.apply(&s.spec(env, v), Mode::Converge)?;
        check(s, env, &seeded).map_err(|e| format!("after apply {} ({v:?}): {e}", i + 1))?;
    }
    Ok(())
}

#[test]
fn the_user_s_entries_keep_their_relative_order_through_every_apply() {
    each("order", |s, env| through_variants(s, env, check_relative_order));
}

#[test]
#[ignore = "card B2 replaces the filter-and-append merge and turns the position checks on"]
fn the_user_s_entries_keep_their_index_through_every_apply() {
    each("positions", |s, env| through_variants(s, env, check_positions));
}

#[test]
fn withdrawal_returns_the_seeded_view_and_leaves_other_files_alone() {
    each("withdraw", |s, env| {
        let d = Driver::new(env);
        let seeded = user_view_of(s, env);
        let untouched: Vec<_> = s.untouched(env).iter().map(|p| (p.clone(), bytes(p))).collect();
        d.apply(&s.spec(env, Variant::Base), Mode::Converge)?;
        d.apply(&s.spec(env, Variant::RefreshChanged), Mode::Converge)?;
        d.apply(&s.spec(env, Variant::RefreshChanged), Mode::Withdraw)?;
        let now = user_view_of(s, env);
        if now != seeded {
            return Err(format!("after withdrawal the user's view is {now:?}, not {seeded:?}"));
        }
        for (p, b) in untouched {
            if bytes(&p) != b {
                return Err(format!("{} changed", p.display()));
            }
        }
        if has_step(&d.plan(&s.spec(env, Variant::Base), Mode::Withdraw)?) {
            return Err("a second withdrawal has steps".into());
        }
        Ok(())
    });
}

#[test]
fn withdrawal_lists_each_user_entry_it_moves_as_awaiting_review() {
    each("review", |s, env| {
        if s.hook_tables(env).is_empty() {
            return Ok(());
        }
        let spec = s.spec(env, Variant::Base);
        let plan = Driver::new(env).plan(&spec, Mode::Withdraw)?;
        let review: Vec<&String> = plan.steps.iter().flat_map(|st| st.review.iter()).collect();
        if let Some(st) = plan.steps.iter().find(|st| !st.review.is_empty() && st.state != State::AwaitingReview) {
            return Err(format!("review lines sit on a {:?} step, not one awaiting review: {st:?}", st.state));
        }
        // The seed holds a user entry after each entry of ours, and removing
        // ours moves it up one.
        let moved = seeded_tables(s, env)
            .iter()
            .flat_map(|t| user_entries(s, t))
            .filter(|(event, _, i)| {
                let entries = seeded_tables(s, env).into_iter().find_map(|t| t.get(event).cloned()).unwrap_or_default();
                entries.as_array().into_iter().flatten().take(*i).any(|e| !s.is_user(e))
            })
            .count();
        if moved == 0 || review.len() != moved || !review.iter().all(|r| r.contains("moves from")) {
            return Err(format!("{moved} user entries move, and the plan lists {review:?}"));
        }
        Ok(())
    });
}

#[test]
fn a_protected_value_is_never_written_and_survives_the_harness_writing_it() {
    each("protect", |s, env| {
        for (p, f, ptr) in s.protected(env) {
            let seeded = activation_core::pointer::get(&view(&p, f, &[]), &ptr).cloned();
            let d = Driver::new(env);
            let spec = s.spec(env, Variant::Base);
            d.plan(&spec, Mode::Converge)?;
            // The harness writes an approval between the plan and the apply.
            let mut text = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
            text.push_str("\n[hooks.state.\"between:Stop:0:0\"]\ntrusted_hash = \"between\"\n");
            std::fs::write(&p, text).map_err(|e| e.to_string())?;
            d.apply(&spec, Mode::Converge)?;
            let after = view(&p, f, &[]);
            let state = activation_core::pointer::get(&after, &ptr).cloned().unwrap_or(Value::Null);
            for want in ["between:Stop:0:0", "/user/hooks.json:Stop:0:0"] {
                if state.get(want).is_none() {
                    return Err(format!("{want} is gone from {ptr} after the apply: {state}"));
                }
            }
            d.apply(&spec, Mode::Withdraw)?;
            let after = activation_core::pointer::get(&view(&p, f, &[]), &ptr).cloned().unwrap_or(Value::Null);
            if after.get("between:Stop:0:0").is_none() || seeded.as_ref().and_then(|v| v.get("/user/hooks.json:Stop:0:0")) != after.get("/user/hooks.json:Stop:0:0") {
                return Err(format!("withdrawal changed {ptr}: {after}"));
            }
        }
        Ok(())
    });
}

#[test]
fn a_link_two_targets_share_goes_with_the_last_of_them() {
    each("shared", |s, env| {
        let link = env.shared_link();
        let spec = s.spec(env, Variant::Base);
        let first = Driver::new(env);
        let other_store = BaseStore::new(env.root.join("state/other"));
        let second = Driver { store: other_store.clone(), others: vec![first.store.clone()], ..Driver::new(env) };
        first.apply(&spec, Mode::Converge)?;
        second.apply(&spec, Mode::Converge)?;
        let first_leaving = Driver { others: vec![other_store.clone()], ..Driver::new(env) };
        first_leaving.apply(&spec, Mode::Withdraw)?;
        if std::fs::read_link(&link).is_err() {
            return Err("the link went while another active target records it".into());
        }
        let last = Driver { store: other_store.clone(), ..Driver::new(env) };
        last.apply(&spec, Mode::Withdraw)?;
        if std::fs::symlink_metadata(&link).is_ok() {
            return Err("the link stayed after the last target withdrew".into());
        }
        // A run that withdraws every target leaves none active, so the link
        // goes even though the other target recorded it.
        first.apply(&spec, Mode::Converge)?;
        second.apply(&spec, Mode::Converge)?;
        Driver::new(env).apply(&spec, Mode::Withdraw)?;
        if std::fs::symlink_metadata(&link).is_ok() {
            return Err("a run that withdraws every target left the shared link".into());
        }
        Ok(())
    });
}

/// Kill and reap a child on every path out of a check.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_running_harness_blocks_the_steps_that_write_what_it_writes() {
    each("running", |s, env| {
        if !s.writes_while_running() {
            return Ok(());
        }
        let spec = s.spec(env, Variant::Base);
        let serve = Running(Command::new(&env.stub).arg("serve").spawn().map_err(|e| e.to_string())?);
        let pid = serve.0.id();
        // Give the process a moment to be listed with its command line.
        std::thread::sleep(std::time::Duration::from_millis(100));
        let d = Driver::new(env);
        let plan = d.plan(&spec, Mode::Converge)?;
        let blocked: Vec<_> = plan.steps.iter().filter(|st| st.state == State::Blocked).collect();
        if blocked.is_empty() || !blocked.iter().all(|st| matches!(&st.blocked_by, Some(Blocker::Process { pid: p, .. }) if *p == pid)) {
            return Err(format!("with the stub running as pid {pid}, the plan blocks {:?}", plan.steps));
        }
        let before = env.writing_calls();
        d.apply(&spec, Mode::Converge)?;
        if env.writing_calls() != before {
            return Err(format!("a blocked apply ran {:?}", env.writing_calls()));
        }
        let forced = Driver { force: true, ..Driver::new(env) };
        let applied = forced.apply(&spec, Mode::Converge)?;
        if applied.steps.iter().any(|st| st.state == State::Blocked) || env.writing_calls() == before {
            return Err(format!("--force did not apply: {:?}", applied.steps));
        }
        if !applied.steps.iter().any(|st| st.notes.iter().any(|n| n.contains("--force") && n.contains(&pid.to_string()))) {
            return Err("the forced plan does not name the running process".into());
        }
        Ok(())
    });
}

/// The child half of the ancestor check: run by the stub harness, so the
/// stub is an ancestor of this run.
#[test]
#[ignore = "run only as the child of a stub harness process"]
fn ancestor_child() {
    let (Some(root), Some(subject), Some(stub)) = (std::env::var_os("HC_CHILD_ROOT"), std::env::var("HC_CHILD_SUBJECT").ok(), std::env::var_os("HC_CHILD_STUB")) else {
        return;
    };
    let env = Env::at(Path::new(&root), Path::new(&stub));
    let s = subjects().into_iter().find(|s| s.name() == subject).expect("the subject");
    let plan = Driver::new(&env).plan(&s.spec(&env, Variant::Base), Mode::Converge).expect("a plan");
    assert!(plan.steps.iter().all(|st| st.state != State::Blocked), "blocked by an ancestor: {:?}", plan.steps);
    assert!(plan.steps.iter().any(|st| st.notes.iter().any(|n| n.contains("started this run"))), "no note names the open session: {:?}", plan.steps);
}

#[test]
fn a_harness_process_that_started_the_run_does_not_block_it() {
    each("ancestor", |s, env| {
        if !s.writes_while_running() {
            return Ok(());
        }
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let out = Command::new(&env.stub)
            .args(["spawn", &me.to_string_lossy(), "--exact", "ancestor_child", "--ignored", "--nocapture"])
            .env("HC_CHILD_ROOT", &env.root)
            .env("HC_CHILD_SUBJECT", s.name())
            .env("HC_CHILD_STUB", &env.stub)
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&out.stdout);
        if !out.status.success() || !text.contains("1 passed") {
            return Err(format!("the run under the stub failed:\n{text}\n{}", String::from_utf8_lossy(&out.stderr)));
        }
        Ok(())
    });
}

#[test]
fn the_spec_a_host_prints_under_protocol_1_is_the_spec_built_in_process() {
    each("protocol", |s, env| {
        let out = Command::new(&env.stub)
            .args(["activation", "spec", "--protocol", "1", "--subject", s.name(), "--root", &env.root.to_string_lossy()])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        let printed: harness_api::ActivationSpec = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
        if printed != s.spec(env, Variant::Base) {
            return Err("the printed spec differs from the one built in process".into());
        }
        let other = Command::new(&env.stub).args(["activation", "spec", "--protocol", "2", "--subject", s.name(), "--root", "/x"]).output().map_err(|e| e.to_string())?;
        if other.status.success() {
            return Err("a host answered a protocol it does not speak".into());
        }
        Ok(())
    });
}

#[test]
fn detection_reports_a_harness_whose_program_or_home_is_present() {
    let root = std::env::temp_dir().join(format!("hc-detect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let runner = activation_core::SystemRunner::default();
    for d in REGISTRY {
        let bin = root.join(d.harness.as_str()).join("bin");
        let user = root.join(d.harness.as_str()).join("user");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        let home_var = root.join(d.harness.as_str()).join("home");
        let var = |name: &str| (Some(name) == d.home.var).then(|| home_var.display().to_string());
        let path = std::env::join_paths([&bin]).unwrap();

        let none = activation_core::detect::detect(d, Some(&path), &user, &var, &[], &runner);
        assert!(!none.found(), "{}: found with neither program nor home: {none:?}", d.name);

        link_program(&stub(), &bin.join(d.program));
        if let Some(h) = d.home_dir(&user, var) {
            std::fs::create_dir_all(h).unwrap();
        }
        let found = activation_core::detect::detect(d, Some(&path), &user, &var, std::slice::from_ref(&home_var), &runner);
        assert!(found.found(), "{}: not found: {found:?}", d.name);
        assert_eq!(found.program, Some(bin.join(d.program)), "{}", d.name);
        assert!(found.version.as_deref().is_some_and(|v| v.contains("9.9.9")), "{}: {found:?}", d.name);
        assert_eq!(found.home_exists, d.home.var.is_some() || d.home.default.is_some(), "{}: {found:?}", d.name);
        assert_eq!(found.target, d.home.var.is_some(), "{}: the target records its home: {found:?}", d.name);
    }
    let _ = std::fs::remove_dir_all(&root);
}

fn statusline_unsupported(f: Facility) -> Support {
    if f == Facility::Statusline {
        Support::Unsupported("no status line command")
    } else {
        Support::Unknown
    }
}

/// The check over every registry row, and over a row that declares a
/// facility unsupported, so the check is seen to bite. Returns how many
/// facilities it checked.
fn unsupported_items_plan_so(row: &harness_api::Descriptor) -> usize {
    let s = JsonSettings;
    let env = world("caps", &stub(), &s);
    let support = |f: Facility| row.support(f);
    let mut checked = 0;
    for f in Facility::ALL {
        let Support::Unsupported(reason) = row.support(f) else { continue };
        let err = row.require(f).expect_err("an unsupported facility");
        assert_eq!((err.harness, err.facility, err.reason.as_str()), (row.harness, f, reason));
        let mut spec = s.spec(&env, Variant::Base);
        for item in &mut spec.items {
            if matches!(item.kind, ItemKind::HookEntries(_)) {
                item.needs = Some(f);
            }
        }
        let runner = activation_core::SystemRunner::default();
        let store = env.store();
        let ctx = activation_core::Context { base: &store, others: &[], processes: &activation_core::HostProcesses, runner: &runner, force: false, asked: false, support: Some(&support) };
        let plan = activation_core::plan(&spec, Mode::Converge, &ctx).expect("a plan");
        let step = plan.steps.iter().find(|st| st.kind == "hook-entries").expect("the hook step");
        assert_eq!(step.state, State::Unsupported, "{f}");
        assert!(step.detail.contains(reason), "{}", step.detail);
        checked += 1;
    }
    let _ = std::fs::remove_dir_all(&env.root);
    checked
}

#[test]
fn a_facility_declared_unsupported_answers_unsupported_and_its_items_plan_so() {
    for d in REGISTRY {
        unsupported_items_plan_so(d);
    }
    let declared = harness_api::Descriptor { facilities: statusline_unsupported, ..*harness_api::HarnessKind::Codex.registered() };
    assert_eq!(unsupported_items_plan_so(&declared), 1);
}

/// With no base on disk, withdrawal removes only exact matches of the
/// shipped hooks for the guessed roots, and a scalar holding the value only
/// ever ours.
#[test]
fn withdrawal_with_no_base_removes_only_exact_matches() {
    let s = JsonSettings;
    let env = world("nobase", &stub(), &s);
    let checkout = env.root.join("checkout");
    let entry = |cmd: String| serde_json::json!({"matcher": "", "hooks": [{"type": "command", "command": cmd}]});
    let prefs = serde_json::json!({
        "hooks": {"Stop": [
            entry(format!("\"{}/bin/host\" stop", env.app.display())),
            entry(format!("\"{}/bin/host\" stop", checkout.display())),
            entry(format!("\"{}/bin/host\" stop --mine", env.app.display())),
            entry("/usr/bin/user-a".into())
        ]},
        "theme": "agent-theme"
    });
    std::fs::write(env.prefs(), prefs.to_string()).unwrap();
    Driver::new(&env).apply(&s.spec(&env, Variant::Base), Mode::Withdraw).unwrap();
    let after = view(&env.prefs(), Format::Json, &[]);
    assert_eq!(
        after,
        serde_json::json!({"hooks": {"Stop": [entry(format!("\"{}/bin/host\" stop --mine", env.app.display())), entry("/usr/bin/user-a".into())]}}),
        "the shipped entry for the app and the guessed checkout go; a user's entry the predicate claims and the user's own stay; the theme only ours goes"
    );
    let _ = std::fs::remove_dir_all(&env.root);
}
