// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Claude Code's user and project settings.

use ways_core::agents::AgentConfig;

pub struct ClaudeSettings;

impl AgentConfig for ClaudeSettings {
    fn language(&self) -> Option<String> {
        ways_core::util::env_project_dir()
            .and_then(|dir| read_language_from_json(&std::path::Path::new(&dir).join(".claude/settings.json")))
            .or_else(|| read_language_from_json(&crate::settings_json()))
    }

    fn enabled_plugins(&self, project: &std::path::Path) -> Vec<String> {
        let project = project.join(".claude");
        enabled_plugins(&[
            crate::current_config_dir().join("settings.json"),
            project.join("settings.json"),
            project.join("settings.local.json"),
        ])
    }
}

fn read_language_from_json(path: &std::path::Path) -> Option<String> {
    let content = std::fs::read_to_string(path).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&content).ok()?;
    parsed
        .get("language")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Plugins enabled across Claude Code's settings layers, later layers
/// overriding earlier ones per plugin: the `enabledPlugins` map, whose `true`
/// entries are what `claude plugin list` reports as enabled. Read from the
/// files, so no macro spawns the Node CLI to ask.
fn enabled_plugins(layers: &[std::path::PathBuf]) -> Vec<String> {
    let mut state = std::collections::BTreeMap::new();
    for layer in layers {
        let Ok(text) = std::fs::read_to_string(layer) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(map) = v.get("enabledPlugins").and_then(|m| m.as_object()) {
            for (id, on) in map {
                state.insert(id.clone(), on.as_bool() == Some(true));
            }
        }
    }
    state.into_iter().filter(|(_, on)| *on).map(|(id, _)| id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_plugins_layer_later_files_over_earlier() {
        let dir = std::env::temp_dir().join(format!("ways-plugins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let user = dir.join("user.json");
        let project = dir.join("project.json");
        std::fs::write(&user, r#"{"enabledPlugins":{"a@m":true,"b@m":true,"c@m":false}}"#).unwrap();
        std::fs::write(&project, r#"{"enabledPlugins":{"b@m":false,"c@m":true}}"#).unwrap();
        let got = enabled_plugins(&[user, dir.join("missing.json"), project]);
        assert_eq!(got, vec!["a@m".to_string(), "c@m".to_string()]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
