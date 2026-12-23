// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The wrap's handoff file, one per session, and its compaction
//! instructions.
//!
//! A session's handoff lives in the ways state folder, at
//! `$XDG_STATE_HOME/agent-ways/handoffs/<project key>/<member id>.md`
//! ([`session_path`]), and never in the project's tree. The project key is
//! attend's key for the project the session works in ([`project_key`]), so
//! attend and ways name one folder per project. The project is the root of
//! the directory the session started in ([`project_root`]): a managed
//! worktree `<main>/.claude/worktrees/<x>` counts as `<main>`, as attend
//! counts it, then the nearest ancestor holding `.agents/`, else the nearest
//! holding `.git`, never the home directory; outside any project, the start
//! directory itself. The member id is attend's id for the session: a Claude
//! Code session's own id, and for any other harness an id derived from its
//! harness and native id ([`member_id`]). Two sessions in one project
//! therefore write two files in one folder, and a session of any harness
//! finds the others' handoffs there ([`list_in`]). This module is the one
//! place that computes the path; `ways handoff path` prints it and
//! `ways handoff list` lists a project's folder for everything that is not
//! Rust.
//!
//! The wrap skill writes the date, the HEAD commit and `wrap=<id>` on the
//! file's first line. A handoff is fresh for a wrap when that line carries
//! the wrap's id ([`is_fresh_for`]); where no wrap id is recorded, when it
//! names today and the current HEAD ([`is_fresh_by_head`]). attend's check
//! builds a relay compaction's instructions from it, and
//! `ways hook pre-compact` builds a native compaction's from it, so both
//! read freshness and cut the text the same way.
//!
//! References:
//! - ADR-519 item 1 (amended 2026-12-15): each session writes its handoff
//!   to the state folder, keyed by attend's project key and its member id,
//!   so any harness can pick up another's handoff and nothing is planted in
//!   the project tree; gen2 reads no `.claude/handoff.wrap.md`.
//! - ADR-420 item 3: a Claude Code session's member id is its session id;
//!   another harness's is derived from its harness and native id.
//! - ADR-420 item 4: attend's project key, in harness-neutral code.
//! - ADR-417 items 3 and 4: a native compaction and a relay compaction both
//!   take their instructions from the handoff.
//! - ADR-418 §13 (amended 2026-12-03): a boundary compaction's instructions
//!   are the agent's focus, then the instructions built from the handoff.

use crate::proc::Outcome;
use harness_api::{HarnessKind, MemberId, NativeId, DESCRIPTORS};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The folder under the ways state root that holds the handoffs.
pub const DIR: &str = "handoffs";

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

/// The folder every project's handoffs sit under:
/// `$XDG_STATE_HOME/agent-ways/handoffs`.
pub fn root() -> PathBuf {
    crate::paths::state_root().join(DIR)
}

/// Whether `id` can name a handoff file: 1 to 64 letters, digits and `-`,
/// as a member id is, so it can never step out of the folder.
pub fn is_member_name(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The project a session that started in `start` works in: `start` with a
/// managed worktree cut back to its main checkout
/// (`harness_api::project::normalize_origin`), then the project root
/// enclosing that ([`crate::util::project_root_of`]), else that directory
/// itself, so a session outside any project keys its handoffs by where it
/// started. `None` for a relative or empty `start`.
///
/// References:
/// - ADR-171: a session's identity anchor cuts the managed-worktree suffix.
pub fn project_root(start: &Path) -> Option<PathBuf> {
    if !start.is_absolute() {
        return None;
    }
    let start = PathBuf::from(harness_api::project::normalize_origin(&start.to_string_lossy()));
    Some(crate::util::project_root_of(&start).unwrap_or(start))
}

/// attend's key of the project a session that started in `start` works in
/// ([`project_root`]): the name of its folder under [`root`], and of the
/// project's tray in attend.
pub fn project_key(start: &Path) -> Option<String> {
    let key = harness_api::project::attend_key(&project_root(start)?.to_string_lossy());
    (!key.is_empty()).then_some(key)
}

/// The handoffs folder of the project a session that started in `start`
/// works in, under the handoffs root `under`.
pub fn project_dir_in(under: &Path, start: &Path) -> Option<PathBuf> {
    Some(under.join(project_key(start)?))
}

/// The handoff of the session `member` that started in `start`, under the
/// handoffs root `under`: `<under>/<project key>/<member>.md`. `None` where
/// `member` cannot name a file ([`is_member_name`]) or `start` names no
/// project.
pub fn path_in(under: &Path, start: &Path, member: &str) -> Option<PathBuf> {
    if !is_member_name(member) {
        return None;
    }
    Some(project_dir_in(under, start)?.join(format!("{member}.md")))
}

/// The handoff of the session `member` that started in `start`: [`path_in`]
/// under [`root`].
pub fn session_path(start: &Path, member: &str) -> Option<PathBuf> {
    path_in(&root(), start, member)
}

/// Create the folder that holds the handoff at `file`, and the handoffs
/// root above it, each readable by the user alone. A handoff carries a
/// session's plans and the paths it worked on, so no other user reads it.
pub fn ensure_dir(file: &Path) -> std::io::Result<PathBuf> {
    let dir = file.parent().ok_or_else(|| std::io::Error::other(format!("{} has no folder", file.display())))?;
    create_private(dir)?;
    if let Some(up) = dir.parent().filter(|up| up.file_name() == Some(OsStr::new(DIR))) {
        create_private(up)?;
    }
    Ok(dir.to_path_buf())
}

/// Create `dir` and any missing folder above it, and make `dir` readable by
/// the user alone, whatever mode it had.
#[cfg(unix)]
pub fn create_private(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
pub fn create_private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// One handoff in a project's folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The member id of the session that wrote it: the file's name.
    pub member: String,
    pub path: PathBuf,
    /// When the file last changed.
    pub modified: SystemTime,
    /// The wrap id its first line carries.
    pub wrap_id: Option<String>,
}

/// The handoffs in the project folder `dir`, newest first: each
/// `<member id>.md` in it. Empty where the folder does not exist.
pub fn list_in(dir: &Path) -> Vec<Entry> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Entry> = read
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let member = path.file_name()?.to_str()?.strip_suffix(".md")?.to_string();
            let meta = e.metadata().ok().filter(std::fs::Metadata::is_file)?;
            if !is_member_name(&member) {
                return None;
            }
            let wrap_id = first_line(&path).as_deref().and_then(wrap_id_of).map(str::to_string);
            Some(Entry { member, modified: meta.modified().ok()?, wrap_id, path })
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.member.cmp(&b.member)));
    out
}

/// The first line of the file at `path`, read no further.
fn first_line(path: &Path) -> Option<String> {
    use std::io::BufRead;
    let mut line = String::new();
    std::io::BufReader::new(std::fs::File::open(path).ok()?).read_line(&mut line).ok()?;
    Some(line)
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

/// The harness and member id a tool shell's variables name, read through
/// `var`, for a caller that found no harness's process above it. Where one
/// is found, that process decides and only its own variable counts
/// (`harness_api::hold_to_nearest`): Claude Code started from a Codex shell
/// inherits that shell's variable too. Without that knowledge each harness
/// descriptor's variable, such as Codex's `CODEX_THREAD_ID`, comes before
/// Claude Code's `CLAUDE_CODE_SESSION_ID`, since a Codex session started
/// from a Claude Code shell inherits it. `None` where no variable names a
/// session.
///
/// References:
/// - ADR-420 item 2, Discover: the descriptors name each harness's
///   variable.
pub fn shell_member(var: &dyn Fn(&str) -> Option<String>) -> Option<(HarnessKind, String)> {
    let named = |name: &str| var(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    if let Some(found) = DESCRIPTORS.iter().find_map(|d| named(d.session_var).and_then(|id| member_id(d.harness, &id)).map(|m| (d.harness, m))) {
        return Some(found);
    }
    let id = named(CLAUDE_SESSION_VAR)?;
    member_id(HarnessKind::ClaudeCode, &id).map(|m| (HarnessKind::ClaudeCode, m))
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

/// The short HEAD commit of the repository `dir` sits in; `None` when git
/// fails or runs past [`GIT_WAIT`].
pub fn head_short(dir: &Path) -> Option<String> {
    head_short_by(OsStr::new("git"), dir, GIT_WAIT)
}

fn head_short_by(program: &OsStr, dir: &Path, limit: Duration) -> Option<String> {
    let Outcome::Stdout(h) = git(program, dir, &["rev-parse", "--short", "HEAD"], limit) else { return None };
    let h = h.trim();
    (!h.is_empty()).then(|| h.to_string())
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

/// Whether the handoff `text` names `head` (a short or full commit) and
/// `date` (`YYYY-MM-DD`) on its first line: the freshness test where no
/// wrap id is recorded.
///
/// References:
/// - ADR-417 item 3: without a recorded wrap, today's date and HEAD decide.
pub fn is_fresh_by_head(text: &str, head: &str, date: &str) -> bool {
    let Some(first) = text.lines().next() else { return false };
    let words: Vec<&str> = first.split_whitespace().collect();
    let names_head = !head.is_empty() && words.iter().any(|w| w.len() >= 7 && (head.starts_with(*w) || w.starts_with(head)));
    names_head && words.contains(&date)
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
        let s = instructions(HANDOFF, Path::new("/state/handoffs/-r-1b/s1.md"), None);
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26")), "{s}");
        assert!(s.ends_with("DO NEXT — start #1."), "{s}");
        // A blank focus is none.
        assert_eq!(instructions(HANDOFF, Path::new("/state/handoffs/-r-1b/s1.md"), Some("  ")), s);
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
        let file = Path::new("/state/handoffs/-r-1b/s1.md");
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
        assert!(s.ends_with("(The handoff continues in /state/handoffs/-r-1b/s1.md; read it there.)"));
        // Without the focus the same handoff fits whole.
        assert!(instructions(&text, file, None).contains("KEY FILES"));
    }

    #[test]
    fn a_long_handoff_is_cut_at_a_section_boundary_within_the_cap() {
        let filler = "x".repeat(99) + "\n";
        let text = format!("2026-11-26 e6bbfbdd wrap=abcdefgh\n\nTASKS — keep.\n{}\nDO NEXT — first.\n{}\nKEY FILES / BRANCHES — tail.\n{}", filler.repeat(40), filler.repeat(40), filler.repeat(40));
        let s = instructions(&text, Path::new("/state/handoffs/-r-1b/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.contains("DO NEXT — first."), "the sections that fit stay");
        assert!(!s.contains("KEY FILES"), "the section that does not fit is cut whole");
        assert!(s.ends_with("(The handoff continues in /state/handoffs/-r-1b/s1.md; read it there.)"), "{}", &s[s.len() - 80..]);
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
        let s = instructions(&text, Path::new("/state/handoffs/-r-1b/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26 e6bbfbdd wrap=abcdefgh\nContinue work on demo.\n\nTASKS — recreate these.\n#1 [OPEN] task 1\n")), "{}", &s[..300]);
        assert!(s.contains("DO NEXT — start #1."), "DO NEXT stays whole");
        assert!(s.contains("#2 [OPEN] task 2\n"), "as many tasks as fit");
        assert!(!s.contains("#100 [OPEN]"), "the tasks that do not fit are cut");
        let kept = s.matches("[OPEN] task").count();
        assert!(s.contains(&format!("(Tasks #{} to #100 are in /state/handoffs/-r-1b/s1.md; read them there.)", kept + 1)), "{}", &s[s.len() - 300..]);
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
        let s = instructions(&text, Path::new("/state/handoffs/-r-1b/s1.md"), None);
        assert!(s.chars().count() <= CAP, "{}", s.chars().count());
        assert!(s.contains(&format!("TASKS — keep.\n#1 [OPEN] one\n{}", filler.repeat(20))) && s.contains("DO NEXT — first."), "{s}");
        assert!(!s.contains("Tasks #"), "TASKS is whole");
        assert!(!s.contains("KEY FILES") && !s.contains("LANDED"), "the other sections go");
        assert!(s.starts_with(&format!("{LEAD}\n\n2026-11-26 e6bbfbdd wrap=abcdefgh\n")));
        assert!(s.ends_with("(The handoff continues in /state/handoffs/-r-1b/s1.md; read it there.)"));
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

    /// A git that hangs gives no repository root and no HEAD within the
    /// limit, though the directory sits in a repository by its `.git`.
    #[cfg(unix)]
    #[test]
    fn a_hung_git_gives_no_root_and_no_head_within_the_limit() {
        let (dir, git) = fake_git("hung", "sleep 10\necho /from/git");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let limit = Duration::from_millis(300);
        let started = std::time::Instant::now();
        let root = repo_root_by(git.as_os_str(), &dir, limit);
        let head = head_short_by(git.as_os_str(), &dir, limit);
        let took = started.elapsed();
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(root, None, "a timeout is no root, not the .git fallback");
        assert_eq!(head, None);
        assert!(took < Duration::from_secs(3), "both calls return near their limit, took {took:?}");
    }

    /// A git that answers is taken, and one that fails falls back to the
    /// nearest `.git`, with no HEAD.
    #[cfg(unix)]
    #[test]
    fn a_git_that_answers_or_fails_is_taken_within_the_limit() {
        let (dir, git) = fake_git("answers", "echo /from/git");
        assert_eq!(repo_root_by(git.as_os_str(), &dir, GIT_WAIT), Some(PathBuf::from("/from/git")));
        assert_eq!(head_short_by(git.as_os_str(), &dir, GIT_WAIT).as_deref(), Some("/from/git"));
        let (failing, false_git) = fake_git("fails", "exit 128");
        std::fs::create_dir_all(failing.join(".git")).unwrap();
        let sub = failing.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(repo_root_by(false_git.as_os_str(), &sub, GIT_WAIT), Some(failing.clone()));
        assert_eq!(head_short_by(false_git.as_os_str(), &sub, GIT_WAIT), None);
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&failing).ok();
    }

    #[test]
    fn without_an_id_head_and_date_decide_freshness() {
        assert!(is_fresh_by_head(HANDOFF, "e6bbfbdd", "2026-11-26"));
        assert!(is_fresh_by_head(HANDOFF, "e6bbfbdd0123", "2026-11-26"), "a longer HEAD");
        assert!(!is_fresh_by_head(HANDOFF, "e6bbfbdd", "2026-11-27"), "another day");
        assert!(!is_fresh_by_head(HANDOFF, "abcdef12", "2026-11-26"), "another commit");
        assert!(!is_fresh_by_head("", "e6bbfbdd", "2026-11-26"));
    }

    /// A directory of its own under the system temp dir.
    fn scratch(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("ways-core-handoff-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(&dir).unwrap()
    }

    /// Each session has its own file in its project's folder under the
    /// handoffs root, named by its member id, so two sessions in one
    /// project never share one. The folder is attend's key of the project
    /// root: a session started in a subdirectory or in a managed worktree
    /// of the checkout keys by the checkout, and one outside any project by
    /// where it started. Nothing is written into the project.
    ///
    /// References:
    /// - ADR-519 item 1 (amended 2026-12-15): the handoff lives in the
    ///   state folder, keyed by attend's project key and the member id.
    #[test]
    fn each_session_has_its_own_handoff_keyed_by_its_project() {
        let base = scratch("two");
        let under = base.join("state/handoffs");
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        let key = harness_api::project::attend_key(&repo.to_string_lossy());
        assert_eq!(project_key(&repo).as_deref(), Some(key.as_str()));
        let a = path_in(&under, &repo.join("src/deep"), "aaaaaaaa-0000-0000-0000-000000000001").unwrap();
        let b = path_in(&under, &repo, "bbbbbbbb-0000-0000-0000-000000000002").unwrap();
        assert_eq!(a, under.join(&key).join("aaaaaaaa-0000-0000-0000-000000000001.md"));
        assert_eq!(b, under.join(&key).join("bbbbbbbb-0000-0000-0000-000000000002.md"));
        // A managed worktree keys by its main checkout, as attend does.
        let wt = repo.join(".claude/worktrees/x");
        std::fs::create_dir_all(wt.join("sub")).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: x\n").unwrap();
        assert_eq!(project_root(&wt.join("sub")), Some(repo.clone()));
        assert_eq!(project_dir_in(&under, &wt), Some(under.join(&key)));
        // A directory with .agents/ nested in the checkout is a project of its own.
        let nested = repo.join("engineering");
        std::fs::create_dir_all(nested.join(".agents")).unwrap();
        assert_eq!(project_root(&nested.join(".agents")), Some(nested.clone()));
        // A directory outside any project keys by itself, whatever encloses
        // the temp dir: where nothing under the base marks a root, the
        // directory's project is the base's, or the directory itself.
        let loose = base.join("loose");
        std::fs::create_dir_all(&loose).unwrap();
        let want = crate::util::project_root_of(&base).unwrap_or_else(|| loose.clone());
        assert_eq!(project_root(&loose), Some(want));
        // No path for a name that could leave the folder, or a relative start.
        assert_eq!(path_in(&under, &repo, "../x"), None);
        assert_eq!(path_in(&under, &repo, ""), None);
        assert_eq!(path_in(&under, Path::new("rel"), "s1"), None);
        assert!(!repo.join(".agents").exists(), "nothing is planted in the project");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The handoffs root and the project's folder are made readable by the
    /// user alone, and the listing gives each handoff newest first with
    /// the wrap id its first line carries, skipping what is no handoff.
    #[cfg(unix)]
    #[test]
    fn the_folder_is_private_and_lists_newest_first() {
        use std::os::unix::fs::PermissionsExt;
        let base = scratch("list");
        let under = base.join("state/handoffs");
        let old = under.join("k1/aaaaaaaa-0000-0000-0000-000000000001.md");
        let dir = ensure_dir(&old).unwrap();
        assert_eq!(dir, under.join("k1"));
        for d in [&under, &dir] {
            assert_eq!(std::fs::metadata(d).unwrap().permissions().mode() & 0o777, 0o700, "{}", d.display());
        }
        std::fs::write(&old, "2026-12-14 abcdef12 wrap=20261214T1200Z-00000001\nold\n").unwrap();
        let new = dir.join("bbbbbbbb-0000-0000-0000-000000000002.md");
        std::fs::write(&new, "2026-12-15 abcdef12 wrap=20261215T1200Z-00000002\nnew\n").unwrap();
        let earlier = SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(earlier).unwrap();
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join("bad name.md"), "x").unwrap();
        let listed = list_in(&dir);
        let got: Vec<(&str, Option<&str>)> = listed.iter().map(|e| (e.member.as_str(), e.wrap_id.as_deref())).collect();
        assert_eq!(
            got,
            [("bbbbbbbb-0000-0000-0000-000000000002", Some("20261215T1200Z-00000002")), ("aaaaaaaa-0000-0000-0000-000000000001", Some("20261214T1200Z-00000001"))]
        );
        assert_eq!(listed[0].path, new);
        assert_eq!(list_in(&under.join("none")), []);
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
        // A tool shell names its session.
        let claude = |n: &str| (n == CLAUDE_SESSION_VAR).then(|| sid.to_string());
        assert_eq!(shell_member(&claude), Some((HarnessKind::ClaudeCode, sid.to_string())));
        let codex = |n: &str| (n == "CODEX_THREAD_ID").then(|| thread.to_string());
        assert_eq!(shell_member(&codex), Some((HarnessKind::Codex, derived.clone())));
        // Codex started from a Claude Code shell inherits its variable: the
        // innermost harness, Codex, names the session.
        let both = |n: &str| match n {
            CLAUDE_SESSION_VAR => Some(sid.to_string()),
            "CODEX_THREAD_ID" => Some(thread.to_string()),
            _ => None,
        };
        assert_eq!(shell_member(&both), Some((HarnessKind::Codex, derived)));
        assert_eq!(shell_member(&|_: &str| None), None);
        assert_eq!(shell_member(&|_: &str| Some("  ".to_string())), None);
        assert_eq!(harness_of(thread, &codex), HarnessKind::Codex);
        assert_eq!(harness_of(sid, &codex), HarnessKind::ClaudeCode);
    }
}
