// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Codex's local plugin supplies hooks and MCP. Its CLI owns config.toml
//! and the operator reviews each hook through Ways or /hooks.
//!
//! References:
//! - ADR-520 item 3

use harness_api::activation::*;
use harness_api::HarnessKind;
use serde_json::{json, Value};
use std::path::Path;

pub const EVENTS: &[&str] = &["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop"];

fn args(words: &str) -> Vec<String> {
    words.split_whitespace().map(String::from).collect()
}

fn file(path: &str, content: Value) -> BundleFile {
    BundleFile { path: path.into(), content: content.to_string() }
}

pub fn spec(app: &Path, home: &Path, user: &Path) -> ActivationSpec {
    let descriptor = HarnessKind::Codex.registered();
    let config = home.join("config.toml").display().to_string();
    let roots = activation_core::template::Roots::of_app(app);
    let command = roots.command(&format!("{{bin}}/{}", super::HOST_NAME));
    let mut hooks = json!({});
    for event in EVENTS {
        hooks[*event] = json!([{"hooks":[{"type":"command", "command":command, "timeout":10}]}]);
    }
    let files = vec![
        file(".agents/plugins/marketplace.json", json!({
            "name":"agent-ways", "plugins":[{
                "name":"agent-ways", "source":{"source":"local","path":"./plugins/agent-ways"},
                "policy":{"installation":"AVAILABLE","authentication":"ON_INSTALL"}
            }]
        })),
        file("plugins/agent-ways/.codex-plugin/plugin.json", json!({
            "name":"agent-ways","version":"{version}","description":"Ways guidance, Attend messages and Ways lookups"
        })),
        file("plugins/agent-ways/hooks/hooks.json", json!({"hooks": hooks})),
        file("plugins/agent-ways/.mcp.json", json!({"mcpServers":{"agent-ways":{
            "command":roots.plain("{bin}/ways-mcp"),"args":[]
        }}})),
    ];
    let plugin = Extension {
        id: "agent-ways".into(), marketplace: "agent-ways".into(),
        bundle: Bundle::Rendered { files, version: "2.1.0-aw{hash}".into() },
        program: descriptor.program.into(),
        env: vec![EnvVar { name: descriptor.home.var.unwrap().into(), value: home.display().to_string() }],
        listed: "{id}@{marketplace}".into(),
        // An authenticated CLI may consult remote marketplaces for an
        // unfiltered list. This local plugin only needs its own scope.
        list: Listing { args: args("plugin list --marketplace {marketplace} --json"), array: "/installed".into(), key: "/pluginId".into(), value: "/version".into() },
        markets: Listing { args: args("plugin marketplace list --json"), array: "/marketplaces".into(), key: "/name".into(), value: "/root".into() },
        // Adding an installed plugin updates it in place. Removing first
        // makes Codex delete the user's per-tool choices with the plugin.
        add: args("plugin add {listed}"), remove: args("plugin remove {listed}"),
        update: Some(args("plugin add {listed}")),
        market_add: args("plugin marketplace add {dir}"), market_remove: args("plugin marketplace remove {marketplace}"),
        writes: Some(config.clone()), floor: None,
        review_hooks: EVENTS.iter().map(|s| s.to_string()).collect(),
    };
    ActivationSpec {
        harness: descriptor.harness, protocol: PROTOCOL_VERSION,
        home: home.display().to_string(), app: app.display().to_string(), bin: roots.bin.display().to_string(),
        items: vec![
            ItemKind::Extension(plugin).into(),
            ItemKind::Link { path: user.join(".agents/skills").display().to_string(), folder: "skills".into() }.into(),
            ItemKind::Protect { document: Document { path: config.clone(), format: Format::Toml }, pointer: "/hooks/state".into() }.into(),
        ],
        running: Running {
            programs: vec![Program { program: descriptor.program.into(), package: descriptor.package.into() }],
            writes: vec![config],
            // This package updater survives `codex app-server daemon stop`.
            // The actual server and interactive clients still block writes.
            exclude: vec![format!("{} app-server daemon pid-update-loop", descriptor.program)],
        },
        review: Some("/hooks".into()),
    }
}
