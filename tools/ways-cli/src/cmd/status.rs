// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Jonathan Muse
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Engine health dashboard — binary, model, corpus, project status.
//! Replaces embed-status.sh (301 lines).

use anyhow::Result;
use serde_json::json;
use std::path::Path;

pub fn run(json_output: bool) -> Result<()> {
    let xdg_cache = crate::paths::corpus_dir();
    let ways_dir = crate::paths::shipped_ways_root();
    // Engine detection
    let way_embed = crate::paths::way_embed_in(&xdg_cache);
    let model_path = xdg_cache.join(crate::paths::EN_MODEL);
    let corpus_path = xdg_cache.join("ways-corpus.jsonl");
    let manifest_path = xdg_cache.join("embed-manifest.json");

    let model_exists = model_path.is_file();
    let corpus_exists = corpus_path.is_file();
    let sidecar = crate::cmd::scan::sidecar_state(&crate::util::project_dir());

    // Post-ADR-125: embedding is the sole engine. "none" means model or corpus missing.
    let engine = if way_embed.is_some() && model_exists && corpus_exists {
        "embedding"
    } else {
        "none"
    };

    // Way counts: builtin (shipped) + user (operator's own, $XDG_CONFIG) —
    // ADR-143, in ADR-516's origin words.
    let (builtin_total, builtin_semantic) = count_ways(&ways_dir);
    let user_ways_dir = crate::paths::user_ways_root();
    let (user_total, user_semantic) = count_ways(&user_ways_dir);

    // Corpus stats. Entries without an embedding match on keywords only, so
    // report both counts: a corpus whose embedding pass never succeeded looks
    // complete by entry count alone (#645).
    let (corpus_count, corpus_embedded) = if corpus_exists {
        std::fs::read_to_string(&corpus_path)
            .map(|c| {
                let lines: Vec<&str> = c.lines().filter(|l| !l.is_empty()).collect();
                let embedded = lines.iter().filter(|l| l.contains("\"embedding\"")).count();
                (lines.len(), embedded)
            })
            .unwrap_or((0, 0))
    } else {
        (0, 0)
    };

    // Manifest data
    let manifest: Option<serde_json::Value> = if manifest_path.is_file() {
        std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|c| serde_json::from_str(&c).ok())
    } else {
        None
    };

    let manifest_global_hash = manifest
        .as_ref()
        .and_then(|m| m["global_hash"].as_str())
        .unwrap_or("")
        .to_string();

    // ADR-156 calibration: the semantic lane fires only when a calibration is
    // present. Surface it so a corpus that predates calibration (semantic lane
    // silently keyword-only) is visible rather than a mystery.
    let calibration = manifest.as_ref().and_then(|m| m.get("calibration"));
    let cal_en_auc = calibration.and_then(|c| c["en"]["auc"].as_f64());
    let cal_multi_auc = calibration.and_then(|c| c["multi"]["auc"].as_f64());

    // Project data from manifest
    let projects: Vec<serde_json::Value> = manifest
        .as_ref()
        .and_then(|m| m["projects"].as_object())
        .map(|obj| {
            obj.iter()
                .map(|(encoded, data)| {
                    json!({
                        "encoded": encoded,
                        "path": data["path"],
                        "ways_count": data["ways_count"],
                        "ways_hash": data["ways_hash"],
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    // Output language
    let output_language = crate::cmd::language::resolve_language();

    // config::global() — future migration: ctx.config.disabled_domains
    let disabled = crate::config::global().disabled_domains.clone();
    // ADR-131: project-scope per-way toggles. Every key of the overlay's
    // `ways:` map is checked, as `ways settings lint` checks it; one naming
    // no way switches nothing, so it is listed apart from those in effect.
    let project = crate::util::project_dir();
    let project_file = ways_core::settings::project_file(Path::new(&project));
    let overlay = agent_settings::load::Layer::read(
        &ways_core::settings::SCHEMA,
        "project",
        ways_core::settings::FILE,
        agent_settings::LayerScope::Project,
        &project_file,
    );
    let toggle_check = crate::cmd::toggle_check::check(&crate::cmd::toggle_check::overlay_keys(&overlay), Path::new(&project));
    let toggles_checked = toggle_check != crate::cmd::toggle_check::Check::NoShippedWays;
    let unmatched = match toggle_check {
        crate::cmd::toggle_check::Check::Checked(u) => u,
        crate::cmd::toggle_check::Check::NoShippedWays => Vec::new(),
    };
    let config = crate::config::global();
    let in_effect = |keys: &[String]| -> Vec<String> {
        keys.iter().filter(|k| !unmatched.iter().any(|u| &u.key == *k)).cloned().collect()
    };
    let disabled_ways = in_effect(config.disabled_ways());
    let enabled_ways = in_effect(config.enabled_ways());
    // ADR-503 §4: a section that fell back is reported here as well as on
    // the stderr of the command that loaded it, which a hook hides.
    let settings_findings = settings_findings();

    if json_output {
        let output = json!({
            "install": install_json(),
            "engine": {
                "active": engine,
            },
            "gate": gate_json(),
            "judge": judge_json(),
            "binaries": {
                "ways": std::env::current_exe().ok().map(|p| p.display().to_string()),
                "way_embed": way_embed.as_ref().map(|p| p.display().to_string()),
                "ways_agent": crate::cmd::agent::resolve().map(|p| p.display().to_string()),
            },
            "model": {
                "path": model_path.display().to_string(),
                "exists": model_exists,
            },
            "corpus": {
                "path": corpus_path.display().to_string(),
                "exists": corpus_exists,
                "entries": corpus_count,
                "embedded": corpus_embedded,
            },
            "body_sidecar": sidecar_json(&sidecar),
            "calibration": {
                "present": cal_en_auc.is_some(),
                "en_auc": cal_en_auc,
                "multi_auc": cal_multi_auc,
            },
            "manifest": {
                "exists": manifest.is_some(),
                "global_hash": manifest_global_hash,
            },
            "ways": {
                "builtin": { "total": builtin_total, "semantic": builtin_semantic },
                "user": { "total": user_total, "semantic": user_semantic },
            },
            "projects": projects,
            "output_language": output_language,
            "disabled_domains": disabled,
            "disabled_ways": disabled_ways,
            "enabled_ways": enabled_ways,
            "toggles_checked": toggles_checked,
            "unmatched_toggles": unmatched.iter().map(|u| json!({
                "key": u.key,
                "nearest": u.nearest,
                "file": project_file.display().to_string(),
            })).collect::<Vec<_>>(),
            "settings_findings": settings_findings,
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else {
        let mut out = String::new();
        agent_fmt::say!(out, "Ways Engine Status");
        agent_fmt::say!(out, "{}", agent_theme::underline("=================="));
        agent_fmt::say!(out);
        agent_fmt::say!(out, "Install:   {}", install_line());
        agent_fmt::say!(out);

        // Engine & language
        agent_fmt::say!(out, "Engine:    {engine}");
        agent_fmt::say!(out, "Gate:      {}", gate_line());
        let (unset, sessions, profiles) = judge_state();
        for line in judge_text(&unset, &sessions, &profiles) {
            agent_fmt::say!(out, "{line}");
        }
        agent_fmt::say!(out, "Language:  {output_language}");
        agent_fmt::say!(out);

        // Binaries
        agent_fmt::say!(out, "Binaries:");
        if let Ok(exe) = std::env::current_exe() {
            agent_fmt::say!(out, "  ways:      {}", exe.display());
        }
        if let Some(ref embed) = way_embed {
            agent_fmt::say!(out, "  way-embed: {}", binary_with_version(embed));
        } else {
            agent_fmt::say!(out, "  way-embed: not found");
        }
        agent_fmt::say!(out, "  ways-mcp:  {}", mcp_binary_line());
        match crate::cmd::agent::resolve() {
            Some(p) => agent_fmt::say!(out, "  ways-agent: {}", p.display()),
            None => agent_fmt::say!(out, "  ways-agent: not found — the relevance gate is off until `ways manage update --commit` installs it"),
        }
        // The install summary above uses each target's activation plan.
        // These two extra probes read Claude Code's registration files.
        for t in install_targets().0.iter().filter(|t| t.is_active_claude_code()) {
            agent_fmt::say!(out, "  mcp:       {} in {}", mcp_registration(&t.dir()), t.path);
            for line in crate::cmd::mods::status_lines(&t.dir(), &t.config_path()) {
                agent_fmt::say!(out, "  mod:       {line} in {}", t.path);
            }
        }
        agent_fmt::say!(out);

        // Model
        let model_status = if model_exists { "OK" } else { "MISSING" };
        agent_fmt::say!(out, "Model:     {} ({})", model_path.display(), model_status);

        // Corpus
        if corpus_exists {
            let note = if corpus_embedded < corpus_count {
                " — entries without embeddings match on keywords only; run `ways corpus`"
            } else {
                ""
            };
            agent_fmt::say!(out, 
                "Corpus:    {} ({} entries, {} embedded){}",
                corpus_path.display(),
                corpus_count,
                corpus_embedded,
                note
            );
            // The last build did not fully embed: the corpus above may be
            // a kept earlier one, so its counts can look healthy (#645).
            let last_embedded = manifest
                .as_ref()
                .and_then(|m| m["embedded"].as_bool())
                .unwrap_or(true);
            if !last_embedded {
                let reason = manifest
                    .as_ref()
                    .and_then(|m| m["reason"].as_str())
                    .unwrap_or("reason not recorded");
                agent_fmt::say!(out, "           last build did not fully embed: {reason}; run `ways corpus`");
            }
        } else {
            agent_fmt::say!(out, "Corpus:    MISSING — run `ways corpus` to generate");
        }

        // Dual corpus status
        let en_corpus = xdg_cache.join("ways-corpus-en.jsonl");
        let multi_corpus = xdg_cache.join("ways-corpus-multi.jsonl");
        let multi_model_path = xdg_cache.join(crate::paths::MULTI_MODEL);
        let en_count = if en_corpus.is_file() { count_lines(&en_corpus) } else { 0 };
        let multi_count = if multi_corpus.is_file() { count_lines(&multi_corpus) } else { 0 };
        if en_count > 0 || multi_count > 0 {
            agent_fmt::say!(out, "  EN corpus:    {} ways", en_count);
            agent_fmt::say!(out, "  Multi corpus: {} ways", multi_count);
            if multi_count > 0 && !multi_model_path.is_file() {
                agent_fmt::say!(out, "  ⚠ {} multilingual ways but model missing — run: make setup", multi_count);
            }
        }

        if corpus_exists {
            agent_fmt::say!(out, "{}", sidecar_line(&sidecar));
        }

        // Calibration (ADR-156): without it the semantic lane cannot fire.
        if corpus_exists {
            match cal_en_auc {
                Some(auc) => {
                    let multi = cal_multi_auc
                        .map(|a| format!(", multi AUC {a:.3}"))
                        .unwrap_or_default();
                    agent_fmt::say!(out, "Calibration: EN AUC {auc:.3}{multi}");
                }
                None => agent_fmt::say!(out, 
                    "Calibration: MISSING — semantic lane disabled (keyword-only); run `ways corpus`"
                ),
            }
        }
        agent_fmt::say!(out);

        // Ways
        agent_fmt::say!(out, "Builtin ways: {} total, {} semantic", builtin_total, builtin_semantic);
        if user_total > 0 {
            agent_fmt::say!(out, "User ways: {} total, {} semantic", user_total, user_semantic);
        }

        if !disabled.is_empty() {
            agent_fmt::say!(out, "Disabled domains: {}", disabled.join(", "));
        }
        if !disabled_ways.is_empty() {
            agent_fmt::say!(out, "Disabled ways:    {} (project scope, ADR-131; `dir/**` covers every way under `dir`)", disabled_ways.join(", "));
            let on = &enabled_ways;
            if !on.is_empty() {
                agent_fmt::say!(out, "Enabled:          {} (overrides a broader disabling pattern)", on.join(", "));
            }
        }
        if !toggles_checked {
            agent_fmt::say!(out, "Way toggles: not checked, because the shipped ways were not found");
        }
        if !unmatched.is_empty() {
            let keys: Vec<String> = unmatched
                .iter()
                .map(|u| match &u.nearest {
                    Some(n) => format!("{}, nearest {n}", u.key),
                    None => u.key.clone(),
                })
                .collect();
            agent_fmt::say!(out, "Toggles naming no way: {} in {} switch nothing", keys.join("; "), project_file.display());
        }
        if !settings_findings.is_empty() {
            agent_fmt::say!(out, "Settings:  {} finding(s); `ways settings lint` lists them, `ways settings fix <section>` repairs one", settings_findings.len());
            for f in &settings_findings {
                agent_fmt::say!(out, "  {f}");
            }
        }
        agent_fmt::say!(out);

        // Projects
        if !projects.is_empty() {
            agent_fmt::say!(out, "Projects:");
            for proj in &projects {
                let path = proj["path"].as_str().unwrap_or("?");
                let count = proj["ways_count"].as_u64().unwrap_or(0);
                // Shorten home prefix
                let display = path.replace(&home_dir().display().to_string(), "~");
                agent_fmt::say!(out, "  {display}: {count} ways");
            }
        } else {
            agent_fmt::say!(out, "Projects: none in manifest");
        }
        agent_fmt::print_block(&out);
    }

    Ok(())
}

fn count_ways(dir: &Path) -> (usize, usize) {
    let mut total = 0;
    let mut semantic = 0;

    for path in crate::scanner::md_files(dir, crate::scanner::MdKind::Ways) {
        let content = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        if !crate::frontmatter::opens_with_fence(&content) {
            continue;
        }

        total += 1;

        // Semantic way: description + vocabulary in its frontmatter (a body
        // line never counts).
        if let Some((fm, _)) = crate::frontmatter::split(&content) {
            let has = |f: &str| fm.lines().any(|l| l.starts_with(f));
            if has("description:") && has("vocabulary:") {
                semantic += 1;
            }
        }
    }

    (total, semantic)
}

/// ADR-701 §7: which state body confirmation runs in, and why it dropped.
pub(crate) fn sidecar_line(state: &Result<(usize, usize), crate::cmd::scan::sidecar::Fallback>) -> String {
    match state {
        Ok((ways, sections)) => format!("Body sidecar: in use ({ways} ways, {sections} sections)"),
        Err(why) => format!("Body sidecar: not used, confirmation embeds per call — {why}"),
    }
}

fn sidecar_json(state: &Result<(usize, usize), crate::cmd::scan::sidecar::Fallback>) -> serde_json::Value {
    match state {
        Ok((ways, sections)) => json!({ "used": true, "ways": ways, "sections": sections }),
        Err(why) => json!({ "used": false, "reason": why.to_string() }),
    }
}

fn count_lines(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .map(|c| c.lines().filter(|l| !l.is_empty()).count())
        .unwrap_or(0)
}

use crate::util::home_dir;

/// The install state (ADR-184 item 1): installed and inactive, or active with
/// the targets and their converged state.
fn install_targets() -> (Vec<crate::config::Target>, bool) {
    let project_dir = crate::util::project_dir();
    let cfg = crate::config::Config::load(&project_dir);
    (cfg.targets(), cfg.targets_explicit())
}

fn install_line() -> String {
    let (targets, explicit) = install_targets();
    install_summary(&targets, explicit)
}

/// The Install line: a one-line summary that points to `ways manage target
/// list` for the per-target detail (ADR-509 §6).
fn install_summary(targets: &[crate::config::Target], explicit: bool) -> String {
    let enabled: Vec<&crate::config::Target> = targets.iter().filter(|t| t.enabled).collect();
    if enabled.is_empty() {
        return "installed, inactive (no enabled target; `ways manage target add <dir> --commit` activates one)".to_string();
    }
    let names: Vec<String> = enabled
        .iter()
        .map(|t| format!("{} [{}]", t.path, crate::cmd::target::state(t)))
        .collect();
    format!(
        "active, {} of {} target{} enabled: {}{}; `ways manage target list` shows each",
        enabled.len(),
        targets.len(),
        if targets.len() == 1 { "" } else { "s" },
        names.join(", "),
        if explicit { "" } else { " (implicit)" }
    )
}

fn install_json() -> serde_json::Value {
    let (targets, explicit) = install_targets();
    let any_enabled = targets.iter().any(|t| t.enabled);
    json!({
        "state": if any_enabled { "active" } else { "installed" },
        "explicit": explicit,
        "targets": targets.iter().map(|t| json!({
            "path": t.path,
            "harness": t.harness_name(),
            "enabled": t.enabled,
            "observe": t.observes(),
            "state": crate::cmd::target::state(t),
            "mcp_command": if t.is_claude_code() {
                crate::cmd::mcp_register::status(&t.dir(), &harness_claude::projection_root())
            } else { None },
            "mods": if t.is_active_claude_code() { crate::cmd::mods::status_json(&t.dir(), &t.config_path()) } else { serde_json::Value::Null },
        })).collect::<Vec<_>>(),
    })
}

/// `bin` with what its `--version` prints, if it answers.
fn version_of(bin: &Path) -> Option<String> {
    let out = super::proc::retry_if_busy(|| std::process::Command::new(bin).arg("--version").output()).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn binary_with_version(bin: &Path) -> String {
    match version_of(bin) {
        Some(v) => format!("{} ({v})", bin.display()),
        None => bin.display().to_string(),
    }
}

/// The installed ways-mcp and its version: what new sessions start. A running
/// session reports its own server's version through `ways_status`.
fn mcp_binary_line() -> String {
    let bin = crate::paths::data_root().join("bin").join("ways-mcp");
    match version_of(&bin) {
        Some(v) => format!("{} ({v})", bin.display()),
        None => "not installed (`make ways-mcp` in the app directory, or `ways manage update --commit`)".to_string(),
    }
}

/// Findings in the live settings files: ways' and the agent's.
fn settings_findings() -> Vec<String> {
    let project = crate::util::project_dir();
    let mut layers = ways_core::settings::layers(std::path::Path::new(&project));
    layers.extend(ways_agent_core::settings::layers());
    layers.iter().filter(|l| l.present).flat_map(|l| l.findings.iter().map(|f| f.to_string())).collect()
}

/// Whether a target has the agent-ways MCP server registered.
fn mcp_registration(dir: &std::path::Path) -> String {
    match crate::cmd::mcp_register::status(dir, &harness_claude::projection_root()) {
        Some(cmd) => format!("{} → {cmd}", crate::cmd::mcp_register::SERVER),
        None => format!("{} not registered (`ways manage repair --commit` registers it)", crate::cmd::mcp_register::SERVER),
    }
}

/// The relevance gate's settings (ADR-196), read without touching the key.
/// Hooks gate only on the key file (ADR-502 §6), so that is the key reported.
fn gate_settings() -> Result<Option<(ways_agent_core::profile::Settings, Option<std::path::PathBuf>)>> {
    use ways_agent_core::{keys, profile};
    let user = profile::UserLayer::load(&profile::user_layer_path())?;
    let settings = profile::resolve(&user, |p| keys::locate_file(p).is_some())?;
    Ok(settings.map(|s| {
        let file = keys::locate_file(s.profile.provider);
        (s, file)
    }))
}

/// The key file's last check, when it still describes the file and model.
fn file_check(
    provider: ways_agent_core::profile::Provider,
    file: &Path,
    model: &str,
) -> Option<ways_agent_core::keys::CheckRecord> {
    let source = ways_agent_core::keys::Source::File(file.to_path_buf());
    ways_agent_core::keys::last_check(provider).filter(|r| r.describes(&source, model))
}

/// The variable holding a key that hooks never see: set, with no key file.
fn env_only(provider: ways_agent_core::profile::Provider) -> Option<&'static str> {
    use ways_agent_core::keys;
    provider.key_env().filter(|_| keys::env_set(provider) && keys::locate_file(provider).is_none())
}

/// What the gate line says of the engine's key file.
fn key_phrase(file: Option<&Path>, check: Option<&str>, env_only: Option<&str>) -> String {
    match (file, check) {
        (Some(path), Some("valid")) => format!("key from {}, checked valid", path.display()),
        (Some(path), Some(result)) => format!("key from {}, last check {result}: fails open", path.display()),
        (Some(path), None) => format!("key from {}, not checked yet: the agent checks it on first use", path.display()),
        (None, _) => match env_only {
            Some(var) => format!("key only in ${var}; hooks read the key file: fails open"),
            None => "no key: fails open".to_string(),
        },
    }
}

/// What the gate line says of a keyless engine (ADR-708): the ways-judge mod,
/// or the key engine that stands in without it.
fn keyless_phrase(state: &ways_agent_core::keys::Readiness) -> String {
    use ways_agent_core::keys::Readiness;
    match state {
        Readiness::Ready(..) => "the ways-judge mod judges on Claude Code's own account".to_string(),
        Readiness::Fallback(p, _) => format!("ways-judge mod not enabled: the {p} key engine judges instead"),
        Readiness::Unverified(p, None) => format!("ways-judge mod not enabled: the {p} key stands in, not checked yet"),
        Readiness::Unverified(p, Some(r)) => format!("ways-judge mod not enabled: the {p} key stands in, last check {r}: fails open"),
        Readiness::Off => "gate.mode off".to_string(),
        Readiness::ModDisabled => {
            format!("ways-judge mod disabled and no key: fails open (`{}`)", crate::cmd::judge::enable_command())
        }
        Readiness::NoMod | Readiness::NoKey(_) => {
            "no ways-judge mod and no key: fails open (`ways judge-setup` installs the mod or adds a key)".to_string()
        }
        Readiness::Config(e) => format!("agent.yaml does not load: {e}"),
    }
}

fn gate_line() -> String {
    use ways_agent_core::profile::Provider;
    match gate_settings() {
        Err(e) => format!("config error: {e:#}"),
        Ok(None) => match Provider::ALL.into_iter().find_map(|p| env_only(p).map(|v| (p, v))) {
            Some((p, var)) => format!("off — key only in ${var}; hooks read the key file (`ways agent key add --provider {p}`)"),
            None => "off — no key (`ways agent key add --provider anthropic`)".to_string(),
        },
        Ok(Some((s, file))) => {
            let p = s.profile.provider;
            let key = if p.keyless() {
                keyless_phrase(&crate::cmd::judge::readiness())
            } else {
                let check = file.as_deref().and_then(|f| file_check(p, f, &s.profile.model));
                key_phrase(file.as_deref(), check.as_ref().map(|r| r.result.as_str()), env_only(p))
            };
            format!(
                "{} — {} {} at threshold {}, {key}",
                s.mode.as_str(),
                s.profile.provider,
                s.profile.model,
                s.profile.threshold
            )
        }
    }
}

/// What the judge lines report (ADR-708 §8): the engine an unset
/// `gate.engine` resolves to, the live sessions with their resolutions, and
/// the profiles, for their display names.
fn judge_state() -> (String, Vec<ways_agent_core::live::LiveSession>, std::collections::BTreeMap<String, ways_agent_core::profile::Profile>) {
    use ways_agent_core::{keys, live, profile};
    let user = profile::UserLayer::load_with_findings(&profile::user_layer_path()).map(|(u, _)| u).unwrap_or_default();
    let profiles = profile::profiles(&user);
    let unset = live::unset_engine_line(&profiles, |p| keys::locate_file(p).is_some());
    (unset, live::live_sessions(&crate::cmd::judge::session_dirs()), profiles)
}

/// The lines under the Gate line: the unset engine, then each live session's
/// engine and why, which for a session with no engine names the remedy.
fn judge_text(
    unset: &str,
    sessions: &[ways_agent_core::live::LiveSession],
    profiles: &std::collections::BTreeMap<String, ways_agent_core::profile::Profile>,
) -> Vec<String> {
    let mut out = vec![format!("           unset engine resolves to {unset}")];
    if sessions.is_empty() {
        out.push("Sessions:  none live".to_string());
    }
    for (i, s) in sessions.iter().enumerate() {
        let head = if i == 0 { "Sessions:  " } else { "           " };
        out.push(format!("{head}{}", ways_agent_core::live::session_line(s, profiles)));
    }
    out
}

fn judge_json() -> serde_json::Value {
    let (unset, sessions, _) = judge_state();
    json!({
        "unset_engine": unset,
        "sessions": sessions.iter().map(|s| json!({
            "session": s.session,
            // True only for a resolution the session holds in its judge state.
            "held": s.held,
            "engine": s.engine.as_ref().and_then(|e| e.resolution.engine.clone()),
            "reason": s.engine.as_ref().map(|e| e.resolution.reason.clone()),
            "provider": s.engine.as_ref().and_then(|e| e.provider).map(|p| p.as_str()),
        })).collect::<Vec<_>>(),
    })
}

fn gate_json() -> serde_json::Value {
    match gate_settings() {
        Err(e) => json!({ "error": format!("{e:#}") }),
        Ok(None) => json!({
            "mode": "off",
            "reason": "no key",
            "key_only_in_env": ways_agent_core::profile::Provider::ALL.into_iter().find_map(env_only),
        }),
        Ok(Some((s, file))) => json!({
            "mode": s.mode.as_str(),
            "engine": s.engine,
            "provider": s.profile.provider.as_str(),
            "model": s.profile.model,
            "threshold": s.profile.threshold,
            "key_check": file.as_deref().and_then(|f| file_check(s.profile.provider, f, &s.profile.model)).map(|r| r.result),
            "key_source": file.map(|f| f.display().to_string()),
            "key_only_in_env": env_only(s.profile.provider),
            "judge": s.profile.provider.keyless().then(|| keyless_phrase(&crate::cmd::judge::readiness())),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{install_summary, keyless_phrase, sidecar_json, sidecar_line};

    #[test]
    fn a_keyless_engine_is_never_told_to_add_its_own_key() {
        use ways_agent_core::keys::Readiness;
        use ways_agent_core::profile::{Mode, Provider};
        assert!(keyless_phrase(&Readiness::Ready(Provider::ClaudeCode, Mode::Enforce)).contains("ways-judge mod judges"));
        assert!(keyless_phrase(&Readiness::Fallback(Provider::Anthropic, Mode::Enforce)).contains("the anthropic key engine judges instead"));
        let none = keyless_phrase(&Readiness::NoMod);
        assert!(none.contains("no ways-judge mod and no key") && none.contains("ways judge-setup"), "{none}");
        for state in [Readiness::NoMod, Readiness::Unverified(Provider::Openrouter, None)] {
            assert!(!keyless_phrase(&state).contains("--provider claude-code"));
        }
        assert!(keyless_phrase(&Readiness::ModDisabled).contains("disabled"));
        let config = keyless_phrase(&Readiness::Config("bad yaml".into()));
        assert_eq!(config, "agent.yaml does not load: bad yaml", "a config error is not a missing mod");
    }

    #[test]
    fn each_live_session_shows_its_engine_and_a_fallback_its_reason() {
        use ways_agent_core::engine::{resolve_session, Resolution, SessionEngine, EXPLICIT};
        use ways_agent_core::live::LiveSession;
        use ways_agent_core::profile::{shipped, Provider};
        let fell = resolve_session(Some("claude-code"), &shipped(), false, |p| p == Provider::Anthropic);
        let sessions = [
            LiveSession {
                session: "3f6c2a91-4b7e".into(),
                engine: Some(SessionEngine { resolution: Resolution { engine: Some("claude-code".into()), reason: EXPLICIT.into() }, provider: Some(Provider::ClaudeCode) }),
                held: true,
            },
            LiveSession { session: "bbbbbbbb-0000".into(), engine: Some(SessionEngine { resolution: fell, provider: Some(Provider::Anthropic) }), held: true },
        ];
        let text = super::judge_text("anthropic (Anthropic API key)", &sessions, &shipped());
        assert_eq!(
            text,
            [
                "           unset engine resolves to anthropic (Anthropic API key)",
                "Sessions:  3f6c2a91  claude-code (Claude Code internal) — explicit",
                "           bbbbbbbb  anthropic (Anthropic API key) — claude-code unavailable: no Claude Code host",
            ]
        );
        assert_eq!(super::judge_text("x", &[], &shipped())[1], "Sessions:  none live");
    }
    use crate::cmd::scan::sidecar::Fallback;
    use serde_json::json;

    #[test]
    fn the_sidecar_line_names_the_state_and_the_reason() {
        assert_eq!(sidecar_line(&Ok((137, 647))), "Body sidecar: in use (137 ways, 647 sections)");
        let incomplete = Err(Fallback::Incomplete { missing: vec!["a".into()], stale: vec!["b".into(), "c".into(), "d".into(), "e".into()] });
        assert_eq!(
            sidecar_line(&incomplete),
            "Body sidecar: not used, confirmation embeds per call — incomplete (missing a; stale b, c, d and 1 more); run `ways corpus`"
        );
        assert!(sidecar_line(&Err(Fallback::NoVectors)).ends_with("the corpus was built with a way-embed that cannot return chunk vectors, which way-embed 1.2.0 adds; `ways manage update --commit` installs it once it is published and rebuilds the corpus"));
        assert!(sidecar_line(&Err(Fallback::BuiltWithoutVectors)).ends_with("built without chunk vectors; run `ways corpus`"));
        assert!(sidecar_line(&Err(Fallback::BuildFailed("boom".into()))).ends_with("build failed: boom"));
        assert_eq!(sidecar_json(&Err(Fallback::Absent)), json!({ "used": false, "reason": "absent; run `ways corpus`" }));
        assert_eq!(sidecar_json(&Ok((1, 2))), json!({ "used": true, "ways": 1, "sections": 2 }));
    }

    use super::key_phrase;
    use std::path::Path;

    #[test]
    fn a_key_only_in_the_variable_is_named_and_never_reported_checked() {
        let line = key_phrase(None, None, Some("ANTHROPIC_API_KEY"));
        assert_eq!(line, "key only in $ANTHROPIC_API_KEY; hooks read the key file: fails open");
        assert_eq!(key_phrase(None, None, None), "no key: fails open");
        let file = Path::new("/k/anthropic");
        assert_eq!(key_phrase(Some(file), Some("valid"), None), "key from /k/anthropic, checked valid");
        assert!(key_phrase(Some(file), Some("invalid"), None).ends_with("last check invalid: fails open"));
    }

    #[test]
    fn the_install_line_points_to_the_target_list() {
        let t = crate::config::Target { path: "/nonexistent/.claude".into(), enabled: true, harness: None, observe: None, config: None };
        assert!(install_summary(&[t], true).ends_with("; `ways manage target list` shows each"));
        assert!(install_summary(&[], true).contains("`ways manage target add <dir> --commit`"));
    }
}
