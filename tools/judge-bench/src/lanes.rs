// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The turns each lane's live request sent, rebuilt from the transcript cut
//! at the scan's second, and the parts the input variants read beside them.

use serde_json::Value;
use ways_agent_core::judge::Turn;

use crate::rebuild::{self, Line};
use crate::request::Parts;
use crate::select::Scan;
use crate::{corpus, effect};

/// The tools each lane's settings.json matcher sends it.
const FILE_TOOLS: &[&str] = &["Edit", "Write"];
const TOOL_TOOLS: &[&str] = &["EnterPlanMode", "ExitPlanMode", "Workflow", "WebFetch"];
const POST_TOOLS: &[&str] = &["Edit", "Write", "Bash", "Agent", "Task"];
const TASK_TOOLS: &[&str] = &["Agent", "Task"];

/// The first `max` characters of `text`, `…` after when cut.
fn head(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Variant I6's account of what a post-tool call did, from its input.
fn post_detail(name: &str, input: &Value, kind: Option<&str>) -> Option<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str);
    match name {
        "Write" => {
            let how = if kind == Some("update") { "Overwrote" } else { "Created" };
            Some(format!("{how} {}. Content begins: {}", s("file_path")?, head(s("content").unwrap_or(""), 400)))
        }
        "Edit" => Some(format!("Edited {}. New text begins: {}", s("file_path")?, head(s("new_string").unwrap_or(""), 400))),
        "Bash" => Some(format!("Ran: {}", head(s("command")?, 300))),
        "Agent" | "Task" => Some(format!("Started a subagent: {}", head(s("description").or(s("prompt"))?, 300))),
        _ => None,
    }
}

/// The turns `scan`'s lane sent, from the transcript cut at its second,
/// and the parts the input variants read.
pub fn turns(scan: &Scan, lines: &[Line]) -> Result<(Vec<Turn>, Parts), String> {
    use rebuild::{assistant, user};
    let end = rebuild::cut(lines, scan.secs);
    let requests = rebuild::requests(lines, end, 2);
    // `tool_turns`: the request, if any, then the call.
    let with_call = |call: String, effect: String| {
        let mut t: Vec<Turn> = requests.first().cloned().map(user).into_iter().collect();
        t.push(assistant(call.clone()));
        (t, Parts { requests: requests.clone(), call: Some(call), effect: Some(effect), ..Parts::default() })
    };
    let input_str = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    match scan.lane.as_str() {
        "command" => {
            let recorded = scan.command.as_deref().ok_or("no recorded command")?;
            let head = recorded.split('…').next().unwrap_or(recorded);
            let (_, input) = rebuild::tool_use(lines, end, |name, input| {
                name == "Bash" && input.get("command").and_then(Value::as_str).is_some_and(|c| c.starts_with(head))
            })
            .ok_or("no matching Bash call")?;
            let command = input_str(&input, "command").unwrap_or_default();
            let description = input_str(&input, "description").map(|d| d.to_lowercase());
            let (turns, mut parts) = with_call(rebuild::bash_call(&command, description.as_deref()), effect::bash(&command));
            parts.command = Some(command);
            parts.tool = Some("Bash".into());
            Ok((turns, parts))
        }
        "file" => {
            let (name, input) = rebuild::tool_use(lines, end, |name, input| FILE_TOOLS.contains(&name) && input.get("file_path").is_some()).ok_or("no Edit or Write call")?;
            let path = input_str(&input, "file_path").unwrap_or_default();
            let (turns, mut parts) = with_call(format!("About to edit: {path}"), effect::tool(&name));
            parts.path = Some(path);
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "tool" => {
            let patterns: Vec<regex::Regex> =
                scan.ways.iter().filter_map(|w| corpus::field(&scan.project, w, "tool_name")).filter_map(|p| regex::Regex::new(&format!("^(?:{p})$")).ok()).collect();
            let (name, _) = rebuild::tool_use(lines, end, |name, _| TOOL_TOOLS.contains(&name) && (patterns.is_empty() || patterns.iter().any(|r| r.is_match(name))))
                .ok_or("no tool-lane call")?;
            let (turns, mut parts) = with_call(format!("About to use the {name} tool."), effect::tool(&name));
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "post_tool" => {
            let (name, input, kind) = rebuild::last_result(lines, end, |name| POST_TOOLS.contains(&name)).ok_or("no post-tool call")?;
            let effect = match input_str(&input, "command") {
                Some(command) if name == "Bash" => effect::bash(&command),
                _ => effect::tool(&name),
            };
            let (turns, mut parts) = with_call(format!("Used the {name} tool."), effect);
            parts.detail = post_detail(&name, &input, kind.as_deref());
            parts.path = input_str(&input, "file_path");
            parts.command = input_str(&input, "command");
            parts.written_lines = (name == "Write").then(|| input_str(&input, "content").map(|c| c.matches('\n').count())).flatten();
            parts.tool = Some(name);
            Ok((turns, parts))
        }
        "task" => {
            // The live lane sends the brief alone. The variants put the
            // dispatching agent's requests in <request> and the dispatch,
            // with its brief, in <action>.
            let (name, input) = rebuild::tool_use(lines, end, |name, input| TASK_TOOLS.contains(&name) && input.get("prompt").is_some()).ok_or("no Agent call")?;
            let brief = input_str(&input, "prompt").unwrap_or_default().to_lowercase();
            let parts = Parts { requests, call: Some(format!("About to start a subagent with this brief: {brief}")), effect: Some(effect::tool(&name)), ..Parts::default() };
            Ok((vec![user(brief)], parts))
        }
        "state" | "prompt" => {
            let at = rebuild::prompt_at(lines, scan.secs, scan.lane == "prompt");
            let (turn, before) = match (scan.lane.as_str(), at) {
                ("prompt", None) => return Err("no prompt near the scan".into()),
                ("prompt", Some((i, p))) => (Some(p.to_lowercase()), i),
                (_, Some((i, p))) if !rebuild::is_system_envelope(&p) => (Some(p), i),
                (_, at) => (requests.first().cloned(), at.map_or(end, |(i, _)| i)),
            };
            let mut asked: Vec<String> = turn.clone().into_iter().collect();
            asked.extend(rebuild::requests(lines, before, 1).into_iter().filter(|e| Some(e) != turn.as_ref()));
            let parts = Parts { requests: asked, reply: rebuild::reply_before(lines, before), ..Parts::default() };
            Ok((turn.map(user).into_iter().collect(), parts))
        }
        other => Err(format!("lane {other} not rebuilt")),
    }
}
