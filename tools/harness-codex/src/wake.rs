// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One short-lived client of the local Codex TUI's app server. Never
//! resume a thread or pick one from a directory. A closed TUI can leave a
//! loaded, idle thread behind, so also fence on the original terminal.
use harness_api::{HarnessKind, WakeRequest, WakeResult};
use serde_json::{json, Value};
use std::fs;
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn terminal(pid: &Path, cwd: &Path) -> Option<String> {
    let stat = fs::read_to_string(pid.join("stat")).ok()?;
    let (name, fields) = stat.rsplit_once(") ")?;
    let fields: Vec<_> = fields.split_whitespace().collect();
    // Linux stat 7 = controlling terminal, 22 = process start time.
    if !name.ends_with(" (codex") || *fields.get(4)? == "0" || fs::read_link(pid.join("cwd")).ok()? != cwd {
        return None;
    }
    Some(format!("{}:{}", pid.file_name()?.to_str()?, fields.get(19)?))
}

fn attachment(cwd: &Path, pinned: Option<&str>) -> Option<String> {
    let cwd = cwd.canonicalize().ok()?;
    if let Some(token) = pinned {
        let pid = token.split_once(':')?.0.parse::<u32>().ok()?;
        return terminal(&Path::new("/proc").join(pid.to_string()), &cwd).filter(|t| t == token);
    }
    // Process evidence is only a lifetime guard. If two clients might
    // own the attachment, keep turn-boundary delivery alone.
    let mut matches = fs::read_dir("/proc")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().parse::<u32>().is_ok())
        .filter_map(|e| terminal(&e.path(), &cwd));
    let token = matches.next()?;
    matches.next().is_none().then_some(token)
}

const CLIENT_NAME: &str = "agent_ways_attend";

/// Codex answered a request with an error, so it was read and not granted.
#[derive(Debug)]
struct Declined(String);

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} refused", self.0)
    }
}

impl std::error::Error for Declined {}

/// The time Codex has for what it answers from memory, and for a list of
/// turns, for which it may read a long thread from disk. A Stop hook that asks
/// about a batch has 9 seconds in all.
const CALL: Duration = Duration::from_secs(2);
const TURNS: Duration = Duration::from_secs(4);

struct Client {
    ws: WebSocket<UnixStream>,
    deadline: Instant,
}

impl Client {
    fn rpc(&mut self, id: u32, method: &str, params: Value) -> Result<Value> {
        self.ws.send(Message::text(json!({"id":id,"method":method,"params":params}).to_string()))?;
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(io::Error::from(io::ErrorKind::TimedOut).into());
            }
            self.ws.get_mut().set_read_timeout(Some(left))?;
            let Message::Text(data) = self.ws.read()? else { continue };
            let msg: Value = serde_json::from_str(&data)?;
            if msg["id"] == id && msg.get("method").is_none() {
                return msg.get("result").cloned().ok_or_else(|| Declined(method.into()).into());
            }
        }
    }

    /// Give what is asked next `limit` of its own.
    fn limit(&mut self, limit: Duration) {
        self.deadline = Instant::now() + limit;
    }

    fn connect() -> Result<Self> {
        let home = PathBuf::from(std::env::var_os("HOME").ok_or("no home")?);
        let target = HarnessKind::Codex.registered().home_dir(&home, |k| std::env::var(k).ok()).ok_or("no target")?;
        let socket = target.join("app-server-control/app-server-control.sock");
        let stream = UnixStream::connect(socket)?;
        let timeout = CALL;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        let (ws, _) = tungstenite::client("ws://localhost/", stream)?;
        let mut client = Self { ws, deadline: Instant::now() + timeout };
        client.rpc(
            1,
            "initialize",
            json!({
                "clientInfo":{"name":CLIENT_NAME,"version":env!("CARGO_PKG_VERSION")},
                "capabilities":{"experimentalApi":true}
            }),
        )?;
        client.ws.send(Message::text(r#"{"method":"initialized"}"#))?;
        Ok(client)
    }
}

fn bare_codex(argv: &[u8]) -> bool {
    let Some(exe) = argv.strip_suffix(&[0]) else { return false };
    !exe.contains(&0) && exe.rsplit(|b| *b == b'/').next() == Some(b"codex")
}

#[derive(Debug, PartialEq)]
enum Launch {
    Bare,
    Resume(String),
    Other,
}

impl Launch {
    fn parse(argv: &[u8]) -> Self {
        if bare_codex(argv) {
            return Self::Bare;
        }
        let Some(argv) = argv.strip_suffix(&[0]) else { return Self::Other };
        let mut args = argv.split(|b| *b == 0);
        if args.next().and_then(|p| p.rsplit(|b| *b == b'/').next()) != Some(b"codex")
            || args.next() != Some(b"resume")
        {
            return Self::Other;
        }
        let Some(id) = args.next().and_then(|s| std::str::from_utf8(s).ok()) else { return Self::Other };
        // Never infer what a picker, --last or a session name selected.
        if args.next().is_some() || id.len() != 36 || !id.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() }
        }) {
            return Self::Other;
        }
        Self::Resume(id.to_owned())
    }

    fn read(token: &str) -> Option<Self> {
        let pid = token.split_once(':')?.0.parse::<u32>().ok()?;
        Some(Self::parse(&fs::read(format!("/proc/{pid}/cmdline")).ok()?))
    }

    fn identifies(&self, id: &str) -> bool {
        matches!(self, Self::Bare) || matches!(self, Self::Resume(expected) if expected == id)
    }

    fn candidate(&self, id: &str, start: u64) -> bool {
        match self {
            Self::Resume(expected) => expected == id,
            _ => fresh(id, start),
        }
    }
}

fn top_level(thread: &Value, id: &str) -> bool {
    thread["sessionId"] == id
        && thread["forkedFromId"].is_null()
        && thread["parentThreadId"].is_null()
        && thread["attachedToThreadId"].is_null()
}

fn interactive(thread: &Value, id: &str, identified: bool) -> bool {
    // On daemon startup Codex 0.179 can report this observer's client
    // name for threads created by codex-tui. Only recognize that specific
    // fallback for a bare launch or an exact resume of this top-level session.
    let tui = thread["originator"] == "codex-tui"
        || (identified && thread["originator"] == CLIENT_NAME && thread["source"] == "vscode" && top_level(thread, id));
    thread["id"] == id
        && tui
        && thread["ephemeral"] == false
        && thread["threadSource"] == "user"
        && thread["canAcceptDirectInput"] == true
}

// Codex allocates a UUIDv7 before SessionStart. Compare its millisecond
// timestamp to this terminal's birth, since loaded IDs outlive their TUIs.
fn started(token: &str) -> Option<u64> {
    born(token).filter(|(_, age)| *age < 60000).map(|(at, _)| at)
}

/// When the process `token` names began, in Unix milliseconds, and its age.
fn born(token: &str) -> Option<(u64, u64)> {
    let ticks = token.split_once(':')?.1.parse::<u64>().ok()?;
    // SAFETY: sysconf takes only the numeric selector and borrows no data.
    let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let uptime: f64 = fs::read_to_string("/proc/uptime").ok()?.split_whitespace().next()?.parse().ok()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
    let age = ((uptime * 1000.) as u64).saturating_sub(ticks.checked_mul(1000)?.checked_div(hz.try_into().ok()?)?);
    Some((now.saturating_sub(age), age))
}

/// When the process at the other end of `socket` began.
fn peer_born(socket: &UnixStream) -> Option<u64> {
    // SAFETY: the kernel writes at most `len` bytes of a plain struct.
    let peer = unsafe {
        let mut peer: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let read = libc::getsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&raw mut peer).cast(), &mut len);
        (read == 0).then_some(peer)
    }?;
    let stat = fs::read_to_string(format!("/proc/{}/stat", peer.pid)).ok()?;
    let start = stat.rsplit_once(") ")?.1.split_whitespace().nth(19)?.to_owned();
    Some(born(&format!("{}:{start}", peer.pid))?.0)
}

/// When the turn ended that the user interrupted, while the user has started
/// none since. Codex gives that turn the status `interrupted`, and gives the
/// same to one it ended itself: with an error that says why, or with no end
/// time where a server died under it. One that ended before this terminal or
/// this app server began may have been ended by either closing, so it is not
/// known, and counts as no.
///
/// `held` is the end an earlier answer gave. A rewind takes the interrupted
/// turn out of the thread, so it holds until a turn ends later. `untouched`
/// says the thread has no turn.
///
/// References:
/// - ADR-521 item 2: an adapter that cannot tell says so.
fn user_interrupted(client: &mut Client, thread: &str, token: &str, untouched: bool, held: Option<u64>) -> Result<Option<u64>> {
    if untouched {
        return Ok(held);
    }
    let unknown = |why: &str| {
        eprintln!("wake: it cannot be known whether the user interrupted the last turn ({why}); it holds no message back");
        Ok(None)
    };
    client.limit(TURNS);
    let page = match client.rpc(4, "thread/turns/list", json!({"threadId":thread,"limit":1,"sortDirection":"desc","itemsView":"summary"})) {
        // A hold already known stands while the turns cannot be read.
        Err(e) if held.is_some() && (e.is::<Declined>() || timed_out(e.as_ref())) => return Ok(held),
        Err(e) if e.is::<Declined>() => return unknown("this Codex does not list a thread's turns"),
        Err(e) if timed_out(e.as_ref()) => return unknown("the list of its turns took too long"),
        page => page?,
    };
    let last = &page["data"][0];
    let ended = last["completedAt"].as_u64();
    if held.is_some_and(|h| last.is_null() || ended.is_some_and(|e| e <= h)) {
        return Ok(held);
    }
    let Some(ended) = ended.filter(|_| last["status"] == "interrupted" && last["error"].is_null()) else { return Ok(None) };
    let began = born(token).map(|(at, _)| at).zip(peer_born(client.ws.get_ref())).map(|(terminal, server)| terminal.max(server));
    match began {
        // The end is in whole seconds.
        Some(began) if ended * 1000 + 999 >= began => Ok(Some(ended)),
        Some(_) => unknown("it ended before this terminal or its app server began"),
        None => unknown("the start of its terminal or app server cannot be read"),
    }
}

fn fresh(id: &str, start: u64) -> bool {
    id.len() == 36
        && id.get(14..15) == Some("7")
        && id.get(..13).and_then(|s| u64::from_str_radix(&s.replace('-', ""), 16).ok()).is_some_and(|t| t >= start)
}

fn find(cwd: &Path, start: u64, launch: &Launch) -> Result<Option<harness_api::NativeId>> {
    let mut client = Client::connect()?;
    let loaded = client.rpc(2, "thread/loaded/list", json!({}))?;
    if !loaded["nextCursor"].is_null() {
        return Err("incomplete thread list".into());
    }
    let mut found = None;
    for (i, id) in loaded["data"]
        .as_array()
        .ok_or("missing loaded threads")?
        .iter()
        .filter_map(Value::as_str)
        .filter(|id| launch.candidate(id, start))
        .enumerate()
    {
        let view = client.rpc(3 + i as u32, "thread/read", json!({"threadId":id,"includeTurns":false}))?;
        let t = &view["thread"];
        if t["cwd"].as_str().map(Path::new) != Some(cwd) {
            continue;
        }
        if !interactive(t, id, launch.identifies(id))
            || found.is_some()
            || (!matches!(launch, Launch::Resume(_)) && t["preview"] != "")
            || t["status"]["type"] != "idle"
            || !top_level(t, id)
        {
            return Err("no unique untouched thread".into());
        }
        found = Some(harness_api::NativeId::new(id)?);
    }
    Ok(found)
}

pub fn candidates() -> Result<()> {
    let mut found = Vec::new();
    for entry in fs::read_dir("/proc")?.flatten() {
        let pid = entry.path();
        if fs::read_to_string(pid.join("comm")).as_deref().ok() != Some("codex\n") {
            continue;
        }
        let Ok(origin) = fs::read_link(pid.join("cwd")) else { continue };
        let Some(token) = terminal(&pid, &origin) else { continue };
        if started(&token).is_some() {
            found.push(harness_api::Candidate { origin, attachment: token });
        }
    }
    serde_json::to_writer(io::stdout().lock(), &found)?;
    Ok(())
}

// Neither an MCP handshake nor a roster probe proves hook trust. Require the
// running thread to have the operator-reviewed local integration.
fn reviewed(id: &str) -> Result<bool> {
    let hooks = Client::connect()?.rpc(2, "hooks/list", json!({"threadId":id}))?;
    let exe = std::env::current_exe()?;
    Ok(hooks["data"][0]["hooks"].as_array().is_some_and(|entries| {
        ["sessionStart", "stop"].iter().all(|event| {
            entries.iter().any(|h| {
                h["pluginId"] == "agent-ways@agent-ways"
                    && h["eventName"] == *event
                    && h["enabled"] == true
                    && h["trustStatus"] == "trusted"
                    && h["command"].as_str().is_some_and(|command| Path::new(command.trim_matches('"')) == exe)
            })
        })
    }))
}

pub fn discover() -> Result<()> {
    let pin = std::env::args().nth(2);
    let cwd = std::env::current_dir()?.canonicalize()?;
    let mut found = None;
    if let Some(token) = attachment(&cwd, None) {
        if let Some(start) = started(&token).filter(|_| pin.as_ref().is_none_or(|p| p == &token)) {
            let launch = Launch::read(&token).ok_or("terminal exited")?;
            // MCP initialization and the daemon publishing its thread race.
            for _ in 0..if pin.is_some() { 1 } else { 20 } {
                std::thread::sleep(Duration::from_millis(200));
                if attachment(&cwd, None).as_ref() != Some(&token) {
                    break;
                }
                if let Some(native_id) = find(&cwd, start, &launch)? {
                    if !reviewed(native_id.as_str())? || attachment(&cwd, None).as_ref() != Some(&token)
                        || Launch::read(&token).as_ref() != Some(&launch)
                    {
                        break;
                    }
                    let (pid, stamp) = token.split_once(':').ok_or("invalid terminal token")?;
                    let process = harness_api::TerminalProcess { pid: pid.parse()?, start: stamp.parse()? };
                    found = Some(harness_api::Discovery {
                        native_id, resumed: matches!(launch, Launch::Resume(_)), attachment: token, process: Some(process)
                    });
                    break;
                }
            }
        }
    }
    serde_json::to_writer(io::stdout().lock(), &found)?;
    Ok(())
}

/// What the thread says of a batch that went out.
enum Found {
    Yes,
    No,
    /// Codex cannot say, or not in time.
    Unknown,
}

/// Whether the user message `id`, sent at `sent_at`, is in one of the
/// thread's turns. Pages back, newest first, to a turn that began before it
/// went out: that one may have been running then, and have taken it in, and
/// none before can hold it. The summary of a turn names the message it began
/// with and, in a Codex that reports them, those that joined it; the last page
/// is read whole for one that does not.
fn arrived(thread: &str, id: &str, sent_at: Option<u64>, limit: Duration) -> Result<Found> {
    fn walk(v: &Value, seen: &mut dyn FnMut(&serde_json::Map<String, Value>)) {
        match v {
            Value::Object(m) => {
                seen(m);
                m.values().for_each(|v| walk(v, seen));
            }
            Value::Array(a) => a.iter().for_each(|v| walk(v, seen)),
            _ => {}
        }
    }
    let mut client = Client::connect()?;
    client.limit(limit);
    let (mut held, mut messages, mut ids) = (false, false, false);
    let (mut cursor, mut view) = (Value::Null, "summary");
    for call in 2.. {
        let params = json!({"threadId":thread,"limit":10,"cursor":cursor,"sortDirection":"desc","itemsView":view});
        let page = match client.rpc(call, "thread/turns/list", params) {
            // Codex lists no turns of a thread that has none.
            Err(e) if e.is::<Declined>() => {
                let read = client.rpc(call + 1, "thread/read", json!({"threadId":thread,"includeTurns":false}))?;
                return Ok(if read["thread"]["preview"] == "" { Found::No } else { Found::Unknown });
            }
            Err(e) if timed_out(e.as_ref()) => return Ok(Found::Unknown),
            page => page?,
        };
        walk(&page["data"], &mut |m| {
            let client = m.get("clientId").filter(|c| !c.is_null());
            ids |= client.is_some();
            held |= client.is_some_and(|c| c == id);
            messages |= m.get("type").is_some_and(|t| t == "userMessage");
        });
        if held {
            return Ok(Found::Yes);
        }
        let turns = page["data"].as_array().map(Vec::as_slice).unwrap_or_default();
        let before = sent_at.is_some_and(|at| turns.iter().any(|t| t["startedAt"].as_u64().is_some_and(|s| s < at)));
        match () {
            _ if view == "full" => break,
            _ if before || page["nextCursor"].is_null() => view = "full",
            _ => cursor = page["nextCursor"].clone(),
        }
    }
    // An older Codex keeps no id with a message.
    Ok(if messages && !ids { Found::Unknown } else { Found::No })
}

/// Whether `e` is a read that ran out of time.
fn timed_out(e: &(dyn std::error::Error + 'static)) -> bool {
    let io = match e.downcast_ref::<tungstenite::Error>() {
        Some(tungstenite::Error::Io(io)) => Some(io),
        _ => e.downcast_ref::<io::Error>(),
    };
    io.is_some_and(|e| matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock))
}

/// The adapter's answer to `req`. An error means that nobody knows what came
/// of it; one before the turn was asked for is certain, and answered so.
fn answer(req: WakeRequest) -> Result<WakeResult> {
    let sends = req.message.is_some();
    let mut sent = false;
    match check(req, &mut sent) {
        Err(e) if sends && !sent => {
            eprintln!("wake: {e}; nothing was sent");
            Ok(WakeResult::Absent)
        }
        done => done,
    }
}

/// `began` is set right before the turn is asked for.
fn check(req: WakeRequest, began: &mut bool) -> Result<WakeResult> {
    let cwd = Path::new(&req.session.origin);
    if req.session.harness != HarnessKind::Codex {
        return Err("wrong harness".into());
    }
    // A question about a batch needs no terminal: the thread keeps its turns
    // after the terminal closed.
    if let (None, Some(sent)) = (&req.message, &req.id) {
        return Ok(match arrived(req.session.native_id.as_str(), sent, req.sent_at, TURNS)? {
            Found::Yes => WakeResult::Submitted,
            Found::No => WakeResult::Absent,
            Found::Unknown => WakeResult::Unknown,
        });
    }
    let Some(token) = attachment(cwd, req.attachment.as_deref()) else { return Ok(WakeResult::Gone) };
    let id = req.session.native_id.as_str();
    let mut client = Client::connect()?;
    let thread = client.rpc(2, "thread/read", json!({"threadId":id,"includeTurns":false}))?;
    let thread = &thread["thread"];
    let Some(launch) = Launch::read(&token) else { return Ok(WakeResult::Gone) };
    if matches!(&launch, Launch::Resume(expected) if expected != id)
        || !interactive(thread, id, launch.identifies(id))
        || (thread["originator"] == CLIENT_NAME && thread["cwd"].as_str().map(Path::new) != Some(cwd))
    {
        return Ok(WakeResult::Gone);
    }
    if thread["status"]["type"] != "idle" {
        return Ok(WakeResult::Busy(token));
    }
    let Some(message) = req.message else { return Ok(WakeResult::Idle(token)) };
    if req.attachment.is_none() || attachment(cwd, Some(&token)).is_none() {
        return Ok(WakeResult::Gone);
    }
    // Asked only with a message to send: Codex may read the whole thread.
    if let Some(end) = user_interrupted(&mut client, id, &token, thread["preview"] == "", req.held)? {
        return Ok(WakeResult::Interrupted(end));
    }
    let mut params = json!({"threadId":id, "input":[{"type":"text","text":message}]});
    if let Some(sent) = &req.id {
        params["clientUserMessageId"] = json!(sent);
    }
    client.limit(CALL);
    *began = true;
    let answer = client.rpc(3, "turn/start", params);
    if let Ok(reply) = &answer {
        let turn = &reply["turn"];
        if turn["id"].as_str().is_some_and(|id| !id.is_empty()) && matches!(turn["status"].as_str(), Some("inProgress" | "completed")) {
            return Ok(WakeResult::Submitted);
        }
    }
    // Without that answer, only the thread can say whether the batch is in it.
    // It would be in the newest turn, so a short look is enough here.
    let newest = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    if req.id.as_ref().is_some_and(|sent| matches!(arrived(id, sent, Some(newest), CALL), Ok(Found::Yes))) {
        return Ok(WakeResult::Submitted);
    }
    match answer {
        Err(e) if e.is::<Declined>() => Ok(WakeResult::Refused),
        Err(e) => Err(e),
        Ok(_) => Err("no turn accepted".into()),
    }
}

pub fn serve() -> Result<()> {
    let request = serde_json::from_reader(io::stdin().lock().take(128 * 1024))?;
    serde_json::to_writer(io::stdout().lock(), &answer(request)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_resume_matches_the_selected_older_thread() {
        let id = "01a28fe8-550f-7ad1-8bef-60b072cd1f61";
        let launch = Launch::parse(format!("/opt/bin/codex\0resume\0{id}\0").as_bytes());
        assert_eq!(launch, Launch::Resume(id.into()));
        assert!(launch.candidate(id, u64::MAX));
        assert!(launch.identifies(id));
        let other = "01a28fe8-550f-7ad1-8bef-60b072cd1f62";
        assert!(!launch.candidate(other, 0));
        assert!(!launch.identifies(other));
        for args in ["codex", "codex resume", "codex resume --last", "codex resume name",
                     &format!("other resume {id}"), &format!("codex resume {id} prompt"), &format!("codex exec resume {id}")] {
            let parsed = Launch::parse(format!("{}\0", args.replace(' ', "\0")).as_bytes());
            assert!(!parsed.candidate(id, u64::MAX));
            assert!(!matches!(parsed, Launch::Resume(_)));
        }
    }

    #[test]
    fn never_adopt_an_id_that_predates_the_terminal() {
        let id = "01a28fe8-550f-7ad1-8bef-60b072cd1f61";
        assert!(fresh(id, 0x01a28fe8550f));
        assert!(!fresh(id, 0x01a28fe85510));
        assert!(!fresh(&id.replace("-7ad1", "-4ad1"), 0));
        assert!(!fresh("unknown", 0));
    }

    #[test]
    fn a_cold_daemon_can_label_a_bare_tui_with_the_observer_name() {
        assert!(bare_codex(b"codex\0"));
        assert!(bare_codex(b"/opt/bin/codex\0"));
        for argv in [b"codex\0exec\0".as_slice(), b"codex\0app-server\0", b"codex\0resume\0", b"other\0", b""] {
            assert!(!bare_codex(argv));
        }
        let t = json!({"id":"one","sessionId":"one","originator":CLIENT_NAME,"source":"vscode",
            "ephemeral":false,"threadSource":"user","canAcceptDirectInput":true});
        assert!(interactive(&t, "one", true));
        assert!(!interactive(&t, "one", false));
        for (key, value) in [
            ("source", json!("exec")),
            ("originator", json!("other-client")),
            ("sessionId", json!("other")),
            ("parentThreadId", json!("other")),
            ("forkedFromId", json!("other")),
            ("attachedToThreadId", json!("other")),
        ] {
            let mut changed = t.clone();
            changed[key] = value;
            assert!(!interactive(&changed, "one", true));
        }
    }

    #[test]
    fn only_the_loaded_interactive_user_thread() {
        let t = json!({"id":"one","originator":"codex-tui","ephemeral":false,"threadSource":"user","canAcceptDirectInput":true});
        assert!(interactive(&t, "one", false));
        assert!(!interactive(&t, "two", false));
        for (key, value) in [
            ("ephemeral", json!(true)),
            ("originator", json!("exec")),
            ("canAcceptDirectInput", Value::Null),
            ("threadSource", json!("subAgent")),
        ] {
            let mut changed = t.clone();
            changed[key] = value;
            assert!(!interactive(&changed, "one", true));
        }
    }
}
