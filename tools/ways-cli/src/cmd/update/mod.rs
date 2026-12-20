// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways manage update` — update the agent-ways install from the binary itself.
//!
//! The 1.0 lifecycle separates the *app source* (`$XDG_DATA/agent-ways`, a git
//! checkout) from its *projection* (`~/.claude`, symlinks + a merged
//! `settings.json`) — ADR-142. Updating means refreshing the source, its
//! binaries, and reprojecting. This wraps the mainline flow behind one
//! command, with the same guard/gate the other lifecycle verbs use.
//!
//! Without `--commit` it changes nothing but a fetch and prints what the
//! update would do: versions, release notes, the source delta, local changes,
//! the actions on this machine and any dev links (ADR-511, `whatif`).
//!
//! Two properties the naive `make update` lacks:
//!
//! - **Prefer pre-built binaries.** `make update` force-*builds* via cargo/cmake,
//!   which fails for anyone without a toolchain. This mirrors the *install* flow
//!   instead: download-first, build-fallback. Update manages the **whole suite**
//!   uniformly — `ways` (downgrade-guarded), way-embed (its own cache path), and
//!   the rest (`ways-audit`, `attend`, `attend-chat`) through one
//!   `refresh_component` path via their download-first `make` targets. No tool has
//!   a separate lifecycle, and none is optional to keep current; only the build
//!   fallback needs cargo (`attend-chat` falls back to a build until its first
//!   release is cut).
//! - **Rename-then-revert, never leave a broken install.** Each component's
//!   binary is *renamed* aside (not removed) to defeat the "already installed"
//!   early-return; if re-acquiring it fails, the old binary is moved back. A
//!   failed update restores the prior state rather than stranding a binary-less
//!   setup. (Self-replacement is safe on Unix: the running process keeps its own
//!   inode, so replacing `bin/ways` under it is fine and the new binary lands for
//!   the next invocation. On Windows a running `.exe` can't be replaced; there the
//!   command fails early and safe — it shells `bash`/`make`, absent on a bare
//!   Windows install — rather than corrupting anything.)

mod delta;
mod notes;
pub mod release_notes;
mod whatif;

use super::lifecycle::{self, Mode, Steps};
use crate::paths;
use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

pub fn run(mode: Mode, git_ref: Option<String>, verbose: bool, json: bool) -> Result<()> {
    let app = paths::data_root();

    // Guard: the app source must be an agent-ways git checkout.
    if !is_app_checkout(&app) {
        bail!(
            "no agent-ways app source at {} (expected a git checkout with the agent-ways \
             Makefile). Re-run the installer to (re)stage it.",
            app.display()
        );
    }
    lifecycle::set_verbose(verbose);

    if mode == Mode::WhatIf {
        let channel = match git_ref {
            Some(r) => whatif::Channel::Ref(r),
            None => whatif::Channel::Release { upstream: whatif::upstream(&app) },
        };
        if json {
            // The check for a program to read: no release notes, so no
            // request to GitHub.
            let doc = whatif::json(&whatif::gather(&app, channel, verbose, None));
            println!("{}", serde_json::to_string_pretty(&doc)?);
            return Ok(());
        }
        whatif::render(&whatif::gather(&app, channel, verbose, Some(&notes::fetch))).print();
        return Ok(());
    }

    let has_toolchain = tool_present("cargo");

    // `--ref` is a different lifecycle from "pull the latest release": it pins
    // the app checkout to an arbitrary branch/tag/sha and builds the whole suite
    // from source. An unpublished ref has no pre-built binary to download, and
    // the ADR-150 downgrade guard is intentionally bypassed — you are pinning a
    // ref, not chasing newest. Handled entirely by run_ref_upgrade.
    if let Some(git_ref) = git_ref {
        return run_ref_upgrade(&app, &git_ref, has_toolchain);
    }

    let ways_bin = app.join("bin").join(exe("ways"));

    // 1. Pull. Capture HEAD before/after so we can tell what the pull actually
    //    touched. Content lands far more often than a release is cut, so the common
    //    update is docs/ways-only (e.g. a change to core.md). Refreshing the suite for
    //    that is pure churn: every binary it fetches or builds comes from the same
    //    code as the one installed. Gate each build group on whether its own source
    //    moved in this pull, and
    //    each suite binary also on whether it is older than its Cargo.toml.
    let head_before = git_head(&app);
    Steps::stage("Pull");
    Steps::info(format!("app {}", app.display()));
    pull(&app)?;
    let head_after = git_head(&app);
    match (head_before.as_deref(), head_after.as_deref()) {
        (Some(a), Some(b)) if a == b => Steps::ok("already up to date"),
        (Some(a), Some(b)) => {
            let n = count(&app, a, b);
            Steps::ok(format!("fast-forwarded {} → {} ({n} commit{})", short(a), short(b), if n == "1" { "" } else { "s" }))
        }
        _ => Steps::ok("pulled"),
    }

    let (committed_cargo, committed_embed) = match (head_before.as_deref(), head_after.as_deref()) {
        // Both HEADs resolved — classify the diff. If git can't produce it, refresh
        // to be safe (Some→unwrap_or). If either HEAD is unreadable (odd/detached
        // state), also refresh to be safe.
        (Some(a), Some(b)) => changed_build_groups(&app, a, b).unwrap_or((true, true)),
        _ => (true, true),
    };
    // The diff above sees committed history only; also fold in any uncommitted
    // binary-source edits so a dirty working tree isn't compiled out by a
    // content-only pull. (The "installed binary matches source" guarantee this gate
    // relies on is really "matches HEAD, assuming the prior build was clean.")
    let (wt_cargo, wt_embed) = working_tree_build_groups(&app);
    let cargo_changed = committed_cargo || wt_cargo;
    // way-embed's source can also move past the installed binary before its
    // release exists; once the release ships, no later pull need touch
    // tools/way-embed, so the version is checked as well (#772).
    let way_embed_changed = committed_embed
        || wt_embed
        || crate::paths::way_embed_in(&crate::paths::corpus_dir()).is_some_and(|bin| way_embed_stale(&app, &bin));

    // The diff misses a binary the source moved past before this pull, as when an
    // earlier update ran before the release assets existed (#772). A suite binary
    // older than its Cargo.toml at HEAD is refreshed whether or not the pull
    // touched it.
    let stale = if cargo_changed { Vec::new() } else { stale_suite_binaries(&app) };

    let before = binary_versions(&app);
    Steps::stage("Binaries");

    // Content-only update: nothing that feeds a binary changed and no binary is
    // older than its source. Skip the whole
    // download/build/relink dance and just reproject the pulled content (core.md,
    // ways, skills, hooks). This is the fast path the churn report was about — a
    // metadata pull must not trigger a cargo + cmake rebuild of the suite. The one
    // build it allows is relink's for a suite binary the install lacks, when the
    // pre-built download fails and cargo is present; it stops once the binary exists.
    if !cargo_changed && !way_embed_changed && stale.is_empty() {
        Steps::ok("no binary source changed: the binaries stay");
        // relink is idempotent and cheap when the suite is complete. It runs on every
        // update, not just rebuilds: it installs a suite binary the install lacks and
        // self-heals a missing or broken PATH symlink.
        relink(&app);
        reproject(&app, &ways_bin)?;
        print_complete(&version_changes(&before, &binary_versions(&app)));
        judge_setup();
        retired_settings(&ways_bin);
        return Ok(());
    }

    // 2. Core — ways. Download-first, rename-revert safe, with the ADR-150
    //    downgrade guard: a pre-built built from older binary source than the
    //    pulled checkout is refused (built from source instead, or the previous
    //    binary kept) so the updater can never move backward. A failed refresh
    //    reverts and CONTINUES (we still reproject the pulled source) rather than
    //    aborting mid-update. Skipped when the cargo suite's source didn't move; a
    //    stale ways is refreshed in step 4. Each refreshed binary's line says
    //    whether its version moved, read from the binary before and after.
    let ways_refreshed = if cargo_changed {
        Steps::act("ways: pre-built first, downgrade-guarded");
        match refresh_ways(&app, has_toolchain) {
            Ok(()) => {
                Steps::ok(refreshed_line(&app, "ways", &before));
                true
            }
            Err(e) => {
                Steps::warn(format!("ways NOT refreshed ({e}); the previous binary stays"));
                false
            }
        }
    } else {
        true // ways source unchanged
    };

    // 3. Matcher — way-embed. Use its own force-refresh target: `rebuild-binary`
    //    owns way-embed's cache install path and is download-first, so the generic
    //    rename dance (which targets app/bin) doesn't apply here. Optional —
    //    semantic matching degrades to regex without it.
    if way_embed_changed {
        Steps::act("way-embed: pre-built first");
        match run_step(Command::new("make").args(["-C", "tools/way-embed", "rebuild-binary"]).current_dir(&app), "way-embed refresh") {
            Ok(()) => Steps::ok(refreshed_line(&app, "way-embed", &before)),
            Err(e) => Steps::warn(format!("way-embed not refreshed ({e}); semantic matching degrades to regex until the next update")),
        }
    }

    // 4. The rest of the suite — ways-audit, ways-mcp, ways-agent and the
    //    attend pair — through the same download-first `refresh_component` path,
    //    so the whole collection updates uniformly. A failed refresh reverts and
    //    keeps the current version.
    if cargo_changed {
        for comp in suite_bins(&app).iter().filter(|n| *n != "ways") {
            Steps::act(format!("{comp}: pre-built first"));
            match refresh_component(&app, comp, &[comp.as_str()], &app) {
                Ok(()) => Steps::ok(refreshed_line(&app, comp, &before)),
                Err(e) => Steps::warn(format!("{comp} not refreshed ({e}); it keeps its current version")),
            }
        }
    }
    for s in &stale {
        Steps::act(format!("{} is {}, its source is {}: refreshing it", s.name, s.installed, s.source));
        match refresh_stale(&app, s, has_toolchain) {
            Ok(()) => Steps::ok(refreshed_line(&app, &s.name, &before)),
            Err(e) => Steps::warn(e.to_string()),
        }
    }

    // Ensure every suite binary is installed and linked onto PATH. Refreshing only
    // updates `bin/`; a binary NEWLY ADDED to the suite has no `$XDG_BIN` symlink
    // from the original `make install`. `make relink` installs any suite binary
    // missing from `bin/`, then links what exists. The pulled Makefile owns the
    // suite list, so an updater older than a component still installs it here.
    relink(&app);

    // 5. Regenerate the corpus + reproject with whatever ways binary is now in place.
    //    Always runs, so a failed binary refresh doesn't leave the pulled source
    //    un-projected.
    reproject(&app, &ways_bin)?;

    if ways_refreshed {
        print_complete(&version_changes(&before, &binary_versions(&app)));
    } else {
        Steps::stage("Done");
        Steps::warn("The source is updated and reprojected, but the ways binary refresh failed (no pre-built");
        Steps::info("available and no build toolchain?). The install still runs the previous binary: retry");
        Steps::info("`ways manage update --commit`, or `make update-binaries` with a toolchain, then restart Claude Code.");
    }
    judge_setup();
    retired_settings(&ways_bin);
    Ok(())
}

/// Step 1: `scripts/update.sh`, the autostash-safe pull. Its output is kept
/// unless it warns (a stash that did not restore cleanly) or fails.
fn pull(app: &Path) -> Result<()> {
    let (ok, out) = lifecycle::run_quiet(Command::new("bash").arg("scripts/update.sh").current_dir(app)).context("running scripts/update.sh")?;
    if !ok {
        Steps::fail("the pull stopped; nothing after it ran");
        bail!("the pull failed — see the output above");
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if text.contains('⚠') {
        Steps::warn("local changes conflicted with upstream; they are safe in the stash:");
        Steps::output(&out);
    } else if text.contains("could not stash") {
        Steps::warn("the local changes could not be stashed; the pull ran over them");
    } else if text.contains("Local changes present") {
        Steps::ok("local changes stashed and restored");
    }
    Ok(())
}

/// `make relink`: install any suite binary still missing, link the suite onto
/// PATH. A failure is reported, never fatal.
fn relink(app: &Path) {
    match run_step(Command::new("make").arg("relink").current_dir(app), "relink") {
        Ok(()) => Steps::ok(format!("suite linked onto PATH in {}", lifecycle::xdg_bin().display())),
        Err(e) => Steps::warn(format!("could not relink binaries ({e}); run `make link` in {} to fix PATH links", app.display())),
    }
}

fn short(sha: &str) -> String {
    sha.chars().take(8).collect()
}

/// Commits in `a..b`, or `?`.
fn count(app: &Path, a: &str, b: &str) -> String {
    Command::new("git")
        .args(["rev-list", "--count", &format!("{a}..{b}")])
        .current_dir(app)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "?".into())
}

/// The relevance judge's check and offer, after an update that succeeded. Its
/// failure is reported and never fails the update.
fn judge_setup() {
    Steps::stage("Judge");
    if let Err(e) = super::judge::setup() {
        Steps::warn(format!("judge setup: {e:#}"));
    }
}

/// The files that still hold a retired settings section, each with the
/// command that moves it (ADR-512 item 2), as the newly installed binary
/// knows them: `ways_bin retired-settings`, a fixed name (ADR-507 §2), so a
/// section a later release retires is reported by the update that installs
/// it. A binary without the name prints nothing here. The update rewrites
/// none of the files.
fn retired_settings(ways_bin: &Path) {
    let Ok(out) = super::proc::retry_if_busy(|| Command::new(ways_bin).arg("retired-settings").output()) else { return };
    let text = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if !out.status.success() || lines.is_empty() {
        return;
    }
    Steps::stage("Retired settings");
    for l in lines {
        Steps::warn(l);
    }
    Steps::info("The update leaves these as they are.");
}

/// Current HEAD sha of the app checkout, or None if git can't answer.
pub(super) fn git_head(app: &Path) -> Option<String> {
    Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(app)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Which build groups the pull touched, by diffing `a..b` for changed paths.
/// Returns `(cargo_suite_changed, way_embed_changed)`, or None if git can't produce
/// the diff (caller then refreshes to be safe). Equal shas short-circuit to
/// `(false, false)` — the pull was a no-op.
fn changed_build_groups(app: &Path, a: &str, b: &str) -> Option<(bool, bool)> {
    if a == b {
        return Some((false, false));
    }
    let out = Command::new("git")
        .args(["diff", "--name-only", a, b])
        .current_dir(app)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(classify_build_groups(text.lines(), &embedded_assets(app)))
}

/// The checked-in list of files outside `tools/` that a cargo suite binary
/// embeds at compile time (`include_str!`/`include_bytes!`), one path prefix per
/// line. The update reads it from the pulled checkout, so a release that embeds
/// a new file classifies a change to it by its own list rather than by the
/// running updater's.
pub(super) const EMBEDDED_ASSETS: &str = "tools/embedded-assets";

/// The prefixes a checkout without `tools/embedded-assets` embeds. Such a
/// checkout is older than the file, and embeds nothing outside `tools/` beyond
/// these two.
const EMBEDDED_ASSETS_WITHOUT_THE_FILE: &[&str] = &["hooks/memory-seed/", "attend/sensors/"];

/// The prefixes in the text of a `tools/embedded-assets` file, skipping blank
/// lines and `#` comments; with no file (`None`), the list a checkout from
/// before the file embeds.
pub(super) fn embedded_asset_prefixes(text: Option<&str>) -> Vec<String> {
    match text {
        Some(t) => t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(str::to_string).collect(),
        None => EMBEDDED_ASSETS_WITHOUT_THE_FILE.iter().map(|p| p.to_string()).collect(),
    }
}

/// The embedded-asset prefixes of the checkout at `app`.
pub(super) fn embedded_assets(app: &Path) -> Vec<String> {
    embedded_asset_prefixes(std::fs::read_to_string(app.join(EMBEDDED_ASSETS)).ok().as_deref())
}

/// Pure classifier: given changed repo-relative paths, decide which build groups
/// they touch — `(cargo_suite, way_embed)`. way-embed (C++/cmake) is built from
/// `tools/way-embed/`, and the cargo suite (`ways`, `ways-audit`, `attend`,
/// `attend-chat`, and their shared crates) from the rest of `tools/`. The root
/// `Makefile` drives both builds, so a change to it flags both. The cargo suite
/// also embeds a few files outside `tools/`; a path under one of the `embedded`
/// prefixes (`tools/embedded-assets`) counts as cargo source. Any other path,
/// such as docs, skills, ways and the hooks no binary embeds, feeds no binary.
fn classify_build_groups<'a>(paths: impl Iterator<Item = &'a str>, embedded: &[String]) -> (bool, bool) {
    let (mut cargo, mut embed) = (false, false);
    for p in paths.map(str::trim).filter(|p| !p.is_empty()) {
        if p == "Makefile" {
            cargo = true;
            embed = true;
        } else if let Some(rest) = p.strip_prefix("tools/") {
            if rest.starts_with("way-embed/") {
                embed = true;
            } else {
                cargo = true;
            }
        } else if embedded.iter().any(|pre| p.starts_with(pre.as_str())) {
            cargo = true;
        }
    }
    (cargo, embed)
}

/// Which build groups the working tree diverges from HEAD on — staged + unstaged
/// tracked changes. The `changed_build_groups` diff keys on committed HEAD, so
/// uncommitted edits to binary source (unusual on the release channel, but
/// possible) are invisible to it and a content-only pull would skip compiling
/// them. This closes that: `git diff --name-only HEAD` reuses the same classifier.
/// (Untracked-only new files are excluded; a real new module needs a tracked `mod`
/// line, which this catches.) `(false, false)` if git can't answer.
fn working_tree_build_groups(app: &Path) -> (bool, bool) {
    let Some(out) = Command::new("git")
        .args(["--no-optional-locks", "diff", "--name-only", "HEAD"])
        .current_dir(app)
        .output()
        .ok()
        .filter(|o| o.status.success())
    else {
        return (false, false);
    };
    classify_build_groups(String::from_utf8_lossy(&out.stdout).lines(), &embedded_assets(app))
}

/// Whether a file the cargo suite builds from differs between commit `a` and
/// the checkout at `b`: changed in the commits between them, or edited in the
/// working tree and not yet committed. The guard asks this of a download built
/// at `a`; an uncommitted edit is source the download lacks, so it counts.
/// None when git cannot list the diff between the commits.
fn cargo_source_changed(app: &Path, a: &str, b: &str) -> Option<bool> {
    let (committed, _) = changed_build_groups(app, a, b)?;
    Some(committed || working_tree_build_groups(app).0)
}

/// The suite binaries, from `tools/suite-bins`: the list the pulled Makefile
/// builds and links, so an updater older than a component still refreshes it.
fn suite_bins(app: &Path) -> Vec<String> {
    std::fs::read_to_string(app.join("tools/suite-bins"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect()
}

/// A suite binary whose version differs from its source's.
#[derive(Debug, PartialEq, Eq)]
struct Stale {
    name: String,
    installed: String,
    source: String,
}

/// Every installed suite binary whose `--version` is older than the version in
/// the `Cargo.toml` under `tools/` whose package bears its name. A binary that
/// is missing, does not run, or reports no version is left to `make relink`;
/// one ahead of its source is left alone.
fn stale_suite_binaries(app: &Path) -> Vec<Stale> {
    let sources = source_versions(app);
    suite_bins(app)
        .into_iter()
        .filter_map(|name| {
            let installed = installed_version(&app.join("bin").join(exe(&name)))?;
            let source = sources.iter().find(|(n, _)| *n == name)?.1.clone();
            version_older(&installed, &source).then_some(Stale { name, installed, source })
        })
        .collect()
}

/// What an update can tell about one binary: the version it reports, without
/// its name (`1.35.0 (ways-v1.35.0-0-g48ce52b)`), and its size and content
/// hash, which move on a rebuild at the same version and stay put when the
/// same release is downloaded again.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    version: String,
    stamp: Option<(u64, u64)>,
}

/// A file's size and a hash of its bytes, for telling two copies apart
/// within one update run.
fn content_stamp(p: &Path) -> Option<(u64, u64)> {
    use std::hash::{Hash, Hasher};
    let bytes = std::fs::read(p).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    Some((bytes.len() as u64, h.finish()))
}

/// Each binary an update can refresh, by name and path: the suite under
/// `bin/` and the cached way-embed.
fn binary_paths(app: &Path) -> Vec<(String, std::path::PathBuf)> {
    let mut bins: Vec<(String, std::path::PathBuf)> =
        suite_bins(app).into_iter().map(|n| (n.clone(), app.join("bin").join(exe(&n)))).collect();
    if let Some(p) = crate::paths::way_embed_in(&crate::paths::corpus_dir()) {
        bins.push(("way-embed".to_string(), p));
    }
    bins
}

/// What one binary reports now, or None when it does not answer `--version`.
fn seen_at(name: &str, p: &Path) -> Option<Seen> {
    let line = version_line(p)?;
    let version = line.strip_prefix(name).unwrap_or(&line).trim().to_string();
    Some(Seen { version, stamp: content_stamp(p) })
}

/// Each binary an update can refresh, as it is now. A binary that does not
/// answer `--version` is left out.
fn binary_versions(app: &Path) -> Vec<(String, Seen)> {
    binary_paths(app).into_iter().filter_map(|(name, p)| seen_at(&name, &p).map(|s| (name, s))).collect()
}

/// The line for one binary a refresh step has just re-acquired, against what
/// `before` held: the move the closing summary names, or that it stays at
/// its version because the binary fetched is the one already installed.
fn refreshed_line(app: &Path, name: &str, before: &[(String, Seen)]) -> String {
    let was: Vec<(String, Seen)> = before.iter().filter(|(n, _)| n == name).cloned().collect();
    let now: Vec<(String, Seen)> =
        binary_paths(app).into_iter().filter(|(n, _)| n == name).filter_map(|(n, p)| seen_at(&n, &p).map(|s| (n, s))).collect();
    refresh_outcome(name, &was, &now)
}

/// [`refreshed_line`] over the binary's state before and after.
fn refresh_outcome(name: &str, was: &[(String, Seen)], now: &[(String, Seen)]) -> String {
    match (version_changes(was, now).pop(), now.first()) {
        (Some(change), _) => change,
        (None, Some((_, seen))) => format!("{name} stays at {}: the binary fetched matches the one installed", seen.version),
        (None, None) => format!("{name} is in place but does not answer --version"),
    }
}

/// One entry per binary that moved: `name old → new`, `name v (rebuilt)` for a
/// new file at the same version, `name v (new)`, or `name v → not answering`.
fn version_changes(before: &[(String, Seen)], after: &[(String, Seen)]) -> Vec<String> {
    let mut changes: Vec<String> = after
        .iter()
        .filter_map(|(name, now)| match before.iter().find(|(b, _)| b == name) {
            None => Some(format!("{name} {} (new)", now.version)),
            Some((_, was)) if was.version != now.version => Some(format!("{name} {} → {}", was.version, now.version)),
            Some((_, was)) if was.stamp != now.stamp => Some(format!("{name} {} (rebuilt)", now.version)),
            Some(_) => None,
        })
        .collect();
    changes.extend(
        before
            .iter()
            .filter(|(name, _)| !after.iter().any(|(a, _)| a == name))
            .map(|(name, was)| format!("{name} {} → not answering", was.version)),
    );
    changes
}

/// The closing lines of an update whose ways binary is in place.
fn print_complete(changes: &[String]) {
    Steps::stage("Done");
    if changes.is_empty() {
        Steps::ok("Update complete (binaries unchanged).");
        Steps::info("Restart Claude Code to pick up the refreshed ways, skills, and hooks.");
    } else {
        Steps::ok("Update complete:");
        for c in changes {
            Steps::line(lifecycle::Mark::Up, c);
        }
        Steps::info("Restart Claude Code to pick up the new binaries (a running session keeps the");
        Steps::info("old hooks, ways, and skills in memory).");
    }
}

/// way-embed's version in its source: the `#define VERSION` in way-embed.cpp.
fn way_embed_source_version(app: &Path) -> Option<String> {
    std::fs::read_to_string(app.join("tools/way-embed/way-embed.cpp"))
        .ok()?
        .lines()
        .find_map(|l| {
            let rest = l.trim().strip_prefix("#define VERSION ")?;
            Some(rest.split('"').nth(1)?.to_string())
        })
}

/// Whether the installed way-embed is older than its source. A binary that
/// does not run, or a source with no version, is not reported stale.
fn way_embed_stale(app: &Path, bin: &Path) -> bool {
    match (installed_version(bin), way_embed_source_version(app)) {
        (Some(installed), Some(source)) => version_older(&installed, &source),
        _ => false,
    }
}

/// `(package name, version)` of each crate directly under `tools/`.
fn source_versions(app: &Path) -> Vec<(String, String)> {
    let Ok(dirs) = std::fs::read_dir(app.join("tools")) else { return Vec::new() };
    dirs.flatten()
        .filter_map(|d| std::fs::read_to_string(d.path().join("Cargo.toml")).ok())
        .filter_map(|m| Some((package_field(&m, "name")?, package_field(&m, "version")?)))
        .collect()
}

/// The first line a binary prints for `--version`.
fn version_line(bin: &Path) -> Option<String> {
    let out = super::proc::retry_if_busy(|| Command::new(bin).arg("--version").output()).ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&out.stdout).lines().next().map(|l| l.trim().to_string())
}

/// The version a binary reports: the second word of `--version`, as in
/// `attend 0.15.1 (47d7a97)`.
fn installed_version(bin: &Path) -> Option<String> {
    version_line(bin)?.split_whitespace().nth(1).map(str::to_string)
}

/// Whether version `a` is older than `b`: numeric `X.Y.Z` cores compared in
/// order, and at an equal core a pre-release (`1.2.0-rc1`) is older than the
/// release. Versions that do not parse are older when they differ.
pub(crate) fn version_older(a: &str, b: &str) -> bool {
    fn parse(v: &str) -> Option<(Vec<u64>, bool)> {
        let (core, pre) = match v.split_once('-') {
            Some((c, _)) => (c, true),
            None => (v, false),
        };
        Some((core.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?, pre))
    }
    match (parse(a), parse(b)) {
        (Some((ac, ap)), Some((bc, bp))) => ac < bc || (ac == bc && ap && !bp),
        _ => a != b,
    }
}

/// A string field under `[package]` in a Cargo.toml, such as `name` or `version`.
fn package_field(manifest: &str, field: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some(value) = line.strip_prefix(field).and_then(|r| r.trim_start().strip_prefix('=')) {
                return Some(value.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Regenerate the corpus (best-effort — a failure keeps the previous corpus and
/// the next session retries) and
/// reproject `~/.claude` with the installed ways binary. This is where the pulled
/// content (ways, skills, hooks, core.md) reaches the projection, so it runs on
/// every update path — including the content-only fast path.
fn reproject(app: &Path, ways_bin: &Path) -> Result<()> {
    if !ways_bin.exists() {
        bail!("no ways binary at {} after update — cannot reconcile. Re-run the installer.", ways_bin.display());
    }
    regenerate_corpus(app, ways_bin);
    reconcile(app, ways_bin)
}

/// Regenerate the corpus, best-effort.
fn regenerate_corpus(app: &Path, ways_bin: &Path) {
    Steps::stage("Corpus");
    match run_step(Command::new(ways_bin).args(["corpus", "--quiet"]).current_dir(app), "ways corpus") {
        Ok(()) => Steps::ok("corpus regenerated"),
        Err(e) => Steps::warn(format!("corpus not regenerated ({e}); the next session retries")),
    }
}

/// Reproject every target through the fixed name `reconcile` (ADR-509 §4),
/// which applies on every release. Its own report of what moved is shown,
/// indented under the stage.
fn reconcile(app: &Path, ways_bin: &Path) -> Result<()> {
    Steps::stage("Reproject");
    let (ok, out) = lifecycle::run_quiet(Command::new(ways_bin).arg("reconcile").current_dir(app)).context("running the reconcile of the projection")?;
    if !ok {
        bail!("`ways manage repair` failed — see the output above");
    }
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        eprintln!("    {line}");
    }
    Steps::ok("projection reconciled");
    Ok(())
}

/// `ways manage update --ref <ref>` — pin the install to a branch, tag, or commit and
/// build the whole suite from source, then relink + reconcile. Distinct from the
/// release-channel update: fetch-and-checkout instead of pull, force source
/// builds instead of download-first (an unpublished ref has no pre-built
/// binary), and no downgrade guard (an explicit pin is not a downgrade). Lands on
/// a detached HEAD at the ref; `ways manage update --ref main --commit` returns to the channel.
fn run_ref_upgrade(app: &Path, git_ref: &str, has_toolchain: bool) -> Result<()> {
    let ways_bin = app.join("bin").join(exe("ways"));

    if !has_toolchain {
        bail!(
            "`ways manage update --ref` builds the suite from source, which needs a Rust toolchain \
             (cargo not found). Install it (https://rustup.rs/), then retry."
        );
    }

    // 1. Fetch the ref. A targeted fetch puts exactly <ref> into FETCH_HEAD,
    //    which then detaches uniformly whether it is a branch, tag, or sha. If
    //    the server won't serve the ref directly (rare — e.g. a bare sha), fall
    //    back to a full fetch and resolve the name in the working checkout.
    Steps::stage("Fetch");
    Steps::info(format!("app {}", app.display()));
    let direct = lifecycle::run_quiet_ok(Command::new("git").args(["fetch", "origin", git_ref]).current_dir(app));
    let checkout_target = if direct {
        "FETCH_HEAD".to_string()
    } else {
        Steps::info(format!("{git_ref} could not be fetched directly; fetching all refs and tags"));
        run_step(Command::new("git").args(["fetch", "--tags", "origin"]).current_dir(app), "git fetch")?;
        git_ref.to_string()
    };
    Steps::ok(format!("fetched {git_ref}"));

    // 2. Pin to the ref (detached). Fails loudly on a dirty tree rather than
    //    discarding local changes — the app checkout is normally clean (build
    //    artifacts are gitignored; corpus/settings land outside it).
    Steps::stage("Checkout");
    run_step(
        Command::new("git")
            .args(["-c", "advice.detachedHead=false", "checkout", "--detach", &checkout_target])
            .current_dir(app),
        "git checkout",
    )?;
    Steps::ok(format!("{git_ref} checked out on a detached HEAD"));

    // 3-5. Build the suite and way-embed from source, then relink.
    build_from_source(app)?;

    // 6. Regenerate the corpus (best-effort) and reproject with the newly-built
    //    ways binary. Reconcile always runs so the checked-out source is projected.
    if !ways_bin.exists() {
        bail!("no ways binary at {} after the source build — cannot reconcile.", ways_bin.display());
    }
    regenerate_corpus(app, &ways_bin);
    reconcile(app, &ways_bin)?;

    Steps::stage("Done");
    Steps::ok(format!("Upgraded to {git_ref} (built from source; the checkout is on a detached HEAD)."));
    Steps::info("Return to the release channel with:  ways manage update --ref main --commit");
    Steps::info("Restart Claude Code to pick up the new version. A running session takes the");
    Steps::info("attend mod's new code with /reload-plugins; the attend binary is read at each call.");
    judge_setup();
    retired_settings(&ways_bin);
    Ok(())
}

/// The `*-rebuild` targets that build the Rust suite from source. ways-mcp
/// and ways-agent join when the checkout's Makefile has their targets; an
/// older ref has neither.
pub(super) fn source_targets(app: &Path) -> Vec<&'static str> {
    let mut targets = vec!["ways-rebuild", "ways-audit-rebuild", "attend-rebuild", "attend-chat-rebuild"];
    if has_make_target(app, "ways-mcp-rebuild") {
        targets.insert(2, "ways-mcp-rebuild");
    }
    if has_make_target(app, "ways-agent-rebuild") {
        let at = targets.iter().position(|t| *t == "attend-rebuild").unwrap_or(targets.len());
        targets.insert(at, "ways-agent-rebuild");
    }
    if has_make_target(app, "agent-ways-codex-rebuild") {
        targets.push("agent-ways-codex-rebuild");
    }
    targets
}

/// Build the suite and way-embed from the checkout's source, then link the
/// suite onto PATH: the binaries of a `--ref` install, which no release
/// publishes. `ways manage reinstall` of such an install builds through here
/// too.
pub(super) fn build_from_source(app: &Path) -> Result<()> {
    // The Rust suite, forced from source: an unpublished ref has no download.
    // The *-rebuild targets each cargo-build and relink.
    let targets = source_targets(app);
    Steps::stage("Build");
    Steps::act(format!("building the suite from source ({}); this takes a few minutes", targets.join(" ")));
    run_step(Command::new("make").args(&targets).current_dir(app), "suite source build")?;
    Steps::ok("suite built");

    // way-embed from source. Its default make target is a source build (cmake),
    // unlike `rebuild-binary` which is download-first — so the ref's own
    // matcher is what gets installed. Optional: semantic matching degrades to
    // regex without it.
    Steps::act("building way-embed from source");
    match run_step(
        Command::new("make").args(["-C", "tools/way-embed"]).current_dir(app),
        "way-embed source build",
    ) {
        Ok(()) => {
            // The engine's paths::way_embed() resolves the cache copy
            // ($XDG_CACHE/agent-ways/user/way-embed) BEFORE the app's bin/
            // copy. A prior release install leaves a cache copy that would
            // shadow this fresh source build, which lands in bin/, so the ref's
            // way-embed would build but never actually run. Remove the shadowing
            // copy; it is regenerable cache (a later `ways manage update` re-downloads it).
            let cached = crate::paths::corpus_dir().join(exe("way-embed"));
            if cached.exists() {
                match std::fs::remove_file(&cached) {
                    Ok(()) => Steps::info(format!("cleared the shadowing cache binary {}", cached.display())),
                    Err(e) => Steps::warn(format!("could not clear the cache binary {} ({e})", cached.display())),
                }
            }
            Steps::ok("way-embed built");
        }
        Err(e) => Steps::warn(format!("way-embed not rebuilt ({e}); semantic matching degrades to regex")),
    }

    // Install any suite binary still missing and link the suite onto PATH.
    relink(app);
    Ok(())
}

/// Refresh one component binary safely: keep a copy of the existing binary,
/// run the target with `WAYS_REFRESH=1` (so it re-acquires the binary instead
/// of early-returning "already installed"), and on failure rename the copy
/// back. On Unix the binary stays in place throughout: the download and the build
/// each rename the new one over it, so a hook that runs it meanwhile finds
/// the old one or the new one, never nothing.
fn refresh_component(app: &Path, name: &str, make_args: &[&str], make_dir: &Path) -> Result<()> {
    let bin = app.join("bin").join(exe(name));
    let backup = app.join("bin").join(format!("{}.pre-update", exe(name)));

    // Recover from an interrupted run of an older updater, which moved the
    // binary aside: restore the good copy before we start.
    if !bin.exists() && backup.exists() {
        std::fs::rename(&backup, &bin)
            .with_context(|| format!("restoring an orphaned backup {}", backup.display()))?;
    }

    let had = bin.exists();
    if had {
        keep_copy(&bin, &backup)?;
    }

    let built = run_make_fresh(make_dir, make_args) && bin.exists();

    if built {
        if had {
            let _ = std::fs::remove_file(&backup);
        }
        Ok(())
    } else {
        if had {
            std::fs::rename(&backup, &bin)
                .with_context(|| format!("reverting {} after a failed refresh", bin.display()))?;
        }
        bail!("`make {}` did not produce a working {name} binary — reverted", make_args.join(" "));
    }
}

/// Keep a copy of `bin` at `backup`, leaving `bin` where it is: a symlink as
/// a symlink to the same place, a file as a copy of its bytes. A copy rather
/// than a hard link, so a target that writes the new binary into the old
/// file cannot change the backup too. On Windows, where a running binary
/// cannot be replaced but can be renamed, `bin` is renamed to `backup`.
fn keep_copy(bin: &Path, backup: &Path) -> Result<()> {
    let _ = std::fs::remove_file(backup);
    if cfg!(windows) {
        return std::fs::rename(bin, backup).with_context(|| format!("renaming {} aside", bin.display()));
    }
    #[cfg(unix)]
    if let Ok(target) = std::fs::read_link(bin) {
        return std::os::unix::fs::symlink(&target, backup).with_context(|| format!("keeping {} as {}", bin.display(), backup.display()));
    }
    std::fs::copy(bin, backup).map(|_| ()).with_context(|| format!("keeping {} as {}", bin.display(), backup.display()))
}

/// Refresh a stale suite binary whose source this pull did not change. The
/// binary stays in place while `download-prebuilt.sh` checks the latest release
/// (one API call; replaced only by a newer release), so a release that lags its
/// version bump is not downloaded again on every update. A binary still older
/// than its source is then built, when cargo is present, with the
/// rename-revert protection of `refresh_component`.
fn refresh_stale(app: &Path, stale: &Stale, has_toolchain: bool) -> Result<()> {
    let name = stale.name.as_str();
    let fetched = lifecycle::run_quiet_ok(Command::new("bash").args(["tools/scripts/download-prebuilt.sh", name]).current_dir(app));
    let Some(now) = stale_suite_binaries(app).into_iter().find(|s| s.name == name) else {
        return Ok(());
    };
    // The download script says on stderr why it failed, or why it kept the
    // binary without checking (no gh, GitHub unreachable).
    let why = if fetched { format!("no {name} {} release reachable", now.source) } else { "the release download failed".to_string() };
    if !has_toolchain {
        bail!(
            "{name} is {}, source is {}: {why}, and no toolchain to build it; the next update checks again",
            now.installed, now.source
        );
    }
    Steps::info(format!("{why}; building {name} from source"));
    refresh_component(app, name, &[&format!("{name}-rebuild")], app)
}

/// How a candidate binary's build compares to the pulled source (ADR-150).
#[derive(Debug, PartialEq, Eq)]
enum Freshness {
    /// Same commit with no uncommitted binary-source edit in the checkout, or
    /// the source is an ancestor of the candidate — safe to install.
    AtLeastAsNew,
    /// The candidate's commit is an ancestor of the source, and no file the
    /// cargo suite builds from changed between the two: the source builds the
    /// same code, so the candidate is a valid update. Main usually runs a few
    /// docs and ways commits past the latest release, and this keeps the
    /// release in that case.
    BehindInContentOnly,
    /// The candidate lacks binary source the checkout holds, committed after
    /// it or edited and not yet committed — installing it would downgrade.
    Older,
    /// Lineage can't be established (unparseable/absent provenance, sha not in
    /// local history). Caller decides — prefer building when a toolchain exists.
    Unknown,
}

/// Refresh the `ways` binary safely, with the downgrade guard. Download-first
/// (`make ways`), then compare the freshly-installed binary's baked `git describe`
/// against the pulled source. Keep the download when it is at least as new, or
/// behind only in files the cargo suite is not built from; otherwise build from source
/// (toolchain present) or restore the previous binary (none) — never leave an
/// older binary in place, never leave the slot empty.
fn refresh_ways(app: &Path, has_toolchain: bool) -> Result<()> {
    let bin = app.join("bin").join(exe("ways"));
    let backup = app.join("bin").join(format!("{}.pre-update", exe("ways")));

    // Recover an orphaned backup from an interrupted prior run.
    if !bin.exists() && backup.exists() {
        std::fs::rename(&backup, &bin)
            .with_context(|| format!("restoring an orphaned backup {}", backup.display()))?;
    }

    // The binary stays in place, as in `refresh_component`: every hook runs
    // it, so it is never missing while one starts.
    let source = source_describe(app);
    let had = bin.exists();
    if had {
        keep_copy(&bin, &backup)?;
    }

    // Download-first (build fallback lives inside the Makefile `ways` target).
    let installed = run_make_fresh(app, &["ways"]) && bin.exists();
    if !installed {
        if had {
            std::fs::rename(&backup, &bin)?;
        }
        bail!("`make ways` did not produce a ways binary — reverted");
    }

    // Guard: is the just-installed binary built from the pulled source's code?
    let candidate = read_build_describe(&bin);
    let verdict = match (candidate.as_deref(), source.as_deref()) {
        (Some(c), Some(s)) => compare_freshness(
            c,
            s,
            |a, b| is_ancestor(app, a, b),
            |a, b| cargo_source_changed(app, a, b),
        ),
        _ => Freshness::Unknown,
    };
    match &verdict {
        Freshness::AtLeastAsNew => {}
        Freshness::BehindInContentOnly => Steps::info(format!(
            "the downloaded pre-built ({}) is behind the pulled source ({}) only in files the cargo suite is not built from, so it is kept",
            candidate.as_deref().unwrap_or("?"),
            source.as_deref().unwrap_or("?"),
        )),
        Freshness::Older => Steps::warn(format!(
            "the downloaded pre-built ({}) is behind the pulled source ({}) in binary source, so it is not a valid update",
            candidate.as_deref().unwrap_or("?"),
            source.as_deref().unwrap_or("?"),
        )),
        Freshness::Unknown => Steps::warn(format!(
            "could not verify the downloaded binary's lineage (candidate {}, source {})",
            candidate.as_deref().unwrap_or("?"),
            source.as_deref().unwrap_or("?"),
        )),
    }

    match guard_action(&verdict, had, has_toolchain) {
        GuardAction::KeepDownload => {
            if had {
                let _ = std::fs::remove_file(&backup);
            }
            Ok(())
        }
        GuardAction::BuildFromSource => {
            Steps::act("building ways from source (the pulled checkout is authoritative)");
            if run_make(app, &["ways-rebuild"]) && bin.exists() {
                if had {
                    let _ = std::fs::remove_file(&backup);
                }
                Ok(())
            } else {
                if had {
                    std::fs::rename(&backup, &bin)?;
                }
                bail!("source build failed — reverted to the previous binary");
            }
        }
        GuardAction::RestorePrevious => {
            // guard_action only returns this when `had`, so the backup exists.
            std::fs::rename(&backup, &bin).with_context(|| {
                format!("restoring {} (unverifiable/older download, no toolchain)", bin.display())
            })?;
            bail!(
                "downloaded ways binary is not a verified upgrade and no toolchain is present \
                 — kept the previous binary (install a toolchain, then `ways manage update --commit`)"
            );
        }
    }
}

/// What the guard does with a freshly-downloaded binary.
#[derive(Debug, PartialEq, Eq)]
enum GuardAction {
    /// Accept the download.
    KeepDownload,
    /// Build from the pulled source instead (the checkout is authoritative).
    BuildFromSource,
    /// Restore the previously-installed binary — never downgrade to something
    /// older-or-unverifiable when we can't build.
    RestorePrevious,
}

/// The guard's decision table (ADR-150 §3). A download that is provably at least
/// as new, or behind only in files the cargo suite is not built from, is kept. Anything
/// `Older` or `Unknown` is not trusted: build from source
/// when a toolchain is present (the checkout can't be behind itself); else restore
/// the previously-running binary rather than downgrade. The *only* time an
/// unprovable/older download is kept is when there is no previous binary AND no
/// toolchain — an empty slot is worse than an unverifiable one.
fn guard_action(verdict: &Freshness, had: bool, has_toolchain: bool) -> GuardAction {
    match verdict {
        Freshness::AtLeastAsNew | Freshness::BehindInContentOnly => GuardAction::KeepDownload,
        Freshness::Older | Freshness::Unknown => {
            if has_toolchain {
                GuardAction::BuildFromSource
            } else if had {
                GuardAction::RestorePrevious
            } else {
                GuardAction::KeepDownload
            }
        }
    }
}

/// Whether the Makefile in `dir` defines `target`. `make -n` exits 2 on a
/// missing rule and 0 on a target it could run.
fn has_make_target(dir: &Path, target: &str) -> bool {
    Command::new("make")
        .args(["-n", target])
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Run a `make` target in `dir`, returning whether it succeeded. Its output
/// shows under `--verbose` or when it fails.
fn run_make(dir: &Path, args: &[&str]) -> bool {
    lifecycle::run_quiet_ok(Command::new("make").args(args).current_dir(dir))
}

/// `run_make` with `WAYS_REFRESH=1`: a suite binary's target and the download
/// script re-acquire a binary that is already installed.
fn run_make_fresh(dir: &Path, args: &[&str]) -> bool {
    lifecycle::run_quiet_ok(Command::new("make").args(args).env("WAYS_REFRESH", "1").current_dir(dir))
}

/// The pulled source's `git describe`, or None. KEEP IN LOCKSTEP with the flag
/// list in build.rs (`WAYS_BUILD`): the guard compares shas derived from both, so
/// the abbreviation length and `--long`/`--match` flags must be identical or it
/// keys off divergent strings.
///
/// `git describe --dirty` refreshes and rewrites the index even under
/// `--no-optional-locks`, and the reinstall plan reads this, so the dirty
/// mark comes from `status --porcelain --untracked-files=no` instead, which
/// does not write. It is the same mark: describe's `-dirty` also counts
/// tracked changes only.
pub(super) fn source_describe(app: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("--no-optional-locks")
            .args(args)
            .current_dir(app)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let describe = git(&["describe", "--tags", "--always", "--long", "--match", "ways-v*"]).filter(|s| !s.is_empty())?;
    let dirty = git(&["status", "--porcelain", "--untracked-files=no"]).is_some_and(|s| !s.is_empty());
    Some(if dirty { format!("{describe}-dirty") } else { describe })
}

/// The `git describe` a binary bakes, read from its `--version` output —
/// the parenthesized provenance in `ways X.Y.Z (ways-v...-g<sha>)`. None when the
/// binary predates baked provenance (no parenthetical) or can't be run.
fn read_build_describe(bin: &Path) -> Option<String> {
    let out = super::proc::retry_if_busy(|| Command::new(bin).arg("--version").output()).ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    let start = s.find('(')?;
    let end = s[start..].find(')')? + start;
    let inner = s[start + 1..end].trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

/// Whether commit `a` is an ancestor of commit `b` (Some(true)/Some(false)), or
/// None if git can't answer (unknown sha, not a repo). Mirrors
/// `git merge-base --is-ancestor` exit semantics (0 = ancestor, 1 = not).
fn is_ancestor(app: &Path, a: &str, b: &str) -> Option<bool> {
    let status = Command::new("git")
        .args(["merge-base", "--is-ancestor", a, b])
        .current_dir(app)
        .status()
        .ok()?;
    match status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// Extract the commit sha from a `git describe --long` string:
/// `ways-v1.0.0-78-gc595437` → `c595437`; a bare `--always` sha → itself; a
/// trailing `-dirty` and the `unknown` sentinel are handled. None when no sha is
/// present (e.g. a legacy tag-only describe with no `-g` suffix).
fn describe_sha(desc: &str) -> Option<String> {
    let d = desc.trim();
    let d = d.strip_suffix("-dirty").unwrap_or(d);
    if d.is_empty() || d == "unknown" {
        return None;
    }
    // The `--long` format always ends `-g<sha>`; take the sha after the last `-g`.
    if let Some(idx) = d.rfind("-g") {
        let sha = &d[idx + 2..];
        if !sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(sha.to_string());
        }
    }
    // `--always` with no reachable tag emits a bare sha.
    if d.len() >= 4 && d.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(d.to_string());
    }
    None
}

/// Compare a candidate binary's build against the source. `is_ancestor(a, b)`
/// answers whether commit `a` precedes `b`, and `binary_source_changed(a, b)`
/// whether a file the cargo suite builds from differs between commit `a` and
/// the checkout at `b`, uncommitted edits included. At the same commit the
/// candidate is `Older` when the checkout holds such an edit and `AtLeastAsNew`
/// otherwise. A non-ancestor (source behind/diverged) is `AtLeastAsNew`. A
/// strict ancestor is `BehindInContentOnly` when no binary source changed in
/// between, and `Older` when some did or git cannot list the diff. Anything we
/// can't resolve is `Unknown`.
fn compare_freshness(
    candidate: &str,
    source: &str,
    is_ancestor: impl Fn(&str, &str) -> Option<bool>,
    binary_source_changed: impl Fn(&str, &str) -> Option<bool>,
) -> Freshness {
    let (Some(cand), Some(src)) = (describe_sha(candidate), describe_sha(source)) else {
        return Freshness::Unknown;
    };
    // The shas are abbreviated, and git sizes the abbreviation by the repository's
    // object count: the release build's shallow checkout gives 7 characters, a full
    // clone of this repo 8. One sha prefixing the other is the same commit. Without
    // this, `is_ancestor` reports the commit as its own ancestor → `Older`, and an
    // install with no toolchain keeps its previous binary.
    if cand.starts_with(&src) || src.starts_with(&cand) {
        return if binary_source_changed(&cand, &src) == Some(true) { Freshness::Older } else { Freshness::AtLeastAsNew };
    }
    match is_ancestor(&cand, &src) {
        Some(true) if binary_source_changed(&cand, &src) == Some(false) => Freshness::BehindInContentOnly,
        Some(true) => Freshness::Older,
        Some(false) => Freshness::AtLeastAsNew,
        None => Freshness::Unknown,
    }
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

pub(super) fn tool_present(tool: &str) -> bool {
    Command::new(tool)
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// True if `dir` is an agent-ways git checkout (has `.git` and a Makefile that
/// mentions agent-ways).
pub(super) fn is_app_checkout(dir: &Path) -> bool {
    dir.join(".git").exists()
        && std::fs::read_to_string(dir.join("Makefile"))
            .map(|m| m.contains("agent-ways"))
            .unwrap_or(false)
}

/// Run one step of a commit run. Its output shows under `--verbose`, or
/// below the step when it fails.
pub(super) fn run_step(cmd: &mut Command, label: &str) -> Result<()> {
    let (ok, out) = lifecycle::run_quiet(cmd).with_context(|| format!("running `{label}` (is it installed?)"))?;
    if !ok {
        bail!("`{label}` failed ({}) — see the output above", out.status);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    fn tmp() -> crate::test_dir::TestDir {
        crate::test_dir::TestDir::at(std::env::temp_dir().join(format!("ways-update-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst))))
    }

    #[test]
    fn version_older_orders_by_numeric_core_then_pre_release() {
        assert!(version_older("0.4.0", "0.5.1"));
        assert!(version_older("0.9.0", "0.10.0"), "numeric, not string, order");
        assert!(version_older("1.2.0-rc1", "1.2.0"));
        assert!(!version_older("1.2.0-rc1", "1.2.0-rc2"), "two pre-releases of one core are level");
        assert!(!version_older("0.5.1", "0.5.1"));
        assert!(!version_older("0.6.0", "0.5.1"), "a binary ahead of its source is not stale");
        assert!(version_older("garbage", "0.5.1"));
        assert!(!version_older("garbage", "garbage"));
    }

    #[test]
    fn package_field_reads_the_package_table_only() {
        let manifest = "[workspace]\nversion = \"9.9.9\"\n\n[package]\nname = \"attend\"\nversion = \"0.15.1\"\n\n[dependencies]\nversion = \"1\"\n";
        assert_eq!(package_field(manifest, "version").as_deref(), Some("0.15.1"));
        assert_eq!(package_field(manifest, "name").as_deref(), Some("attend"));
        assert_eq!(package_field("[package]\nversion=\"1.2.3\"\n", "version").as_deref(), Some("1.2.3"));
        assert_eq!(package_field("[package]\nversion.workspace = true\n", "version"), None);
        assert_eq!(package_field("[dependencies]\nversion = \"1\"\n", "version"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_binary_whose_version_differs_from_its_cargo_toml_is_stale() {
        use std::os::unix::fs::PermissionsExt;
        let app = tmp();
        let bin_dir = app.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let crate_at = |dir: &str, name: &str, version: &str| {
            let d = app.join("tools").join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("Cargo.toml"), format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n")).unwrap();
        };
        let bin = |name: &str, out: &str| {
            let b = bin_dir.join(name);
            std::fs::write(&b, format!("#!/bin/sh\necho '{out}'\n")).unwrap();
            std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        crate_at("ways-cli", "ways", "1.30.1");
        bin("ways", "ways 1.30.1 (ways-v1.30.1-2-gaabfd2c)");
        crate_at("ways-agent", "ways-agent", "0.5.1");
        bin("ways-agent", "ways-agent 0.4.0");
        crate_at("attend", "attend", "0.15.1");
        bin("attend", "attend 0.15.1 (47d7a97)");
        crate_at("attend-chat", "attend-chat", "0.6.2");
        bin("attend-chat", "attend-chat 0.7.0-dev"); // ahead of its source: left alone
        crate_at("ways-audit", "ways-audit", "1.0.1"); // no binary: left to relink
        bin("unlisted", "unlisted 0.0.1"); // not in suite-bins: ignored
        std::fs::write(app.join("tools/suite-bins"), "# comment\nways\nways-audit\nways-agent\nattend\nattend-chat\n").unwrap();

        assert_eq!(
            stale_suite_binaries(&app),
            vec![Stale { name: "ways-agent".into(), installed: "0.4.0".into(), source: "0.5.1".into() }]
        );
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn is_app_checkout_requires_git_and_agentways_makefile() {
        let dir = tmp();
        assert!(!is_app_checkout(&dir));
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join("Makefile"), "all:\n\techo hi\n").unwrap();
        assert!(!is_app_checkout(&dir), "git + Makefile but not agent-ways");
        std::fs::write(dir.join("Makefile"), "# agent-ways\nall:\n").unwrap();
        assert!(is_app_checkout(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_recovers_an_orphaned_backup_from_an_interrupted_run() {
        // Prior run was killed after rename-aside: slot empty, good copy in backup.
        let app = tmp();
        std::fs::create_dir_all(app.join("bin")).unwrap();
        // Use the same OS-aware binary name the production code derives via `exe()`
        // (`ways.exe` on Windows); hardcoding the Unix name here made the recovery
        // branch look for a backup the test never created, failing Windows-only.
        std::fs::write(app.join("bin").join(format!("{}.pre-update", exe("ways"))), "GOOD").unwrap();
        // Even though this refresh's make target fails, recovery restores the good
        // copy first, and the revert keeps it in place.
        let _ = refresh_component(&app, "ways", &["bogus-target"], &app);
        let bin = app.join("bin").join(exe("ways"));
        assert!(bin.exists(), "orphaned backup must be restored");
        assert_eq!(std::fs::read_to_string(&bin).unwrap(), "GOOD");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn refresh_reverts_the_binary_when_the_build_fails() {
        // A make target that can't produce the binary (bogus target) must leave the
        // original binary in place, not stranded.
        let app = tmp();
        std::fs::create_dir_all(app.join("bin")).unwrap();
        // OS-aware name (see the sibling recovery test): keeps this test genuinely
        // exercising the revert path on Windows rather than passing vacuously.
        let bin = app.join("bin").join(exe("ways"));
        std::fs::write(&bin, "OLD-BINARY").unwrap();
        // No Makefile / bogus target -> make fails -> revert.
        let err = refresh_component(&app, "ways", &["definitely-not-a-real-target"], &app).unwrap_err();
        assert!(err.to_string().contains("reverted"), "got: {err}");
        assert!(bin.exists(), "original binary must be restored");
        assert_eq!(std::fs::read_to_string(&bin).unwrap(), "OLD-BINARY", "and be the same file");
        assert!(!app.join("bin").join(format!("{}.pre-update", exe("ways"))).exists(), "backup consumed by the revert");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[cfg(unix)]
    #[test]
    fn a_refresh_never_leaves_the_binary_missing() {
        // Every hook runs a binary in bin/, so the refresh keeps it in place
        // while the target runs, and the target renames the new one over it.
        let app = tmp();
        std::fs::create_dir_all(app.join("bin")).unwrap();
        std::fs::write(app.join("bin/ways-agent"), "OLD").unwrap();
        std::fs::write(
            app.join("Makefile"),
            "ways-agent:\n\t@if [ -e bin/ways-agent ]; then echo present; else echo missing; fi > seen\n\t@echo \"$$WAYS_REFRESH\" >> seen\n\t@printf NEW > bin/.next && mv -f bin/.next bin/ways-agent\n",
        )
        .unwrap();
        refresh_component(&app, "ways-agent", &["ways-agent"], &app).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("seen")).unwrap(), "present\n1\n", "the binary was missing while the target ran");
        assert_eq!(std::fs::read_to_string(app.join("bin/ways-agent")).unwrap(), "NEW");
        assert!(!app.join("bin/ways-agent.pre-update").exists(), "the kept copy goes after a refresh");

        // A failed target keeps the binary too, and the copy is renamed back.
        std::fs::write(app.join("Makefile"), "ways-agent:\n\t@if [ -e bin/ways-agent ]; then echo present; else echo missing; fi > seen\n\t@false\n").unwrap();
        refresh_component(&app, "ways-agent", &["ways-agent"], &app).unwrap_err();
        assert_eq!(std::fs::read_to_string(app.join("seen")).unwrap(), "present\n");
        assert_eq!(std::fs::read_to_string(app.join("bin/ways-agent")).unwrap(), "NEW");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn the_closing_line_names_what_moved_including_a_rebuild_at_the_same_version() {
        let (t0, t1) = (0xa, 0xb);
        let seen = |v: &str, len: u64, hash: u64| Seen { version: v.to_string(), stamp: Some((len, hash)) };
        let before = vec![
            ("ways".to_string(), seen("1.35.0 (ways-v1.35.0-0-g48ce52b)", 10, t0)),
            ("attend".to_string(), seen("0.15.3 (a8b0511)", 20, t0)),
            ("way-embed".to_string(), seen("1.1.2", 30, t0)),
            ("ways-audit".to_string(), seen("1.0.2", 40, t0)),
        ];
        assert!(version_changes(&before, &before).is_empty(), "nothing moved");

        let after = vec![
            ("ways".to_string(), seen("1.35.0 (ways-v1.35.0-3-gabc1234)", 10, t1)),
            ("attend".to_string(), seen("0.15.3 (a8b0511)", 20, t0)),
            ("way-embed".to_string(), seen("1.1.2", 30, t1)),
            ("ways-mcp".to_string(), seen("0.1.0", 50, t1)),
        ];
        assert_eq!(
            version_changes(&before, &after),
            [
                "ways 1.35.0 (ways-v1.35.0-0-g48ce52b) → 1.35.0 (ways-v1.35.0-3-gabc1234)",
                "way-embed 1.1.2 (rebuilt)",
                "ways-mcp 0.1.0 (new)",
                "ways-audit 1.0.2 → not answering",
            ]
        );
    }

    #[test]
    fn a_refresh_line_says_whether_the_version_moved() {
        let seen = |v: &str, hash: u64| vec![("attend".to_string(), Seen { version: v.to_string(), stamp: Some((20, hash)) })];
        assert_eq!(refresh_outcome("attend", &seen("0.35.2", 1), &seen("0.36.0", 2)), "attend 0.35.2 → 0.36.0");
        assert_eq!(
            refresh_outcome("attend", &seen("0.35.2", 1), &seen("0.35.2", 1)),
            "attend stays at 0.35.2: the binary fetched matches the one installed"
        );
        assert_eq!(refresh_outcome("attend", &seen("0.35.2", 1), &seen("0.35.2", 2)), "attend 0.35.2 (rebuilt)");
        assert_eq!(refresh_outcome("attend", &[], &seen("0.35.2", 1)), "attend 0.35.2 (new)");
        assert_eq!(refresh_outcome("attend", &[], &[]), "attend is in place but does not answer --version");
    }

    #[test]
    fn the_same_bytes_written_again_carry_the_same_stamp() {
        let dir = tmp();
        let (a, b) = (dir.join("a"), dir.join("b"));
        std::fs::write(&a, b"release bytes").unwrap();
        std::fs::write(&b, b"release bytes").unwrap();
        assert_eq!(content_stamp(&a), content_stamp(&b), "a re-download of the same release is unchanged");
        std::fs::write(&b, b"rebuilt bytes").unwrap();
        assert_ne!(content_stamp(&a), content_stamp(&b), "a rebuild is seen");
    }

    #[cfg(unix)]
    #[test]
    fn way_embed_is_stale_only_when_it_reports_a_version_older_than_its_source() {
        use std::os::unix::fs::PermissionsExt;
        let app = tmp();
        let bin = app.join("way-embed");
        let reports = |v: &str| {
            std::fs::write(&bin, format!("#!/bin/sh\necho 'way-embed {v}'\n")).unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        reports("1.1.2");
        assert!(!way_embed_stale(&app, &bin), "no source: not stale");

        std::fs::create_dir_all(app.join("tools/way-embed")).unwrap();
        std::fs::write(
            app.join("tools/way-embed/way-embed.cpp"),
            "#define VERSION_MAJOR 9\n#define VERSION \"1.2.0\" // the release\nint main() {}\n",
        )
        .unwrap();
        assert_eq!(way_embed_source_version(&app).as_deref(), Some("1.2.0"));
        assert!(way_embed_stale(&app, &bin), "1.1.2 under a 1.2.0 source");
        reports("1.2.0");
        assert!(!way_embed_stale(&app, &bin), "matches its source");
        reports("1.3.0");
        assert!(!way_embed_stale(&app, &bin), "ahead of its source");
        std::fs::remove_file(&bin).unwrap();
        assert!(!way_embed_stale(&app, &bin), "missing binary: left to relink");
    }

    #[cfg(unix)]
    fn stale_app(release_version: &str) -> crate::test_dir::TestDir {
        use std::os::unix::fs::PermissionsExt;
        let app = tmp();
        let exec = |p: &Path, body: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        std::fs::create_dir_all(app.join("tools/ways-agent")).unwrap();
        std::fs::write(app.join("tools/suite-bins"), "ways-agent\n").unwrap();
        std::fs::write(app.join("tools/ways-agent/Cargo.toml"), "[package]\nname = \"ways-agent\"\nversion = \"0.5.1\"\n").unwrap();
        exec(&app.join("bin/ways-agent"), "#!/bin/sh\necho 'ways-agent 0.4.0'\n");
        // The fake download logs its call and installs the latest release.
        exec(
            &app.join("tools/scripts/download-prebuilt.sh"),
            &format!("#!/bin/sh\necho download >> calls\nprintf '#!/bin/sh\\necho \"ways-agent {release_version}\"\\n' > bin/ways-agent\n"),
        );
        std::fs::write(
            app.join("Makefile"),
            "ways-agent-rebuild:\n\techo rebuild >> calls\n\tprintf '#!/bin/sh\\necho \"ways-agent 0.5.1\"\\n' > bin/ways-agent\n\tchmod +x bin/ways-agent\n",
        )
        .unwrap();
        app
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_binary_takes_the_latest_release_in_place_and_builds_only_when_still_behind() {
        let stale = |app: &Path| stale_suite_binaries(app).pop().expect("ways-agent is stale");
        let calls = |app: &Path| std::fs::read_to_string(app.join("calls")).unwrap_or_default();

        // The release caught up with the source: one download, no build.
        let app = stale_app("0.5.1");
        refresh_stale(&app, &stale(&app), true).unwrap();
        assert_eq!(calls(&app), "download\n");
        assert!(stale_suite_binaries(&app).is_empty());
        assert!(!app.join("bin/ways-agent.pre-update").exists(), "the binary was never moved aside for the download");
        let _ = std::fs::remove_dir_all(&app);

        // The release lags the source: the download leaves it behind, so it is built.
        let app = stale_app("0.5.0");
        refresh_stale(&app, &stale(&app), true).unwrap();
        assert_eq!(calls(&app), "download\nrebuild\n");
        assert!(stale_suite_binaries(&app).is_empty());
        let _ = std::fs::remove_dir_all(&app);

        // No toolchain: it stays at the latest release and says why.
        let app = stale_app("0.5.0");
        let err = refresh_stale(&app, &stale(&app), false).unwrap_err().to_string();
        assert!(err.contains("no ways-agent 0.5.1 release reachable"), "got: {err}");
        assert_eq!(calls(&app), "download\n");
        let _ = std::fs::remove_dir_all(&app);

        // A failed download says so, and the build still runs.
        let app = stale_app("0.5.0");
        std::fs::write(app.join("tools/scripts/download-prebuilt.sh"), "#!/bin/sh\necho download >> calls\nexit 1\n").unwrap();
        let err = refresh_stale(&app, &stale(&app), false).unwrap_err().to_string();
        assert!(err.contains("the release download failed"), "got: {err}");
        refresh_stale(&app, &stale(&app), true).unwrap();
        assert_eq!(calls(&app), "download\ndownload\nrebuild\n");
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn describe_sha_extracts_the_commit() {
        assert_eq!(describe_sha("ways-v1.0.0-78-gc595437").as_deref(), Some("c595437"));
        assert_eq!(describe_sha("ways-v1.0.0-78-gc595437-dirty").as_deref(), Some("c595437"));
        // Bare `--always` sha (no reachable tag).
        assert_eq!(describe_sha("69a8475").as_deref(), Some("69a8475"));
        assert_eq!(describe_sha("69a8475-dirty").as_deref(), Some("69a8475"));
        // No sha to key on.
        assert_eq!(describe_sha("unknown"), None);
        assert_eq!(describe_sha(""), None);
        assert_eq!(describe_sha("ways-v1.0.0"), None); // legacy tag-only, no -g suffix
    }

    #[test]
    fn compare_freshness_orders_by_commit_ancestry() {
        // Equal shas → at least as new, without consulting git.
        assert_eq!(
            compare_freshness("ways-v1.0.0-0-gc0ffee", "ways-v1.0.0-0-gc0ffee", |_, _| panic!("not called"), |_, _| Some(false)),
            Freshness::AtLeastAsNew
        );
        // Candidate is an ancestor of source, binary source changed between them
        // → older → refuse (downgrade).
        assert_eq!(
            compare_freshness(
                "ways-v1.0.0-0-gc0ffee",
                "ways-v1.0.0-78-gbeef00",
                |a, b| {
                    assert_eq!((a, b), ("c0ffee", "beef00"));
                    Some(true)
                },
                |a, b| {
                    assert_eq!((a, b), ("c0ffee", "beef00"));
                    Some(true)
                }
            ),
            Freshness::Older
        );
        // Candidate not an ancestor (source behind / diverged) → not a downgrade.
        assert_eq!(
            compare_freshness("ways-v1.1.0-0-gaaaa11", "ways-v1.0.0-0-gbbbb22", |_, _| Some(false), |_, _| panic!("not called")),
            Freshness::AtLeastAsNew
        );
        // Git can't resolve the ancestry (sha not local) → Unknown.
        assert_eq!(
            compare_freshness("ways-v1.0.0-0-gabc123", "ways-v1.0.0-1-gdef456", |_, _| None, |_, _| panic!("not called")),
            Freshness::Unknown
        );
        // The same commit abbreviated to different lengths (shallow CI checkout vs a
        // full clone) is the same commit, without consulting git.
        assert_eq!(
            compare_freshness("ways-v1.24.0-0-g64ef02c", "ways-v1.24.0-0-g64ef02cb", |_, _| panic!("not called"), |_, _| Some(false)),
            Freshness::AtLeastAsNew
        );
        assert_eq!(
            compare_freshness("ways-v1.24.0-0-g64ef02cb", "ways-v1.24.0-0-g64ef02c", |_, _| panic!("not called"), |_, _| Some(false)),
            Freshness::AtLeastAsNew
        );
        // Different lengths that are not prefixes are different commits: git decides.
        assert_eq!(
            compare_freshness(
                "ways-v1.0.0-0-gabc1234",
                "ways-v1.0.0-3-gabd12345",
                |a, b| {
                    assert_eq!((a, b), ("abc1234", "abd12345"));
                    Some(true)
                },
                |_, _| Some(true)
            ),
            Freshness::Older
        );
        // Unparseable candidate provenance (legacy binary → describe_sha None) → Unknown.
        assert_eq!(
            compare_freshness("unknown", "ways-v1.0.0-1-gdef456", |_, _| panic!("not called"), |_, _| panic!("not called")),
            Freshness::Unknown
        );
    }

    #[test]
    fn a_release_at_the_source_commit_is_older_when_the_checkout_holds_binary_source_edits() {
        // The checkout sits exactly at the release tag.
        let at_tag = |dirty_binary_source: bool| {
            compare_freshness("ways-v1.53.1-0-g67afde3", "ways-v1.53.1-0-g67afde3a-dirty", |_, _| panic!("not called"), move |a, b| {
                assert_eq!((a, b), ("67afde3", "67afde3a"));
                Some(dirty_binary_source)
            })
        };
        // An uncommitted edit under tools/: the release lacks it, so it is built.
        assert_eq!(at_tag(true), Freshness::Older);
        assert_eq!(guard_action(&at_tag(true), true, true), GuardAction::BuildFromSource);
        // A clean checkout, or edits outside binary source: the release is kept.
        assert_eq!(at_tag(false), Freshness::AtLeastAsNew);
    }

    #[test]
    fn a_release_behind_main_only_in_docs_is_a_valid_update() {
        // The release tag at 67afde3, main two docs commits past it: no binary
        // source changed between them, so the release builds the same code.
        let docs_only = compare_freshness(
            "ways-v1.53.1-0-g67afde3",
            "ways-v1.53.1-2-g98431a9b",
            |_, _| Some(true),
            |a, b| {
                assert_eq!((a, b), ("67afde3", "98431a9b"));
                Some(false)
            },
        );
        assert_eq!(docs_only, Freshness::BehindInContentOnly);
        assert_eq!(guard_action(&docs_only, true, false), GuardAction::KeepDownload, "kept with no toolchain");
        assert_eq!(guard_action(&docs_only, true, true), GuardAction::KeepDownload, "kept, not rebuilt, with one");

        // The same ancestry with binary source changed in between is still a downgrade.
        let code_changed = compare_freshness("ways-v1.53.1-0-g67afde3", "ways-v1.53.1-2-g98431a9b", |_, _| Some(true), |_, _| Some(true));
        assert_eq!(code_changed, Freshness::Older);
        assert_eq!(guard_action(&code_changed, true, true), GuardAction::BuildFromSource);

        // Git cannot list the diff: the guard holds.
        assert_eq!(
            compare_freshness("ways-v1.53.1-0-g67afde3", "ways-v1.53.1-2-g98431a9b", |_, _| Some(true), |_, _| None),
            Freshness::Older
        );
    }

    /// A checkout in a temporary git repository, for the guard's diff.
    fn git_app() -> (crate::test_dir::TestDir, impl Fn(&[&str]) -> String) {
        let app = tmp();
        std::fs::create_dir_all(&*app).unwrap();
        let dir = app.to_path_buf();
        let git = move |args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q"]);
        (app, git)
    }

    #[test]
    fn the_guard_counts_binary_source_committed_or_edited_since_the_download() {
        let (app, git) = git_app();
        let write = |rel: &str, text: &str| {
            let p = app.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        write("tools/x/src/lib.rs", "fn a() {}\n");
        write("hooks/ways/core.md", "one\n");
        write("hooks/new-embed/x.md", "one\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "release"]);
        let release = git(&["rev-parse", "HEAD"]);

        // A docs-only commit past the release: no binary source changed.
        write("hooks/ways/core.md", "two\n");
        git(&["commit", "-qam", "docs"]);
        let docs = git(&["rev-parse", "HEAD"]);
        assert_eq!(cargo_source_changed(&app, &release, &docs), Some(false));

        // An uncommitted edit to binary source on top of it: the download lacks it.
        write("tools/x/src/lib.rs", "fn b() {}\n");
        assert_eq!(cargo_source_changed(&app, &release, &docs), Some(true), "an uncommitted edit under tools/ counts");
        git(&["checkout", "-q", "--", "tools/x/src/lib.rs"]);

        // An embedded file the checkout's own list names counts as binary source.
        write("tools/embedded-assets", "hooks/new-embed/\n");
        write("hooks/new-embed/x.md", "two\n");
        git(&["add", "-A"]);
        git(&["commit", "-qm", "embed"]);
        let embed = git(&["rev-parse", "HEAD"]);
        assert_eq!(changed_build_groups(&app, &docs, &embed), Some((true, false)));

        // Git cannot resolve a commit: the guard holds.
        assert_eq!(cargo_source_changed(&app, "0000000000", &docs), None);
    }

    #[test]
    fn guard_action_never_downgrades() {
        use Freshness::*;
        use GuardAction::*;
        // A proven-fresh download, or one behind only in content, is always kept,
        // regardless of toolchain/previous.
        for &had in &[true, false] {
            for &tc in &[true, false] {
                assert_eq!(guard_action(&AtLeastAsNew, had, tc), KeepDownload);
                assert_eq!(guard_action(&BehindInContentOnly, had, tc), KeepDownload);
            }
        }
        // Older/Unknown with a toolchain → build from source (authoritative checkout).
        assert_eq!(guard_action(&Older, true, true), BuildFromSource);
        assert_eq!(guard_action(&Unknown, false, true), BuildFromSource);
        // Older/Unknown, no toolchain, but a previous binary exists → restore it
        // rather than downgrade. (Finding #1: an Unknown legacy download must NOT
        // evict a newer previous binary.)
        assert_eq!(guard_action(&Older, true, false), RestorePrevious);
        assert_eq!(guard_action(&Unknown, true, false), RestorePrevious);
        // Older/Unknown, no toolchain, AND no previous binary → keep the download;
        // an unverifiable binary still beats an empty slot.
        assert_eq!(guard_action(&Older, false, false), KeepDownload);
        assert_eq!(guard_action(&Unknown, false, false), KeepDownload);
    }

    #[test]
    fn classify_build_groups_routes_changed_paths() {
        let embedded = embedded_asset_prefixes(None);
        let c = |paths: std::array::IntoIter<&str, 1>| classify_build_groups(paths, &embedded);
        let many = |paths: &[&str]| classify_build_groups(paths.iter().copied(), &embedded);
        // Docs/ways-only pull → no binary group (the churn-report case).
        assert_eq!(many(&["CLAUDE.md", "hooks/ways/core.md", "docs/x.md", "skills/y/SKILL.md"]), (false, false));
        // Cargo suite source → cargo only.
        assert_eq!(c(["tools/ways-cli/src/main.rs"].into_iter()), (true, false));
        assert_eq!(c(["tools/ways-core/src/lib.rs"].into_iter()), (true, false));
        assert_eq!(c(["tools/Cargo.lock"].into_iter()), (true, false));
        assert_eq!(c(["tools/attend/src/config.rs"].into_iter()), (true, false));
        // way-embed source → embed only.
        assert_eq!(c(["tools/way-embed/way-embed.cpp"].into_iter()), (false, true));
        // Embedded asset outside tools/ (include_str! into ways) → cargo.
        assert_eq!(c(["hooks/memory-seed/seed-v1.md"].into_iter()), (true, false));
        assert_eq!(c(["attend/sensors/git.yaml"].into_iter()), (true, false));
        // The checkout's own list decides: a prefix a later release adds counts.
        let later = embedded_asset_prefixes(Some("# comment\n\nhooks/memory-seed/\nhooks/new-embed/\n"));
        assert_eq!(later, ["hooks/memory-seed/", "hooks/new-embed/"]);
        assert_eq!(classify_build_groups(["hooks/new-embed/x.md"].into_iter(), &later), (true, false));
        assert_eq!(c(["hooks/new-embed/x.md"].into_iter()), (false, false), "not in the list without the file");
        // Root Makefile drives both builds.
        assert_eq!(c(["Makefile"].into_iter()), (true, true));
        // Mixed change touches both.
        assert_eq!(many(&["tools/way-embed/x.cpp", "tools/attend/src/lib.rs"]), (true, true));
        // Blank/whitespace lines are ignored.
        assert_eq!(many(&["", "  ", "CLAUDE.md"]), (false, false));
    }

    // --- Durability guard for finding #1: an embedded asset that escapes `tools/`
    // must be listed in tools/embedded-assets, or a change to it silently skips
    // the rebuild. Walk the source for include_str!/include_bytes! literals, resolve
    // each relative to its file, and assert every one that lands outside `tools/` is
    // covered. A future escaping include that isn't listed fails this test. ---

    fn find_include_paths(contents: &str) -> Vec<String> {
        let mut out = Vec::new();
        for marker in ["include_str!(\"", "include_bytes!(\""] {
            let mut rest = contents;
            while let Some(i) = rest.find(marker) {
                let after = &rest[i + marker.len()..];
                if let Some(end) = after.find('"') {
                    out.push(after[..end].to_string());
                    rest = &after[end..];
                } else {
                    break;
                }
            }
        }
        out
    }

    fn normalize(p: &Path) -> std::path::PathBuf {
        use std::path::Component;
        let mut out = std::path::PathBuf::new();
        for comp in p.components() {
            match comp {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        out
    }

    fn visit_rs(dir: &Path, f: &mut dyn FnMut(&Path, &str)) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == "target" || n == "llama.cpp") {
                    continue;
                }
                visit_rs(&p, f);
            } else if p.extension().is_some_and(|x| x == "rs") {
                if let Ok(c) = std::fs::read_to_string(&p) {
                    f(&p, &c);
                }
            }
        }
    }

    #[test]
    fn embedded_assets_outside_tools_are_classified() {
        // Read at run time: a test binary reused from another checkout keeps the
        // path it was built at.
        let crate_root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())); // tools/ways-cli
        let tools = crate_root.parent().unwrap(); // tools/
        let repo = tools.parent().unwrap(); // repo root
        let mut escaping: Vec<String> = Vec::new();
        visit_rs(tools, &mut |file, contents| {
            for lit in find_include_paths(contents) {
                let resolved = normalize(&file.parent().unwrap().join(&lit));
                if !resolved.starts_with(tools) {
                    let rel = resolved
                        .strip_prefix(repo)
                        .unwrap_or(&resolved)
                        .to_string_lossy()
                        .replace('\\', "/");
                    escaping.push(rel);
                }
            }
        });
        // Sanity: the known escape (memory-seed → ways) is found, so a broken walker
        // can't pass this test vacuously.
        assert!(
            escaping.iter().any(|r| r.starts_with("hooks/memory-seed/")),
            "expected to find the memory-seed include escape; found: {escaping:?}",
        );
        let listed = std::fs::read_to_string(repo.join(EMBEDDED_ASSETS)).expect("tools/embedded-assets is checked in");
        let prefixes = embedded_asset_prefixes(Some(&listed));
        for rel in &escaping {
            assert!(
                prefixes.iter().any(|pre| rel.starts_with(pre.as_str())),
                "embedded asset `{rel}` escapes tools/ but isn't in tools/embedded-assets \
                 — a change to it would skip the rebuild. Add its prefix.",
            );
        }
    }
}
