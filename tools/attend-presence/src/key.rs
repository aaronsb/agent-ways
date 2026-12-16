// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The names attend gives a project's signal tray and instance registry.
//! The key is computed in `harness_api::project`, so the ways engine names
//! a project's handoffs folder by it without linking attend's presence
//! code; this module keeps attend's call sites where they were.
//!
//! References:
//! - ADR-420 item 4: the project-key function lives in harness-neutral
//!   code, keeping exactly the names it produces.

pub use harness_api::project::{attend_key, attend_key_slug};
