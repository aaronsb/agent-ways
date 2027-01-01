// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How far a message has got on its way to a session.

use serde::{Deserialize, Serialize};

/// Short-lived evidence of a newly launched terminal. A directory alone
/// cannot identify a session. The adapter must confirm this exact attachment.
#[derive(Debug, Serialize, Deserialize)]
pub struct Candidate {
    pub origin: std::path::PathBuf,
    pub attachment: String,
}

/// A fresh or explicitly resumed interactive session identified in the
/// MCP server's startup directory. The host verifies the attachment again
/// before delivery. No message, tool call or hook is implied.
#[derive(Debug, Serialize, Deserialize)]
pub struct Discovery {
    pub native_id: crate::NativeId,
    /// The operator explicitly selected this existing session in the new
    /// terminal. Only this evidence permits reattaching an existing member.
    #[serde(default)]
    pub resumed: bool,
    pub attachment: String,
    /// Optional local lifetime evidence independent of the wake transport.
    #[serde(default)]
    pub process: Option<TerminalProcess>,
}

/// The exact terminal process an adapter observed, including the OS start
/// stamp so a reused PID cannot keep a departed session on the roster.
#[derive(Debug, Serialize, Deserialize)]
pub struct TerminalProcess {
    pub pid: u32,
    pub start: u64,
}

/// An adapter checks its attachment and optionally submits one framed batch.
/// Only the registered native id addresses the session. The opaque attachment
/// pins the original interactive client across checks.
///
/// A batch goes out under an `id` of attend's, which the harness keeps with
/// the turn. An `id` with no `message` asks whether that batch arrived: the
/// answer is [`WakeResult::Submitted`], [`WakeResult::Absent`] or
/// [`WakeResult::Unknown`].
#[derive(Debug, Serialize, Deserialize)]
pub struct WakeRequest {
    pub session: crate::SessionRef,
    pub attachment: Option<String>,
    pub message: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    /// When the batch a question is about went out, in Unix seconds: no turn
    /// that ended before holds it.
    #[serde(default)]
    pub sent_at: Option<u64>,
    /// The end of the turn the user interrupted, as the last answer gave it.
    /// Until a later turn ends, the user has started none.
    #[serde(default)]
    pub held: Option<u64>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WakeResult {
    /// The interactive client or its loaded session is gone.
    Gone,
    Busy(String),
    Idle(String),
    /// Idle, and the user interrupted its last turn, which ended then, in Unix
    /// seconds. A request that carries a message is answered so, and starts
    /// nothing; a look says `Idle`.
    Interrupted(u64),
    /// The harness accepted a new turn containing this batch.
    Submitted,
    /// The harness answered that it takes no turn, and holds none of the batch.
    Refused,
    /// The harness holds none of the batch: it was never sent, or no turn
    /// that could hold it does.
    Absent,
    /// The harness cannot say whether it holds the batch.
    Unknown,
}

/// The delivery state of one message to one session. A message moves
/// forward through the states in this order, and the order is the derived
/// `Ord`.
///
/// No state proves that the session read the message, and no path
/// promises exactly-once delivery. A successful Stop write ends automatic
/// retries. Unacknowledged output stays pending and the original remains
/// retrievable in the inbox.
///
/// References:
/// - ADR-420 item 5: the states, what each one proves, and retries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeliveryState {
    /// No drain has handed the message to the session yet.
    Pending,
    /// An adapter has written the message into the harness's hook output.
    /// That shows what attend handed over, not what the harness did with it.
    Offered,
    /// The harness has taken a turn request that carries the message.
    Submitted,
}

impl DeliveryState {
    /// The state's stored name: `pending`, `offered` or `submitted`.
    pub fn as_str(self) -> &'static str {
        match self {
            DeliveryState::Pending => "pending",
            DeliveryState::Offered => "offered",
            DeliveryState::Submitted => "submitted",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_order_forward_and_serialize_by_name() {
        assert!(DeliveryState::Pending < DeliveryState::Offered && DeliveryState::Offered < DeliveryState::Submitted);
        for s in [DeliveryState::Pending, DeliveryState::Offered, DeliveryState::Submitted] {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.as_str()));
        }
    }
}
