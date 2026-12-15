// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Mechanical hook I/O that every thin hook host shares.
//!
//! A hook host is the program an agent harness runs for a hook event. A
//! thin host does three things: it decodes the harness's native payload
//! into a [`HookEvent`], it calls the shared operations every harness
//! calls, and it renders the [`HookOutput`] they return into the harness's
//! native output. This crate does the plumbing around those three steps,
//! the same for every harness:
//!
//! - It reads stdin up to a size cap ([`read_capped`]).
//! - It keeps a deadline that the caller sets a little inside the
//!   harness's hook timeout ([`Deadline`]). The operations see the deadline
//!   and stop early, and the host stops waiting for them when it passes.
//! - It runs the operations in a fixed order and joins their outputs into
//!   one response, giving each operation only the bytes that are still
//!   free under the harness's output budget ([`run_operations`]).
//! - It logs to stderr, since stdout carries the harness's output ([`log`]).
//!
//! This crate knows no harness and holds no attend or ways logic. The
//! adapter supplies the decode, the budget and the render through a
//! [`Host`], and maps a [`HostError`] to its harness's exit code.
//!
//! References:
//! - ADR-420 item 1: thin hosts, mechanical hook I/O in one shared crate,
//!   and several hooks on one event run in a fixed order with one bounded
//!   response.
//! - ADR-420 item 6: the output budget comes from the adapter.

use harness_api::{HookEvent, HookEventKind, HookOutput};
use std::fmt::Display;
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The text placed between two operations' contributions to the same
/// field of the joined output.
pub const SEPARATOR: &str = "\n\n";

/// One shared operation, such as attend's turn-boundary drain or the ways
/// engine's injection. It gets the event, the deadline and the most bytes
/// it may return, and it keeps its text within that number: what does not
/// fit stays with the operation for a later event. A plain function
/// pointer, so the composition root can list operations in a static table.
pub type Operation = fn(&HookEvent, &Deadline, usize) -> HookOutput;

/// The point in time a hook must finish by.
#[derive(Clone, Copy, Debug)]
pub struct Deadline {
    end: Instant,
}

impl Deadline {
    /// A deadline `budget` from now.
    pub fn after(budget: Duration) -> Deadline {
        Deadline { end: Instant::now() + budget }
    }

    /// The time left before the deadline, zero once it has passed.
    pub fn remaining(&self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }

    /// Whether the deadline has passed.
    pub fn passed(&self) -> bool {
        self.remaining().is_zero()
    }

    /// `want`, cut to what is left once `reserve` is kept back for the
    /// steps after this one.
    pub fn within(&self, want: Duration, reserve: Duration) -> Duration {
        want.min(self.remaining().saturating_sub(reserve))
    }
}

/// Why a hook run produced no output.
#[derive(Debug)]
pub enum HostError {
    /// Reading stdin failed.
    Read(std::io::Error),
    /// The payload was larger than the cap.
    InputTooLarge { limit: usize },
    /// The adapter could not decode the payload.
    Decode(String),
    /// The operations did not finish before the deadline.
    Deadline { after: Duration },
    /// An operation ended without returning, as a panic does.
    OperationFailed,
    /// The adapter could not render the output for this event.
    Render(String),
    /// The joined output was larger than the budget the adapter set.
    OverBudget { len: usize, budget: usize },
    /// Writing the output to stdout failed.
    Write(std::io::Error),
}

impl Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HostError::Read(e) => write!(f, "reading the hook payload failed: {e}"),
            HostError::InputTooLarge { limit } => write!(f, "the hook payload is larger than {limit} bytes"),
            HostError::Decode(e) => write!(f, "the hook payload could not be decoded: {e}"),
            HostError::Deadline { after } => write!(f, "the hook's operations did not finish within {} ms", after.as_millis()),
            HostError::OperationFailed => f.write_str("a hook operation ended without returning"),
            HostError::Render(e) => write!(f, "the hook output could not be rendered: {e}"),
            HostError::OverBudget { len, budget } => write!(f, "the hook output takes {len} bytes, over its budget of {budget}"),
            HostError::Write(e) => write!(f, "writing the hook output failed: {e}"),
        }
    }
}

impl std::error::Error for HostError {}

/// Writes one line to stderr, prefixed with the host's name. stdout is
/// reserved for the harness's output.
pub fn log(host: &str, message: impl Display) {
    eprintln!("{host}: {message}");
}

/// Reads all of `input`, refusing a payload larger than `cap` bytes.
pub fn read_capped(input: impl Read, cap: usize) -> Result<Vec<u8>, HostError> {
    let mut raw = Vec::new();
    input.take(cap as u64 + 1).read_to_end(&mut raw).map_err(HostError::Read)?;
    if raw.len() > cap {
        return Err(HostError::InputTooLarge { limit: cap });
    }
    Ok(raw)
}

/// Runs `operations` in order on `event` and joins what they return into
/// one output under `budget` bytes.
///
/// Each operation is offered the bytes still free, less a separator for
/// each field that already holds text. An operation that returns more than
/// it was offered is a bug in that operation: its part is dropped and
/// logged, and the others' parts stand. Once the deadline has passed, the
/// operations not yet run are skipped, so their work waits for a later
/// event.
pub fn run_operations(host: &str, operations: &[Operation], event: &HookEvent, deadline: &Deadline, budget: usize) -> HookOutput {
    let mut joined = HookOutput::new(budget);
    for (index, operation) in operations.iter().enumerate() {
        if deadline.passed() {
            log(host, format_args!("the deadline passed; operations {index} and later were skipped"));
            break;
        }
        let reserve = joined.additional_context.as_ref().map_or(0, |_| SEPARATOR.len()) + joined.block_reason.as_ref().map_or(0, |_| SEPARATOR.len());
        let offered = budget.saturating_sub(joined.len_bytes() + reserve);
        let part = operation(event, deadline, offered);
        if part.len_bytes() > offered {
            log(host, format_args!("operation {index} returned {} bytes, over the {offered} it was offered; its output is dropped", part.len_bytes()));
            continue;
        }
        append(&mut joined.additional_context, part.additional_context);
        append(&mut joined.block_reason, part.block_reason);
    }
    joined
}

fn append(field: &mut Option<String>, part: Option<String>) {
    match (field.as_mut(), part) {
        (_, None) => {}
        (None, Some(text)) => *field = Some(text),
        (Some(existing), Some(text)) => {
            existing.push_str(SEPARATOR);
            existing.push_str(&text);
        }
    }
}

/// One harness's thin host: the limits it keeps and the adapter functions
/// it calls. The adapter's crate supplies the functions; the host binary,
/// the composition root, builds the `Host` and supplies the operations.
pub struct Host<DecodeError, RenderError> {
    /// The name the host logs under.
    pub name: &'static str,
    /// The largest payload the host reads.
    pub max_input_bytes: usize,
    /// How long the hook may run: a little inside the harness's hook
    /// timeout, so the host finishes before the harness kills it.
    pub deadline: Duration,
    /// The adapter's decode of a native payload.
    pub decode: fn(&[u8]) -> Result<HookEvent, DecodeError>,
    /// The most bytes the harness takes in this event's output.
    pub budget_bytes: fn(&HookEventKind) -> usize,
    /// The adapter's render into the harness's native output; `None`
    /// writes nothing.
    pub render: fn(&HookEventKind, &HookOutput) -> Result<Option<serde_json::Value>, RenderError>,
}

impl<DecodeError: Display, RenderError: Display> Host<DecodeError, RenderError> {
    /// Handles one hook event: reads the payload from `input`, decodes it,
    /// runs `operations` in order under the deadline and the budget,
    /// renders the joined output and writes it to `output` as one line.
    ///
    /// On an error nothing is written, and the adapter maps the error to
    /// its harness's exit code. The operations run on a worker thread, so
    /// the host can stop waiting at the deadline even if an operation does
    /// not check it; the worker ends with the process.
    pub fn run(&self, input: impl Read, mut output: impl Write, operations: &'static [Operation]) -> Result<(), HostError> {
        let deadline = Deadline::after(self.deadline);
        let raw = read_capped(input, self.max_input_bytes)?;
        let event = (self.decode)(&raw).map_err(|e| HostError::Decode(e.to_string()))?;
        let budget = (self.budget_bytes)(&event.kind);

        let (send, receive) = mpsc::channel();
        let worker_event = event.clone();
        let name = self.name;
        std::thread::spawn(move || {
            let joined = run_operations(name, operations, &worker_event, &deadline, budget);
            let _ = send.send(joined);
        });
        let joined = match receive.recv_timeout(deadline.remaining()) {
            Ok(joined) => joined,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(HostError::Deadline { after: self.deadline }),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(HostError::OperationFailed),
        };
        if !joined.fits() {
            return Err(HostError::OverBudget { len: joined.len_bytes(), budget });
        }

        let rendered = (self.render)(&event.kind, &joined).map_err(|e| HostError::Render(e.to_string()))?;
        if let Some(value) = rendered {
            writeln!(output, "{value}").and_then(|()| output.flush()).map_err(HostError::Write)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::NativeId;

    fn event() -> HookEvent {
        HookEvent { session_id: NativeId::new("s").unwrap(), cwd: "/c".to_string(), turn_id: None, kind: HookEventKind::Stop { stop_hook_active: false } }
    }

    fn decode(raw: &[u8]) -> Result<HookEvent, String> {
        if raw == b"stop" {
            Ok(event())
        } else {
            Err(format!("unknown payload {:?}", String::from_utf8_lossy(raw)))
        }
    }

    fn render(_: &HookEventKind, out: &HookOutput) -> Result<Option<serde_json::Value>, String> {
        Ok(out.block_reason.as_ref().map(|r| serde_json::json!({ "reason": r })))
    }

    fn host(deadline: Duration) -> Host<String, String> {
        Host { name: "test-host", max_input_bytes: 16, deadline, decode, budget_bytes: |_| 20, render }
    }

    fn says(text: &'static str) -> HookOutput {
        HookOutput { additional_context: None, block_reason: Some(text.to_string()), budget_bytes: 0 }
    }

    fn first(_: &HookEvent, _: &Deadline, _: usize) -> HookOutput {
        says("first")
    }
    fn second(_: &HookEvent, _: &Deadline, _: usize) -> HookOutput {
        says("second")
    }
    fn greedy(_: &HookEvent, _: &Deadline, offered: usize) -> HookOutput {
        HookOutput { additional_context: Some("x".repeat(offered + 1)), block_reason: None, budget_bytes: 0 }
    }
    fn fills(_: &HookEvent, _: &Deadline, offered: usize) -> HookOutput {
        HookOutput { additional_context: Some("y".repeat(offered)), block_reason: None, budget_bytes: 0 }
    }
    fn slow(_: &HookEvent, _: &Deadline, _: usize) -> HookOutput {
        std::thread::sleep(Duration::from_secs(5));
        says("late")
    }
    fn panics(_: &HookEvent, _: &Deadline, _: usize) -> HookOutput {
        panic!("operation failed")
    }

    #[test]
    fn a_payload_over_the_cap_is_refused() {
        assert_eq!(read_capped(&b"0123456789"[..], 10).unwrap().len(), 10);
        assert!(matches!(read_capped(&b"0123456789!"[..], 10), Err(HostError::InputTooLarge { limit: 10 })));
    }

    #[test]
    fn operations_run_in_order_and_join_into_one_response() {
        static OPS: [Operation; 2] = [first, second];
        let mut out = Vec::new();
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\"reason\":\"first\\n\\nsecond\"}\n");
    }

    #[test]
    fn each_operation_is_offered_only_what_is_left() {
        let deadline = Deadline::after(Duration::from_secs(5));
        // "first" takes 5 bytes and the separator 2, so `fills` gets 13 of 20.
        let joined = run_operations("t", &[first, fills, second], &event(), &deadline, 20);
        assert_eq!(joined.block_reason.as_deref(), Some("first"), "nothing was left for second");
        assert_eq!(joined.additional_context.as_deref().map(str::len), Some(13));
        assert!(joined.fits());
    }

    #[test]
    fn an_operation_over_its_offer_is_dropped_and_the_rest_stand() {
        let deadline = Deadline::after(Duration::from_secs(5));
        let joined = run_operations("t", &[greedy, first], &event(), &deadline, 20);
        assert_eq!(joined.additional_context, None);
        assert_eq!(joined.block_reason.as_deref(), Some("first"));
    }

    #[test]
    fn an_empty_output_writes_nothing() {
        static OPS: [Operation; 0] = [];
        let mut out = Vec::new();
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn errors_write_nothing() {
        static SLOW: [Operation; 1] = [slow];
        static PANICS: [Operation; 1] = [panics];
        static NONE: [Operation; 0] = [];
        let mut out = Vec::new();
        assert!(matches!(host(Duration::from_secs(5)).run(&b"what"[..], &mut out, &NONE), Err(HostError::Decode(_))));
        assert!(matches!(host(Duration::from_secs(5)).run(&b"0123456789abcdefg"[..], &mut out, &NONE), Err(HostError::InputTooLarge { .. })));
        let started = Instant::now();
        assert!(matches!(host(Duration::from_millis(100)).run(&b"stop"[..], &mut out, &SLOW), Err(HostError::Deadline { .. })));
        assert!(started.elapsed() < Duration::from_secs(4), "the host stopped waiting at the deadline");
        assert!(matches!(host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &PANICS), Err(HostError::OperationFailed)));
        assert!(out.is_empty());
    }

    #[test]
    fn a_deadline_reports_what_is_left() {
        let deadline = Deadline::after(Duration::from_secs(10));
        assert!(!deadline.passed());
        assert_eq!(deadline.within(Duration::from_secs(1), Duration::from_secs(2)), Duration::from_secs(1));
        assert!(deadline.within(Duration::from_secs(60), Duration::from_secs(2)) <= Duration::from_secs(8));
        assert!(Deadline::after(Duration::ZERO).passed());
    }
}
