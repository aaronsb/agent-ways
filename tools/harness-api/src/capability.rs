// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What a harness offers that a feature relies on, and how well.

use crate::HarnessKind;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Something a harness offers that an agent-ways feature relies on, such
/// as a prompt hook or a skills folder. One variant per facility in
/// `docs/reference/features.yaml`, under the same name
/// ([`Facility::as_str`]); `features check` fails when the two lists differ.
///
/// References:
/// - ADR-520 item 7: the capability declaration.
/// - ADR-521 item 2: the last five rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Facility {
    HookSessionStart,
    HookPrompt,
    HookPreTool,
    HookPostTool,
    HookStop,
    HookPreCompact,
    HookSubagentStart,
    HookTaskCreated,
    HookIf,
    Mod,
    PluginInstall,
    Mcp,
    McpRegister,
    McpChannel,
    Transcript,
    SessionRegistry,
    PromptCache,
    CompactionControl,
    ModelCall,
    SettingsMerge,
    SkillsDir,
    AgentsDir,
    CommandsDir,
    ThemesDir,
    Statusline,
    TaskList,
    MemoryDir,
    HarnessTools,
    CompactionSignal,
    TokenPosition,
    IdleWake,
    MessageQueue,
    HookBackground,
}

impl Facility {
    /// Every facility, in the order `features.yaml` lists them.
    pub const ALL: [Facility; 33] = [
        Facility::HookSessionStart,
        Facility::HookPrompt,
        Facility::HookPreTool,
        Facility::HookPostTool,
        Facility::HookStop,
        Facility::HookPreCompact,
        Facility::HookSubagentStart,
        Facility::HookTaskCreated,
        Facility::HookIf,
        Facility::Mod,
        Facility::PluginInstall,
        Facility::Mcp,
        Facility::McpRegister,
        Facility::McpChannel,
        Facility::Transcript,
        Facility::SessionRegistry,
        Facility::PromptCache,
        Facility::CompactionControl,
        Facility::ModelCall,
        Facility::SettingsMerge,
        Facility::SkillsDir,
        Facility::AgentsDir,
        Facility::CommandsDir,
        Facility::ThemesDir,
        Facility::Statusline,
        Facility::TaskList,
        Facility::MemoryDir,
        Facility::HarnessTools,
        Facility::CompactionSignal,
        Facility::TokenPosition,
        Facility::IdleWake,
        Facility::MessageQueue,
        Facility::HookBackground,
    ];

    /// The facility's key in `features.yaml`, such as `hook:prompt`.
    pub fn as_str(self) -> &'static str {
        match self {
            Facility::HookSessionStart => "hook:session-start",
            Facility::HookPrompt => "hook:prompt",
            Facility::HookPreTool => "hook:pre-tool",
            Facility::HookPostTool => "hook:post-tool",
            Facility::HookStop => "hook:stop",
            Facility::HookPreCompact => "hook:pre-compact",
            Facility::HookSubagentStart => "hook:subagent-start",
            Facility::HookTaskCreated => "hook:task-created",
            Facility::HookIf => "hook-if",
            Facility::Mod => "mod",
            Facility::PluginInstall => "plugin-install",
            Facility::Mcp => "mcp",
            Facility::McpRegister => "mcp-register",
            Facility::McpChannel => "mcp-channel",
            Facility::Transcript => "transcript",
            Facility::SessionRegistry => "session-registry",
            Facility::PromptCache => "prompt-cache",
            Facility::CompactionControl => "compaction-control",
            Facility::ModelCall => "model-call",
            Facility::SettingsMerge => "settings-merge",
            Facility::SkillsDir => "skills-dir",
            Facility::AgentsDir => "agents-dir",
            Facility::CommandsDir => "commands-dir",
            Facility::ThemesDir => "themes-dir",
            Facility::Statusline => "statusline",
            Facility::TaskList => "task-list",
            Facility::MemoryDir => "memory-dir",
            Facility::HarnessTools => "harness-tools",
            Facility::CompactionSignal => "compaction-signal",
            Facility::TokenPosition => "token-position",
            Facility::IdleWake => "idle-wake",
            Facility::MessageQueue => "message-queue",
            Facility::HookBackground => "hook-background",
        }
    }

    /// The facility in a few plain words, for a message that says a
    /// harness lacks it.
    pub fn phrase(self) -> &'static str {
        match self {
            Facility::HookSessionStart => "a session-start hook",
            Facility::HookPrompt => "a prompt hook",
            Facility::HookPreTool => "a hook before a tool call",
            Facility::HookPostTool => "a hook after a tool call",
            Facility::HookStop => "a hook at the end of a turn",
            Facility::HookPreCompact => "a hook before a compaction",
            Facility::HookSubagentStart => "a hook when a subagent starts",
            Facility::HookTaskCreated => "a hook when a task is created",
            Facility::HookIf => "a condition on a hook entry",
            Facility::Mod => "a plugin module API",
            Facility::PluginInstall => "plugin installation",
            Facility::Mcp => "MCP servers",
            Facility::McpRegister => "MCP server registration",
            Facility::McpChannel => "MCP channel delivery",
            Facility::Transcript => "session transcripts agent-ways can read",
            Facility::SessionRegistry => "a record of running sessions",
            Facility::PromptCache => "a prompt cache",
            Facility::CompactionControl => "compaction control",
            Facility::ModelCall => "model calls on the session's credentials",
            Facility::SettingsMerge => "a settings file agent-ways merges into",
            Facility::SkillsDir => "a skills folder",
            Facility::AgentsDir => "a subagents folder",
            Facility::CommandsDir => "a slash commands folder",
            Facility::ThemesDir => "a themes folder",
            Facility::Statusline => "a command-driven status line",
            Facility::TaskList => "a task list",
            Facility::MemoryDir => "a memory folder",
            Facility::HarnessTools => "the built-in tools a skill names",
            Facility::CompactionSignal => "a report that a session was compacted",
            Facility::TokenPosition => "the session's token count",
            Facility::IdleWake => "a way to start a turn in an idle session",
            Facility::MessageQueue => "a queue for a busy or closed session",
            Facility::HookBackground => "a hook that does not hold up the tool",
        }
    }
}

impl std::fmt::Display for Facility {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Facility {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Facility::ALL.into_iter().find(|f| f.as_str() == s).ok_or_else(|| format!("unknown facility {s:?}"))
    }
}

impl Serialize for Facility {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Facility {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// How well a harness offers a facility. A reason says, in plain words,
/// what is missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported,
    Partial(&'static str),
    Unsupported(&'static str),
    /// Nobody has checked this harness for the facility yet.
    Unknown,
}

impl Support {
    /// The word `features.yaml`'s check compares: `supported`, `partial`,
    /// `unsupported` or `unknown`.
    pub fn word(self) -> &'static str {
        match self {
            Support::Supported => "supported",
            Support::Partial(_) => "partial",
            Support::Unsupported(_) => "unsupported",
            Support::Unknown => "unknown",
        }
    }

    /// The reason a partial or unsupported facility carries.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Support::Partial(r) | Support::Unsupported(r) => Some(r),
            Support::Supported | Support::Unknown => None,
        }
    }
}

/// An operation needs a facility the harness declares unsupported. No
/// operation falls back to another harness's behaviour; it returns this,
/// and the command line prints it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub harness: HarnessKind,
    pub facility: Facility,
    pub reason: String,
}

impl std::fmt::Display for Unsupported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = self.harness.registered().name;
        write!(f, "{name} does not offer {} ({}): {}", self.facility.phrase(), self.facility, self.reason)
    }
}

impl std::error::Error for Unsupported {}

/// Claude Code's facilities. agent-ways was built on Claude Code, and
/// `features.yaml`'s Claude Code column is checked against it.
///
/// References:
/// - ADR-406 item 6: attend uses none of Claude Code's own messaging between
///   sessions.
/// - Claude Code subagents documentation, "Auto-compaction",
///   <https://code.claude.com/docs/en/sub-agents.md>: a subagent compacts on
///   its own, recorded in its own transcript.
pub(crate) fn claude_code(f: Facility) -> Support {
    match f {
        Facility::HookSessionStart
        | Facility::HookPrompt
        | Facility::HookPreTool
        | Facility::HookPostTool
        | Facility::HookStop
        | Facility::HookPreCompact
        | Facility::HookSubagentStart
        | Facility::HookTaskCreated
        | Facility::HookIf
        | Facility::Mod
        | Facility::PluginInstall
        | Facility::Mcp
        | Facility::McpRegister
        | Facility::McpChannel
        | Facility::Transcript
        | Facility::SessionRegistry
        | Facility::PromptCache
        | Facility::CompactionControl
        | Facility::ModelCall
        | Facility::SettingsMerge
        | Facility::SkillsDir
        | Facility::AgentsDir
        | Facility::CommandsDir
        | Facility::ThemesDir
        | Facility::Statusline
        | Facility::TaskList
        | Facility::MemoryDir
        | Facility::HarnessTools
        | Facility::TokenPosition
        | Facility::IdleWake
        | Facility::HookBackground => Support::Supported,
        Facility::CompactionSignal => {
            Support::Partial("SessionStart reports the main conversation's compaction as its source; a subagent compacts on its own, and Claude Code's documentation does not say that any hook reports it")
        }
        Facility::MessageQueue => {
            Support::Partial("Claude Code's own cross-session messages queue for a live session, and attend does not use them; nothing is known to hold a message for a closed session")
        }
    }
}

/// Codex's facilities, as far as codex-cli 0.178.0 was read and observed.
/// A facility nobody has checked is unknown. The last five rows were read in
/// Codex 0.180.0's source and hooks documentation, not observed:
/// `core/src/hook_runtime.rs`, `hooks/src/events/model_request.rs`,
/// `hooks/src/engine/command_runner.rs` and
/// `app-server-protocol/src/protocol/common.rs`.
///
/// References:
/// - ADR-520's basis: what was read and observed of codex-cli 0.178.0.
/// - ADR-521 item 2: the features an adapter reports.
/// - Codex hooks documentation, "Common input fields", "PreModelRequest and
///   PostModelRequest" and "Run hooks in the background",
///   <https://learn.chatgpt.com/docs/hooks>.
pub(crate) fn codex(f: Facility) -> Support {
    match f {
        Facility::HookSessionStart
        | Facility::HookPrompt
        | Facility::HookPreTool
        | Facility::HookPostTool
        | Facility::HookStop
        | Facility::PluginInstall
        | Facility::Mcp
        | Facility::McpRegister
        | Facility::Statusline
        | Facility::SkillsDir
        | Facility::HookBackground => Support::Supported,
        Facility::CompactionSignal => Support::Partial("SessionStart reports the main thread's compaction as its source; a subagent's own runs PostCompact with its agent_id, and agent-ways registers no hook for that"),
        Facility::TokenPosition => {
            Support::Partial("Codex gives token counts only to a PostModelRequest hook, without the window's size, and agent-ways registers none; Codex says the format of the transcript, which holds both, may change")
        }
        Facility::IdleWake if cfg!(target_os = "linux") => {
            Support::Partial("the local app server's turn/start wakes an idle thread; agent-ways uses it on Linux, for one interactive terminal it can identify")
        }
        Facility::IdleWake => Support::Unsupported("agent-ways identifies the Codex terminal it may wake through /proc, which only Linux has"),
        Facility::MessageQueue => {
            Support::Partial("the app server's thread/queue methods, marked experimental, hold a message and start a turn for it once the thread is idle; attend keeps messages in its own inbox, since a queued one costs a turn of its own and the terminal does not show it")
        }
        Facility::HookPreCompact => {
            Support::Partial("PreCompact honours systemMessage and can stop the compaction, but cannot supply the compaction instructions")
        }
        Facility::HookSubagentStart
        | Facility::HookTaskCreated
        | Facility::HookIf
        | Facility::Mod
        | Facility::McpChannel
        | Facility::Transcript
        | Facility::SessionRegistry
        | Facility::PromptCache
        | Facility::CompactionControl
        | Facility::ModelCall
        | Facility::SettingsMerge
        | Facility::AgentsDir
        | Facility::CommandsDir
        | Facility::ThemesDir
        | Facility::TaskList
        | Facility::MemoryDir
        | Facility::HarnessTools => Support::Unknown,
    }
}

/// Every harness's facility table, as `ways harness capabilities --json`
/// prints it and `docs/scripts/features check` reads it: the facility
/// names in order, and per harness each facility's support word and
/// reason.
pub fn capabilities_json() -> serde_json::Value {
    let harnesses: Vec<serde_json::Value> = crate::REGISTRY
        .iter()
        .map(|d| {
            let table: serde_json::Map<String, serde_json::Value> = Facility::ALL
                .iter()
                .map(|f| {
                    let s = d.support(*f);
                    let mut cell = serde_json::Map::new();
                    cell.insert("support".into(), s.word().into());
                    if let Some(r) = s.reason() {
                        cell.insert("reason".into(), r.into());
                    }
                    (f.as_str().to_string(), serde_json::Value::Object(cell))
                })
                .collect();
            serde_json::json!({ "harness": d.harness.as_str(), "name": d.name, "facilities": table })
        })
        .collect();
    serde_json::json!({
        "facilities": Facility::ALL.iter().map(|f| f.as_str()).collect::<Vec<_>>(),
        "harnesses": harnesses,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facility_names_round_trip_and_are_distinct() {
        let mut names: Vec<&str> = Facility::ALL.iter().map(|f| f.as_str()).collect();
        for f in Facility::ALL {
            assert_eq!(f.as_str().parse::<Facility>(), Ok(f));
            assert_eq!(serde_json::to_string(&f).unwrap(), format!("\"{}\"", f.as_str()));
        }
        names.sort();
        names.dedup();
        assert_eq!(names.len(), Facility::ALL.len());
        assert!("none".parse::<Facility>().is_err(), "none is no facility");
    }

    #[test]
    fn an_unsupported_facility_reads_in_plain_words() {
        let e = Unsupported { harness: HarnessKind::Codex, facility: Facility::Statusline, reason: "no status line command".into() };
        assert_eq!(e.to_string(), "Codex does not offer a command-driven status line (statusline): no status line command");
    }

    #[test]
    fn the_capabilities_document_lists_every_facility_for_every_harness() {
        let doc = capabilities_json();
        assert_eq!(doc["facilities"].as_array().unwrap().len(), Facility::ALL.len());
        for (h, d) in doc["harnesses"].as_array().unwrap().iter().zip(crate::REGISTRY) {
            assert_eq!(h["harness"], d.harness.as_str());
            assert_eq!(h["facilities"].as_object().unwrap().len(), Facility::ALL.len());
        }
        assert_eq!(doc["harnesses"][1]["facilities"]["hook:pre-compact"]["support"], "partial");
        assert!(doc["harnesses"][1]["facilities"]["hook:pre-compact"]["reason"].is_string());
    }
}
