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
//! wrap skill's handoff outline when it is not. The handoff is the one in
//! the session's project directory: `CLAUDE_PROJECT_DIR`, where Claude Code
//! started the session, else the payload's `cwd`. The outline names the
//! payload's session in its RESUME line.
//!
//! The hook always exits 0 and never blocks: a block during context-limit
//! recovery fails the request.
//!
//! References:
//! - ADR-417 item 3: a PreCompact hook steers each compaction with the wrap's handoff.
//!   Amended 2026-12-10: the handoff lives in the session's project directory.
//! - ADR-418 items 11 and 13: the handoff names its session, and each decision says what it blocks, its lean and whether the lean can be undone.

use std::ffi::OsStr;
use std::path::Path;
use std::time::Duration;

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
    let out = respond(&raw, project.as_deref(), OsStr::new("attend"), &local_today);
    if !out.is_empty() {
        use std::io::Write;
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
}

/// The instructions for the payload `raw`, reading the handoff in `project`
/// (`CLAUDE_PROJECT_DIR`), or in the payload's `cwd` where `project` is
/// `None` or empty, asking the program `attend` for the wrap id and `today`
/// for the local date (`YYYY-MM-DD`).
pub(super) fn respond(raw: &str, project: Option<&str>, attend: &OsStr, today: &dyn Fn() -> String) -> String {
    let payload: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    let text_at = |key: &str| payload.get(key).and_then(serde_json::Value::as_str).unwrap_or("");
    if !text_at("custom_instructions").trim().is_empty() {
        return String::new();
    }
    let fallback = || outline(text_at("session_id"));
    let dir = project.filter(|p| !p.is_empty()).unwrap_or(text_at("cwd"));
    if dir.is_empty() {
        return fallback();
    }
    let dir = Path::new(dir);
    let path = handoff::path(dir);
    let Ok(text) = std::fs::read_to_string(&path) else { return fallback() };
    // The id attend recorded decides; where attend has none, or names
    // another wrap than the file's (one it did not hear of, such as a wrap
    // in a session without the mod), today's date and HEAD decide.
    let by_head = || handoff::head_short(dir).is_some_and(|head| handoff::is_fresh_by_head(&text, &head, &today()));
    let fresh = wrap_id(attend).is_some_and(|id| handoff::is_fresh_for(&text, &id)) || by_head();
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
    const TODAY: &str = "2026-11-26";

    fn today() -> String {
        TODAY.to_string()
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let o = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    /// A repository with one commit, and a scratch directory beside it for
    /// stub programs. Returns the guard, the repository and its short HEAD.
    fn repo(tag: &str) -> (TestDir, PathBuf, String) {
        let top = TestDir::at(std::env::temp_dir().join(format!("ways-pre-compact-{tag}-{}", std::process::id()))).resolved();
        let root = top.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
        let head = git(&root, &["rev-parse", "--short", "HEAD"]);
        (top, root, head)
    }

    fn write_handoff(root: &Path, first_line: &str) -> PathBuf {
        let path = handoff::path(root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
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

    fn payload(cwd: &Path, custom: Option<&str>) -> String {
        serde_json::json!({
            "session_id": SESSION,
            "hook_event_name": "PreCompact",
            "trigger": "auto",
            "custom_instructions": custom,
            "cwd": cwd,
        })
        .to_string()
    }

    #[test]
    fn custom_instructions_print_nothing() {
        let (top, root, head) = repo("custom");
        write_handoff(&root, &format!("{TODAY} {head} wrap={ID}"));
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, Some("keep the parser work")), None, attend.as_os_str(), &today);
        assert_eq!(out, "");
        let blank = respond(&payload(&root, Some("  \n")), None, attend.as_os_str(), &today);
        assert!(blank.starts_with(handoff::LEAD), "blank instructions count as none: {blank}");
    }

    #[test]
    fn a_handoff_carrying_the_recorded_wrap_id_is_given() {
        let (top, root, _) = repo("byid");
        // Another day and commit on the first line: the id alone decides.
        let path = write_handoff(&root, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let attend = stub_attend(&top, &format!("{ID}\n"), 0);
        let out = respond(&payload(&root, None), None, attend.as_os_str(), &today);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(out, handoff::instructions(&text, &path, None));
    }

    #[test]
    fn a_handoff_from_another_wrap_and_another_day_gives_the_outline() {
        let (top, root, head) = repo("staleid");
        write_handoff(&root, &format!("2026-11-25 {head} wrap=20261126T2100Z-3f9a1c2e"));
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &today), outline(SESSION));
    }

    /// The finding's sequence: attend recorded relay wrap A, then a `/wrap
    /// handoff` wrote B without attend hearing of it, then a bare
    /// `/compact`. B names today and HEAD, so it is given.
    #[test]
    fn a_handoff_whose_id_attend_did_not_record_is_given_when_fresh_by_head_and_date() {
        let (top, root, head) = repo("unrecorded");
        let path = write_handoff(&root, &format!("{TODAY} {head} wrap=20261126T2210Z-3f9a1c2e"));
        let attend = stub_attend(&top, ID, 0);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &today), handoff::instructions(&text, &path, None));
    }

    #[test]
    fn without_attend_head_and_date_decide() {
        let (top, root, head) = repo("nohead");
        let path = write_handoff(&root, &format!("{TODAY} {head} wrap={ID}"));
        let text = std::fs::read_to_string(&path).unwrap();
        let missing = top.join("no-such-attend");
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str(), &today), handoff::instructions(&text, &path, None));
        // attend present but with no recorded wrap: the same fallback.
        let none = stub_attend(&top, "", 1);
        assert_eq!(respond(&payload(&root, None), None, none.as_os_str(), &today), handoff::instructions(&text, &path, None));
        let empty = stub_attend(&top, "", 0);
        assert_eq!(respond(&payload(&root, None), None, empty.as_os_str(), &today), handoff::instructions(&text, &path, None));
        // Another day fails the fallback.
        let tomorrow = || "2026-11-27".to_string();
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str(), &tomorrow), outline(SESSION));
    }

    /// A session started in a subdirectory of a repository keeps its
    /// handoff in that directory. The hook reads it from the project
    /// directory Claude Code names, where the payload's cwd may have moved
    /// below it, and from the payload's cwd where no project directory is
    /// named. The handoff at the repository root belongs to another
    /// session: a subdirectory session without a handoff of its own gets
    /// the outline, though the root's is fresh by HEAD and date.
    #[test]
    fn a_subdirectory_session_is_given_its_own_handoff() {
        let (top, root, head) = repo("subdir");
        write_handoff(&root, &format!("{TODAY} {head} wrap=20261126T2100Z-00000000"));
        let sub = root.join("engineering");
        std::fs::create_dir_all(sub.join("src")).unwrap();
        let path = write_handoff(&sub, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let attend = stub_attend(&top, ID, 0);
        let want = handoff::instructions(&std::fs::read_to_string(&path).unwrap(), &path, None);
        assert_eq!(respond(&payload(&sub, None), None, attend.as_os_str(), &today), want);
        assert_eq!(respond(&payload(&sub.join("src"), None), sub.to_str(), attend.as_os_str(), &today), want);
        let comms = root.join("comms");
        std::fs::create_dir_all(&comms).unwrap();
        let missing = top.join("no-such-attend");
        assert_eq!(respond(&payload(&comms, None), None, missing.as_os_str(), &today), outline(SESSION));
    }

    #[test]
    fn no_handoff_gives_the_outline() {
        let (top, root, _) = repo("nofile");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str(), &today), outline(SESSION));
    }

    /// The outline follows the wrap skill's Step 3: a RESUME line naming
    /// the session from the payload, and DECISIONS lines that say what each
    /// blocks, the lean, and whether the lean can be undone.
    #[test]
    fn the_outline_carries_the_resume_line_and_the_decisions_form() {
        let (top, root, _) = repo("outline");
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, None), None, attend.as_os_str(), &today);
        assert!(out.contains(&format!("- RESUME: `claude --resume {SESSION}`, and what only the transcript holds")), "{out}");
        assert!(out.contains("`N. <question> — blocks: <task ids | none> — lean: <the lean> — reversible: <yes | no>`"), "{out}");
        assert!(out.find("- RESUME:") < out.find("- LANDED:"), "RESUME comes before LANDED: {out}");
        // No session id in the payload: the outline names the placeholder.
        let bare = serde_json::json!({ "hook_event_name": "PreCompact", "cwd": root }).to_string();
        assert!(respond(&bare, None, attend.as_os_str(), &today).contains("`claude --resume <session id>`"));
        // A session id that is not an id's shape is not copied in.
        let odd = serde_json::json!({ "session_id": "x`; rm -rf /", "cwd": root }).to_string();
        assert!(respond(&odd, None, attend.as_os_str(), &today).contains("`claude --resume <session id>`"));
    }

    #[test]
    fn bad_input_gives_the_outline() {
        let (top, _, _) = repo("bad");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond("", None, attend.as_os_str(), &today), outline(""));
        assert_eq!(respond("{not json", None, attend.as_os_str(), &today), outline(""));
        let outside = top.join("not-a-repo");
        std::fs::create_dir_all(&outside).unwrap();
        assert_eq!(respond(&payload(&outside, None), None, attend.as_os_str(), &today), outline(SESSION));
    }

    #[test]
    fn a_hung_attend_is_killed_and_the_fallback_decides() {
        let (top, root, head) = repo("hung");
        let path = write_handoff(&root, &format!("{TODAY} {head} wrap={ID}"));
        let bin = top.join("attend");
        std::fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = std::time::Instant::now();
        let out = respond(&payload(&root, None), None, bin.as_os_str(), &today);
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert_eq!(out, handoff::instructions(&std::fs::read_to_string(&path).unwrap(), &path, None));
    }
}
