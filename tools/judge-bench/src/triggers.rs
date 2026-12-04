// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Why a candidate was proposed, for variant I7 and the labelling items:
//! one plain line for a deterministic trigger, none for a semantic or
//! keyword match (#1420).
//!
//! The decision record names each candidate's channel, and a matcher score
//! (`p`) beside it marks a semantic match:
//!
//! | Channel | Trigger | Reason |
//! |---|---|---|
//! | `postcheck` | the way's `postcheck.sh` after a tool call | `softwaredev/code/quality`: the edited file's length (500 lines or more); otherwise the call it matched |
//! | `file` | `files:` (a way), or a check's file pattern (no `p`) | the edited path matches the pattern |
//! | `bash` | `commands:` (a way), or a check's command pattern (no `p`) | the matching command segment, and a check's `when: file_exists`; a way with no `commands:` matched its keyword `pattern:` and gets none |
//! | `tool` | `tool_name:` | the tool about to be used |
//! | `state` | `trigger:` | the trigger's condition |
//! | `keyword`, `semantic:*`, a check with `p` | no deterministic trigger | none |

use crate::corpus;
use crate::request::Parts;

/// The reason line for each candidate, in order; empty for none.
pub fn reasons(project: &str, ways: &[String], channels: &[(String, bool)], parts: &Parts) -> Vec<String> {
    ways.iter().zip(channels).map(|(way, (channel, scored))| reason(project, way, channel, *scored, parts).unwrap_or_default()).collect()
}

fn reason(project: &str, way: &str, channel: &str, scored: bool, parts: &Parts) -> Option<String> {
    let check = way.starts_with("check:");
    if check && scored {
        return None;
    }
    let whose = if check { "this check's" } else { "this guidance's" };
    match channel {
        "postcheck" if way == "softwaredev/code/quality" => Some(match parts.written_lines {
            Some(n) => format!("the written file has 500 or more lines after this edit ({n} lines)"),
            None => "the edited file has 500 or more lines after this edit".into(),
        }),
        "postcheck" => Some(format!("this guidance's post-tool check matched the {} call", parts.tool.as_deref()?)),
        "file" => Some(format!("the file being edited, {}, matches {whose} file pattern", parts.path.as_deref()?)),
        "bash" => {
            // A way with no `commands:` reached this channel through its
            // keyword `pattern:`, which gets no line.
            let pattern = corpus::field(project, way, "commands")?;
            let segment = matching_segment(&pattern, parts.command.as_deref()?);
            let mut line = match segment {
                Some(seg) => format!("the command segment `{seg}` matches {whose} command pattern"),
                None => format!("the command matches {whose} command pattern"),
            };
            if let Some(f) = when_file_exists(project, way) {
                line.push_str(&format!(", and the project has a {f}"));
            }
            Some(line)
        }
        "tool" => Some(format!("the agent is about to use the {} tool, which this guidance is set to follow", parts.tool.as_deref()?)),
        "state" => {
            let trigger = corpus::field(project, way, "trigger")?;
            Some(match trigger.as_str() {
                "context-threshold" => format!("the conversation has used {}% or more of its context window", corpus::field(project, way, "threshold")?),
                "session-start" => "it is shown once per session, and it has not been shown in this session yet".into(),
                "file-exists" => format!("{} exists in the project", corpus::field(project, way, "path")?),
                other => format!("its {other} trigger holds"),
            })
        }
        _ => None,
    }
}

/// The first operative segment of `command` that the `commands:` pattern
/// matches, as the commands lane matches it (each operative segment alone).
fn matching_segment(pattern: &str, command: &str) -> Option<String> {
    let re = regex::Regex::new(pattern).ok()?;
    command_describer::parse(command)
        .into_iter()
        .filter(|s| s.role == command_describer::Role::Operative)
        .find(|s| re.is_match(&s.text))
        .map(|s| s.text.chars().take(80).collect())
}

/// A `when: file_exists:` precondition in the way's frontmatter.
fn when_file_exists(project: &str, way: &str) -> Option<String> {
    let content = std::fs::read_to_string(corpus::file(project, way)?).ok()?;
    let (yaml, _) = ways_core::frontmatter::split(&content)?;
    yaml.lines().find_map(|l| l.strip_prefix("  file_exists:").map(|v| v.trim().to_string()))
}
