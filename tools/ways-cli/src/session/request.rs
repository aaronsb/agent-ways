// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the operator asked, kept for the judge where the engine cannot read
//! the session's transcript.
//!
//! The judge reads the agent's request and its call. Where the harness's
//! adapter reports transcripts agent-ways can read, the request is looked up
//! there (scan/lookbehind.rs) and nothing is kept here. Anywhere else, a
//! harness that does not say included, the prompt event is the one place the
//! text passes the engine, so it is kept from there, for the agent thread
//! the event names:
//!
//! ```text
//! $XDG_STATE_HOME/agent-ways/refire-counts/<member>/request/<agent>
//! ```
//!
//! It sits beside the record of shown ways ([`super::shown`]) and not in the
//! session's runtime folder, which a compaction clears: the task goes on
//! after one, and no prompt event repeats it. So it also goes when that
//! record goes, by `ways session reset --confirm` and by the pruning at
//! SessionStart. A start under the same id that is no compaction drops it
//! too; a harness that gives the session after a `/clear` a new id leaves the
//! old session's file to those two.
//!
//! The file is the operator's text. Only its owner can read it, each prompt
//! replaces the last, it holds at most [`CAP_BYTES`], and no log row carries
//! it.
//!
//! References:
//! - ADR-712 §4: a tool lane's judge input is the request and the call.
//! - ADR-521 item 2: the engine asks for a reported fact and names no
//!   harness.

use std::io::Write;
use std::path::{Path, PathBuf};

use harness_api::{Facility, Support};

/// The most text kept. The judge is sent each turn's end, 1,200 characters
/// in the shipped profiles, so the end is what is kept.
const CAP_BYTES: usize = 8 * 1024;

/// Whether the engine reads this session's requests from a transcript: the
/// session's harness reports that it has some agent-ways can read.
pub fn in_transcript(session_id: &str) -> bool {
    super::harness_of_session(session_id).registered().support(Facility::Transcript) == Support::Supported
}

fn dir(session_id: &str) -> Option<PathBuf> {
    super::is_plain_session_id(session_id).then(|| super::shown::root().join(super::member_key(session_id)).join("request"))
}

fn path(session_id: &str) -> Option<PathBuf> {
    Some(dir(session_id)?.join(super::current_agent()))
}

/// Keep `prompt` as the calling agent's request, in place of the last one.
/// When it cannot be written the last one goes too: the judge is told
/// nothing rather than something the operator has moved on from.
pub fn keep(session_id: &str, prompt: &str) {
    let Some(path) = path(session_id) else { return };
    if write_private(&path, tail(prompt)).is_err() {
        let _ = std::fs::remove_file(&path);
    }
}

/// Drop the calling agent's request.
pub fn forget(session_id: &str) {
    if let Some(path) = path(session_id) {
        let _ = std::fs::remove_file(path);
    }
}

/// Drop the request of every agent thread of the session.
pub fn clear(session_id: &str) {
    if let Some(dir) = dir(session_id) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The calling agent's request with whitespace collapsed, as a transcript's
/// is read; `None` when none is kept.
pub fn kept(session_id: &str) -> Option<String> {
    let text = std::fs::read_to_string(path(session_id)?).ok()?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The last [`CAP_BYTES`] of `text`, from a character boundary.
fn tail(text: &str) -> &str {
    let mut start = text.len().saturating_sub(CAP_BYTES);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// Write `text` to `path` through a file only its owner can read from the
/// moment it exists, renamed into place, so a reader sees a whole request.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_file_name(format!(".{}.{}", path.file_name().unwrap_or_default().to_string_lossy(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    let written = open.open(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_a_long_prompt_is_kept_from_a_character_boundary() {
        assert_eq!(tail("short"), "short");
        let long = format!("{}é{}", "a".repeat(100), "b".repeat(CAP_BYTES - 1));
        let kept = tail(&long);
        assert_eq!(kept, "b".repeat(CAP_BYTES - 1), "the cap falls inside the é, which is dropped whole");
        assert_eq!(tail(&"x".repeat(CAP_BYTES + 5)).len(), CAP_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn a_request_is_readable_by_its_owner_alone_and_replaced_whole() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ways-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("request/main");
        for text in ["the first and longer request", "the second"] {
            write_private(&path, text).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1, "one copy, and no temporary file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
