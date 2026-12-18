// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The one activation driver every harness shares.
//!
//! An adapter states what its harness needs in one target as an
//! [`ActivationSpec`](harness_api::ActivationSpec): links, hook entries,
//! strings, scalars, named entries, extensions and protected pointers. This
//! crate turns the spec and the target's base into a [`Plan`], applies it
//! under `--commit`, and withdraws it ([`plan`], [`apply`]). It is the only
//! code that writes a harness's files or runs a harness's registration
//! commands, and it knows no harness: every file name, key, command and
//! program comes from the spec.
//!
//! - [`codec`]: JSON with key order kept, and TOML with the user's comments
//!   kept, read and written through JSON pointers.
//! - [`base`]: the base store, what the last apply wrote.
//! - The merge-with-base of each item kind, generalised from the three-way
//!   merge `ways-cli` runs for the first harness's settings file; every write keeps a backup and checks that the
//!   user's view of the document is unchanged.
//! - [`detect`]: which harnesses the host has, from the registry rows.
//! - The running-harness rule: a step that writes a document the harness
//!   writes while it runs is blocked while a process of that harness runs,
//!   unless it is an ancestor of the run, and `--force` runs it.
//!
//! References:
//! - ADR-520 item 3: the driver, its item kinds, the base store, the merge
//!   and withdrawal rules, the running-harness rule and the plan's shape.
//! - ADR-142, ADR-144: the three-way merge and the one reconciler this
//!   generalises.
//! - ADR-511: every mutating verb reports before `--commit`.

pub mod base;
pub mod codec;
pub mod detect;
mod doc;
mod driver;
pub mod env;
mod link;
pub mod plan;
pub mod pointer;
mod registrar;
pub mod template;

pub use base::BaseStore;
pub use driver::{apply, plan, Context};
pub use env::{HostProcesses, Output, Proc, Processes, Runner, SystemRunner};
pub use link::same_path;
pub use plan::{Applied, Blocker, Mode, Plan, State, Step};

/// Why the driver could not plan or apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}
