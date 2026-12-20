// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The synchronized copies of attend's messaging guidance say alike what
//! each copy must carry: the `/attend` primer (`skills/attend/SKILL.md`)
//! and the attend way tree (`hooks/ways/softwaredev/environment/attend/`,
//! the parent way and its children read as one text). Both are read at
//! test time from the repository; neither is part of attend's binary.

use std::path::Path;

/// The attend way and its children, which together carry what the way
/// once held in one file.
const WAY_TREE: [&str; 4] = ["attend.md", "inbound/inbound.md", "keepwarm/keepwarm.md", "channels/channels.md"];

/// The two synchronized sources, by name, with their text.
fn sources() -> [(&'static str, String); 2] {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |rel: &str| std::fs::read_to_string(repo.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let way = WAY_TREE.iter().map(|f| read(&format!("hooks/ways/softwaredev/environment/attend/{f}"))).collect::<Vec<_>>().join("\n\n");
    [("SKILL.md", read("skills/attend/SKILL.md")), ("attend way", way)]
}

/// The synchronized sources say alike that the operator sets
/// `mods.attend.listening: active` (the clean-slate test's finding 7). They
/// no longer give auto mode as the reason: that refusal was seen for a
/// project config under `.claude/`, and is unverified for `.agents/`.
#[test]
fn the_synced_sources_say_the_operator_sets_listening_active() {
    const MARK: &str = "**Starting active is the operator's setting.**";
    let sources = sources();
    let paragraphs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(name, text)| {
            let para = text.lines().find(|l| l.starts_with(MARK)).unwrap_or_else(|| panic!("{name} lacks the paragraph"));
            (*name, para)
        })
        .collect();
    for (name, para) in &paragraphs {
        assert!(para.contains("mods.attend.listening: active") && para.contains("The operator sets it"), "{name}: {para}");
        assert_eq!(*para, paragraphs[0].1, "{name} differs from {}", paragraphs[0].0);
    }
}

/// The synchronized sources say the same `**What wakes you.**` paragraph,
/// word for word.
#[test]
fn the_synced_sources_say_the_same_what_wakes_you() {
    const MARK: &str = "**What wakes you.**";
    let sources = sources();
    let paragraphs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(name, text)| (*name, text.lines().find(|l| l.starts_with(MARK)).unwrap_or_else(|| panic!("{name} lacks the paragraph"))))
        .collect();
    assert_eq!(paragraphs[0].1, paragraphs[1].1, "{} and {} differ", paragraphs[0].0, paragraphs[1].0);
}

/// The synchronized sources say alike that `#open` reaches every listening
/// session, other projects included, and send project chatter to a named
/// channel or a direct message.
#[test]
fn the_synced_sources_say_open_reaches_every_project() {
    const LINE: &str = "`#open` reaches every listening session, in other projects too, so keep chatter about this project to a named channel or a direct message.";
    for (name, text) in sources() {
        assert_eq!(text.matches(LINE).count(), 1, "{name} lacks the #open line");
    }
}
