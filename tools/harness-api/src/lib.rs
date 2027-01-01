// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The value types that every agent harness shares with attend and the ways
//! engine.
//!
//! An agent harness is a program that runs an agent session, such as Claude
//! Code or Codex. attend and the ways engine are split into a core that
//! knows no harness and one adapter crate per harness. This crate is what
//! both sides agree on:
//!
//! - [`HarnessKind`]: which harness, and the prefix its lines carry in a
//!   signal's `from` field.
//! - [`NativeId`] and [`MemberId`]: the id a harness gives its session, and
//!   the UUID-shaped id attend knows the session by, with
//!   [`MemberId::derive`] for a harness other than Claude Code.
//! - [`SessionRef`] and [`Resolution`]: a session bound to its member id,
//!   and the answers to "which session is this process".
//! - [`DeliveryState`]: how far a message has got on its way to a session.
//! - [`HookEvent`] and [`HookOutput`]: a harness's hook payload and hook
//!   output, in a shape no harness owns.
//! - [`Discover`]: one harness's answer to "which session is this
//!   process", and [`resolve_first`] over several.
//! - [`Descriptor`] and [`REGISTRY`]: each harness's row of facts as data:
//!   its program, its home, how its tool shell names its session, its host,
//!   and its facility table of [`Facility`] by [`Support`], with
//!   [`Unsupported`] for an operation that needs a facility it lacks.
//! - [`activation`]: the [`ActivationSpec`] an adapter gives the activation
//!   driver for one target, protocol version [`PROTOCOL_VERSION`].
//! - [`Lifecycle`]: one harness's evidence of which of its sessions run and
//!   which exited, with the [`Presence`] the core gives a session from it.
//! - [`Limit`]: a fact an adapter reports, or that it does not know it, and
//!   [`TextLimit`], the text one hook may add.
//! - [`Usage`]: the optional capability that gives a session's
//!   [`TurnUsage`]: the tokens and model of its newest turn, and its
//!   [`ContextWindow`].
//! - [`project`]: the origin a session counts as having started in, and
//!   attend's key for a project, which names its tray and its handoffs
//!   folder for every harness. Pure functions over a path string.
//!
//! This crate does no I/O: it reads no file and no environment variable,
//! and it starts no process. It holds no adapter either. Code that knows a
//! harness's files, hook JSON or configuration lives in that harness's
//! adapter crate, which depends on this one. The capability traits, such
//! as discovering sessions and delivering messages, join this crate one at
//! a time, each together with its first consumer.
//!
//! References:
//! - ADR-420 item 1: the crate kinds, and what `harness-api` holds.
//! - ADR-420 item 2: the capabilities the traits will carry.
//! - ADR-420 item 3: member ids and their derivation.
//! - ADR-420 item 4: attend's project key, in harness-neutral code.
//! - ADR-520 items 1, 3 and 7: the descriptor's home, version and host
//!   fields, the activation spec, and the capability declaration.
//! - ADR-521 item 2: an adapter reports limits and features.

pub mod activation;
mod capability;
mod delivery;
mod descriptor;
mod discover;
mod harness;
mod hook;
mod id;
mod lifecycle;
mod limit;
pub mod project;
mod session;
mod usage;

pub use activation::{ActivationSpec, PROTOCOL_VERSION};
pub use capability::{capabilities_json, Facility, Support, Unsupported};
pub use delivery::{Candidate, DeliveryState, Discovery, TerminalProcess, WakeRequest, WakeResult};
pub use descriptor::{Descriptor, Home, HookReview, McpBinding, ReviewerPolicy, ToolPolicy, ToolRegistration, ToolStorage, StatusLine, StatusLinePolicy, DESCRIPTORS, MCP_TOOLS, REGISTRY};
pub use discover::{hold_to_nearest, resolve_first, Discover};
pub use harness::{HarnessKind, UnknownHarness};
pub use hook::{tool_result_failed, HookEvent, HookEventKind, HookOutput, StartSource};
pub use id::{is_member_id_shape, IdError, MemberId, NativeId, NAMESPACE};
pub use lifecycle::{Evidence, Lifecycle, Presence, Sighting};
pub use limit::{Limit, Over, TextLimit, TextUnit};
pub use session::{Resolution, SessionRef};
pub use usage::{ContextWindow, CountSource, Owner, Thread, TurnUsage, Usage, WindowSource};
