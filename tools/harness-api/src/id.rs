// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The id a harness gives its session, and the id attend knows it by.

use crate::HarnessKind;
use serde::{Deserialize, Serialize};

/// The namespace under which [`MemberId::derive`] derives member ids.
/// Every tool that derives a member id for a harness session uses this
/// constant, so one (harness, native id) pair names one member everywhere.
/// It never changes: a new namespace would give every registered session
/// a new id and strand the records written under the old one.
pub const NAMESPACE: uuid::Uuid = uuid::uuid!("ab116a24-2a56-43ba-83c5-7de079fba6f2");

/// Why a string is not a valid id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdError {
    /// A native id that is empty, or only whitespace.
    EmptyNativeId,
    /// A native id that holds a control character, such as a newline, which
    /// would break the line-framed records that store it.
    ControlInNativeId,
    /// A member id that is not UUID-shaped ([`is_member_id_shape`]).
    NotUuidShaped(String),
}

impl std::fmt::Display for IdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdError::EmptyNativeId => f.write_str("the native id is empty"),
            IdError::ControlInNativeId => f.write_str("the native id holds a control character"),
            IdError::NotUuidShaped(id) => write!(f, "member id {id:?} is not UUID-shaped (8-4-4-4-12 hex digits)"),
        }
    }
}

impl std::error::Error for IdError {}

/// The id a harness gives one of its sessions: Claude Code's session id,
/// Codex's thread id. attend treats it as opaque text. It is not empty and
/// holds no control character.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NativeId(String);

impl NativeId {
    /// `id` as a native id, refused when it is empty or holds a control
    /// character.
    pub fn new(id: impl Into<String>) -> Result<NativeId, IdError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(IdError::EmptyNativeId);
        }
        if id.chars().any(char::is_control) {
            return Err(IdError::ControlInNativeId);
        }
        Ok(NativeId(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NativeId {
    type Error = IdError;
    fn try_from(id: String) -> Result<Self, Self::Error> {
        NativeId::new(id)
    }
}

impl From<NativeId> for String {
    fn from(id: NativeId) -> String {
        id.0
    }
}

impl std::fmt::Display for NativeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Whether `id` has a UUID's shape: five groups of 8, 4, 4, 4 and 12 hex
/// digits joined by hyphens. This is the shape attend-groups'
/// `is_agent_member` accepts for an agent, so a member id of any harness
/// reads as an agent there and never as a person's sanitized username.
pub fn is_member_id_shape(id: &str) -> bool {
    let parts: Vec<&str> = id.split('-').collect();
    parts.len() == 5
        && [8usize, 4, 4, 4, 12]
            .iter()
            .zip(&parts)
            .all(|(len, p)| p.len() == *len && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The id attend knows a session by, in every channel, tray and roster. It
/// is UUID-shaped ([`is_member_id_shape`]). A Claude Code session's member
/// id is its session id. A session of any other harness gets one from
/// [`MemberId::derive`].
///
/// References:
/// - ADR-420 item 3: member ids stay UUID-shaped.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MemberId(String);

impl MemberId {
    /// `id` as a member id, refused when it is not UUID-shaped.
    pub fn parse(id: impl Into<String>) -> Result<MemberId, IdError> {
        let id = id.into();
        if is_member_id_shape(&id) {
            Ok(MemberId(id))
        } else {
            Err(IdError::NotUuidShaped(id))
        }
    }

    /// The member id of session `native_id` of `harness`: a version-5 UUID
    /// under [`NAMESPACE`] over the text `<len(name)>:<name><native id>`,
    /// where `name` is the harness's stored name ([`HarnessKind::as_str`]).
    /// The length prefix keeps two pairs from encoding to the same text, as
    /// `("ab", "c")` and `("a", "bc")` would if the parts were only joined.
    ///
    /// The same pair always gives the same id, so a resumed session keeps
    /// its id even when attend's records are lost, and a fork, which has a
    /// new native id, gets a new one. A Claude Code session does not use
    /// this: its member id is its session id.
    ///
    /// The encoding and the namespace are the ones the spike of this
    /// decision used, so the ids it issued stay valid.
    ///
    /// References:
    /// - ADR-420 item 3: the derivation and its unambiguous encoding.
    /// - ADR-420 item 8: the spike branch that proved the naming.
    pub fn derive(harness: HarnessKind, native_id: &NativeId) -> MemberId {
        let name = harness.as_str();
        let text = format!("{}:{name}{}", name.len(), native_id.as_str());
        MemberId(uuid::Uuid::new_v5(&NAMESPACE, text.as_bytes()).hyphenated().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for MemberId {
    type Error = IdError;
    fn try_from(id: String) -> Result<Self, Self::Error> {
        MemberId::parse(id)
    }
}

impl From<MemberId> for String {
    fn from(id: MemberId) -> String {
        id.0
    }
}

impl std::fmt::Display for MemberId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn native(id: &str) -> NativeId {
        NativeId::new(id).unwrap()
    }

    /// One pair computed with the spike's own `member_id` (a0282f3c,
    /// tools/attend-presence/src/harness.rs) and checked with Python's
    /// `uuid.uuid5`. A change to the namespace, the encoding or the
    /// harness's stored name fails here.
    #[test]
    fn a_known_codex_thread_keeps_the_id_the_spike_gave_it() {
        let id = MemberId::derive(HarnessKind::Codex, &native("019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f"));
        assert_eq!(id.as_str(), "91b9ebeb-0514-5cfc-b0ac-6e0480b5d52f");
    }

    #[test]
    fn a_derived_id_is_stable_uuid_shaped_and_tells_pairs_apart() {
        let a = MemberId::derive(HarnessKind::Codex, &native("thread-1"));
        assert_eq!(a, MemberId::derive(HarnessKind::Codex, &native("thread-1")));
        assert!(is_member_id_shape(a.as_str()));
        assert_eq!(a.as_str().as_bytes()[14], b'5', "a version-5 UUID");
        assert_ne!(a, MemberId::derive(HarnessKind::Codex, &native("thread-2")));
        assert_ne!(a, MemberId::derive(HarnessKind::ClaudeCode, &native("thread-1")));
    }

    #[test]
    fn a_member_id_must_be_uuid_shaped() {
        for ok in ["6a6c93a6-4e04-5393-8b21-fc6fadddd562", "ABCDEF01-2345-6789-abcd-ef0123456789"] {
            assert!(MemberId::parse(ok).is_ok(), "{ok}");
        }
        for bad in ["", "aaron", "pid-123", "6a6c93a6-4e04-5393-8b21-fc6fadddd56", "6a6c93a6-4e04-5393-8b21-fc6fadddd56g", "6a6c93a64e0453938b21fc6fadddd562"] {
            assert_eq!(MemberId::parse(bad), Err(IdError::NotUuidShaped(bad.to_string())), "{bad}");
        }
        assert!(serde_json::from_str::<MemberId>("\"aaron\"").is_err());
        let id: MemberId = serde_json::from_str("\"6a6c93a6-4e04-5393-8b21-fc6fadddd562\"").unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"6a6c93a6-4e04-5393-8b21-fc6fadddd562\"");
    }

    #[test]
    fn a_native_id_is_one_non_empty_line() {
        assert_eq!(NativeId::new(""), Err(IdError::EmptyNativeId));
        assert_eq!(NativeId::new("  "), Err(IdError::EmptyNativeId));
        assert_eq!(NativeId::new("a\nb"), Err(IdError::ControlInNativeId));
        assert_eq!(native("thread 1").as_str(), "thread 1");
        assert!(serde_json::from_str::<NativeId>("\"\"").is_err());
    }
}
