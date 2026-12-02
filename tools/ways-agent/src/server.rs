// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The resident agent (ADR-502 §1-4, §8).
//!
//! One per user, listening on a Unix socket of mode 0600 and answering only
//! connections from the same uid. It starts under an exclusive lock, so two
//! hooks racing to start it leave one agent; it exits when idle, and when its
//! own binary is replaced on disk, so an update takes effect at the next
//! prompt. Each connection carries one request and gets its own thread;
//! provider calls share one connection pool and a machine-wide cap.

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{bail, Context, Result};

use crate::continuance;
use crate::cost::JudgeCall;
use crate::engine::{Continuance, Resolution, EXPLICIT};
use crate::judge::{self, Candidate};
use crate::profile::{self, Mode, Profile, Provider, Settings};
use crate::protocol::{self, ContinuanceRequest, Continued, Envelope, JudgeRequest, Judged, Reply, Request, Status, Verdict};
use crate::{keys, net};

/// The longest request line the agent reads.
const MAX_REQUEST: u64 = 4 * 1024 * 1024;

/// The fallback reason of a request whose engine judges inside Claude Code,
/// which the hook should have sent to the session's host (ADR-708 §2).
const NOT_AGENT_ENGINE: &str = "not_agent_engine";
/// Latency samples kept for the status percentiles.
const SAMPLES: usize = 200;

pub struct Options {
    pub idle: Duration,
}

/// Runs the agent until it is idle, replaced, or told to shut down. Returns
/// `Ok` without serving when another agent holds the lock.
pub fn serve(options: Options) -> Result<()> {
    let sock = protocol::socket_path();
    let dir = sock.parent().context("socket path has no parent")?.to_path_buf();
    protocol::secure_dir(&dir).map_err(anyhow::Error::msg)?;
    // The lock names `<target>.lock`: the socket path without its extension,
    // so the lock file is the `<sock stem>.lock` an older agent also takes.
    let lock_target = sock.with_extension("");
    let Some(lock) = agent_settings::writer::Lock::try_acquire(&lock_target)
        .with_context(|| format!("locking {}", agent_settings::writer::lock_path(&lock_target).display()))?
    else {
        return Ok(());
    };
    // Holding the lock, a socket left behind is stale. Anything else at the
    // path is not ours to delete.
    match std::fs::symlink_metadata(&sock) {
        Ok(m) if m.file_type().is_socket() => std::fs::remove_file(&sock)?,
        Ok(_) => bail!("{} exists and is not a socket; not replacing it", sock.display()),
        Err(_) => {}
    }
    let listener = UnixListener::bind(&sock).with_context(|| format!("binding {}", sock.display()))?;
    std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))?;

    let state = Arc::new(State::new());
    let exe = Exe::current();
    watchdog(Arc::clone(&state), sock.clone(), options.idle, exe.clone());

    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            // Out of descriptors, say: wait rather than spin.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let state = Arc::clone(&state);
        let sock = sock.clone();
        let exe = exe.clone();
        state.conns.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            state.touch();
            let shutdown = {
                // Released on every exit from this block, unwinding included.
                let _conn = ConnGuard(&state);
                handle(stream, &state)
            };
            state.touch();
            if shutdown {
                // Let other sessions' calls finish, for a few seconds at most.
                let until = Instant::now() + Duration::from_secs(5);
                while state.conns.load(Ordering::SeqCst) > 0 && Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(20));
                }
                leave(&sock);
            }
            // A replaced binary exits once no connection is open; the
            // watchdog catches the case where another still was.
            if state.conns.load(Ordering::SeqCst) == 0 && exe.as_ref().is_some_and(Exe::replaced) {
                leave(&sock);
            }
        });
    }
    drop(lock);
    Ok(())
}

/// One open connection, counted until dropped.
struct ConnGuard<'a>(&'a State);

impl Drop for ConnGuard<'_> {
    fn drop(&mut self) {
        self.0.conns.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Removes the socket and exits. The lock goes with the process.
fn leave(sock: &Path) -> ! {
    let _ = std::fs::remove_file(sock);
    std::process::exit(0);
}

fn watchdog(state: Arc<State>, sock: PathBuf, idle: Duration, exe: Option<Exe>) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(5));
        let busy = state.conns.load(Ordering::SeqCst) > 0;
        if !busy && (state.idle_for() >= idle || exe.as_ref().is_some_and(Exe::replaced)) {
            leave(&sock);
        }
    });
}

/// Handles one connection. True when the request was a shutdown.
fn handle(stream: UnixStream, state: &State) -> bool {
    if !same_user(&stream) {
        return false;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    if BufReader::new((&stream).take(MAX_REQUEST)).read_line(&mut line).is_err() {
        return false;
    }
    let (reply, shutdown) = match serde_json::from_str::<Envelope>(&line) {
        Err(e) => (Reply::Error { message: format!("bad request: {e}") }, false),
        Ok(env) if env.protocol != protocol::PROTOCOL => (
            Reply::Error { message: format!("protocol {} not served; this agent speaks {}", env.protocol, protocol::PROTOCOL) },
            false,
        ),
        Ok(env) => match env.request {
            Request::Judge(_) | Request::Continuance(_) if state.draining.load(Ordering::SeqCst) => {
                (Reply::Fallback { reason: "agent_stopping".into(), latency_ms: 0, call: None }, false)
            }
            Request::Judge(req) => (state.judge(req), false),
            Request::Continuance(req) => (state.continuance(&req, &profile::user_layer_path()), false),
            Request::Status => (Reply::Status(state.status()), false),
            Request::Shutdown => {
                state.draining.store(true, Ordering::SeqCst);
                (Reply::Ok, true)
            }
        },
    };
    let envelope = protocol::ReplyEnvelope { agent: agent_id(), reply };
    if let Ok(mut text) = serde_json::to_string(&envelope) {
        text.push('\n');
        let _ = (&stream).write_all(text.as_bytes());
    }
    shutdown
}

fn agent_id() -> protocol::AgentId {
    protocol::AgentId {
        version: env!("CARGO_PKG_VERSION").to_string(),
        core: protocol::CORE_VERSION.to_string(),
        exe: std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
    }
}

/// True when the peer runs as this user.
fn same_user(stream: &UnixStream) -> bool {
    // SAFETY: getuid has no preconditions and cannot fail.
    let me = unsafe { libc::getuid() };
    peer_uid(stream) == Some(me)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: SO_PEERCRED fills a ucred of the length we pass.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: getpeereid writes the two ids of a connected Unix socket.
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    (rc == 0).then_some(uid)
}

/// The binary this agent runs from, to notice an update replacing it.
#[derive(Clone)]
struct Exe {
    path: PathBuf,
    stamp: (SystemTime, u64),
}

impl Exe {
    fn current() -> Option<Exe> {
        let path = std::env::current_exe().ok()?;
        let stamp = Self::stamp(&path)?;
        Some(Exe { path, stamp })
    }

    fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    /// Changed or gone: an update that swaps the file changes its stamp, and
    /// one that removes it fails the stat.
    fn replaced(&self) -> bool {
        Self::stamp(&self.path) != Some(self.stamp)
    }
}

struct State {
    started: Instant,
    /// Connections accepted and not yet answered. Exits wait for zero.
    conns: AtomicUsize,
    /// Set by a shutdown: new judge requests fall back while open ones finish.
    draining: std::sync::atomic::AtomicBool,
    last_activity: AtomicU64,
    http: ureq::Agent,
    slots: Mutex<usize>,
    freed: Condvar,
    /// Set while a key check runs in the background, so a burst of first
    /// prompts starts one check.
    checking: Arc<std::sync::atomic::AtomicBool>,
    stats: Mutex<Stats>,
}

#[derive(Default)]
struct Stats {
    requests: u64,
    judged: u64,
    fallbacks: BTreeMap<String, u64>,
    latencies: VecDeque<u64>,
}

impl State {
    fn new() -> State {
        State {
            started: Instant::now(),
            conns: AtomicUsize::new(0),
            draining: std::sync::atomic::AtomicBool::new(false),
            last_activity: AtomicU64::new(agent_fmt::when::now_secs()),
            http: net::agent(Duration::from_secs(60)),
            slots: Mutex::new(0),
            freed: Condvar::new(),
            checking: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            stats: Mutex::new(Stats::default()),
        }
    }

    fn touch(&self) {
        self.last_activity.store(agent_fmt::when::now_secs(), Ordering::Relaxed);
    }

    fn idle_for(&self) -> Duration {
        Duration::from_secs(agent_fmt::when::now_secs().saturating_sub(self.last_activity.load(Ordering::Relaxed)))
    }

    fn in_flight(&self) -> usize {
        *self.slots.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Settings re-read per request, so `ways settings` and key changes
    /// apply without a restart.
    /// A broken agent.yaml or a bad `mode` fails closed: the gate is off.
    fn settings() -> Result<Option<Settings>> {
        Self::settings_as(None)
    }

    /// [`State::settings`] with the session's engine in place of agent.yaml's
    /// (ADR-708 §2), when the request names one.
    fn settings_as(engine: Option<&str>) -> Result<Option<Settings>> {
        Self::settings_at(&profile::user_layer_path(), engine, |p| keys::locate(p).is_some())
    }

    fn settings_at(path: &std::path::Path, engine: Option<&str>, has_key: impl Fn(Provider) -> bool) -> Result<Option<Settings>> {
        profile::gate_settings_as(path, engine, has_key)
    }

    fn judge(&self, req: JudgeRequest) -> Reply {
        let begun = Instant::now();
        let outcome = self.judge_inner(&req, begun);
        let latency_ms = begun.elapsed().as_millis() as u64;
        let mut stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        stats.requests += 1;
        match outcome {
            Ok(mut judged) => {
                stats.judged += 1;
                stats.latencies.push_back(latency_ms);
                if stats.latencies.len() > SAMPLES {
                    stats.latencies.pop_front();
                }
                judged.latency_ms = latency_ms;
                Reply::Judged(judged)
            }
            Err((reason, call)) => {
                let key = reason.split(':').next().unwrap_or("other").to_string();
                *stats.fallbacks.entry(key).or_default() += 1;
                Reply::Fallback { reason, latency_ms, call }
            }
        }
    }

    /// Judges the request. A failure carries the provider call when one was
    /// made, so the hook can count it.
    fn judge_inner(&self, req: &JudgeRequest, begun: Instant) -> Result<Judged, (String, Option<Box<JudgeCall>>)> {
        self.prepare(req, begun).map_err(|reason| (reason, None))?.call(self)
    }

    /// Everything before the provider call: settings, key, slot, deadline.
    fn prepare<'r>(&'r self, req: &'r JudgeRequest, begun: Instant) -> Result<Prepared<'r>, String> {
        if req.candidates.is_empty() {
            return Err("no_candidates".to_string());
        }
        let settings = Self::settings_as(req.engine.as_deref()).map_err(|e| format!("config: {e:#}"))?;
        let Some(settings) = settings else { return Err("off".to_string()) };
        self.prepare_with(req, settings, begun)
    }

    /// [`State::prepare`] once the settings are read. The `claude-code`
    /// engine judges inside Claude Code (ADR-708 §2): the agent refuses it
    /// before reading a key, taking a slot or building a request, so it never
    /// sends that engine's request to a provider. A hook routes a
    /// claude-code session to its host, so this refusal means a request went
    /// the wrong way, not a missing key: [`NOT_AGENT_ENGINE`].
    fn prepare_with<'r>(&'r self, req: &'r JudgeRequest, settings: Settings, begun: Instant) -> Result<Prepared<'r>, String> {
        if settings.mode == Mode::Off {
            return Err("off".to_string());
        }
        let p = &settings.profile;
        if p.provider == Provider::ClaudeCode {
            return Err(format!("{NOT_AGENT_ENGINE}: {}", net::NOT_CALLED));
        }
        let Some((key, source)) = keys::read(p.provider).map_err(|e| format!("key: {e:#}"))? else {
            return Err("no_key".to_string());
        };
        self.verified(p.provider, &key, &source, &p.model)?;
        // The hook says how long it waits for this request, what is left of
        // its lane's budget; a hook that does not say gets the profile's.
        let deadline = Duration::from_millis(req.deadline_ms.unwrap_or(p.timeout_ms).min(profile::MAX_TIMEOUT_MS));
        let _slot = self.acquire(p.concurrency, deadline.saturating_sub(begun.elapsed()))?;
        let remaining = deadline.saturating_sub(begun.elapsed());
        if remaining.is_zero() {
            // Not `deadline`, which the hook reads as a provider call of
            // unknown cost: none was made.
            return Err("deadline: before call".to_string());
        }
        let turns = judge::render_turns(&req.turns, judge::window(p.turns, req.min_turns), p.max_turn_chars);
        let prompt = judge::render_prompt(&turns, &req.candidates);
        Ok(Prepared { req, settings, key, prompt, remaining, _slot })
    }

    /// Answers a continuance request with the continuance judgement of the
    /// engine the session resolved to, read from the layer at `path`.
    /// `gate.mode` governs disclosure only, so it does not stop this call.
    /// The disclosure statistics do not count it: its deadline is tens of
    /// seconds, and its latency would swamp theirs.
    ///
    /// References:
    /// - ADR-418 §10: on a key engine the ways agent makes the call.
    fn continuance(&self, req: &ContinuanceRequest, path: &Path) -> Reply {
        let begun = Instant::now();
        let outcome = self.prepare_continuance(req, path, begun).map_err(|reason| (reason, None)).and_then(|p| p.call(self));
        let latency_ms = begun.elapsed().as_millis() as u64;
        match outcome {
            Ok(continued) => Reply::Continued(Continued { latency_ms, ..continued }),
            Err((reason, call)) => Reply::Fallback { reason, latency_ms, call },
        }
    }

    /// Everything before the continuance call: the judgement, the key, a
    /// slot and the deadline. The `claude-code` engine is refused before any
    /// key is read, as [`State::prepare_with`] refuses it.
    fn prepare_continuance(&self, req: &ContinuanceRequest, path: &Path, begun: Instant) -> Result<PreparedContinuance<'_>, String> {
        let profiles = continuance::layer_profiles(path)?;
        let held = Resolution { engine: Some(req.engine.clone()), reason: EXPLICIT.to_string() };
        let (Some(judgement), Some(p)) = (Continuance::of(&held, &profiles), profiles.get(&req.engine)) else {
            return Err(format!("{}: {}", crate::engine::CONFIG, profile::names_no_profile(&req.engine)));
        };
        if p.provider == Provider::ClaudeCode {
            return Err(format!("{NOT_AGENT_ENGINE}: {}", net::NOT_CALLED));
        }
        let Some((key, source)) = keys::read(p.provider).map_err(|e| format!("key: {e:#}"))? else {
            return Err("no_key".to_string());
        };
        // The key's approval is its check against the profile's disclosure
        // model: one record per provider, which a check against the
        // continuance model would overwrite.
        self.verified(p.provider, &key, &source, &p.model)?;
        let deadline = Duration::from_millis(req.deadline_ms.unwrap_or(judgement.timeout_ms).min(profile::MAX_JUDGEMENT_TIMEOUT_MS));
        let _slot = self.acquire(p.concurrency, deadline.saturating_sub(begun.elapsed()))?;
        let remaining = deadline.saturating_sub(begun.elapsed());
        if remaining.is_zero() {
            return Err("deadline: before call".to_string());
        }
        let prompt = continuance::render_prompt(&req.handoff, &req.conditions);
        Ok(PreparedContinuance { profile: p.clone(), judgement, key, prompt, remaining, _slot })
    }

    /// A working key is the operator's approval to gate (ADR-196 §6): judge
    /// only with a key whose last recorded check passed. A key never checked,
    /// or replaced since, is checked in the background, and requests fall
    /// back until the result is recorded: a check takes up to 15 s per call,
    /// past any hook's deadline, and a hook that stops reading must mean the
    /// provider call is in flight. A check that could not reach a verdict is
    /// retried after five minutes.
    fn verified(&self, provider: Provider, key: &str, source: &keys::Source, model: &str) -> Result<(), String> {
        // How long a result stands before it is checked again: a check that
        // reached no verdict soon, a key without credit after an hour (it may
        // have been topped up), a verdict on the key itself until it changes.
        let retry_after = |r: &str| match r {
            "unreachable" | "rate_limited" | "failed" => Some(300),
            "no_credit" => Some(3600),
            _ => None,
        };
        let current = |r: &keys::CheckRecord| {
            r.describes(source, model) && retry_after(&r.result).is_none_or(|s| r.age_s() < s)
        };
        let Some(record) = keys::last_check(provider).filter(current) else {
            self.check_in_background(provider, key, source, model);
            return Err("key_unverified: checking".to_string());
        };
        match record.result.as_str() {
            "valid" => Ok(()),
            other => Err(format!("key_unverified: last check {other}")),
        }
    }

    /// Starts a key check unless one is running, and records its result.
    fn check_in_background(&self, provider: Provider, key: &str, source: &keys::Source, model: &str) {
        if self.checking.swap(true, Ordering::SeqCst) {
            return;
        }
        // Cleared on every exit from the thread, unwinding included, so a
        // failed check never stops the next one.
        struct Clear(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Clear {
            fn drop(&mut self) {
                self.0.store(false, Ordering::SeqCst);
            }
        }
        let clear = Clear(Arc::clone(&self.checking));
        let (key, source, model) = (key.to_string(), source.clone(), model.to_string());
        std::thread::spawn(move || {
            let _clear = clear;
            let result = net::check(provider, &key, &model);
            keys::record_check(provider, &keys::CheckRecord::now(result.record_word(), &model, &source));
        });
    }

    /// Waits up to `wait` for one of `cap` provider slots.
    fn acquire(&self, cap: usize, wait: Duration) -> Result<Slot<'_>, String> {
        let mut used = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        let until = Instant::now() + wait;
        while *used >= cap {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("busy".to_string());
            }
            used = self.freed.wait_timeout(used, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *used += 1;
        Ok(Slot(self))
    }

    fn status(&self) -> Status {
        let settings = Self::settings().ok().flatten();
        // Read before taking `stats`: `acquire` holds `slots`, and no thread
        // may hold `stats` while it waits for `slots`.
        let in_flight = self.in_flight();
        let stats = self.stats.lock().unwrap_or_else(|e| e.into_inner());
        let mut sorted: Vec<u64> = stats.latencies.iter().copied().collect();
        sorted.sort_unstable();
        let pct = |q: f64| (!sorted.is_empty()).then(|| sorted[((sorted.len() - 1) as f64 * q).round() as usize]);
        Status {
            version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            uptime_s: self.started.elapsed().as_secs(),
            engine: settings.as_ref().map(|s| s.engine.clone()),
            engine_set: settings.as_ref().map(|s| s.engine_set),
            model: settings.as_ref().map(|s| s.profile.model.clone()),
            mode: settings.as_ref().map(|s| s.mode),
            requests: stats.requests,
            judged: stats.judged,
            fallbacks: stats.fallbacks.clone(),
            in_flight,
            concurrency: settings.as_ref().map(|s| s.profile.concurrency).unwrap_or(0),
            latency_p50_ms: pct(0.5),
            latency_p95_ms: pct(0.95),
        }
    }
}

/// A judge request ready for its provider call, holding its slot.
struct Prepared<'r> {
    req: &'r JudgeRequest,
    settings: Settings,
    key: String,
    prompt: String,
    remaining: Duration,
    _slot: Slot<'r>,
}

impl Prepared<'_> {
    /// Makes the provider call. Every outcome past this point was a call the
    /// provider may bill, so each carries a [`JudgeCall`].
    fn call(self, state: &State) -> Result<Judged, (String, Option<Box<JudgeCall>>)> {
        let p = &self.settings.profile;
        let n = self.req.candidates.len();
        let priced = |usage| JudgeCall::priced(&self.settings.engine, p, n, usage);
        let (p_yes, usage) = net::judge(&state.http, p.provider, &self.key, &p.model, p.effort, &self.prompt, n, self.remaining)
            .map_err(|f| (f.reason, Some(Box::new(priced(f.usage)))))?;
        Ok(Judged {
            engine: self.settings.engine.clone(),
            provider: p.provider,
            model: p.model.clone(),
            mode: self.settings.mode,
            threshold: p.threshold,
            verdicts: self
                .req
                .candidates
                .iter()
                .zip(p_yes)
                .map(|(Candidate { id, .. }, p_yes)| Verdict { id: id.clone(), p_yes, critique: None })
                .collect(),
            latency_ms: 0,
            call: Some(priced(usage)),
        })
    }
}

/// A continuance request ready for its provider call, holding its slot.
struct PreparedContinuance<'r> {
    profile: Profile,
    judgement: Continuance,
    key: String,
    prompt: String,
    remaining: Duration,
    _slot: Slot<'r>,
}

impl PreparedContinuance<'_> {
    /// Makes the call with no tools and parses the reply. Every outcome past
    /// this point was a call the provider may bill, so each carries a
    /// [`JudgeCall`] priced for the continuance model.
    fn call(self, state: &State) -> Result<Continued, (String, Option<Box<JudgeCall>>)> {
        let j = &self.judgement;
        let priced = |usage| Box::new(continuance::priced_call(j, &self.profile, usage));
        let (text, usage) =
            net::complete(&state.http, j.provider, &self.key, &j.model, continuance::SYSTEM, &self.prompt, j.max_tokens, self.remaining)
                .map_err(|f| (f.reason, Some(priced(f.usage))))?;
        let verdict = continuance::parse_reply(&text).map_err(|e| (e.reason(), Some(priced(usage.clone()))))?;
        Ok(Continued {
            engine: j.engine.clone(),
            provider: j.provider,
            model: j.model.clone(),
            verdict,
            latency_ms: 0,
            call: Some(*priced(usage)),
        })
    }
}

/// A held provider slot, released on drop.
struct Slot<'a>(&'a State);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        let mut used = self.0.slots.lock().unwrap_or_else(|e| e.into_inner());
        *used = used.saturating_sub(1);
        self.0.freed.notify_one();
    }
}

/// Asks a running agent to stop. Ok(false) when none was running.
pub fn stop() -> Result<bool> {
    match crate::client::call(Request::Shutdown, Duration::from_secs(5), false) {
        Ok(Reply::Ok) => Ok(true),
        Ok(other) => bail!("unexpected reply: {other:?}"),
        Err(reason) if reason == "agent_absent" => Ok(false),
        Err(reason) => bail!("{reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_cap_concurrency_and_time_out_as_busy() {
        let state = State::new();
        let a = state.acquire(1, Duration::from_millis(10)).unwrap();
        assert_eq!(state.in_flight(), 1);
        assert_eq!(state.acquire(1, Duration::from_millis(20)).err(), Some("busy".to_string()));
        drop(a);
        assert_eq!(state.in_flight(), 0);
        assert!(state.acquire(1, Duration::from_millis(10)).is_ok());
    }

    #[test]
    fn status_and_acquire_run_concurrently_without_deadlock() {
        let state = Arc::new(State::new());
        let workers: Vec<_> = (0..4)
            .map(|i| {
                let state = Arc::clone(&state);
                std::thread::spawn(move || {
                    for _ in 0..2000 {
                        if i % 2 == 0 {
                            drop(state.acquire(2, Duration::from_millis(5)));
                        } else {
                            let _ = state.status();
                        }
                    }
                })
            })
            .collect();
        let deadline = Instant::now() + Duration::from_secs(20);
        for w in workers {
            while !w.is_finished() {
                assert!(Instant::now() < deadline, "status and acquire deadlocked");
                std::thread::sleep(Duration::from_millis(10));
            }
            w.join().unwrap();
        }
        assert_eq!(state.in_flight(), 0);
    }

    #[test]
    fn an_empty_candidate_list_falls_back_without_a_call() {
        let state = State::new();
        let req = JudgeRequest { session: "s".into(), tool: "t".into(), turns: vec![], candidates: vec![], engine: None, min_turns: None, deadline_ms: None };
        assert!(matches!(state.judge(req), Reply::Fallback { reason, .. } if reason == "no_candidates"));
    }

    /// ADR-708 §2's fallback: agent.yaml names claude-code, no host
    /// registered, an anthropic key is configured, so the session resolved
    /// to anthropic and says so in the request. The agent judges with that,
    /// where agent.yaml alone would be refused.
    #[test]
    fn a_session_resolved_to_a_key_engine_is_judged_on_it_over_agent_yaml() {
        let dir = std::env::temp_dir().join(format!("ways-agent-session-engine-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.yaml");
        std::fs::write(&path, "engine: claude-code\nmode: enforce\n").unwrap();
        let anthropic_key = |p: Provider| p == Provider::Anthropic;
        let state = State::new();
        let req = JudgeRequest {
            session: "s".into(),
            tool: "claude-code".into(),
            turns: vec![],
            candidates: vec![Candidate { id: "a/b".into(), text: "a › b\nd".into() }],
            engine: Some("anthropic".into()),
            min_turns: None,
            deadline_ms: None,
        };
        let held = State::settings_at(&path, req.engine.as_deref(), anthropic_key).unwrap().unwrap();
        // The key path from here on: prepare_with refuses only claude-code
        // (not called, since it would check this host's real key).
        assert_eq!((held.engine.as_str(), held.profile.provider), ("anthropic", Provider::Anthropic));
        // The same request with no engine named reads agent.yaml's and is refused.
        let unnamed = State::settings_at(&path, None, anthropic_key).unwrap().unwrap();
        let reason = state.prepare_with(&req, unnamed, Instant::now()).err().expect("refused");
        assert!(reason.starts_with(NOT_AGENT_ENGINE), "{reason}");
        std::fs::remove_dir_all(&dir).ok();
    }

    fn continuance_request(engine: &str) -> ContinuanceRequest {
        ContinuanceRequest {
            session: "s".into(),
            engine: engine.into(),
            handoff: "Continue work on x.".into(),
            conditions: serde_json::from_str(include_str!("../../ways-agent-core/tests/fixtures/conditions.json")).unwrap(),
            deadline_ms: None,
        }
    }

    #[test]
    fn a_continuance_request_on_claude_code_or_no_profile_falls_back_and_sends_nothing() {
        let dir = std::env::temp_dir().join(format!("ways-agent-continuance-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.yaml");
        // gate.mode governs disclosure only: off does not stop a continuance call.
        std::fs::write(&path, "engine: claude-code\nmode: off\n").unwrap();
        let state = State::new();
        let Reply::Fallback { reason, call, .. } = state.continuance(&continuance_request("claude-code"), &path) else { panic!("not a fallback") };
        assert_eq!((reason, call), (format!("not_agent_engine: {}", net::NOT_CALLED), None));
        let Reply::Fallback { reason, .. } = state.continuance(&continuance_request("nosuch"), &path) else { panic!("not a fallback") };
        assert_eq!(reason, "config: engine 'nosuch' names no profile");
        std::fs::write(&path, "engine: [x\n").unwrap();
        let Reply::Fallback { reason, .. } = state.continuance(&continuance_request("anthropic"), &path) else { panic!("not a fallback") };
        assert!(reason.starts_with("config: "), "{reason}");
        // No slot taken and no key check started.
        assert_eq!(state.in_flight(), 0);
        assert!(!state.checking.load(Ordering::SeqCst));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_agent_refuses_claude_code_and_sends_nothing() {
        let state = State::new();
        let req = JudgeRequest {
            session: "s".into(),
            tool: "claude-code".into(),
            turns: vec![],
            candidates: vec![Candidate { id: "a/b".into(), text: "a › b\nd".into() }],
            engine: None,
            min_turns: None,
            deadline_ms: None,
        };
        for mode in ["enforce", "shadow"] {
            let user: profile::UserLayer = serde_yaml::from_str(&format!("engine: claude-code\nmode: {mode}\n")).unwrap();
            // Every key "present": the refusal is the engine's, not a missing key's.
            let settings = profile::resolve(&user, |_| true).unwrap().unwrap();
            let reason = state.prepare_with(&req, settings, Instant::now()).err().expect("refused");
            assert_eq!(reason, format!("not_agent_engine: {}", net::NOT_CALLED), "{mode}");
            // No slot taken and no key check started: no request was built.
            assert_eq!(state.in_flight(), 0);
            assert!(!state.checking.load(Ordering::SeqCst));
        }
    }
}
