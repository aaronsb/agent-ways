// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend keepwarm brief`: the conditions the continuance judge reads at a
//! work boundary, as one JSON object of the shape `ways-agent-core`'s
//! `Conditions` defines. attend measures what it can see: the keepwarm
//! reading and ledger, the messages awaiting a reply, git, and the open
//! PRs through `gh`. The mod passes what only it sees on stdin, and attend
//! merges it. Every probe runs against one deadline, [`PROBE`] after the
//! start; a probe that fails or runs past it reports `"unknown"`, and the
//! verb exits 0 whatever the probes did.
//!
//! The project is the session's project directory, where Claude Code
//! started the session. The attend mod passes the handoff it reads there
//! with `--handoff`, and the git measures run in the directory that holds
//! the file's `.claude/`. Without the flag the handoff and the measures
//! come from the directory the session record names, which for a session
//! in a managed worktree, or one that moved into a worktree, is the main
//! checkout instead. The status and the commits and merges since the wrap
//! are limited to the project directory, so a session in one subdirectory
//! of a repository does not read another's work as its own.
//!
//! References:
//! - ADR-418 §10: the conditions row of the brief table. Amended
//!   2026-12-10: the handoff and the git measures belong to the session's
//!   project directory.
//! - ADR-418 §13 (amended 2026-12-03): the judge reads the focus, whether
//!   the operator is in the turn, and the turns and minutes since the last
//!   compaction.

use crate::cli::KeepwarmBriefArgs;
use crate::util::keepwarm_dir;
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long the probes have, all together.
const PROBE: Duration = Duration::from_secs(2);
/// How long past the deadline a probe's thread is waited for, so a command
/// killed at the deadline reports through its own path.
const GRACE: Duration = Duration::from_millis(250);
/// The most stdin the brief reads.
const MAX_STDIN: u64 = 1024 * 1024;
/// The most a probe's command may print.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// The most commits, merges or PRs the brief lists, so the judge's brief
/// stays bounded. Commits and merges past it are counted in one last line.
const MAX_LISTED: usize = 50;
/// The most commits the brief reads in a subdirectory session, so a stale
/// handoff in a large repository still answers by the deadline.
const MAX_SCANNED: usize = 2_000;

/// A measure, or `"unknown"` when its probe failed or timed out.
struct M<T>(Option<T>);

impl<T: Serialize> Serialize for M<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match &self.0 {
            Some(v) => v.serialize(s),
            None => s.serialize_str("unknown"),
        }
    }
}

#[derive(Serialize)]
struct OpenPr {
    number: u64,
    title: String,
    /// The checks rolled up to one state: `fail`, `pending`, `pass`, or
    /// `none` for a PR with no checks.
    checks: String,
}

#[derive(Serialize)]
struct Relays {
    n: u32,
    max: u32,
}

/// The brief's conditions, in the order `Conditions` declares them.
#[derive(Serialize)]
struct Conditions {
    fill_pct: M<f64>,
    fill_tokens: M<u64>,
    price_per_ping_usd: M<f64>,
    agents_in_flight: M<Vec<String>>,
    shells_in_flight: M<Vec<String>>,
    watchers_in_flight: M<Vec<String>>,
    /// Direct messages to peer sessions that await a reply. A question to
    /// the operator is not counted here but in `operator_questions`: the two
    /// come from one awaiting count, split by recipient, so they sum to it.
    threads_awaiting_reply: M<u64>,
    operator_questions: M<u64>,
    tasks_open: M<Vec<String>>,
    tasks_in_progress: M<Vec<String>>,
    git_status: M<String>,
    open_prs: M<Vec<OpenPr>>,
    minutes_since_operator_prompt: M<u64>,
    relays: M<Relays>,
    commits_since_wrap: M<Vec<String>>,
    merges_since_wrap: M<Vec<String>>,
    tasks_closed_since_wrap: M<Vec<String>>,
    /// What the session waits on the operator for, one line each: a wait
    /// the ledger holds since the operator's last prompt, and each one-way
    /// decision the handoff lists. Unknown where the handoff cannot be read.
    ///
    /// References:
    /// - ADR-418 item 6: waiting on the operator is pending.
    waiting_on_operator: M<Vec<String>>,
    operator_in_turn: M<bool>,
    compacted_this_session: M<bool>,
    turns_since_compaction: M<u64>,
    minutes_since_compaction: M<u64>,
    focus: M<String>,
}

/// What the mod passes on stdin: a JSON object whose `agents_in_flight`,
/// `shells_in_flight`, `watchers_in_flight`, `tasks_open`,
/// `tasks_in_progress` and `tasks_closed_since_wrap` are lists of lines,
/// whose `background_finished` lists the background tasks a task
/// notification reported ended, each as `{"id", "at_ms"}` with the time
/// the mod heard it in epoch milliseconds, whose `window` is the model's
/// whole window in tokens, whose `operator_prompt_at` is the operator's
/// last prompt in epoch seconds, whose `operator_in_turn` says whether an
/// operator's prompt started the turn or waits to start the next, whose
/// `turns_since_compaction` counts the main-loop turns since the last
/// compaction the mod saw, whose `compacted_at` is that compaction in epoch
/// seconds, or the session's start, whose `compacted_this_session` says
/// which of the two the counts run from (false for the session's start or
/// a `/clear`), and whose `focus` is the compact message the agent gave
/// the boundary tool. The mod alone sees the turns and every compaction, a
/// `/compact` typed and an automatic one included. Over a transcript it
/// did not see start, as after a resume, it gives neither count nor
/// `compacted_this_session`, and all three are unknown until it sees a
/// compaction or a session's start. A key attend measures itself is not
/// read from it, and a key missing or of another shape is not given.
#[derive(Default)]
struct FromMod {
    doc: Value,
}

impl FromMod {
    fn lines(&self, key: &str) -> M<Vec<String>> {
        let list = self.doc.get(key).and_then(Value::as_array);
        M(list.and_then(|l| l.iter().map(|v| v.as_str().map(str::to_string)).collect()))
    }

    fn ended(&self) -> Vec<sensor_keepwarm::background::Ended> {
        let list = self.doc.get("background_finished").and_then(Value::as_array);
        let one = |v: &Value| {
            let id = v.get("id")?.as_str()?.to_string();
            Some(sensor_keepwarm::background::Ended { id, at_ms: v.get("at_ms")?.as_u64()? })
        };
        list.map(|l| l.iter().filter_map(one).collect()).unwrap_or_default()
    }

    fn window(&self) -> Option<u64> {
        self.doc.get("window").and_then(Value::as_u64)
    }

    fn operator_prompt_at(&self) -> Option<u64> {
        self.doc.get("operator_prompt_at").and_then(Value::as_u64)
    }

    fn operator_in_turn(&self) -> M<bool> {
        M(self.doc.get("operator_in_turn").and_then(Value::as_bool))
    }

    fn compacted_this_session(&self) -> M<bool> {
        M(self.doc.get("compacted_this_session").and_then(Value::as_bool))
    }

    fn turns_since_compaction(&self) -> M<u64> {
        M(self.doc.get("turns_since_compaction").and_then(Value::as_u64))
    }

    /// The minutes from `compacted_at` to `now`.
    fn minutes_since_compaction(&self, now: u64) -> M<u64> {
        M(self.doc.get("compacted_at").and_then(Value::as_u64).map(|at| now.saturating_sub(at) / 60))
    }

    /// The focus, where it holds more than whitespace.
    fn focus(&self) -> M<String> {
        M(self.doc.get("focus").and_then(Value::as_str).filter(|f| !f.trim().is_empty()).map(str::to_string))
    }
}

pub(crate) fn cmd_brief(ident: &attend_presence::session::SessionIdentity, args: &KeepwarmBriefArgs) {
    let deadline = Instant::now() + PROBE;
    let now = sensor_trait::epoch_secs();
    let session = ident.session_resolved.then(|| ident.session_id.clone());
    // Where git is measured: the project directory of the handoff the mod
    // passed, else the one the session record names.
    let project = args.handoff.as_deref().and_then(project_of).unwrap_or_else(|| PathBuf::from(&ident.origin_path));

    let stdin = probe(read_stdin);
    let reading = probe({
        let (session, project) = (session.clone(), ident.origin_path.clone());
        move || sensor_keepwarm::brief::read(&session?, &project, left(deadline))
    });
    let settings = probe({
        let (session, project) = (session.clone(), ident.origin_path.clone());
        move || super::keepwarm::policy_settings(&keepwarm_dir(), &session?, &project, now, left(deadline))
    });
    // One count, so the two fields cannot disagree.
    let awaiting = probe({
        let resolved = session.is_some();
        move || resolved.then(crate::verbs::awaiting::count)
    });
    let status = probe({
        let project = project.clone();
        move || git(&project, &["status", "--porcelain", "--", "."], deadline)
    });
    let since = probe({
        let (project, handoff) = (project.clone(), args.handoff.clone());
        move || {
            let text = handoff_text(&project, handoff)?;
            Some((since_wrap(&project, &text, deadline), text))
        }
    });
    let prs = probe({
        let project = project.clone();
        move || open_prs(&project, deadline)
    });

    let from_mod = take(stdin, deadline).map(|doc| FromMod { doc }).unwrap_or_default();
    let ledger = session.as_deref().and_then(|sid| sensor_keepwarm::read_ledger(&keepwarm_dir(), sid));
    let max_relays = take(settings, deadline)
        .map(|doc| sensor_keepwarm::policy::Config::from_settings(Some(&doc)))
        .filter(|cfg| cfg.settings_ok)
        .map(|cfg| cfg.max_relays);
    let reading = take(reading, deadline);
    let kw = sensor_keepwarm::brief::measure(reading.as_ref(), from_mod.window(), ledger.as_ref(), from_mod.operator_prompt_at(), max_relays, now);
    let awaiting = take(awaiting, deadline);
    let (since, handoff) = take(since, deadline).map_or((None, None), |(s, t)| (s, Some(t)));
    let (commits, merges) = since.unzip();
    let wait = ledger.as_ref().and_then(|l| l.policy.wait.as_ref());
    // No record is a last Stop with nothing in flight; with no session
    // there is no record to read.
    let recorded = session.as_deref().map(|sid| sensor_keepwarm::background::read(&keepwarm_dir(), sid).unwrap_or_default());
    let InFlight { agents, shells, watchers } = in_flight(&from_mod, recorded);
    let conditions = Conditions {
        fill_pct: M(kw.fill_pct),
        fill_tokens: M(kw.fill_tokens),
        price_per_ping_usd: M(kw.price_per_ping_usd),
        agents_in_flight: agents,
        shells_in_flight: shells,
        watchers_in_flight: watchers,
        threads_awaiting_reply: M(awaiting.map(|a| (a.count - a.operator) as u64)),
        operator_questions: M(awaiting.map(|a| a.operator as u64)),
        tasks_open: from_mod.lines("tasks_open"),
        tasks_in_progress: from_mod.lines("tasks_in_progress"),
        git_status: M(take(status, deadline)),
        open_prs: M(take(prs, deadline)),
        minutes_since_operator_prompt: M(kw.minutes_since_operator_prompt),
        relays: M(kw.relays.map(|(n, max)| Relays { n, max })),
        commits_since_wrap: M(commits),
        merges_since_wrap: M(merges),
        tasks_closed_since_wrap: from_mod.lines("tasks_closed_since_wrap"),
        waiting_on_operator: M(handoff.as_deref().map(|text| waiting_on_operator(text, wait))),
        operator_in_turn: from_mod.operator_in_turn(),
        compacted_this_session: from_mod.compacted_this_session(),
        turns_since_compaction: from_mod.turns_since_compaction(),
        minutes_since_compaction: from_mod.minutes_since_compaction(now),
        focus: from_mod.focus(),
    };
    super::print_json(&conditions);
}

struct InFlight {
    agents: M<Vec<String>>,
    shells: M<Vec<String>>,
    watchers: M<Vec<String>>,
}

/// The work in flight, by the check's rule: a list the mod gives of shells
/// or watchers wins over `recorded`, the last Stop's record. The agents the
/// mod lists come from `$.agent.list()`, which covers subagents and
/// teammates and tells one at work from one idle, waiting for a message.
/// Where the mod gives that list, the record adds only the kinds it leaves
/// out, workflows and cloud sessions, after the mod's; its subagents and
/// teammates would count idle teammates as in flight. Where the mod gives
/// no list, every agent the record holds is added. The record leaves out
/// each task that `background_finished` reports ended after that Stop: the
/// boundary runs inside a turn, before the turn's own Stop, so the record
/// is one turn behind. A list is unknown only where the mod gives none and
/// there is no record to read.
///
/// References:
/// - ADR-418 item 5: agents, shells and watchers in flight are pending.
fn in_flight(from_mod: &FromMod, recorded: Option<sensor_keepwarm::background::Background>) -> InFlight {
    let (mod_agents, mod_shells, mod_watchers) =
        (from_mod.lines("agents_in_flight").0, from_mod.lines("shells_in_flight").0, from_mod.lines("watchers_in_flight").0);
    let Some(recorded) = recorded else {
        return InFlight { agents: M(mod_agents), shells: M(mod_shells), watchers: M(mod_watchers) };
    };
    let recorded = recorded.without(&from_mod.ended());
    let live = mod_agents.is_some();
    let listed_live = |a: &str| a.starts_with("subagent: ") || a.starts_with("teammate: ");
    let mut agents = mod_agents.unwrap_or_default();
    for a in recorded.agents {
        if !(live && listed_live(&a)) && !agents.contains(&a) {
            agents.push(a);
        }
    }
    InFlight {
        agents: M(Some(agents)),
        shells: M(Some(mod_shells.unwrap_or(recorded.shells))),
        watchers: M(Some(mod_watchers.unwrap_or(recorded.watchers))),
    }
}

/// The time left before `deadline`.
fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

/// Run `f` on a thread of its own.
fn probe<T: Send + 'static>(f: impl FnOnce() -> Option<T> + Send + 'static) -> mpsc::Receiver<Option<T>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(f()).ok());
    rx
}

/// A probe's measure, or `None` when it has none by the deadline.
fn take<T>(rx: mpsc::Receiver<Option<T>>, deadline: Instant) -> Option<T> {
    rx.recv_timeout(left(deadline) + GRACE).ok().flatten()
}

/// The JSON object on stdin, when stdin is no terminal and holds one.
fn read_stdin() -> Option<Value> {
    use std::io::{IsTerminal, Read};
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return None;
    }
    let mut text = String::new();
    stdin.take(MAX_STDIN).read_to_string(&mut text).ok()?;
    serde_json::from_str::<Value>(&text).ok().filter(Value::is_object)
}

/// `program args` run in `dir`, its stdout when it exits 0 by `deadline`.
/// It runs in a process group of its own, which is killed at the deadline,
/// so nothing it started outlives the probe holding its stdout. It starts
/// through [`sensor_keepwarm::spawn_probe`], so its pipe never leaks into a
/// sibling probe's child.
fn run(program: &str, args: &[&str], dir: &Path, env: &[(&str, &str)], deadline: Instant) -> Option<String> {
    use std::io::Read;
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = sensor_keepwarm::spawn_probe(&mut cmd).ok()?;
    let out = child.stdout.take()?;
    let read = probe(move || {
        let mut buf = Vec::new();
        out.take(MAX_OUTPUT + 1).read_to_end(&mut buf).ok().map(|_| buf)
    });
    let kill = |child: &mut std::process::Child| {
        #[cfg(unix)]
        // SAFETY: kill(2) takes no pointers; a negative pid names the
        // process group the child leads, which process_group(0) made, and
        // the child is not yet reaped, so the group id is still its.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        child.kill().ok();
        child.wait().ok();
    };
    let Some(buf) = read.recv_timeout(left(deadline)).ok().flatten() else {
        kill(&mut child);
        return None;
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                kill(&mut child);
                return None;
            }
        }
    };
    if !status.success() || buf.len() as u64 > MAX_OUTPUT {
        return None;
    }
    String::from_utf8(buf).ok()
}

/// `git args` in the repository at `project`, read-only: it takes no
/// optional lock and asks for nothing.
fn git(project: &Path, args: &[&str], deadline: Instant) -> Option<String> {
    let dir = project.to_string_lossy();
    let argv: Vec<&str> = ["-C", dir.as_ref()].into_iter().chain(args.iter().copied()).collect();
    run("git", &argv, project, &[("GIT_OPTIONAL_LOCKS", "0"), ("GIT_TERMINAL_PROMPT", "0")], deadline)
}

/// The head the handoff names: the second word of its first line,
/// `<date> <short HEAD> wrap=<id>`, when it is a commit's hex.
fn handoff_head(text: &str) -> Option<&str> {
    let head = text.lines().next()?.split_whitespace().nth(1)?;
    ((4..=40).contains(&head.len()) && head.chars().all(|c| c.is_ascii_hexdigit())).then_some(head)
}

/// The project directory of the handoff at `path`: the directory that holds
/// its `.claude/`, or `None` where the file sits in no `.claude` directory.
fn project_of(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    (dir.file_name()? == ".claude").then(|| dir.parent().map(Path::to_path_buf)).flatten()
}

/// The handoff's text: `handoff`, by default `.claude/handoff.wrap.md` in
/// `project`.
fn handoff_text(project: &Path, handoff: Option<PathBuf>) -> Option<String> {
    std::fs::read_to_string(handoff.unwrap_or_else(|| ways_core::handoff::path(project))).ok()
}

/// What the session waits on the operator for: the ledger's `wait`, and
/// each one-way decision in the handoff's `text`.
fn waiting_on_operator(text: &str, wait: Option<&sensor_keepwarm::policy::hold::Wait>) -> Vec<String> {
    let held = wait.map(|w| format!("{}; the operator is likely back about {}", w.cause.describe(), w.until_hm));
    let decisions = sensor_keepwarm::policy::hold::one_way_decisions(text).into_iter().map(|q| format!("a one-way decision waits for the operator: {q}"));
    held.into_iter().chain(decisions).collect()
}

/// The commits since the head the handoff's `text` names, and the merges
/// among them, one `<short> <subject>` line each, newest first, at most
/// [`MAX_LISTED`] of each and then `… N more`. In a session started below
/// the repository's root they are the ones under its project directory
/// ([`since_wrap_under`]).
fn since_wrap(project: &Path, text: &str, deadline: Instant) -> Option<(Vec<String>, Vec<String>)> {
    let range = format!("{}..HEAD", handoff_head(text)?);
    if !git(project, &["rev-parse", "--show-prefix"], deadline)?.trim().is_empty() {
        return since_wrap_under(project, &range, deadline);
    }
    let max = format!("--max-count={MAX_LISTED}");
    let log = |merges: &[&str]| {
        let args: Vec<&str> = ["log", "--format=%h %s", max.as_str()].iter().chain(merges).chain(&[range.as_str(), "--"]).copied().collect();
        let mut lines: Vec<String> = git(project, &args, deadline)?.lines().map(str::to_string).collect();
        if lines.len() == MAX_LISTED {
            let args: Vec<&str> = ["rev-list", "--count"].iter().chain(merges).chain(&[range.as_str(), "--"]).copied().collect();
            let total: usize = git(project, &args, deadline)?.trim().parse().ok()?;
            if total > MAX_LISTED {
                lines.push(format!("… {} more", total - MAX_LISTED));
            }
        }
        Some(lines)
    };
    Some((log(&[])?, log(&["--merges"])?))
}

/// The commits in `range` that change something under `project`, a
/// directory below the repository's root, and the merges among them, listed
/// as [`since_wrap`] lists them. A merge counts when it changes the
/// directory against its first parent, as a merge that brings a side
/// branch's work into it does. Path limiting alone would get merges wrong
/// both ways: git's default history simplification drops a merge whose tree
/// under the path matches one parent, and `--full-history` keeps one that
/// brings only a sibling directory's work. So the log keeps every commit
/// (`--full-history`), names the files each changes under the directory
/// against its first parent, and a commit that names none is left out.
///
/// The log reads at most [`MAX_SCANNED`] commits; past that the last line
/// says the count stops there. `--diff-merges` needs git 2.31 or later, and
/// an older git refuses it, so the commits and merges are then unknown.
fn since_wrap_under(project: &Path, range: &str, deadline: Instant) -> Option<(Vec<String>, Vec<String>)> {
    let max = format!("--max-count={MAX_SCANNED}");
    let args = ["log", "--full-history", "--diff-merges=first-parent", "--name-only", max.as_str(), "--format=%x1e%P%x1f%h %s", range, "--", "."];
    let out = git(project, &args, deadline)?;
    let entries: Vec<&str> = out.split('\x1e').skip(1).collect();
    let cut = entries.len() >= MAX_SCANNED;
    let (mut commits, mut merges) = (Vec::new(), Vec::new());
    for entry in entries {
        let mut lines = entry.lines();
        let (parents, line) = lines.next()?.split_once('\x1f')?;
        if !lines.any(|f| !f.trim().is_empty()) {
            continue;
        }
        if parents.split_whitespace().count() > 1 {
            merges.push(line.to_string());
        }
        commits.push(line.to_string());
    }
    Some((capped(commits, cut), capped(merges, cut)))
}

/// `lines` cut to [`MAX_LISTED`], with `… N more` for the rest. Where the
/// log stopped at [`MAX_SCANNED`] commits (`cut`), the last line says the
/// count is a floor.
fn capped(mut lines: Vec<String>, cut: bool) -> Vec<String> {
    let more = lines.len().saturating_sub(MAX_LISTED);
    lines.truncate(MAX_LISTED);
    match (more, cut) {
        (0, false) => {}
        (n, false) => lines.push(format!("… {n} more")),
        (0, true) => lines.push(format!("… possibly more: the count stops at the {MAX_SCANNED} newest commits")),
        (n, true) => lines.push(format!("… {n} more at least: the count stops at the {MAX_SCANNED} newest commits")),
    }
    lines
}

/// The open PRs whose head is the current branch, in the repository `gh`
/// finds from `project`. None on a detached head.
fn open_prs(project: &Path, deadline: Instant) -> Option<Vec<OpenPr>> {
    let branch = git(project, &["rev-parse", "--abbrev-ref", "HEAD"], deadline)?;
    let branch = branch.trim();
    if branch == "HEAD" {
        return Some(Vec::new());
    }
    let env = [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1")];
    let limit = MAX_LISTED.to_string();
    let args = ["pr", "list", "--head", branch, "--state", "open", "--json", "number,title,statusCheckRollup", "--limit", &limit];
    let out = run("gh", &args, project, &env, deadline)?;
    let list: Vec<Value> = serde_json::from_str(&out).ok()?;
    list.iter()
        .map(|pr| {
            Some(OpenPr {
                number: pr.get("number")?.as_u64()?,
                title: pr.get("title")?.as_str()?.to_string(),
                checks: checks(pr.get("statusCheckRollup").and_then(Value::as_array).map_or(&[][..], Vec::as_slice)).to_string(),
            })
        })
        .collect()
}

/// A PR's `statusCheckRollup` as one state: `fail` when any check failed,
/// else `pending` when any has not finished, else `pass`; `none` with no
/// checks. A check run carries `status` and `conclusion`, a commit status
/// `state`; a state this does not know counts as pending.
fn checks(rollup: &[Value]) -> &'static str {
    if rollup.is_empty() {
        return "none";
    }
    let word = |c: &Value, k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default().to_ascii_uppercase();
    let each = rollup.iter().map(|c| {
        let state = match c.get("__typename").and_then(Value::as_str) {
            Some("StatusContext") => word(c, "state"),
            _ if word(c, "status") != "COMPLETED" => return "pending",
            _ => word(c, "conclusion"),
        };
        match state.as_str() {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => "pass",
            "FAILURE" | "ERROR" | "CANCELLED" | "TIMED_OUT" | "ACTION_REQUIRED" | "STARTUP_FAILURE" | "STALE" => "fail",
            _ => "pending",
        }
    });
    let states: Vec<&str> = each.collect();
    ["fail", "pending"].into_iter().find(|s| states.contains(s)).unwrap_or("pass")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The handoff's project directory is the parent of its `.claude/`; a
    /// file outside one names none.
    #[test]
    fn the_handoffs_project_is_the_parent_of_its_claude_directory() {
        assert_eq!(project_of(Path::new("/r/engineering/.claude/handoff.wrap.md")), Some(PathBuf::from("/r/engineering")));
        assert_eq!(project_of(Path::new("/home/me/elsewhere.md")), None);
        assert_eq!(project_of(Path::new("/r/claude/handoff.wrap.md")), None);
    }

    /// Past [`MAX_LISTED`] the rest is counted, and where the log stopped
    /// at [`MAX_SCANNED`] the count says it is a floor.
    #[test]
    fn a_list_past_the_cap_counts_the_rest_and_a_cut_scan_says_so() {
        let lines = |n: usize| (0..n).map(|i| format!("c{i}")).collect::<Vec<_>>();
        assert_eq!(capped(lines(3), false), lines(3));
        assert_eq!(capped(lines(52), false).last().unwrap(), "… 2 more");
        assert_eq!(capped(lines(3), true).last().unwrap(), "… possibly more: the count stops at the 2000 newest commits");
        assert_eq!(capped(lines(52), true).last().unwrap(), "… 2 more at least: the count stops at the 2000 newest commits");
        assert_eq!(capped(lines(52), true).len(), MAX_LISTED + 1);
    }

    #[test]
    fn the_head_is_the_second_word_of_the_first_line() {
        assert_eq!(handoff_head("2026-11-27 e6bbfbdd wrap=20261127T000000Z-abcdef12\nContinue"), Some("e6bbfbdd"));
        assert_eq!(handoff_head("e6bbfbdd 2026-11-27 wrap=x"), None);
        assert_eq!(handoff_head("<!-- wrap=w1 head=abc -->"), None);
        assert_eq!(handoff_head(""), None);
    }

    /// With no session there is no record to read: what the mod gives
    /// stands, and what it leaves out is unknown, not empty.
    #[test]
    fn without_a_record_to_read_the_work_the_mod_leaves_out_is_unknown() {
        let json = |m: &M<Vec<String>>| serde_json::to_value(m).unwrap();
        let from_mod = FromMod { doc: serde_json::json!({"shells_in_flight": ["cargo test"]}) };
        let f = in_flight(&from_mod, None);
        assert_eq!((json(&f.agents), json(&f.shells), json(&f.watchers)), ("unknown".into(), serde_json::json!(["cargo test"]), "unknown".into()));
        let recorded = sensor_keepwarm::background::Background { agents: vec!["workflow: wave3".into()], watchers: vec!["watch CI".into()], ..Default::default() };
        let f = in_flight(&from_mod, Some(recorded));
        assert_eq!(
            (json(&f.agents), json(&f.shells), json(&f.watchers)),
            (serde_json::json!(["workflow: wave3"]), serde_json::json!(["cargo test"]), serde_json::json!(["watch CI"]))
        );
    }

    /// The mod's agents come from `$.agent.list()`, which tells a teammate
    /// waiting for a message from one at work. Where the mod gives that
    /// list, empty included, the last Stop's subagents and teammates do not
    /// widen it, so an idle teammate is not in flight. The kinds the live
    /// list leaves out, a workflow and a cloud session, still come from the
    /// record, and with no list from the mod the record stands whole.
    #[test]
    fn the_stop_records_subagents_and_teammates_do_not_widen_the_mods_list() {
        let json = |m: &M<Vec<String>>| serde_json::to_value(m).unwrap();
        let payload = r#"{"background_tasks":[
            {"id":"t1","type":"teammate","status":"running","description":"engineering"},
            {"id":"t2","type":"teammate","status":"running","description":"comms"},
            {"id":"a1","type":"subagent","status":"running","description":"review the diff"},
            {"id":"w1","type":"workflow","status":"running","name":"wave3"},
            {"id":"c1","type":"cloud session","status":"running","description":"port the parser"}]}"#;
        let recorded = || sensor_keepwarm::background::from_stop_payload(payload, 100_000);
        let f = in_flight(&FromMod { doc: serde_json::json!({"agents_in_flight": []}) }, recorded());
        assert_eq!(json(&f.agents), serde_json::json!(["workflow: wave3", "cloud session: port the parser"]));
        let f = in_flight(&FromMod { doc: serde_json::json!({"agents_in_flight": ["Explore: map the crate (running)"]}) }, recorded());
        assert_eq!(json(&f.agents), serde_json::json!(["Explore: map the crate (running)", "workflow: wave3", "cloud session: port the parser"]));
        let f = in_flight(&FromMod::default(), recorded());
        assert_eq!(
            json(&f.agents),
            serde_json::json!(["teammate: engineering", "teammate: comms", "subagent: review the diff", "workflow: wave3", "cloud session: port the parser"])
        );
    }

    /// The last Stop, at 100 s, recorded a shell and two watchers in
    /// flight. Their ends reached the session after that Stop, in the turn
    /// that calls the boundary, and the mod passes them with the time it
    /// heard each: the brief lists none of them in flight. An end the mod
    /// heard before the Stop is about an earlier run and changes nothing.
    #[test]
    fn work_the_mod_heard_end_after_the_stop_is_not_in_flight() {
        let json = |m: &M<Vec<String>>| serde_json::to_value(m).unwrap();
        let payload = r#"{"background_tasks":[
            {"id":"b1","type":"shell","status":"running","command":"cargo test"},
            {"id":"m1","type":"monitor","status":"running","description":"watch CI"},
            {"id":"m2","type":"monitor","status":"running","description":"watch logs"}]}"#;
        let recorded = || sensor_keepwarm::background::from_stop_payload(payload, 100_000);
        let ended = serde_json::json!([{"id": "b1", "at_ms": 101_000}, {"id": "m1", "at_ms": 101_500}, {"id": "m2", "at_ms": 102_000}]);
        let from_mod = FromMod { doc: serde_json::json!({"agents_in_flight": [], "background_finished": ended}) };
        let f = in_flight(&from_mod, recorded());
        assert_eq!((json(&f.agents), json(&f.shells), json(&f.watchers)), (serde_json::json!([]), serde_json::json!([]), serde_json::json!([])));
        // Without them, or with ends heard before the Stop, the record stands.
        let before = serde_json::json!([{"id": "b1", "at_ms": 99_000}]);
        for doc in [serde_json::json!({"agents_in_flight": []}), serde_json::json!({"agents_in_flight": [], "background_finished": before})] {
            let f = in_flight(&FromMod { doc }, recorded());
            assert_eq!((json(&f.shells), json(&f.watchers)), (serde_json::json!(["cargo test"]), serde_json::json!(["watch CI", "watch logs"])));
        }
    }

    /// The brief names what the session waits on the operator for: a
    /// relay stop on a decision or doubt the ledger holds, and each one-way
    /// decision in the handoff; a reversible one is no wait.
    #[test]
    fn the_brief_names_what_waits_on_the_operator() {
        use sensor_keepwarm::policy::hold::{Cause, Wait};
        let text = "2026-11-27 e6bbfbdd wrap=20261127T000000Z-abcdef12\nDECISIONS\n1. Cut 1.58.0 now? — blocks: #3 — lean: yes — reversible: no\n2. Rename it? — blocks: none — lean: no — reversible: yes\n\nDO NEXT — start #1.";
        let wait = Wait { cause: Cause::Decision, at: 0, until: 3600, until_hm: "09:00".into(), zone: None, decided: None, pings: 0, ended_at: None, ended_why: None };
        assert_eq!(
            waiting_on_operator(text, Some(&wait)),
            [
                "the relay stopped on a decision; the operator is likely back about 09:00",
                "a one-way decision waits for the operator: Cut 1.58.0 now?",
            ]
        );
        assert!(waiting_on_operator("2026-11-27 e6bbfbdd wrap=x\nDO NEXT — start #1.", None).is_empty());
    }

    /// The compaction's measures come from the mod alone: whether the
    /// operator is in the turn, whether the session compacted, the turns
    /// since the last compaction, the minutes from when it saw that
    /// compaction, and the focus. One it does not give, or gives blank or in
    /// another shape, is unknown.
    #[test]
    fn the_mod_gives_the_turn_the_compaction_and_the_focus() {
        fn json<T: Serialize>(m: &M<T>) -> Value {
            serde_json::to_value(m).unwrap()
        }
        let from_mod = FromMod { doc: serde_json::json!({"operator_in_turn": true, "compacted_this_session": false, "turns_since_compaction": 12, "compacted_at": 1_000, "focus": "keep the plan"}) };
        assert_eq!(json(&from_mod.operator_in_turn()), serde_json::json!(true));
        assert_eq!(json(&from_mod.compacted_this_session()), serde_json::json!(false));
        assert_eq!(json(&from_mod.turns_since_compaction()), serde_json::json!(12));
        assert_eq!(json(&from_mod.minutes_since_compaction(1_000 + 42 * 60 + 59)), serde_json::json!(42));
        assert_eq!(json(&from_mod.focus()), serde_json::json!("keep the plan"));
        let odd = FromMod { doc: serde_json::json!({"operator_in_turn": "yes", "compacted_this_session": "no", "turns_since_compaction": -1, "compacted_at": "then", "focus": "  "}) };
        for v in [json(&odd.operator_in_turn()), json(&odd.compacted_this_session()), json(&odd.turns_since_compaction()), json(&odd.minutes_since_compaction(5_000)), json(&odd.focus())] {
            assert_eq!(v, serde_json::json!("unknown"));
        }
        let none = FromMod::default();
        assert_eq!((json(&none.operator_in_turn()), json(&none.focus())), (serde_json::json!("unknown"), serde_json::json!("unknown")));
        assert_eq!(json(&none.compacted_this_session()), serde_json::json!("unknown"));
    }

    #[test]
    fn checks_roll_up_to_one_state() {
        let run = |status: &str, conclusion: &str| serde_json::json!({"__typename": "CheckRun", "status": status, "conclusion": conclusion});
        let ctx = |state: &str| serde_json::json!({"__typename": "StatusContext", "state": state});
        assert_eq!(checks(&[]), "none");
        assert_eq!(checks(&[run("COMPLETED", "SUCCESS"), ctx("SUCCESS")]), "pass");
        assert_eq!(checks(&[run("QUEUED", ""), ctx("SUCCESS")]), "pending");
        assert_eq!(checks(&[run("QUEUED", ""), ctx("ERROR")]), "fail");
        assert_eq!(checks(&[ctx("EXPECTED")]), "pending");
    }
}
