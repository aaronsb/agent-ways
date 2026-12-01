// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Variant I2's effect line: one plain line saying what a call does to the
//! machine, so the judge can tell a read from a write.
//!
//! A Bash call's line comes from the command describer's class of each
//! operative segment ([`command_describer::Class`]), the most consequential
//! first, each with up to two of the programs that carry it. A call with no
//! class that changes anything reads "reads only". Other tools get a line
//! from the tool's name.

use command_describer::{Class, Role};

/// What a class of segment does, in plain words.
fn phrase(class: Class) -> &'static str {
    match class {
        Class::Publish => "publishes outside the machine",
        Class::VcsWrite => "changes repository state",
        Class::Service => "starts, stops or signals a process",
        Class::Package => "installs or removes packages",
        Class::BuildTest => "builds, tests or lints",
        Class::FileWrite => "writes files",
        Class::VcsRead => "reads repository state",
        Class::Search => "searches files",
        Class::ReadInspect => "reads files",
        Class::Other => "runs other programs",
    }
}

/// The effect line of a Bash command.
pub fn bash(command: &str) -> String {
    let segments = command_describer::parse(command);
    // Class -> the programs that carry it, in the order met.
    let mut by: Vec<(Class, Vec<String>)> = Vec::new();
    for s in segments.iter().filter(|s| s.role == Role::Operative) {
        let Some(class) = s.class else { continue };
        let mut name = s.program.clone().unwrap_or_else(|| "a command".into());
        if let Some(sub) = &s.subcommand {
            name = format!("{name} {sub}");
        } else if s.flags.iter().any(|f| f == "-i") && class == Class::FileWrite {
            name.push_str(" -i");
        }
        match by.iter_mut().find(|(c, _)| *c == class) {
            Some((_, names)) if names.contains(&name) => {}
            Some((_, names)) => names.push(name),
            None => by.push((class, vec![name])),
        }
    }
    by.sort_by_key(|(c, _)| *c);
    let part = |(c, names): &(Class, Vec<String>)| format!("{} ({})", phrase(*c), names.iter().take(2).cloned().collect::<Vec<_>>().join(", "));
    let (actions, rest): (Vec<_>, Vec<_>) = by.iter().partition(|(c, _)| c.is_action());
    if by.is_empty() {
        return "Effect: none recognised (navigation or output only)".into();
    }
    if actions.is_empty() {
        let only_reads = rest.iter().all(|(c, _)| *c != Class::Other);
        let parts: Vec<String> = rest.iter().map(|p| part(p)).collect();
        return if only_reads { format!("Effect: reads only; {}", parts.join("; ")) } else { format!("Effect: changes nothing recognised; {}", parts.join("; ")) };
    }
    let mut parts: Vec<String> = actions.iter().map(|p| part(p)).collect();
    if !rest.is_empty() {
        parts.push(format!("also {}", rest.iter().map(|p| part(p)).collect::<Vec<_>>().join(", ")));
    }
    format!("Effect: {}", parts.join("; "))
}

/// The effect line of another tool's call.
pub fn tool(name: &str) -> String {
    let what = match name {
        "Edit" => "edits a file",
        "Write" => "writes a file",
        "NotebookEdit" => "edits a notebook",
        "Read" => "reads a file only",
        "EnterPlanMode" => "enters plan mode; changes nothing",
        "ExitPlanMode" => "leaves plan mode to start making changes",
        "WebFetch" => "fetches a web page; reads only",
        "Workflow" => "runs a workflow script",
        "Agent" | "Task" => "starts a subagent",
        _ => "uses a tool",
    };
    format!("Effect: {what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strongest_effect_leads() {
        assert_eq!(bash("git log --oneline | head -3"), "Effect: reads only; reads repository state (git log)");
        let push = bash("git commit -m x && git push");
        assert!(push.starts_with("Effect: publishes outside the machine (git push); changes repository state (git commit)"), "{push}");
        let sed = bash("sed -i 's/a/b/' f.txt && grep b f.txt");
        assert!(sed.starts_with("Effect: writes files (sed -i)") && sed.contains("also searches files (grep)"), "{sed}");
        assert_eq!(tool("Edit"), "Effect: edits a file");
    }
}
