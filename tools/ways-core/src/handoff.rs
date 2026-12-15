// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The wrap's handoff file, one per session, and its compaction
//! instructions.
//!
//! A session's handoff lives at `<project>/.agents/handoffs/<member id>.md`
//! ([`path`]). The project is the root of the directory the session started
//! in ([`project_of`]): the nearest ancestor holding `.agents/`, else the
//! nearest holding `.git`, never the home directory. The member id is
//! attend's id for the session: a Claude Code session's own id, and for any
//! other harness an id derived from its harness and native id
//! ([`member_id`]). Two sessions in one project therefore write two files.
//! This module is the one place that computes the path; `ways handoff path`
//! prints it for everything that is not Rust.
//!
//! Whatever first writes into `.agents/handoffs/` also writes a
//! `.gitignore` there that ignores every file in it ([`ensure_dir`]), so the
//! handoffs never show in `git status`.
//!
//! The wrap skill writes the date, the HEAD commit and `wrap=<id>` on the
//! file's first line. A handoff is fresh for a wrap only when that line
//! carries the wrap's id ([`is_fresh_for`]). attend's check builds a relay
//! compaction's instructions from it, and `ways hook pre-compact` builds a
//! native compaction's from it, so both read freshness and cut the text the
//! same way.
//!
//! References:
//! - ADR-519 item 1: each session writes its handoff to
//!   `.agents/handoffs/<member-id>.md`, and whatever first creates the
//!   folder writes a `.gitignore` there; gen2 reads no
//!   `.claude/handoff.wrap.md`.
//! - ADR-420 item 3: a Claude Code session's member id is its session id;
//!   another harness's is derived from its harness and native id.
//! - ADR-417 items 3 and 4: a native compaction and a relay compaction both
//!   take their instructions from the handoff.
//! - ADR-418 §13 (amended 2026-12-03): a boundary compaction's instructions
//!   are the agent's focus, then the instructions built from the handoff.

use crate::proc::Outcome;
use harness_api::{HarnessKind, MemberId, NativeId, DESCRIPTORS};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder under a project's `.agents/` that holds the handoffs.
pub const DIR: &str = "handoffs";

/// What the `.gitignore` in the handoffs folder holds: every file in the
/// folder, itself included, so the folder never shows in `git status`.
pub const GITIGNORE: &str = "# Session handoffs, one per session: never committed.\n*\n";

/// The environment variable Claude Code sets in a tool shell, naming the
/// session.
pub const CLAUDE_SESSION_VAR: &str = "CLAUDE_CODE_SESSION_ID";

/// The line the instructions open with.
pub const LEAD: &str = "Summarize this session as the handoff below; keep its TASKS and DO NEXT whole.";

/// The most instructions a PreCompact hook may print, in characters, and
/// what the relay's instructions are held to as well.
pub const CAP: usize = 10_000;

/// The most of a focus the instructions keep, in characters: a focus is
/// the one line of a wrap's closing `/compact`, and the handoff keeps the
/// rest of the cap.
pub const FOCUS_CAP: usize = 2_000;

/// How long one git call may run before it is killed and taken as no
/// answer.
const GIT_WAIT: Duration = Duration::from_secs(2);

/// A project's handoffs folder: `<project>/.agents/handoffs`.
pub fn dir(project: &Path) -> PathBuf {
    crate::paths::project_agents_dir(project).join(DIR)
}

/// Whether `id` can name a handoff file: 1 to 64 letters, digits and `-`,
/// as a member id is, so it can never step out of the folder.
pub fn is_member_name(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The handoff of the session `member` in the project rooted at `project`:
/// `<project>/.agents/handoffs/<member>.md`. `None` where `member` cannot
/// name a file ([`is_member_name`]).
pub fn path(project: &Path, member: &str) -> Option<PathBuf> {
    is_member_name(member).then(|| dir(project).join(format!("{member}.md")))
}

/// The project a session that started in `start` belongs to: the project
/// root enclosing it ([`crate::util::project_root_of`]), else `start`
/// itself, so a session outside any repository keeps its handoff where it
/// started. `None` for the home directory, which is never a project, and
/// for a relative or empty `start`.
pub fn project_of(start: &Path) -> Option<PathBuf> {
    if !start.is_absolute() || crate::util::is_home(start, &crate::util::home_dir()) {
        return None;
    }
    crate::util::project_root_of(start).or_else(|| Some(start.to_path_buf()))
}

/// The handoff of the session `member` that started in `start`: [`path`]
/// in [`project_of`].
pub fn session_path(start: &Path, member: &str) -> Option<PathBuf> {
    path(&project_of(start)?, member)
}

/// The project whose handoffs folder holds the file at `file`: the parent
/// of its `.agents/`. `None` where the file sits in no
/// `.agents/handoffs/`.
pub fn project_of_file(file: &Path) -> Option<PathBuf> {
    let handoffs = file.parent()?;
    let agents = handoffs.parent()?;
    (handoffs.file_name()? == DIR && agents.file_name()? == crate::paths::PROJECT_DIR).then(|| agents.parent().map(Path::to_path_buf)).flatten()
}

/// Create the project's handoffs folder, with the `.gitignore` that keeps
/// it out of `git status`, and return the folder. An existing `.gitignore`
/// is left as it is.
pub fn ensure_dir(project: &Path) -> std::io::Result<PathBuf> {
    let d = dir(project);
    std::fs::create_dir_all(&d)?;
    let ignore = d.join(".gitignore");
    if !ignore.exists() {
        std::fs::write(&ignore, GITIGNORE)?;
    }
    Ok(d)
}

/// The member id of session `native` of `harness`: a Claude Code session's
/// own id, and [`MemberId::derive`] for any other harness. `None` where the
/// id is empty or cannot name a file.
///
/// References:
/// - ADR-420 item 3: Claude Code ids are unchanged; another harness's are
///   derived.
pub fn member_id(harness: HarnessKind, native: &str) -> Option<String> {
    let id = match harness {
        HarnessKind::ClaudeCode => native.to_string(),
        _ => MemberId::derive(harness, &NativeId::new(native).ok()?).to_string(),
    };
    is_member_name(&id).then_some(id)
}

/// The harness and member id of the session whose tool shell this is, read
/// through `var`: Claude Code's `CLAUDE_CODE_SESSION_ID` first, then each
/// harness descriptor's variable, such as Codex's `CODEX_THREAD_ID`, as
/// attend's resolver asks them. `None` where no variable names a session.
///
/// References:
/// - ADR-420 item 2, Discover: Claude Code first, then the descriptors.
pub fn shell_member(var: &dyn Fn(&str) -> Option<String>) -> Option<(HarnessKind, String)> {
    let named = |name: &str| var(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(id) = named(CLAUDE_SESSION_VAR) {
        return member_id(HarnessKind::ClaudeCode, &id).map(|m| (HarnessKind::ClaudeCode, m));
    }
    DESCRIPTORS.iter().find_map(|d| named(d.session_var).and_then(|id| member_id(d.harness, &id)).map(|m| (d.harness, m)))
}

/// The harness whose tool shell names `native` in its descriptor's
/// variable, read through `var`; Claude Code where none does, since it has
/// no descriptor.
pub fn harness_of(native: &str, var: &dyn Fn(&str) -> Option<String>) -> HarnessKind {
    DESCRIPTORS.iter().find(|d| var(d.session_var).as_deref().map(str::trim) == Some(native)).map_or(HarnessKind::ClaudeCode, |d| d.harness)
}

/// The repository root `dir` sits in, by `git rev-parse --show-toplevel`,
/// else the nearest ancestor holding `.git`; `None` outside a repository,
/// and `None` when git runs past [`GIT_WAIT`], since a hung git says
/// nothing sure about the repository.
pub fn repo_root(dir: &Path) -> Option<PathBuf> {
    repo_root_by(OsStr::new("git"), dir, GIT_WAIT)
}

fn repo_root_by(program: &OsStr, dir: &Path, limit: Duration) -> Option<PathBuf> {
    match git(program, dir, &["rev-parse", "--show-toplevel"], limit) {
        Outcome::Stdout(top) if !top.trim().is_empty() => return Some(PathBuf::from(top.trim())),
        Outcome::TimedOut => return None,
        _ => {}
    }
    dir.ancestors().find(|a| a.join(".git").exists()).map(Path::to_path_buf)
}

/// `git -C dir args`, killed with what it started at `limit`. It takes
/// no optional locks and never prompts for credentials, so it neither
/// holds the index lock of a repository another git is using nor waits
/// on a terminal.
fn git(program: &OsStr, dir: &Path, args: &[&str], limit: Duration) -> Outcome {
    let mut cmd = std::process::Command::new(program);
    cmd.arg("-C").arg(dir).args(args).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0");
    crate::proc::stdout_within(cmd, limit)
}

/// Whether `id` has a wrap id's shape: 8 to 64 letters, digits and `-`.
pub fn is_wrap_id(id: &str) -> bool {
    (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The wrap id the handoff's first line carries, as `wrap=<id>`.
pub fn wrap_id_of(text: &str) -> Option<&str> {
    let first = text.lines().next()?;
    first.split_whitespace().find_map(|w| w.strip_prefix("wrap=")).filter(|id| is_wrap_id(id))
}

/// Whether the handoff `text` is the one wrap `id` wrote.
pub fn is_fresh_for(text: &str, id: &str) -> bool {
    is_wrap_id(id) && wrap_id_of(text) == Some(id)
}

/// Whether `line` opens a handoff section: a markdown heading, or a word in
/// capitals followed by ` —` or `:`, as the skill's `TASKS —` and
/// `DECISIONS:` do.
fn is_section_start(line: &str) -> bool {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return true;
    }
    let head: String = line.chars().take_while(|c| c.is_ascii_uppercase() || matches!(c, ' ' | '/' | ',' | '-')).collect();
    let rest = &line[head.len()..];
    head.chars().filter(|c| c.is_ascii_uppercase()).count() >= 3 && (rest.starts_with(" —") || rest.starts_with('—') || rest.starts_with(':') || head.ends_with(" -"))
}

/// What a handoff section is to the cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The lines before the first section: the first line and the opening.
    Lead,
    Tasks,
    DoNext,
    Other,
}

/// The section `line` opens, by its label: `TASKS —`, `## Do next`.
fn part_of(line: &str) -> Part {
    let label = line.trim_start_matches('#').trim_start().to_ascii_uppercase();
    if label.starts_with("TASKS") {
        Part::Tasks
    } else if label.starts_with("DO NEXT") {
        Part::DoNext
    } else {
        Part::Other
    }
}

/// `text` as its parts in order, each with its own lines.
fn parts(text: &str) -> Vec<(Part, String)> {
    let mut out: Vec<(Part, String)> = vec![(Part::Lead, String::new())];
    for (i, line) in text.split_inclusive('\n').enumerate() {
        if i > 0 && is_section_start(line.trim_end()) {
            out.push((part_of(line.trim_end()), String::new()));
        }
        if let Some((_, body)) = out.last_mut() {
            body.push_str(line);
        }
    }
    out
}

/// The compaction instructions for the handoff `text` read from `file`:
/// `focus` where one is given, the compact message the agent passed the
/// boundary tool, held to [`FOCUS_CAP`] characters, and a blank line; then
/// [`LEAD`], then the handoff, all within [`CAP`] characters, with a
/// closing line saying the file holds the rest. A handoff over the cap
/// keeps its opening, TASKS and DO NEXT: the other sections go first, the
/// last of them first, then TASKS is cut after a whole task, with a line
/// naming the tasks the file still holds. A handoff with neither section
/// is cut at the last section, else the last line, that fits.
pub fn instructions(text: &str, file: &Path, focus: Option<&str>) -> String {
    let lead = match focus.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => format!("{}\n\n{LEAD}", f.chars().take(FOCUS_CAP).collect::<String>()),
        None => LEAD.to_string(),
    };
    let text = text.trim_end();
    let whole = format!("{lead}\n\n{text}");
    if whole.chars().count() <= CAP {
        return whole;
    }
    let tail = format!("\n\n(The handoff continues in {}; read it there.)", file.display());
    let budget = CAP.saturating_sub(lead.chars().count() + 2 + tail.chars().count());
    let body = cut_by_part(text, budget, file).unwrap_or_else(|| cut_prefix(text, budget));
    format!("{lead}\n\n{}{tail}", body.trim_end())
}

/// `text` within `budget`, keeping its opening, TASKS and DO NEXT; `None`
/// where it has no TASKS or DO NEXT, or where they cannot fit.
fn cut_by_part(text: &str, budget: usize, file: &Path) -> Option<String> {
    let mut parts = parts(text);
    if !parts.iter().any(|(p, _)| matches!(p, Part::Tasks | Part::DoNext)) {
        return None;
    }
    let size = |ps: &[(Part, String)]| ps.iter().map(|(_, b)| b.chars().count()).sum::<usize>();
    while size(&parts) > budget {
        let Some(i) = parts.iter().rposition(|(p, _)| *p == Part::Other) else { break };
        parts.remove(i);
    }
    if size(&parts) > budget {
        let i = parts.iter().position(|(p, _)| *p == Part::Tasks)?;
        let room = budget.checked_sub(size(&parts) - parts[i].1.chars().count())?;
        parts[i].1 = cut_tasks(&parts[i].1, room, file)?;
    }
    Some(parts.into_iter().map(|(_, b)| b).collect())
}

/// Whether `line` opens a task: `#3 [OPEN] ...`, `3. ...`, `- ...`.
fn is_task_start(line: &str) -> bool {
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).count();
    match line.as_bytes().first() {
        Some(b'#') => digits(&line[1..]) > 0,
        Some(b'-' | b'*') => line[1..].starts_with(' '),
        Some(c) if c.is_ascii_digit() => matches!(line[digits(line)..].chars().next(), Some('.' | ')')),
        _ => false,
    }
}

/// The task number `#3` opens with, where it has one.
fn task_number(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('#')?;
    let n = rest.chars().take_while(char::is_ascii_digit).count();
    (n > 0).then(|| &rest[..n])
}

/// The TASKS section `body` within `room`: its heading and the whole tasks
/// that fit, then a line naming the tasks the file holds. `None` where not
/// even the heading and that line fit.
fn cut_tasks(body: &str, room: usize, file: &Path) -> Option<String> {
    let mut lines = body.split_inclusive('\n');
    let mut kept = lines.next()?.to_string();
    let mut tasks: Vec<String> = Vec::new();
    for line in lines {
        match tasks.last_mut() {
            Some(t) if !is_task_start(line) => t.push_str(line),
            _ if is_task_start(line) => tasks.push(line.to_string()),
            // Lines under the heading before the first task stay with it.
            _ => kept.push_str(line),
        }
    }
    let note = |from: usize| {
        let first = tasks.get(from).and_then(|t| task_number(t));
        let last = tasks.last().and_then(|t| task_number(t));
        match (first, last) {
            (Some(a), Some(b)) if a == b => format!("(Task #{a} is in {}; read it there.)\n\n", file.display()),
            (Some(a), Some(b)) => format!("(Tasks #{a} to #{b} are in {}; read them there.)\n\n", file.display()),
            _ => format!("(The rest of TASKS is in {}; read it there.)\n\n", file.display()),
        }
    };
    let mut n = 0;
    let mut size = kept.chars().count();
    while n < tasks.len() && size + tasks[n].chars().count() + note(n + 1).chars().count() <= room {
        size += tasks[n].chars().count();
        n += 1;
    }
    let closing = note(n);
    if size + closing.chars().count() > room {
        return None;
    }
    kept.extend(tasks.iter().take(n).map(String::as_str));
    kept.push_str(&closing);
    Some(kept)
}

/// The text up to the last section start that keeps it in `budget`; with
/// none, up to the last line that fits.
fn cut_prefix(text: &str, budget: usize) -> String {
    let mut kept = 0usize;
    let mut cut = 0usize;
    let mut last_line = 0usize;
    for line in text.split_inclusive('\n') {
        let n = line.chars().count();
        if kept > 0 && is_section_start(line.trim_end()) {
            cut = kept;
        }
        if kept + n > budget {
            break;
        }
        kept += n;
        last_line = kept;
    }
    let at = if cut > 0 { cut } else { last_line };
    text.chars().take(at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HANDOFF: &str = "2026-11-26 e6bbfbdd wrap=20261126T2140Z-3f9a1c2e\nContinue work on demo.\n\nTASKS — recreate these.\n#1 [OPEN] one\n\nDO NEXT — start #1.\n";

    #[test]
    fn the_wrap_id_on_the_first_line_decides_freshness() {
        assert_eq!(wrap_id_of(HANDOFF), Some("20261126T2140Z-3f9a1c2e"));
        assert!(is_fresh_for(HANDOFF, "20261126T2140Z-3f9a1c2e"));
        assert!(!is_fresh_for(HANDOFF, "20261126T2100Z-3f9a1c2e"), "another wrap's id");
        assert!(!is_fresh_for("Continue work\nwrap=20261126T2140Z-3f9a1c2e\n", "20261126T2140Z-3f9a1c2e"), "only the first line counts");
        assert!(!is_fresh_for(HANDOFF, "short"), "an id under 8 characters is no id");
        assert_eq!(wrap_id_of("2026-11-26 e6bbfbdd wrap=bad/id!\n"), None);
    }

    #[test]
    fn a_short_handoff_is_given_whole_after_the_lead() {
        let s = instructions(HANDOFF, Path::new("/r/.agents/handoffs/s1.md"), None);
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26")), "{s}");
        assert!(s.ends_with("DO NEXT — start #1."), "{s}");
        // A blank focus is none.
        assert_eq!(instructions(HANDOFF, Path::new("/r/.agents/handoffs/s1.md"), Some("  ")), s);
    }

    /// A focus opens the instructions, then a blank line and the lead. It
    /// counts within the cap, so a long handoff is cut to make room for it,
    /// and a focus past its own cap is held to it.
    ///
    /// References:
    /// - ADR-418 §13 (amended 2026-12-03): the compaction's instructions
    ///   are the focus, then the instructions built from the handoff.
    #[test]
    fn a_focus_opens_the_instructions_within_the_cap() {
        let file = Path::new("/r/.agents/handoffs/s1.md");
        let s = instructions(HANDOFF, file, Some(" keep the parser plan; drop the log reading "));
        assert!(s.starts_with(&format!("keep the parser plan; drop the log reading\n\n{LEAD}\n\n2026-11-26")), "{s}");
        assert!(s.ends_with("DO NEXT — start #1."), "{s}");
        let filler = "x".repeat(99) + "\n";
        let text = format!("2026-11-26 e6bbfbdd wrap=abcdefgh\n\nTASKS — keep.\n{}\nDO NEXT — first.\n\nKEY FILES / BRANCHES — tail.\n{}", filler.repeat(40), filler.repeat(55));
        let s = instructions(&text, file, Some(&"f".repeat(FOCUS_CAP + 500)));
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.starts_with(&format!("{}\n\n{LEAD}", "f".repeat(FOCUS_CAP))), "the focus is held to its cap");
        assert!(s.contains("DO NEXT — first."), "DO NEXT stays");
        assert!(!s.contains("KEY FILES"), "the section that no longer fits beside the focus is cut");
        assert!(s.ends_with("(The handoff continues in /r/.agents/handoffs/s1.md; read it there.)"));
        // Without the focus the same handoff fits whole.
        assert!(instructions(&text, file, None).contains("KEY FILES"));
    }

    #[test]
    fn a_long_handoff_is_cut_at_a_section_boundary_within_the_cap() {
        let filler = "x".repeat(99) + "\n";
        let text = format!("2026-11-26 e6bbfbdd wrap=abcdefgh\n\nTASKS — keep.\n{}\nDO NEXT — first.\n{}\nKEY FILES / BRANCHES — tail.\n{}", filler.repeat(40), filler.repeat(40), filler.repeat(40));
        let s = instructions(&text, Path::new("/r/.agents/handoffs/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.contains("DO NEXT — first."), "the sections that fit stay");
        assert!(!s.contains("KEY FILES"), "the section that does not fit is cut whole");
        assert!(s.ends_with("(The handoff continues in /r/.agents/handoffs/s1.md; read it there.)"), "{}", &s[s.len() - 80..]);
    }

    /// The review's case: a first line, TASKS at 9,800 characters, then DO
    /// NEXT. The cut keeps the first line and DO NEXT whole and as many
    /// whole tasks as fit, with a line naming the file for the rest.
    #[test]
    fn a_long_tasks_section_is_cut_at_a_task_and_do_next_stays() {
        let task = |n: usize| format!("#{n} [OPEN] task {n}\n  {}\n", "d".repeat(90));
        let tasks: String = (1..=100).map(task).collect();
        assert!(tasks.len() > 9_700, "{}", tasks.len());
        let text = format!("2026-11-26 e6bbfbdd wrap=abcdefgh\nContinue work on demo.\n\nTASKS — recreate these.\n{tasks}\nDO NEXT — start #1.\n");
        let s = instructions(&text, Path::new("/r/.agents/handoffs/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26 e6bbfbdd wrap=abcdefgh\nContinue work on demo.\n\nTASKS — recreate these.\n#1 [OPEN] task 1\n")), "{}", &s[..300]);
        assert!(s.contains("DO NEXT — start #1."), "DO NEXT stays whole");
        assert!(s.contains("#2 [OPEN] task 2\n"), "as many tasks as fit");
        assert!(!s.contains("#100 [OPEN]"), "the tasks that do not fit are cut");
        let kept = s.matches("[OPEN] task").count();
        assert!(s.contains(&format!("(Tasks #{} to #100 are in /r/.agents/handoffs/s1.md; read them there.)", kept + 1)), "{}", &s[s.len() - 300..]);
        // A cut task is cut whole: no task line without its description.
        let last = s.lines().rfind(|l| l.starts_with('#')).unwrap();
        let after = s.split(last).nth(1).unwrap();
        assert!(after.starts_with(&format!("\n  {}", "d".repeat(90))), "{}", &after[..40]);
    }

    /// The other sections go before TASKS is cut, the last first, even one
    /// that comes before TASKS; TASKS and DO NEXT stay whole while they fit.
    #[test]
    fn other_sections_are_cut_before_tasks() {
        let filler = "x".repeat(99) + "\n";
        let text = format!(
            "2026-11-26 e6bbfbdd wrap=abcdefgh\n\nLANDED — a.\n{}\nTASKS — keep.\n#1 [OPEN] one\n{}\nDO NEXT — first.\n\nKEY FILES / BRANCHES — k.\n{}",
            filler.repeat(80),
            filler.repeat(20),
            filler.repeat(10)
        );
        let s = instructions(&text, Path::new("/r/.agents/handoffs/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.contains(&format!("TASKS — keep.\n#1 [OPEN] one\n{}", filler.repeat(20))) && s.contains("DO NEXT — first."), "{s}");
        assert!(!s.contains("Tasks #"), "TASKS is whole");
        assert!(!s.contains("KEY FILES") && !s.contains("LANDED"), "the other sections go");
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26 e6bbfbdd wrap=abcdefgh\n")));
        assert!(s.ends_with("(The handoff continues in /r/.agents/handoffs/s1.md; read it there.)"));
    }

    #[test]
    fn a_handoff_with_no_sections_is_cut_at_a_line() {
        let text = "y".repeat(50) + "\n";
        let s = instructions(&text.repeat(400), Path::new("/f"), None);
        assert!(s.chars().count() <= CAP);
        assert!(s.contains("yyyy"));
    }

    #[test]
    fn section_starts_are_headings_and_capital_labels() {
        assert!(is_section_start("TASKS — recreate"));
        assert!(is_section_start("DECISIONS: none"));
        assert!(is_section_start("KEY FILES / BRANCHES — a"));
        assert!(is_section_start("## Tasks"));
        assert!(!is_section_start("Continue work on x"));
        assert!(!is_section_start("#1 [OPEN] x"), "a task line is no heading");
    }

    /// A directory of its own under the system temp dir, holding a fake
    /// `git` script with `body`, and the script's path.
    #[cfg(unix)]
    fn fake_git(tag: &str, body: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ways-core-handoff-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let git = dir.join("git");
        std::fs::write(&git, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
        (dir, git)
    }

    /// A git that hangs gives no repository root within the limit, though
    /// the directory sits in a repository by its `.git`.
    #[cfg(unix)]
    #[test]
    fn a_hung_git_gives_no_root_and_no_head_within_the_limit() {
        let (dir, git) = fake_git("hung", "sleep 10\necho /from/git");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let limit = Duration::from_millis(300);
        let started = std::time::Instant::now();
        let root = repo_root_by(git.as_os_str(), &dir, limit);
        let took = started.elapsed();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(root, None, "a timeout is no root, not the .git fallback");
        assert!(took < Duration::from_secs(3), "the call returns near its limit, took {took:?}");
    }

    /// A git that answers is taken, and one that fails falls back to the
    /// nearest `.git`.
    #[cfg(unix)]
    #[test]
    fn a_git_that_answers_or_fails_is_taken_within_the_limit() {
        let (dir, git) = fake_git("answers", "echo /from/git");
        assert_eq!(repo_root_by(git.as_os_str(), &dir, GIT_WAIT), Some(PathBuf::from("/from/git")));
        let (failing, false_git) = fake_git("fails", "exit 128");
        std::fs::create_dir_all(failing.join(".git")).unwrap();
        let sub = failing.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(repo_root_by(false_git.as_os_str(), &sub, GIT_WAIT), Some(failing.clone()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&failing).ok();
    }

    /// A directory of its own under the system temp dir.
    fn scratch(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ways-core-handoff-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    /// Each session has its own file under the project's
    /// `.agents/handoffs/`, so two sessions in one project never share one.
    ///
    /// References:
    /// - ADR-519 item 1: one handoff per session, named by its member id.
    #[test]
    fn each_session_has_its_own_handoff_under_the_project() {
        let base = scratch("two");
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        let a = session_path(&repo.join("src/deep"), "aaaaaaaa-0000-0000-0000-000000000001").unwrap();
        let b = session_path(&repo, "bbbbbbbb-0000-0000-0000-000000000002").unwrap();
        assert_eq!(a, repo.join(".agents/handoffs/aaaaaaaa-0000-0000-0000-000000000001.md"));
        assert_eq!(b, repo.join(".agents/handoffs/bbbbbbbb-0000-0000-0000-000000000002.md"));
        assert_eq!(project_of_file(&a), Some(repo.clone()));
        assert_eq!(project_of_file(Path::new("/r/.claude/handoff.wrap.md")), None, "a gen1 handoff names no project");
        assert_eq!(project_of_file(Path::new("/r/handoffs/x.md")), None);
        // A directory outside any project keeps its own handoffs.
        let loose = base.join("loose");
        std::fs::create_dir_all(&loose).unwrap();
        assert_eq!(session_path(&loose, "s1"), Some(loose.join(".agents/handoffs/s1.md")));
        // No path for a name that could leave the folder, a relative start, or home.
        assert_eq!(path(&repo, "../x"), None);
        assert_eq!(path(&repo, ""), None);
        assert_eq!(session_path(Path::new("rel"), "s1"), None);
        assert_eq!(session_path(&crate::util::home_dir(), "s1"), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The folder is created with a `.gitignore` that ignores everything
    /// in it, so `git status` shows neither the folder nor a handoff.
    #[test]
    fn the_handoffs_folder_ignores_itself() {
        let base = scratch("ignore");
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git").arg("-C").arg(&base).args(args).output().unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        git(&["init", "-q"]);
        let d = ensure_dir(&base).unwrap();
        assert_eq!(d, base.join(".agents/handoffs"));
        assert_eq!(std::fs::read_to_string(d.join(".gitignore")).unwrap(), GITIGNORE);
        std::fs::write(path(&base, "s1").unwrap(), "2026-12-15 abcdef12 wrap=20261215T1200Z-00000001\n").unwrap();
        assert_eq!(git(&["status", "--porcelain", "--untracked-files=all"]), "", "nothing under .agents/handoffs shows");
        // A second call keeps an edited .gitignore.
        std::fs::write(d.join(".gitignore"), "*\n# kept\n").unwrap();
        ensure_dir(&base).unwrap();
        assert_eq!(std::fs::read_to_string(d.join(".gitignore")).unwrap(), "*\n# kept\n");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A Claude Code session's member id is its session id; a Codex
    /// session's is derived from its thread id, as attend derives it.
    #[test]
    fn the_member_id_follows_the_harness() {
        let sid = "3f9a1c2e-0000-0000-0000-000000000000";
        assert_eq!(member_id(HarnessKind::ClaudeCode, sid).as_deref(), Some(sid));
        let thread = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";
        let derived = MemberId::derive(HarnessKind::Codex, &NativeId::new(thread).unwrap()).to_string();
        assert_eq!(member_id(HarnessKind::Codex, thread), Some(derived.clone()));
        assert_ne!(derived, thread);
        assert_eq!(member_id(HarnessKind::ClaudeCode, "a/b"), None);
        // A tool shell names its session: Claude Code's variable first.
        let claude = |n: &str| (n == CLAUDE_SESSION_VAR).then(|| sid.to_string());
        assert_eq!(shell_member(&claude), Some((HarnessKind::ClaudeCode, sid.to_string())));
        let codex = |n: &str| (n == "CODEX_THREAD_ID").then(|| thread.to_string());
        assert_eq!(shell_member(&codex), Some((HarnessKind::Codex, derived)));
        assert_eq!(shell_member(&|_: &str| None), None);
        assert_eq!(shell_member(&|_: &str| Some("  ".to_string())), None);
        assert_eq!(harness_of(thread, &codex), HarnessKind::Codex);
        assert_eq!(harness_of(sid, &codex), HarnessKind::ClaudeCode);
    }
}
