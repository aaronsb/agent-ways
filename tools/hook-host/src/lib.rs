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
//! - It runs each operation's commit only once the response is written
//!   ([`Part`]).
//! - It logs to stderr, since stdout carries the harness's output ([`log`]),
//!   and it can make a panic exit with the harness's code
//!   ([`exit_on_panic`]).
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
//! - ADR-521 item 2: a limit the adapter does not know is unknown, and the
//!   host then keeps to the quieter choice.

use harness_api::{HookEvent, HookEventKind, HookOutput, Limit};
use std::fmt::Display;
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The text placed between two operations' contributions to the same
/// field of the joined output.
pub const SEPARATOR: &str = "\n\n";

/// The most bytes one hook adds where the adapter does not know what its
/// harness takes. The harnesses read so far show the agent at least the
/// first 2,000 characters of a text over their limit, so a text this short
/// arrives.
pub const QUIET_BYTES: usize = 2_000;

/// How long one hook runs where the adapter does not know what its harness
/// allows: half the shortest bound any hook of ours is registered with.
pub const QUIET_TIME: Duration = Duration::from_secs(5);

/// What an operation does once its output has reached the harness, such
/// as marking the messages it framed as offered.
pub type Commit = Box<dyn FnOnce() + Send>;

/// What one operation returns: the text it wants in the response, and the
/// commit that records the text as sent.
///
/// The host runs the commit only after it has written and flushed the
/// whole response, so an operation never records as sent what the harness
/// never received. A part the host drops, and every part of a run that
/// fails (the deadline, a refused render, a failed write), has its commit
/// discarded.
///
/// References:
/// - ADR-420 item 5: a message is offered once an adapter has written it
///   into the harness's hook output.
pub struct Part {
    pub output: HookOutput,
    pub commit: Option<Commit>,
}

impl Part {
    /// A part with nothing to record once it is written.
    pub fn new(output: HookOutput) -> Part {
        Part { output, commit: None }
    }

    /// A part whose `commit` runs once the response is written.
    pub fn with_commit(output: HookOutput, commit: impl FnOnce() + Send + 'static) -> Part {
        Part { output, commit: Some(Box::new(commit)) }
    }
}

/// One shared operation, such as attend's turn-boundary drain or the ways
/// engine's injection. It gets the event, the deadline and the most bytes
/// it may return, and it keeps its text within that number: what does not
/// fit stays with the operation for a later event.
///
/// An operation changes no durable state itself. Whatever records its
/// output as sent goes in the [`Part`]'s commit. The host may stop
/// waiting for an operation at the deadline and exit while it still runs.
///
/// A plain function pointer, so the composition root can list operations
/// in a static table.
pub type Operation = fn(&HookEvent, &Deadline, usize) -> Part;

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
    /// An operation ended without returning. A panic that unwinds ends
    /// here. Where panics abort, as in the workspace's release profile, a
    /// panic never reaches the host; a host binary calls [`exit_on_panic`]
    /// with this error's exit code, so the process still exits with it.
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

/// Makes a panic anywhere in the process log to stderr and exit with
/// `code`. The panic hook runs before a panic unwinds or aborts, so the
/// harness sees its own failure code and never the abort's signal.
pub fn exit_on_panic(host: &'static str, code: i32) {
    std::panic::set_hook(Box::new(move |info| {
        log(host, format_args!("panicked: {info}"));
        std::process::exit(code);
    }));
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

/// The operations' parts joined into one output, with the commits of the
/// parts it took, in operation order.
pub struct Joined {
    pub output: HookOutput,
    pub commits: Vec<Commit>,
}

/// Runs `operations` in order on `event` and joins what they return into
/// one output under `budget` bytes.
///
/// Each operation is offered the bytes still free, less a separator for
/// each field that already holds text. An operation that returns more than
/// it was offered is a bug in that operation: its part is dropped and
/// logged with its commit, and the others' parts stand. An empty string
/// counts as no text. Once the deadline has passed, the operations not yet
/// run are skipped, so their work waits for a later event.
pub fn run_operations(host: &str, operations: &[Operation], event: &HookEvent, deadline: &Deadline, budget: usize) -> Joined {
    let mut joined = Joined { output: HookOutput::new(budget), commits: Vec::new() };
    for (index, operation) in operations.iter().enumerate() {
        if deadline.passed() {
            log(host, format_args!("the deadline passed; operations {index} and later were skipped"));
            break;
        }
        let out = &joined.output;
        let reserve = out.additional_context.as_ref().map_or(0, |_| SEPARATOR.len()) + out.block_reason.as_ref().map_or(0, |_| SEPARATOR.len());
        let offered = budget.saturating_sub(out.len_bytes() + reserve);
        let part = operation(event, deadline, offered);
        if part.output.len_bytes() > offered {
            log(host, format_args!("operation {index} returned {} bytes, over the {offered} it was offered; its output is dropped", part.output.len_bytes()));
            continue;
        }
        append(&mut joined.output.additional_context, part.output.additional_context);
        append(&mut joined.output.block_reason, part.output.block_reason);
        joined.commits.extend(part.commit);
    }
    joined
}

fn append(field: &mut Option<String>, part: Option<String>) {
    let Some(text) = part.filter(|t| !t.is_empty()) else { return };
    match field {
        None => *field = Some(text),
        Some(existing) => {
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
    /// How long the operations may run: a little inside the harness's hook
    /// timeout, so the host finishes before the harness kills it. It bounds
    /// only the wait for the operations; reading stdin and writing stdout
    /// block outside it.
    pub deadline: Limit<Duration>,
    /// The adapter's decode of a native payload.
    pub decode: fn(&[u8]) -> Result<HookEvent, DecodeError>,
    /// The most bytes the harness takes in this event's output.
    pub budget_bytes: fn(&HookEventKind) -> Limit<usize>,
    /// The adapter's render into the harness's native output; `None`
    /// writes nothing.
    pub render: fn(&HookEventKind, &HookOutput) -> Result<Option<serde_json::Value>, RenderError>,
}

impl<DecodeError: Display, RenderError: Display> Host<DecodeError, RenderError> {
    /// Handles one hook event: reads the payload from `input`, decodes it,
    /// runs `operations` in order under the deadline and the budget,
    /// renders the joined output, writes it to `output` as one line, and
    /// then runs the operations' commits in order.
    ///
    /// On an error nothing is written and no commit runs; the adapter maps
    /// the error to its harness's exit code. The operations run on a worker
    /// thread, so the host can stop waiting at the deadline even if an
    /// operation does not check it; the worker ends with the process.
    pub fn run(&self, input: impl Read, mut output: impl Write, operations: &'static [Operation]) -> Result<(), HostError> {
        let time = self.deadline.known().unwrap_or(QUIET_TIME);
        let deadline = Deadline::after(time);
        let raw = read_capped(input, self.max_input_bytes)?;
        let event = (self.decode)(&raw).map_err(|e| HostError::Decode(e.to_string()))?;
        let budget = (self.budget_bytes)(&event.kind).known().unwrap_or(QUIET_BYTES);

        let (send, receive) = mpsc::channel();
        let worker_event = event.clone();
        let name = self.name;
        std::thread::spawn(move || {
            let _ = send.send(run_operations(name, operations, &worker_event, &deadline, budget));
        });
        let joined = match receive.recv_timeout(deadline.remaining()) {
            Ok(joined) => joined,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err(HostError::Deadline { after: time }),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(HostError::OperationFailed),
        };
        if !joined.output.fits() {
            return Err(HostError::OverBudget { len: joined.output.len_bytes(), budget });
        }

        let rendered = (self.render)(&event.kind, &joined.output).map_err(|e| HostError::Render(e.to_string()))?;
        if let Some(value) = rendered {
            writeln!(output, "{value}").and_then(|()| output.flush()).map_err(HostError::Write)?;
        }
        for commit in joined.commits {
            commit();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_api::NativeId;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn event() -> HookEvent {
        HookEvent { session_id: NativeId::new("s").unwrap(), agent_id: None, cwd: "/c".to_string(), turn_id: None, kind: HookEventKind::Stop { stop_hook_active: false } }
    }

    fn decode(raw: &[u8]) -> Result<HookEvent, String> {
        if raw == b"stop" {
            Ok(event())
        } else {
            Err(format!("unknown payload {:?}", String::from_utf8_lossy(raw)))
        }
    }

    /// Writes the block reason, and refuses one that says "refuse".
    fn render(_: &HookEventKind, out: &HookOutput) -> Result<Option<serde_json::Value>, String> {
        match out.block_reason.as_deref() {
            Some("refuse") => Err("refused".to_string()),
            reason => Ok(reason.map(|r| serde_json::json!({ "reason": r }))),
        }
    }

    fn host(deadline: Duration) -> Host<String, String> {
        Host { name: "test-host", max_input_bytes: 16, deadline: Limit::Known(deadline), decode, budget_bytes: |_| Limit::Known(20), render }
    }

    fn says(text: &str) -> HookOutput {
        HookOutput { additional_context: None, block_reason: Some(text.to_string()), budget_bytes: 0 }
    }

    fn context(text: String) -> HookOutput {
        HookOutput { additional_context: Some(text), block_reason: None, budget_bytes: 0 }
    }

    fn first(_: &HookEvent, _: &Deadline, _: usize) -> Part {
        Part::new(says("first"))
    }
    fn second(_: &HookEvent, _: &Deadline, _: usize) -> Part {
        Part::new(says("second"))
    }
    fn empty(_: &HookEvent, _: &Deadline, _: usize) -> Part {
        Part::new(HookOutput { additional_context: Some(String::new()), block_reason: Some(String::new()), budget_bytes: 0 })
    }
    fn fills(_: &HookEvent, _: &Deadline, offered: usize) -> Part {
        Part::new(context("y".repeat(offered)))
    }
    fn panics(_: &HookEvent, _: &Deadline, _: usize) -> Part {
        panic!("operation failed")
    }

    /// One counter per test, so tests running in parallel do not share one.
    macro_rules! counted {
        ($counter:ident, $name:ident, $output:expr) => {
            static $counter: AtomicUsize = AtomicUsize::new(0);
            #[allow(unused_variables)]
            fn $name(_: &HookEvent, _: &Deadline, offered: usize) -> Part {
                Part::with_commit($output(offered), || {
                    $counter.fetch_add(1, Ordering::SeqCst);
                })
            }
        };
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
        assert_eq!(joined.output.block_reason.as_deref(), Some("first"), "nothing was left for second");
        assert_eq!(joined.output.additional_context.as_deref().map(str::len), Some(13));
        assert!(joined.output.fits());
    }

    /// An adapter that knows neither limit gets the quiet ones, and a known
    /// budget of 0 is not unknown.
    #[test]
    fn unknown_limits_take_the_quiet_ones() {
        static OFFERED: AtomicUsize = AtomicUsize::new(0);
        static LEFT_MS: AtomicUsize = AtomicUsize::new(0);
        fn records(_: &HookEvent, deadline: &Deadline, offered: usize) -> Part {
            OFFERED.store(offered, Ordering::SeqCst);
            LEFT_MS.store(deadline.remaining().as_millis() as usize, Ordering::SeqCst);
            Part::new(HookOutput::new(offered))
        }
        static OPS: [Operation; 1] = [records];
        let unknown = Host { deadline: Limit::Unknown, budget_bytes: |_| Limit::Unknown, ..host(Duration::ZERO) };
        unknown.run(&b"stop"[..], Vec::new(), &OPS).unwrap();
        assert_eq!(OFFERED.load(Ordering::SeqCst), QUIET_BYTES);
        assert!((1..=QUIET_TIME.as_millis() as usize).contains(&LEFT_MS.load(Ordering::SeqCst)));
        let none = Host { budget_bytes: |_| Limit::Known(0), ..host(Duration::from_secs(5)) };
        none.run(&b"stop"[..], Vec::new(), &OPS).unwrap();
        assert_eq!(OFFERED.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn an_empty_string_is_no_text() {
        let deadline = Deadline::after(Duration::from_secs(5));
        let joined = run_operations("t", &[empty], &event(), &deadline, 20);
        assert!(joined.output.is_empty(), "{:?}", joined.output);
        let joined = run_operations("t", &[first, empty, second], &event(), &deadline, 20);
        assert_eq!(joined.output.block_reason.as_deref(), Some("first\n\nsecond"), "no stray separator");
        static OPS: [Operation; 1] = [empty];
        let mut out = Vec::new();
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert!(out.is_empty(), "an empty reason renders as no reason");
    }

    #[test]
    fn an_empty_output_writes_nothing() {
        static OPS: [Operation; 0] = [];
        let mut out = Vec::new();
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn commits_run_in_order_after_the_write() {
        static ORDER: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
        fn a(_: &HookEvent, _: &Deadline, _: usize) -> Part {
            Part::with_commit(says("a"), || ORDER.lock().unwrap().push("a"))
        }
        fn b(_: &HookEvent, _: &Deadline, _: usize) -> Part {
            Part::with_commit(says("b"), || ORDER.lock().unwrap().push("b"))
        }
        static OPS: [Operation; 2] = [a, b];
        /// Fails the test if a commit ran before the response was written.
        struct Watch(Vec<u8>);
        impl Write for Watch {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                assert!(ORDER.lock().unwrap().is_empty(), "a commit ran before the write");
                self.0.write(buf)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut out = Watch(Vec::new());
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert_eq!(String::from_utf8(out.0).unwrap(), "{\"reason\":\"a\\n\\nb\"}\n");
        assert_eq!(*ORDER.lock().unwrap(), ["a", "b"]);
    }

    #[test]
    fn no_commit_runs_when_the_render_is_refused() {
        counted!(RAN, refused, |_| says("refuse"));
        static OPS: [Operation; 1] = [refused];
        let mut out = Vec::new();
        assert!(matches!(host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS), Err(HostError::Render(_))));
        assert!(out.is_empty());
        assert_eq!(RAN.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn no_commit_runs_when_the_write_fails() {
        counted!(RAN, written, |_| says("x"));
        static OPS: [Operation; 1] = [written];
        struct Broken;
        impl Write for Broken {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(matches!(host(Duration::from_secs(5)).run(&b"stop"[..], Broken, &OPS), Err(HostError::Write(_))));
        assert_eq!(RAN.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn no_commit_runs_for_a_part_over_its_budget() {
        counted!(RAN, greedy, |offered: usize| context("x".repeat(offered + 1)));
        static OPS: [Operation; 2] = [greedy, first];
        let mut out = Vec::new();
        host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &OPS).unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "{\"reason\":\"first\"}\n", "the other part stands");
        assert_eq!(RAN.load(Ordering::SeqCst), 0, "the dropped part's commit is discarded");
    }

    #[test]
    fn no_commit_runs_past_the_deadline() {
        counted!(RAN, slow, |_| {
            std::thread::sleep(Duration::from_millis(300));
            says("late")
        });
        static OPS: [Operation; 1] = [slow];
        let mut out = Vec::new();
        assert!(matches!(host(Duration::from_millis(50)).run(&b"stop"[..], &mut out, &OPS), Err(HostError::Deadline { .. })));
        std::thread::sleep(Duration::from_millis(400));
        assert!(out.is_empty());
        assert_eq!(RAN.load(Ordering::SeqCst), 0, "the late part's commit never ran");
    }

    #[test]
    fn errors_write_nothing() {
        static PANICS: [Operation; 1] = [panics];
        static NONE: [Operation; 0] = [];
        let mut out = Vec::new();
        assert!(matches!(host(Duration::from_secs(5)).run(&b"what"[..], &mut out, &NONE), Err(HostError::Decode(_))));
        assert!(matches!(host(Duration::from_secs(5)).run(&b"0123456789abcdefg"[..], &mut out, &NONE), Err(HostError::InputTooLarge { .. })));
        assert!(matches!(host(Duration::from_secs(5)).run(&b"stop"[..], &mut out, &PANICS), Err(HostError::OperationFailed)));
        assert!(out.is_empty());
    }

    /// The test re-runs itself as a child with `exit_on_panic` installed
    /// and a panicking thread; the child must exit with the given code, not
    /// the test harness's 101 for a panic.
    #[test]
    fn a_panic_exits_with_the_code_given() {
        if std::env::var_os("HOOK_HOST_PANIC_CHILD").is_some() {
            exit_on_panic("child", 7);
            let _ = std::thread::spawn(|| panic!("boom")).join();
            unreachable!("the panic hook exits");
        }
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::a_panic_exits_with_the_code_given", "--nocapture"])
            .env("HOOK_HOST_PANIC_CHILD", "1")
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(7), "{}", String::from_utf8_lossy(&child.stderr));
        assert!(String::from_utf8_lossy(&child.stderr).contains("child: panicked: "));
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
