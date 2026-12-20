// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways-audit lint` — claim quality checks.

use anyhow::Result;
use serde_json::{json, Value};
use agent_theme::{paint, Role, Style};

const BOLD: Style = Style::new().bold();
const WARN: Style = Style::new().role(Role::Warn).bold();

/// The directories a relative policy URI may resolve under, in order: the app,
/// where the shipped `governance/` lives, then the project whose ways are
/// being linted, if any. The working directory is never a base, so the result
/// does not depend on where lint runs.
///
/// References:
/// - ADR-519 item 1: agent-ways keeps nothing of its own in `~/.claude`.
pub fn uri_bases(project_root: Option<&std::path::Path>) -> Vec<std::path::PathBuf> {
    let mut bases = vec![ways_core::paths::data_root()];
    bases.extend(project_root.map(std::path::Path::to_path_buf));
    bases
}

pub fn run(manifest: &Value, project_root: Option<&std::path::Path>, json_out: bool) -> Result<()> {
    let bases = uri_bases(project_root);
    let ways = match manifest["ways"].as_object() {
        Some(m) => m,
        None => {
            agent_fmt::print_block("No ways data.\n");
            return Ok(());
        }
    };

    let mut errors: Vec<(String, String)> = Vec::new();
    let mut warnings: Vec<(String, String)> = Vec::new();
    let date_re = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap();

    for (way_id, data) in ways {
        let prov = &data["provenance"];
        if prov.is_null() {
            continue;
        }

        // Check: controls exist
        let ctrl_count = prov["controls"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        if ctrl_count == 0 {
            errors.push((
                way_id.clone(),
                "claim declared but no controls listed".to_string(),
            ));
        }

        // Check: structured controls have justifications
        if let Some(controls) = prov["controls"].as_array() {
            for c in controls {
                if let Some(obj) = c.as_object() {
                    let cid = obj.get("id").and_then(|v| v.as_str()).unwrap_or("?");
                    let j_count = obj
                        .get("justifications")
                        .and_then(|v| v.as_array())
                        .map(|a| a.len())
                        .unwrap_or(0);
                    if j_count == 0 {
                        warnings.push((
                            way_id.clone(),
                            format!("control has no justifications: {cid}"),
                        ));
                    }
                }
            }

            // Check: legacy string controls
            let legacy_count = controls.iter().filter(|c| c.is_string()).count();
            if legacy_count > 0 {
                warnings.push((
                    way_id.clone(),
                    format!("{legacy_count} control(s) in legacy format (no justifications)"),
                ));
            }
        }

        // Check: policy URIs reference real files
        if let Some(policies) = prov["policy"].as_array() {
            for p in policies {
                if let Some(uri) = p["uri"].as_str() {
                    if !uri.starts_with("github://") && !uri.starts_with("http") {
                        let found = bases.iter().any(|base| base.join(uri).exists());
                        if !found {
                            errors.push((
                                way_id.clone(),
                                format!("policy URI not found: {uri}"),
                            ));
                        }
                    }
                }
            }
        }

        // Check: verified date
        match prov["verified"].as_str() {
            None => {
                warnings.push((way_id.clone(), "no verified date".to_string()));
            }
            Some(v) => {
                if !date_re.is_match(v) {
                    errors.push((
                        way_id.clone(),
                        format!("invalid verified date: {v}"),
                    ));
                }
            }
        }

        // Check: rationale
        if prov["rationale"].as_str().is_none() {
            warnings.push((way_id.clone(), "no rationale".to_string()));
        }
    }

    errors.sort();
    warnings.sort();

    let error_count = errors.len();
    let warning_count = warnings.len();

    if json_out {
        let result = json!({
            "errors": error_count,
            "warnings": warning_count,
            "passed": error_count == 0,
            "error_details": errors.iter().map(|(w, m)| json!({"way": w, "message": m})).collect::<Vec<_>>(),
            "warning_details": warnings.iter().map(|(w, m)| json!({"way": w, "message": m})).collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&result)?);
        if error_count > 0 {
            std::process::exit(1);
        }
        return Ok(());
    }

    let mut out = String::new();
    agent_fmt::say!(out);
    agent_fmt::say!(out, "{}", paint(BOLD, "Claim Lint Report"));
    agent_fmt::say!(out);

    for (way, msg) in &errors {
        agent_fmt::say!(
            out,
            "  {} [{:<28}] {}",
            paint(Role::Err, format!("{:<6}", "ERROR")), way, msg
        );
    }
    for (way, msg) in &warnings {
        agent_fmt::say!(
            out,
            "  {} [{:<28}] {}",
            paint(WARN, format!("{:<6}", "WARN")), way, msg
        );
    }

    if error_count == 0 && warning_count == 0 {
        agent_fmt::say!(out, "  {}", paint(Role::Ok, "All claim checks passed."));
    } else {
        agent_fmt::say!(out);
        agent_fmt::say!(
            out,
            "  Results: {}, {}",
            paint(Role::Err, format!("{error_count} error(s)")),
            paint(WARN, format!("{warning_count} warning(s)"))
        );
        if error_count > 0 {
            agent_fmt::say!(out, "  {}", paint(Role::Err, "Lint FAILED — errors must be resolved."));
            agent_fmt::print_block(&out);
            std::process::exit(1);
        }
    }

    agent_fmt::print_block(&out);
    Ok(())
}
