// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways hook pre-compact`: the classic PreCompact hook.
//!
//! Claude Code adds what this hook prints to a compaction's instructions.
//! When the compaction already carries instructions (an operator's
//! `/compact <focus>`, or the attend mod's relay compaction), the hook prints
//! nothing, so the handoff is not given twice. Otherwise it prints the
//! session's handoff as instructions when the handoff is fresh, and the
//! wrap skill's handoff outline when it is not. The handoff is fresh when
//! its first line carries the wrap id attend recorded for the session;
//! where attend records none, because attend is absent or the record
//! failed, when its first line names today's date and the current HEAD of
//! the directory the session started in. The handoff is the session's own
//! (`ways_core::handoff::session_path`), keyed by the project of
//! `CLAUDE_PROJECT_DIR`, where Claude Code started the session, else of
//! the payload's `cwd`. The outline names the payload's session in its
//! RESUME line.
//!
//! The hook always exits 0 and never blocks: a block during context-limit
//! recovery fails the request.
//!
//! References:
//! - ADR-417 item 3: a PreCompact hook steers each compaction with the
//!   wrap's handoff, fresh by the recorded wrap id, else by today's date and
//!   HEAD.
//! - ADR-519 item 1 (amended 2026-12-15): one handoff per session, in the
//!   state folder keyed by attend's project key and the member id.
//! - ADR-418 items 11 and 13: the handoff names its session, and each decision says what it blocks, its lean and whether the lean can be undone.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

use harness_api::HarnessKind;
use ways_core::handoff;

/// How long attend has to name the session's last wrap id.
const ATTEND_WAIT: Duration = Duration::from_secs(3);

/// The wrap skill's handoff outline (its Step 3 sections), for a compaction
/// with no fresh handoff: the summary is structured even when no wrap ran.
/// `{session}` stands for the session id.
const OUTLINE: &str = "Summarize this session as a continuation prompt a stranger could resume from, in these sections:
- The project, its path and purpose, and how to build and test it.
- RESUME: `claude --resume {session}`, and what only the transcript holds that this summary leaves out.
- LANDED: what shipped this session, with PR numbers or commit refs.
- STATE, IN FLIGHT: anything parked, such as a branch, uncommitted files, and why.
- ARTIFACTS: what `git status` does not show that still matters, such as Claude artifacts, files outside this checkout, comments and pull requests in other repositories, background work and its worktrees, and scratch kept, each with its link or path; `none` when there is nothing.
- INVARIANTS / GOTCHAS: what git does not show, such as ordering rules and environment quirks.
- TASKS: every task with its number, status, subject and full description.
- DO NEXT: the immediate next step, then one to three alternatives, each specific enough to start.
- DECISIONS: each choice left to the operator, one line each, as `N. <question> — blocks: <task ids | none> — lean: <the lean> — reversible: <yes | no>`.
- KEY FILES / BRANCHES: the handful that matter, with paths.
If a /goal is active, restate its condition at the top.";

/// The outline naming `session`, or the placeholder `<session id>` where
/// `session` is empty or not an id's shape (letters, digits and `-`).
fn outline(session: &str) -> String {
    let is_id = (1..=64).contains(&session.len()) && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    OUTLINE.replace("{session}", if is_id { session } else { "<session id>" })
}

/// Read the payload on stdin and print the instructions. Every failure ends
/// in the outline or in nothing, never in an error.
pub(super) fn run() {
    let mut raw = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw);
    let project = std::env::var("CLAUDE_PROJECT_DIR").ok();
    let out = respond(&raw, project.as_deref(), OsStr::new("attend"), &handoff::root(), &local_today);
    if !out.is_empty() {
        use std::io::Write;
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
}

/// The instructions for the payload `raw`, reading the session's handoff
/// under the handoffs root `under`, keyed by the project of `project`
/// (`CLAUDE_PROJECT_DIR`), or of the payload's `cwd` where `project` is
/// `None` or empty, asking the program `attend` for the wrap id and
/// `today` for the local date (`YYYY-MM-DD`). Claude Code runs this hook,
/// so the payload's session id is the member id.
pub(super) fn respond(raw: &str, project: Option<&str>, attend: &OsStr, under: &Path, today: &dyn Fn() -> String) -> String {
    let payload: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    let text_at = |key: &str| payload.get(key).and_then(serde_json::Value::as_str).unwrap_or("");
    if !text_at("custom_instructions").trim().is_empty() {
        return String::new();
    }
    let fallback = || outline(text_at("session_id"));
    let dir = Path::new(project.filter(|p| !p.is_empty()).unwrap_or(text_at("cwd")));
    let Some(member) = handoff::member_id(HarnessKind::ClaudeCode, text_at("session_id")) else { return fallback() };
    let Some(path) = handoff::path_in(under, dir, &member) else { return fallback() };
    let Ok(text) = std::fs::read_to_string(&path) else { return fallback() };
    // The id attend recorded decides. Where attend records none, today's
    // date and HEAD decide; a handoff that names another wrap than the one
    // attend recorded is not trusted.
    let fresh = match wrap_id(attend) {
        Some(id) => handoff::is_fresh_for(&text, &id),
        None => handoff::head_short(dir).is_some_and(|head| handoff::is_fresh_by_head(&text, &head, &today())),
    };
    if fresh {
        handoff::instructions(&text, &path, None)
    } else {
        fallback()
    }
}

/// The wrap id attend's ledger recorded for this session's last wrap, by
/// `attend keepwarm wrap-id`. attend finds the session by process ancestry.
/// `None` when attend is absent, fails, prints nothing, or does not answer
/// within [`ATTEND_WAIT`].
fn wrap_id(attend: &OsStr) -> Option<String> {
    let mut cmd = std::process::Command::new(attend);
    cmd.args(["keepwarm", "wrap-id"]);
    let out = crate::cmd::proc::output_within(cmd, ATTEND_WAIT).ok()?;
    let id = out.trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// Today's local date as `YYYY-MM-DD`, by `date +%F` as the wrap skill's
/// shell writes it; the UTC date when `date` cannot say.
fn local_today() -> String {
    std::process::Command::new("date")
        .arg("+%F")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|d| d.len() == 10)
        .unwrap_or_else(|| agent_fmt::when::utc_date(agent_fmt::when::now_secs()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const ID: &str = "20261126T2140Z-3f9a1c2e";
    const SESSION: &str = "3f9a1c2e-0000-0000-0000-000000000000";
    const OTHER: &str = "4a0b2d3f-0000-0000-0000-000000000000";
    const TODAY: &str = "2026-11-26";

    fn today() -> String {
        TODAY.to_string()
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    /// A repository with one commit, a handoffs root, and a scratch
    /// directory beside them for stub programs. Returns the guard, the
    /// repository, the handoffs root and its short HEAD.
    fn repo(tag: &str) -> (TestDir, PathBuf, PathBuf, String) {
        let top = TestDir::at(std::env::temp_dir().join(format!("ways-pre-compact-{tag}-{}", std::process::id()))).resolved();
        let root = top.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "init"]);
        let head = git(&root, &["rev-parse", "--short", "HEAD"]);
        let under = top.join("state/handoffs");
        (top, root, under, head)
    }

    /// The handoff of `session` in the project at `root`, its first line
    /// `first_line`.
    fn write_handoff(under: &Path, root: &Path, session: &str, first_line: &str) -> PathBuf {
        let path = handoff::path_in(under, root, session).unwrap();
        handoff::ensure_dir(&path).unwrap();
        std::fs::write(&path, format!("{first_line}\nContinue the demo.\n\nTASKS — recreate these.\n#1 [OPEN] one\n\nDO NEXT — start #1.\n")).unwrap();
        path
    }

    /// A stub attend that prints `out` and exits `code` for `keepwarm wrap-id`.
    fn stub_attend(dir: &Path, out: &str, code: i32) -> PathBuf {
        let bin = dir.join("attend");
        std::fs::write(
            &bin,
            format!("#!/bin/sh\n[ \"$1 $2\" = \"keepwarm wrap-id\" ] || exit 2\nprintf '%s' '{out}'\nexit {code}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }

    fn payload_of(session: &str, cwd: &Path, custom: Option<&str>) -> String {
        serde_json::json!({
            "session_id": session,
            "hook_event_name": "PreCompact",
            "trigger": "auto",
            "custom_instructions": custom,
            "cwd": cwd,
        })
        .to_string()
    }

    fn payload(cwd: &Path, custom: Option<&str>) -> String {
        payload_of(SESSION, cwd, custom)
    }

    fn given(path: &Path) -> String {
        handoff::instructions(&std::fs::read_to_string(path).unwrap(), path, None)
    }

    #[test]
    fn custom_instructions_print_nothing() {
        let (top, root, under, head) = repo("custom");
        write_handoff(&under, &root, SESSION, &format!("{TODAY} {head} wrap={ID}"));
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, Some("keep the parser work")), None, attend.as_os_str(), &under, &today);
        assert_eq!(out, "");
        let blank = respond(&payload(&root, Some("  \n")), None, attend.as_os_str(), &under, &today);
        assert!(blank.starts_with(handoff::LEAD), "blank instructions count as none: {blank}");
    }

    #[test]
    fn a_handoff_carrying_the_recorded_wrap_id_is_given() {
        let (top, root, under, _) = repo("byid");
        // Another day and commit on the first line: the id alone decides.
        let path = write_handoff(&under, &root, SESSION, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let attend = stub_attend(&top, &format!("{ID}\n"), 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &under, &today), given(&path));
    }

    /// A recorded id decides alone: a handoff from another wrap is not
    /// trusted, though its first line names today and HEAD.
    ///
    /// References:
    /// - ADR-417 item 3: the recorded wrap id decides freshness.
    #[test]
    fn a_handoff_from_another_wrap_than_the_recorded_one_gives_the_outline() {
        let (top, root, under, head) = repo("staleid");
        write_handoff(&under, &root, SESSION, &format!("{TODAY} {head} wrap=20261126T2100Z-3f9a1c2e"));
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &under, &today), outline(SESSION));
    }

    /// With no recorded wrap id, because attend is absent or recorded none,
    /// the session's own handoff is trusted when its first line names
    /// today and the current HEAD; another day fails it.
    ///
    /// References:
    /// - ADR-417 item 3: without a recorded wrap, today's date and HEAD
    ///   decide.
    #[test]
    fn without_a_recorded_wrap_id_head_and_date_decide() {
        let (top, root, under, head) = repo("nohead");
        let path = write_handoff(&under, &root, SESSION, &format!("{TODAY} {head} wrap={ID}"));
        let missing = top.join("no-such-attend");
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str(), &under, &today), given(&path), "no attend");
        let none = stub_attend(&top, "", 1);
        assert_eq!(respond(&payload(&root, None), None, none.as_os_str(), &under, &today), given(&path), "attend records no wrap");
        let empty = stub_attend(&top, "", 0);
        assert_eq!(respond(&payload(&root, None), None, empty.as_os_str(), &under, &today), given(&path), "attend prints nothing");
        // Another day fails the fallback, and so does another commit.
        let tomorrow = || "2026-11-27".to_string();
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str(), &under, &tomorrow), outline(SESSION), "a stale date");
        write_handoff(&under, &root, SESSION, &format!("{TODAY} abcdef12 wrap={ID}"));
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str(), &under, &today), outline(SESSION), "another commit");
    }

    /// Two sessions in one project each have their own handoff, and each
    /// compaction is given its own; a session started in a subdirectory
    /// reads its project's folder, whether Claude Code names the directory
    /// or only the payload's cwd does.
    #[test]
    fn two_sessions_in_one_project_each_get_their_own_handoff() {
        let (top, root, under, _) = repo("two");
        let mine = write_handoff(&under, &root, SESSION, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let theirs = write_handoff(&under, &root, OTHER, &format!("2026-01-01 abcdef12 wrap={ID}"));
        std::fs::write(&theirs, format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — theirs.\n")).unwrap();
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &under, &today), given(&mine));
        assert_eq!(respond(&payload_of(OTHER, &root, None), None, attend.as_os_str(), &under, &today), given(&theirs));
        let sub = root.join("engineering/src");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(respond(&payload(&sub, None), None, attend.as_os_str(), &under, &today), given(&mine));
        assert_eq!(respond(&payload(Path::new("/"), None), sub.to_str(), attend.as_os_str(), &under, &today), given(&mine));
        assert!(!root.join(".agents").exists(), "nothing is planted in the project");
        // A gen1 handoff is never read.
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::write(root.join(".claude/handoff.wrap.md"), format!("2026-01-01 abcdef12 wrap={ID}\n")).unwrap();
        std::fs::remove_file(&mine).unwrap();
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &under, &today), outline(SESSION));
    }

    #[test]
    fn no_handoff_gives_the_outline() {
        let (top, root, under, _) = repo("nofile");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &under, &today), outline(SESSION));
    }

    /// The outline follows the wrap skill's Step 3: a RESUME line naming
    /// the session from the payload, and DECISIONS lines that say what each
    /// blocks, the lean, and whether the lean can be undone.
    #[test]
    fn the_outline_carries_the_resume_line_and_the_decisions_form() {
        let (top, root, under, _) = repo("outline");
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, None), None, attend.as_os_str(), &under, &today);
        assert!(out.contains(&format!("- RESUME: `claude --resume {SESSION}`, and what only the transcript holds")), "{out}");
        assert!(out.contains("`N. <question> — blocks: <task ids | none> — lean: <the lean> — reversible: <yes | no>`"), "{out}");
        assert!(out.find("- RESUME:") < out.find("- LANDED:"), "RESUME comes before LANDED: {out}");
        // No session id in the payload: the outline names the placeholder.
        let bare = serde_json::json!({ "hook_event_name": "PreCompact", "cwd": root }).to_string();
        assert!(respond(&bare, None, attend.as_os_str(), &under, &today).contains("`claude --resume <session id>`"));
        // A session id that is not an id's shape is not copied in.
        let odd = serde_json::json!({ "session_id": "x`; rm -rf /", "cwd": root }).to_string();
        assert!(respond(&odd, None, attend.as_os_str(), &under, &today).contains("`claude --resume <session id>`"));
    }

    #[test]
    fn bad_input_gives_the_outline() {
        let (top, _, under, _) = repo("bad");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond("", None, attend.as_os_str(), &under, &today), outline(""));
        assert_eq!(respond("{not json", None, attend.as_os_str(), &under, &today), outline(""));
    }

    /// A hung attend is killed, records no id, and HEAD and the date
    /// decide.
    #[test]
    fn a_hung_attend_is_killed_and_the_fallback_decides() {
        let (top, root, under, head) = repo("hung");
        let path = write_handoff(&under, &root, SESSION, &format!("{TODAY} {head} wrap={ID}"));
        let bin = top.join("attend");
        std::fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = std::time::Instant::now();
        let out = respond(&payload(&root, None), None, bin.as_os_str(), &under, &today);
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert_eq!(out, given(&path));
    }
}
