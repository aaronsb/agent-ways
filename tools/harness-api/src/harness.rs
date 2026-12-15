// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Which agent harness a session runs in.

use serde::{Deserialize, Serialize};

/// An agent harness that attend and the ways engine know.
///
/// It is written as a kebab-case string (`claude-code`, `codex`) wherever
/// it is stored or serialized. That name is also what [`crate::MemberId::derive`]
/// hashes, so it never changes for a harness that has issued ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HarnessKind {
    /// Anthropic's Claude Code.
    ClaudeCode,
    /// OpenAI's Codex CLI.
    Codex,
}

impl HarnessKind {
    /// Every harness, in a fixed order.
    pub const ALL: [HarnessKind; 2] = [HarnessKind::ClaudeCode, HarnessKind::Codex];

    /// The harness's stored name: `claude-code` or `codex`.
    pub fn as_str(self) -> &'static str {
        match self {
            HarnessKind::ClaudeCode => "claude-code",
            HarnessKind::Codex => "codex",
        }
    }

    /// The prefix a line this harness's adapter writes carries in a
    /// signal's `from` field, before the colon: `claude` for Claude Code,
    /// `codex` for Codex. The member id follows the colon.
    ///
    /// References:
    /// - ADR-401: the prefix of `from` names the writer.
    /// - ADR-420 item 3: `codex:<member id>` for a Codex session.
    pub fn prefix(self) -> &'static str {
        match self {
            HarnessKind::ClaudeCode => "claude",
            HarnessKind::Codex => "codex",
        }
    }

    /// The harness whose `from` prefix is `prefix`, without the colon.
    pub fn from_prefix(prefix: &str) -> Option<HarnessKind> {
        HarnessKind::ALL.into_iter().find(|h| h.prefix() == prefix)
    }

    /// The harness and the member id a `from` field names, when it starts
    /// with a harness's prefix and a colon: `codex:abc` gives
    /// `(Codex, "abc")`. A person's `external:` sender, attend's own
    /// `system:` sender and an unknown prefix give `None`.
    pub fn split_from(from: &str) -> Option<(HarnessKind, &str)> {
        let (prefix, rest) = from.split_once(':')?;
        HarnessKind::from_prefix(prefix).map(|h| (h, rest))
    }
}

impl std::fmt::Display for HarnessKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for HarnessKind {
    type Err = UnknownHarness;

    /// Parse a stored name, `claude-code` or `codex`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        HarnessKind::ALL.into_iter().find(|h| h.as_str() == s).ok_or_else(|| UnknownHarness(s.to_string()))
    }
}

/// A name that is no known harness's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownHarness(pub String);

impl std::fmt::Display for UnknownHarness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let known: Vec<&str> = HarnessKind::ALL.iter().map(|h| h.as_str()).collect();
        write!(f, "unknown harness {:?}; known: {}", self.0, known.join(", "))
    }
}

impl std::error::Error for UnknownHarness {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_prefixes_round_trip() {
        for h in HarnessKind::ALL {
            assert_eq!(h.as_str().parse::<HarnessKind>(), Ok(h));
            assert_eq!(HarnessKind::from_prefix(h.prefix()), Some(h));
            assert_eq!(serde_json::to_string(&h).unwrap(), format!("\"{}\"", h.as_str()));
            assert_eq!(serde_json::from_str::<HarnessKind>(&format!("\"{h}\"")).unwrap(), h);
        }
        assert_eq!((HarnessKind::ClaudeCode.as_str(), HarnessKind::ClaudeCode.prefix()), ("claude-code", "claude"));
        assert_eq!((HarnessKind::Codex.as_str(), HarnessKind::Codex.prefix()), ("codex", "codex"));
        assert!("claude".parse::<HarnessKind>().is_err());
    }

    #[test]
    fn a_from_field_splits_only_on_a_harness_prefix() {
        assert_eq!(HarnessKind::split_from("claude:sid-1"), Some((HarnessKind::ClaudeCode, "sid-1")));
        assert_eq!(HarnessKind::split_from("codex:m-1"), Some((HarnessKind::Codex, "m-1")));
        for other in ["external:aaron@kitty", "system:git", "gemini:x", "claude-code:x", "claude", ""] {
            assert_eq!(HarnessKind::split_from(other), None, "{other}");
        }
    }
}
