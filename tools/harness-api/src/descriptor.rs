// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How a hand-run command in a harness's tool shell names its session.

use crate::HarnessKind;

/// What a harness's tool shell carries that names the session it belongs
/// to. A command an agent runs by hand, such as `attend message send`,
/// reads it to find the caller, and looks the session up in attend's
/// mapping. It is data: reading the variable and the mapping is the
/// generic resolver's work, so the command line needs no adapter linked to
/// resolve such a shell.
///
/// Claude Code has no descriptor. Its adapter binds a shell by walking the
/// process tree to a Claude Code session record.
///
/// References:
/// - ADR-420 item 2, Discover: each installed harness carries a descriptor
///   that declares its binding, read through one generic resolver.
/// - ADR-420 item 3: a Codex tool shell is bound through `CODEX_THREAD_ID`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub harness: HarnessKind,
    /// The environment variable the harness sets in a tool shell, naming
    /// the session's native id.
    pub session_var: &'static str,
    /// The name of the harness's executable: a process whose program has
    /// this file name runs the harness.
    pub program: &'static str,
    /// The npm package that ships the harness, for a process that runs it
    /// as a script under node, bun or deno.
    pub package: &'static str,
}

/// Every harness with a descriptor, in the order a resolver asks them.
pub const DESCRIPTORS: &[Descriptor] =
    &[Descriptor { harness: HarnessKind::Codex, session_var: "CODEX_THREAD_ID", program: "codex", package: "@openai/codex" }];

impl HarnessKind {
    /// This harness's descriptor; `None` for Claude Code, which binds
    /// through its adapter.
    pub fn descriptor(self) -> Option<&'static Descriptor> {
        DESCRIPTORS.iter().find(|d| d.harness == self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_names_its_thread_and_claude_code_has_no_descriptor() {
        assert_eq!(HarnessKind::Codex.descriptor().map(|d| d.session_var), Some("CODEX_THREAD_ID"));
        assert_eq!(HarnessKind::ClaudeCode.descriptor(), None);
        for d in DESCRIPTORS {
            assert_eq!(d.harness.descriptor(), Some(d), "one descriptor per harness");
        }
    }
}
