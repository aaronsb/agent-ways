// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What one Claude Code hook may add to the context, and how long it may
//! take.
//!
//! References:
//! - ADR-521 item 2: the limits an adapter reports.
//! - Claude Code hooks reference, "JSON output",
//!   <https://code.claude.com/docs/en/hooks.md>.

use harness_api::{Over, TextLimit, TextUnit};
use std::time::Duration;

/// Claude Code's cap on one hook's `additionalContext` string: 10,000
/// characters. Over it, Claude Code saves the text to a file and hands the
/// model the path plus a preview of the first 2,000. One `git commit` once
/// matched 17,832 characters across seven ways, so most of that never
/// reached the model.
///
/// It counts as JavaScript does, in UTF-16 code units, which is never less
/// than the `char` count, so a count here errs short.
pub const HOOK_TEXT: TextLimit = TextLimit { max: 10_000, unit: TextUnit::Utf16, over: Over::Preview };

/// How long `ways hook <verb>` may take: a little inside the bound the
/// shipped settings.json gives that command, so it finishes before Claude
/// Code kills it (#1287).
pub fn hook_time(verb: &str) -> Duration {
    match verb {
        // Bounded at 30 s.
        "prompt" | "state" | "queued" | "subagent-start" => Duration::from_secs(28),
        // The PreToolUse and PostToolUse events, stop, session-start and
        // pre-compact are bounded at 10 s or more.
        _ => Duration::from_secs(9),
    }
}
