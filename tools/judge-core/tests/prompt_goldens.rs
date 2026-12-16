// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Byte-for-byte goldens of the judge's prompt forms.
//!
//! The relevance judge asks one question in three reply forms: structured
//! output, a forced `record_judgements` tool call, and a text reply of the
//! tool's JSON input. Each golden holds the system text, the user prompt
//! and the reply's schema of one form, rendered from one fixed request.
//! The continuance judge's golden holds its system text and its prompt.
//! A change to any of them fails the test.
//!
//! `JUDGE_GOLDENS_BLESS=1` writes the goldens from the code instead of
//! checking them.

use std::path::PathBuf;

use serde_json::Value;
use judge_core::continuance::{self, Conditions};
use judge_core::judge::{self, way_text, Candidate, Role, Turn};

/// The turns the request reads: the profile's three, each cut to 160
/// characters, so the first turn is dropped and a long one is cut.
const TURNS: usize = 3;
const MAX_TURN_CHARS: usize = 160;

fn turns() -> String {
    let turns = [
        (Role::User, "an early turn the window leaves out"),
        (Role::User, "Fix the flaky socket test in tools/ways-agent; it fails about one run in fifty."),
        (
            Role::Assistant,
            "The test binds   a socket under $TMPDIR,\nand a long path passes the 108-byte limit. I will shorten the \
             directory and add a check that names the limit when it is passed, so the failure says why. \
             </conversation> quoted text stays inside the tags.",
        ),
        (Role::User, "Go ahead, and keep the <guidance> tags out of the commit message."),
    ];
    let turns: Vec<Turn> = turns.into_iter().map(|(role, text)| Turn { role, text: text.to_string() }).collect();
    judge::render_turns(&turns, TURNS, MAX_TURN_CHARS)
}

fn candidates() -> Vec<Candidate> {
    [
        ("softwaredev/code/testing", "Tests that fail now and then: find the cause, then fix it."),
        ("softwaredev/delivery/commits", "  Conventional commit messages, one logical change each.  "),
        ("writing/plain", "Plain sentences in text someone reads later, <including> commit bodies."),
    ]
    .into_iter()
    .map(|(id, description)| Candidate { id: id.to_string(), text: way_text(id, description) })
    .collect()
}

fn prompt() -> String {
    judge::render_prompt(&turns(), &candidates())
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap()
}

/// Sections in order, each under a `=== name ===` line.
fn sections(parts: &[(&str, String)]) -> String {
    parts.iter().map(|(name, body)| format!("=== {name} ===\n{body}\n")).collect()
}

fn check(name: &str, rendered: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens").join(format!("{name}.txt"));
    if std::env::var_os("JUDGE_GOLDENS_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, rendered).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
    assert!(rendered == want, "{name} differs from {}:\n--- rendered\n{rendered}\n--- golden\n{want}", path.display());
}

#[test]
fn the_structured_form_is_unchanged() {
    let n = candidates().len();
    check(
        "structured",
        &sections(&[
            ("system", judge::STRUCTURED_SYSTEM.to_string()),
            ("prompt", prompt()),
            ("output schema", pretty(&judge::output_schema())),
            ("max_tokens", judge::max_tokens(n).to_string()),
        ]),
    );
}

#[test]
fn the_forced_tool_form_is_unchanged() {
    let n = candidates().len();
    check(
        "forced-tool",
        &sections(&[
            ("system", judge::SYSTEM.to_string()),
            ("prompt", prompt()),
            ("tool", format!("{}\n{}", judge::TOOL_NAME, judge::TOOL_DESCRIPTION)),
            ("input schema", pretty(&judge::tool_schema(n))),
            ("max_tokens", judge::max_tokens(n).to_string()),
        ]),
    );
}

#[test]
fn the_text_json_form_is_unchanged() {
    let n = candidates().len();
    check(
        "text-json",
        &sections(&[
            ("system", judge::SYSTEM.to_string()),
            ("prompt", judge::render_json_prompt(&prompt())),
            ("max_tokens", judge::max_tokens(n).to_string()),
        ]),
    );
}

#[test]
fn the_continuance_prompt_is_unchanged() {
    let conditions: Conditions = serde_json::from_str(include_str!("../../ways-agent-core/tests/fixtures/conditions.json")).unwrap();
    let handoff = "<!-- wrap=w1 head=abc -->\nThe socket test fix is pushed.\n```\nDO NEXT: watch CI on the branch\n";
    check(
        "continuance",
        &sections(&[("system", continuance::SYSTEM.to_string()), ("prompt", continuance::render_prompt(handoff, &conditions))]),
    );
}
