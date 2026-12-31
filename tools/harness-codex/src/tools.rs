// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Codex's tool names, mapped onto the tool inputs the ways engine
//! matches today.
//!
//! The engine's command lane matches a shell command (`Bash`, with
//! `tool_input.command`) and its file lane one path (`Edit` or `Write`, with
//! `tool_input.file_path`). Codex reports its `exec_command` as `Bash` with
//! `tool_input.command`, the shape the engine already reads, and its
//! `apply_patch` as one patch in `tool_input.command` that may name several
//! files. [`TOOLS`] says what becomes of each; [`map_tools`] applies it to
//! an event before the shared operation runs. A tool the table does not
//! name passes through unchanged, and the engine matches nothing on it.
//!
//! This table is a stand-in for the shipped catalog per harness that maps
//! native tool names onto abstract tool types; once that catalog is
//! accepted, these rows move into Codex's catalog file and this module
//! reads it.
//!
//! References:
//! - ADR-420 item 2, Inject: a tool payload is mapped through the harness's
//!   catalog, and a tool that names several files is split into one path
//!   per file before any file rule runs.
//! - ADR-706: the per-harness tool catalog this table becomes.

use crate::apply_patch_paths;
use harness_api::{HookEvent, HookEventKind};
use serde_json::json;
use std::path::{Component, Path, PathBuf};

/// What one Codex tool becomes for the ways engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    /// The tool reaches the hook under a name and an input the engine
    /// already reads.
    Same,
    /// The tool's input is an `apply_patch` patch: one event per file it
    /// touches, as `tool` with `tool_input.file_path`.
    FilePerPath { tool: &'static str },
    /// The tool's input is one the engine already reads, under the name
    /// `tool`.
    Named { tool: &'static str },
}

/// One row of the mapping: Codex's tool name in a hook payload, and what it
/// becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolMapping {
    pub native: &'static str,
    pub mapping: Mapping,
}

/// The Codex tools the ways engine reads. The first two as observed on
/// codex-cli 0.177.4 (see `tests/fixtures/README.md`).
///
/// The last is `ways_read`, by the name its hook gets for a tool of the
/// `agent-ways` MCP server. The name is read in Codex 0.180.0's source, and
/// no payload with it is captured: `core/src/tools/handlers/mcp.rs`
/// (`hook_tool_name_for`) joins the server's namespace and the tool with
/// `__`, and `codex-mcp/src/tools.rs` puts `mcp__` before the server's name
/// and turns each character but a letter, a digit and `_` into `_`. A second
/// server whose name comes out the same gets both a hash in the name; a read
/// is then not recognized, and nothing is recorded.
pub const TOOLS: [ToolMapping; 3] = [
    // `exec_command` reaches hooks as `Bash` with `tool_input.command`.
    ToolMapping { native: "Bash", mapping: Mapping::Same },
    ToolMapping { native: crate::APPLY_PATCH, mapping: Mapping::FilePerPath { tool: "Edit" } },
    ToolMapping { native: "mcp__agent_ways__ways_read", mapping: Mapping::Named { tool: "ways_read" } },
];

/// `event` as the events the ways engine reads, through [`TOOLS`].
///
/// A tool event whose tool splits per file becomes one event per path the
/// patch names, each path made absolute against the event's `cwd`, as a
/// file tool's path is in Claude Code. A patch that names no path becomes
/// no event. A tool the engine knows by another name takes that name. Every
/// other event comes back as it is.
pub fn map_tools(event: &HookEvent) -> Vec<HookEvent> {
    let (HookEventKind::PreTool { tool_name, tool_input } | HookEventKind::PostTool { tool_name, tool_input, .. }) = &event.kind else {
        return vec![event.clone()];
    };
    // The event with another tool and input, the rest of it kept.
    let with = |tool: &str, tool_input: serde_json::Value| {
        let tool_name = tool.to_string();
        let kind = match &event.kind {
            HookEventKind::PostTool { failed, .. } => HookEventKind::PostTool { tool_name, tool_input, failed: *failed },
            _ => HookEventKind::PreTool { tool_name, tool_input },
        };
        HookEvent { kind, ..event.clone() }
    };
    let mapping = TOOLS.iter().find(|t| t.native == tool_name).map_or(Mapping::Same, |t| t.mapping);
    match mapping {
        Mapping::Same => vec![event.clone()],
        Mapping::FilePerPath { tool } => apply_patch_paths(tool_input)
            .into_iter()
            .map(|path| with(tool, json!({ "file_path": absolute(&event.cwd, &path) })))
            .collect(),
        Mapping::Named { tool } => vec![with(tool, tool_input.clone())],
    }
}

/// `path` joined onto `cwd` when it is relative, with its `.` and `..`
/// steps resolved by text alone, so a path that climbs out of the project
/// (`../x`) does not read as one under it. The file need not exist.
fn absolute(cwd: &str, path: &str) -> String {
    let joined = if Path::new(path).is_absolute() || cwd.is_empty() { PathBuf::from(path) } else { Path::new(cwd).join(path) };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                // `..` at the root stays at the root; at the start of a
                // relative path it is kept.
                if !out.pop() && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::NativeId;
    use serde_json::Value;

    fn tool(name: &str, input: Value) -> HookEvent {
        HookEvent {
            session_id: NativeId::new("t").unwrap(),
            agent_id: None,
            cwd: "/work".into(),
            turn_id: Some("turn".into()),
            kind: HookEventKind::PreTool { tool_name: name.into(), tool_input: input },
        }
    }

    #[test]
    fn a_patch_becomes_one_file_event_per_path() {
        let patch = "*** Begin Patch\n*** Add File: one.txt\n+1\n*** Update File: /abs/two.md\n*** End Patch";
        let got = map_tools(&tool("apply_patch", json!({ "command": patch })));
        let paths: Vec<(&str, &Value)> = got
            .iter()
            .map(|e| match &e.kind {
                HookEventKind::PreTool { tool_name, tool_input } => (tool_name.as_str(), &tool_input["file_path"]),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(paths, [("Edit", &json!("/work/one.txt")), ("Edit", &json!("/abs/two.md"))]);
        assert!(got.iter().all(|e| e.turn_id.as_deref() == Some("turn") && e.cwd == "/work"), "the rest of the event is kept");
        assert!(map_tools(&tool("apply_patch", json!({ "command": "no patch" }))).is_empty());
    }

    #[test]
    fn a_path_is_resolved_lexically_against_the_cwd() {
        assert_eq!(absolute("/work/p", "../x.txt"), "/work/x.txt");
        assert_eq!(absolute("/work/p", "./a/../b.txt"), "/work/p/b.txt");
        assert_eq!(absolute("/work/p", "/etc/../tmp/c"), "/tmp/c");
        assert_eq!(absolute("/", "../../x"), "/x");
        assert_eq!(absolute("", "../x"), "../x");
    }

    #[test]
    fn a_tool_the_engine_already_reads_and_an_unknown_one_pass_through() {
        for e in [tool("Bash", json!({ "command": "ls" })), tool("web_search", json!({}))] {
            assert_eq!(map_tools(&e), std::slice::from_ref(&e));
        }
        let stop = HookEvent { kind: HookEventKind::Stop { stop_hook_active: false }, ..tool("Bash", json!({})) };
        assert_eq!(map_tools(&stop), std::slice::from_ref(&stop));
    }
}
