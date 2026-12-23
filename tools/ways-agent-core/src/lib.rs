// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What the ways agent and its clients share: engine profiles, the
//! session's engine, the key store, the kept continuance briefs, and the
//! socket protocol with its client. The judge's question and its reply parser are `judge-core`'s,
//! re-exported here as `judge`, `continuance`, `protocol::JudgeJob`,
//! `protocol::JudgeAnswer`, `profile::Effort` and `cost::Usage`.
//! The crate carries no network code, so the `ways` hook can link it without
//! TLS; the provider clients and the server live in `ways-agent`.
//!
//! References:
//! - ADR-502: the ways agent and the clients that call it.
//! - ADR-708: one judge engine per session.

pub mod briefs;
pub mod client;
pub mod continuance;
pub mod cost;
pub mod engine;
pub mod models;
pub mod keys;
pub mod live;
pub mod model_caps;
pub mod profile;
pub mod protocol;
pub mod settings;
pub mod spend;

pub use judge_core::judge;
