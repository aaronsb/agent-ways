// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The judge's question and its verdicts, the same for every engine and
//! every harness: the relevance judge's prompt in its three reply forms
//! and the parser of its reply, the continuance judge's brief and its
//! closed verdict, and the job a subscription engine carries to the model.
//!
//! The crate does no I/O and links no harness adapter, so any host can
//! build a judge request with it.
//!
//! References:
//! - ADR-714 §1: agent-ways builds the judge prompt and reads the verdict
//!   for every harness.

pub mod call;
pub mod continuance;
pub mod job;
pub mod judge;
