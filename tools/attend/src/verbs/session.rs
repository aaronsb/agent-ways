// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `session register` and `session end`: a session of any harness joins
//! attend's registry under a member id and a name, and leaves it.
//!
//! References:
//! - ADR-420 items 2 to 4: member ids, the mapping record, generations.

use attend_presence::registry::{End, RegisterError, Registry};
use harness_api::HarnessKind;
use serde::Serialize;

/// A registered session, as `attend session register` reports it.
#[derive(Debug, Clone, Serialize)]
pub struct Registered {
    pub member_id: String,
    pub harness: HarnessKind,
    pub native_id: String,
    /// The origin recorded at the first registration.
    pub origin: String,
    /// The name peers see the session by.
    pub name: String,
    /// The instance suffix; `None` for the bare name.
    pub instance: Option<String>,
    /// This attachment's connection generation; `attend session end
    /// --generation` names it.
    pub generation: u64,
}

/// What `attend session end` did.
#[derive(Debug, Clone, Serialize)]
pub struct Ended {
    pub member_id: String,
    /// Whether the attachment ended; `false` when the end named an older
    /// one and was ignored.
    pub ended: bool,
    /// The current generation.
    pub generation: u64,
}

/// Why a registration or an end failed.
#[derive(Debug)]
pub enum SessionError {
    UnknownHarness(harness_api::UnknownHarness),
    /// `--cwd` is not an absolute path.
    RelativeCwd(String),
    Registry(RegisterError),
    /// The heartbeat or the instance registry could not be written.
    Io(std::io::Error),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownHarness(e) => write!(f, "{e}"),
            Self::RelativeCwd(cwd) => write!(f, "--cwd must be an absolute path, not {cwd:?}"),
            Self::Registry(e) => write!(f, "{e}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Register session `native_id` of `harness`, which works at `cwd`: record
/// its binding, take the next generation, touch its heartbeat, and take a
/// name in the instance registry for its origin, so the allocator hands it
/// the next free suffix beside any live session there. A resume keeps its
/// member id and origin.
pub fn register(harness: &str, native_id: &str, cwd: &str) -> Result<Registered, SessionError> {
    let harness: HarnessKind = harness.parse().map_err(SessionError::UnknownHarness)?;
    if !std::path::Path::new(cwd).is_absolute() {
        return Err(SessionError::RelativeCwd(cwd.to_string()));
    }
    let (record, generation) = Registry::user().register(harness, native_id, cwd).map_err(SessionError::Registry)?;
    registered(record, generation)
}

pub(crate) fn registered(record: attend_presence::registry::Record, generation: u64) -> Result<Registered, SessionError> {
    let harness = record.harness;
    let member_id = record.member_id.to_string();
    // Live before the allocator runs, so its own registration and any other
    // registry call that judges it see it holding its name.
    attend_presence::heartbeat::touch(&member_id).map_err(SessionError::Io)?;
    let instance = attend_instances::Registry::new().register(&record.origin, &member_id).map_err(SessionError::Io)?;
    let (_, name) = crate::verbs::peers::names(&record.origin, &member_id, Some(&instance), &[]);
    Ok(Registered {
        member_id,
        harness,
        native_id: record.native_id.to_string(),
        origin: record.origin,
        name,
        instance: Some(instance).filter(|i| i != attend_instances::BARE),
        generation,
    })
}

/// End session `native_id` of `harness`: the attachment of `generation`, or
/// the current one.
pub fn end(harness: &str, native_id: &str, generation: Option<u64>) -> Result<Ended, SessionError> {
    let harness: HarnessKind = harness.parse().map_err(SessionError::UnknownHarness)?;
    let native = harness_api::NativeId::new(native_id).map_err(|e| SessionError::Registry(e.into()))?;
    let member_id = attend_presence::registry::member_id(harness, &native).map_err(|e| SessionError::Registry(e.into()))?.to_string();
    Ok(match Registry::user().end(harness, native_id, generation).map_err(SessionError::Registry)? {
        End::Ended(generation) => Ended { member_id, ended: true, generation },
        End::Ignored { current } => Ended { member_id, ended: false, generation: current },
    })
}
