// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The process serves one hook. Configuration and logging must agree on its
//! harness even in a shell with several harnesses' variables set.

use harness_api::HarnessKind;
use std::sync::Mutex;

/// The hook this process serves: a hook of `harness` for `session`, when
/// the payload names one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    pub harness: HarnessKind,
    pub session: Option<String>,
}

static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

/// Set before reading configuration or writing the first event.
pub fn bind(hook: Option<Hook>) {
    *HOOK.lock().unwrap_or_else(|e| e.into_inner()) = hook;
}

pub fn current() -> Option<Hook> {
    HOOK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
