// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways hook pre-compact`: the classic PreCompact hook.
//!
//! Claude Code adds what this hook prints to a compaction's instructions.
//! When the compaction already carries instructions (an operator's
//! `/compact <focus>`, or the attend mod's relay compaction), the hook prints
//! nothing, so the handoff is not given twice. Otherwise it prints the
//! session's handoff as instructions when its first line carries the wrap
//! id attend recorded for the session, and the wrap skill's handoff outline
//! otherwise. The handoff is the session's own,
//! `<project>/.agents/handoffs/<session id>.md`
//! (`ways_core::handoff::session_path`), in the project enclosing
//! `CLAUDE_PROJECT_DIR`, where Claude Code started the session, else the
//! payload's `cwd`. The outline names the payload's session in its RESUME
//! line.
//!
//! The hook always exits 0 and never blocks: a block during context-limit
//! recovery fails the request.
//!
//! References:
//! - ADR-417 item 3: a PreCompact hook steers each compaction with the wrap's handoff.
//! - ADR-519 item 1: one handoff per session, trusted only when it carries
//!   the id of the wrap being judged.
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
    let out = respond(&raw, project.as_deref(), OsStr::new("attend"));
    if !out.is_empty() {
        use std::io::Write;
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{out}");
        let _ = stdout.flush();
    }
}

/// The instructions for the payload `raw`, reading the session's handoff
/// in the project enclosing `project` (`CLAUDE_PROJECT_DIR`), or the
/// payload's `cwd` where `project` is `None` or empty, and asking the
/// program `attend` for the wrap id. Claude Code runs this hook, so the
/// payload's session id is the member id.
pub(super) fn respond(raw: &str, project: Option<&str>, attend: &OsStr) -> String {
    let payload: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    let text_at = |key: &str| payload.get(key).and_then(serde_json::Value::as_str).unwrap_or("");
    if !text_at("custom_instructions").trim().is_empty() {
        return String::new();
    }
    let fallback = || outline(text_at("session_id"));
    let dir = project.filter(|p| !p.is_empty()).unwrap_or(text_at("cwd"));
    let Some(member) = handoff::member_id(HarnessKind::ClaudeCode, text_at("session_id")) else { return fallback() };
    let Some(path) = handoff::session_path(Path::new(dir), &member) else { return fallback() };
    let Ok(text) = std::fs::read_to_string(&path) else { return fallback() };
    // Only the id attend recorded for this session's wrap decides: a
    // handoff that names another wrap, or one attend did not hear of, is
    // not trusted.
    if wrap_id(attend).is_some_and(|id| handoff::is_fresh_for(&text, &id)) {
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const ID: &str = "20261126T2140Z-3f9a1c2e";
    const SESSION: &str = "3f9a1c2e-0000-0000-0000-000000000000";
    const OTHER: &str = "4a0b2d3f-0000-0000-0000-000000000000";

    /// A repository, and a scratch directory beside it for stub programs.
    fn repo(tag: &str) -> (TestDir, PathBuf) {
        let top = TestDir::at(std::env::temp_dir().join(format!("ways-pre-compact-{tag}-{}", std::process::id()))).resolved();
        let root = top.join("repo");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        (top, root)
    }

    /// The handoff of `session` in the project at `root`, its first line
    /// `first_line`.
    fn write_handoff(root: &Path, session: &str, first_line: &str) -> PathBuf {
        let path = handoff::path(root, session).unwrap();
        handoff::ensure_dir(root).unwrap();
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

    #[test]
    fn custom_instructions_print_nothing() {
        let (top, root) = repo("custom");
        write_handoff(&root, SESSION, &format!("2026-11-26 abcdef12 wrap={ID}"));
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, Some("keep the parser work")), None, attend.as_os_str());
        assert_eq!(out, "");
        let blank = respond(&payload(&root, Some("  \n")), None, attend.as_os_str());
        assert!(blank.starts_with(handoff::LEAD), "blank instructions count as none: {blank}");
    }

    #[test]
    fn a_handoff_carrying_the_recorded_wrap_id_is_given() {
        let (top, root) = repo("byid");
        let path = write_handoff(&root, SESSION, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let attend = stub_attend(&top, &format!("{ID}\n"), 0);
        let out = respond(&payload(&root, None), None, attend.as_os_str());
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(out, handoff::instructions(&text, &path, None));
    }

    /// Only the recorded id decides: a handoff from another wrap, or one
    /// read where attend records none, is not trusted, whatever date and
    /// HEAD it names.
    ///
    /// References:
    /// - ADR-519 item 1: a handoff is trusted only when its wrap id matches.
    #[test]
    fn a_handoff_without_the_recorded_wrap_id_gives_the_outline() {
        let (top, root) = repo("staleid");
        write_handoff(&root, SESSION, "2026-11-26 abcdef12 wrap=20261126T2100Z-3f9a1c2e");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str()), outline(SESSION));
        write_handoff(&root, SESSION, &format!("2026-11-26 abcdef12 wrap={ID}"));
        let missing = top.join("no-such-attend");
        assert_eq!(respond(&payload(&root, None), None, missing.as_os_str()), outline(SESSION));
        let none = stub_attend(&top, "", 1);
        assert_eq!(respond(&payload(&root, None), None, none.as_os_str()), outline(SESSION));
    }

    /// Two sessions in one project each have their own handoff, and each
    /// compaction is given its own; a session started in a subdirectory
    /// reads the project's folder, whether Claude Code names the directory
    /// or only the payload's cwd does.
    #[test]
    fn two_sessions_in_one_project_each_get_their_own_handoff() {
        let (top, root) = repo("two");
        let mine = write_handoff(&root, SESSION, &format!("2026-01-01 abcdef12 wrap={ID}"));
        let theirs = write_handoff(&root, OTHER, &format!("2026-01-01 abcdef12 wrap={ID}"));
        std::fs::write(&theirs, format!("2026-01-01 abcdef12 wrap={ID}\nTASKS — theirs.\n")).unwrap();
        let attend = stub_attend(&top, ID, 0);
        let want = |p: &Path| handoff::instructions(&std::fs::read_to_string(p).unwrap(), p, None);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str()), want(&mine));
        assert_eq!(respond(&payload_of(OTHER, &root, None), None, attend.as_os_str()), want(&theirs));
        let sub = root.join("engineering/src");
        std::fs::create_dir_all(&sub).unwrap();
        assert_eq!(respond(&payload(&sub, None), None, attend.as_os_str()), want(&mine));
        assert_eq!(respond(&payload(Path::new("/"), None), sub.to_str(), attend.as_os_str()), want(&mine));
        // A gen1 handoff is never read.
        let (top1, root1) = repo("gen1");
        std::fs::create_dir_all(root1.join(".claude")).unwrap();
        std::fs::write(root1.join(".claude/handoff.wrap.md"), format!("2026-01-01 abcdef12 wrap={ID}\n")).unwrap();
        assert_eq!(respond(&payload(&root1, None), None, stub_attend(&top1, ID, 0).as_os_str()), outline(SESSION));
    }

    #[test]
    fn no_handoff_gives_the_outline() {
        let (top, root) = repo("nofile");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond(&payload(&root, None), None, attend.as_os_str()), outline(SESSION));
    }

    /// The outline follows the wrap skill's Step 3: a RESUME line naming
    /// the session from the payload, and DECISIONS lines that say what each
    /// blocks, the lean, and whether the lean can be undone.
    #[test]
    fn the_outline_carries_the_resume_line_and_the_decisions_form() {
        let (top, root) = repo("outline");
        let attend = stub_attend(&top, ID, 0);
        let out = respond(&payload(&root, None), None, attend.as_os_str());
        assert!(out.contains(&format!("- RESUME: `claude --resume {SESSION}`, and what only the transcript holds")), "{out}");
        assert!(out.contains("`N. <question> — blocks: <task ids | none> — lean: <the lean> — reversible: <yes | no>`"), "{out}");
        assert!(out.find("- RESUME:") < out.find("- LANDED:"), "RESUME comes before LANDED: {out}");
        // No session id in the payload: the outline names the placeholder.
        let bare = serde_json::json!({ "hook_event_name": "PreCompact", "cwd": root }).to_string();
        assert!(respond(&bare, None, attend.as_os_str()).contains("`claude --resume <session id>`"));
        // A session id that is not an id's shape is not copied in.
        let odd = serde_json::json!({ "session_id": "x`; rm -rf /", "cwd": root }).to_string();
        assert!(respond(&odd, None, attend.as_os_str()).contains("`claude --resume <session id>`"));
    }

    #[test]
    fn bad_input_gives_the_outline() {
        let (top, _) = repo("bad");
        let attend = stub_attend(&top, ID, 0);
        assert_eq!(respond("", None, attend.as_os_str()), outline(""));
        assert_eq!(respond("{not json", None, attend.as_os_str()), outline(""));
    }

    #[test]
    fn a_hung_attend_is_killed_and_the_outline_is_given() {
        let (top, root) = repo("hung");
        write_handoff(&root, SESSION, &format!("2026-11-26 abcdef12 wrap={ID}"));
        let bin = top.join("attend");
        std::fs::write(&bin, "#!/bin/sh\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let start = std::time::Instant::now();
        let out = respond(&payload(&root, None), None, bin.as_os_str());
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());
        assert_eq!(out, outline(SESSION));
    }
}
