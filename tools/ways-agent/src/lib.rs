// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The ways agent (ADR-502): one resident process per user that judges whether
//! a way the matcher picked is relevant to the conversation (ADR-196) and is
//! the one process that reads the provider key.
//!
//! The shared pieces (profiles, the key store, the judge's question, the
//! socket protocol and its client) live in `ways-agent-core`, which the hook
//! links; this crate adds the provider HTTP clients and the server.

pub use ways_agent_core::{client, continuance, cost, engine, judge, keys, model_caps, models, profile, protocol};

pub mod net;
pub mod report;
#[cfg(unix)]
pub mod server;
