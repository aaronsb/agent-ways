// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways handoff path`: print this session's wrap handoff path.
//!
//! The path is `ways_core::handoff`'s, and this verb is how everything that
//! is not Rust learns it: the wrap skill writes there, and the attend mod
//! reads there and hands the path to attend. It lives in `ways` because
//! every caller has `ways`: the wrap skill runs where attend is not
//! installed, and the ways engine is what every harness's hooks call.
//!
//! The session is `--member`, a member id as attend names a session, or
//! `--session`, a harness's own session id, else the one the tool shell names:
//! Claude Code's `CLAUDE_CODE_SESSION_ID`, then each harness descriptor's
//! variable, such as Codex's `CODEX_THREAD_ID`. Its member id is the
//! session id for Claude Code and derived from the harness and native id
//! for any other harness, as attend's registry derives it. The project is
//! the root of `--project`, else `CLAUDE_PROJECT_DIR`, else the working
//! directory.
//!
//! References:
//! - ADR-519 item 1: one handoff per session at
//!   `.agents/handoffs/<member-id>.md`.
//! - ADR-420 items 2 and 3: how a tool shell names its session, and the
//!   member id of each harness's session.

use harness_api::HarnessKind;
use std::path::{Path, PathBuf};

/// What `ways handoff path` was given.
pub struct PathArgs {
    pub session: Option<String>,
    pub member: Option<String>,
    pub harness: Option<HarnessKind>,
    pub project: Option<PathBuf>,
    pub ensure: bool,
}

/// Print the path, or say why there is none and exit 1.
pub fn run(args: PathArgs) -> anyhow::Result<()> {
    let var = |name: &str| std::env::var(name).ok();
    let cwd = std::env::current_dir().unwrap_or_default();
    match resolve(&args, &var, &cwd) {
        Ok(path) => {
            if args.ensure {
                if let Some(project) = ways_core::handoff::project_of_file(&path) {
                    ways_core::handoff::ensure_dir(&project).map_err(|e| anyhow::anyhow!("creating {}: {e}", ways_core::handoff::dir(&project).display()))?;
                }
            }
            println!("{}", path.display());
            Ok(())
        }
        Err(why) => {
            eprintln!("ways handoff path: {why}");
            std::process::exit(1)
        }
    }
}

/// The handoff path for `args`, reading the environment through `var` and
/// taking `cwd` as the working directory.
pub fn resolve(args: &PathArgs, var: &dyn Fn(&str) -> Option<String>, cwd: &Path) -> Result<PathBuf, String> {
    use ways_core::handoff;
    let given = |v: &Option<String>| v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    if let Some(member) = given(&args.member) {
        if !handoff::is_member_name(&member) {
            return Err(format!("{member:?} is no member id"));
        }
        let start = start_of(args, var, cwd);
        return handoff::session_path(&start, &member).ok_or_else(|| format!("{} is in no project for member {member}", start.display()));
    }
    let (harness, member) = match given(&args.session).as_deref() {
        Some(native) => {
            let harness = args.harness.unwrap_or_else(|| handoff::harness_of(native, var));
            let member = handoff::member_id(harness, native).ok_or_else(|| format!("{native:?} is no {harness} session id"))?;
            (harness, member)
        }
        None => handoff::shell_member(var).ok_or_else(|| {
            format!("no session: pass --session, or run it in a tool shell that names one ({})", shell_vars().join(", "))
        })?,
    };
    let start = start_of(args, var, cwd);
    handoff::session_path(&start, &member).ok_or_else(|| format!("{} is in no project for {harness} session {member}", start.display()))
}

/// The directory the session started in: `--project`, else
/// `CLAUDE_PROJECT_DIR`, else `cwd`.
fn start_of(args: &PathArgs, var: &dyn Fn(&str) -> Option<String>, cwd: &Path) -> PathBuf {
    match &args.project {
        Some(p) => absolute(p, cwd),
        None => var("CLAUDE_PROJECT_DIR").filter(|p| !p.is_empty()).map_or_else(|| cwd.to_path_buf(), PathBuf::from),
    }
}

/// The variables a tool shell names its session by.
fn shell_vars() -> Vec<&'static str> {
    std::iter::once(ways_core::handoff::CLAUDE_SESSION_VAR).chain(harness_api::DESCRIPTORS.iter().map(|d| d.session_var)).collect()
}

fn absolute(p: &Path, cwd: &Path) -> PathBuf {
    let p = if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
    std::fs::canonicalize(&p).unwrap_or(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TestDir;

    const SID: &str = "3f9a1c2e-0000-0000-0000-000000000000";
    const THREAD: &str = "019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f";

    fn args(session: Option<&str>, project: Option<&Path>) -> PathArgs {
        PathArgs { session: session.map(str::to_string), member: None, harness: None, project: project.map(Path::to_path_buf), ensure: false }
    }

    fn repo(t: &TestDir) -> PathBuf {
        let root = t.join("repo");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        root
    }

    #[test]
    fn a_claude_session_gets_its_session_id_as_the_name() {
        let t = TestDir::at(std::env::temp_dir().join(format!("ways-handoff-claude-{}", std::process::id()))).resolved();
        let root = repo(&t);
        let shell = |n: &str| (n == "CLAUDE_CODE_SESSION_ID").then(|| SID.to_string());
        let got = resolve(&args(None, Some(&root.join("sub"))), &shell, Path::new("/")).unwrap();
        assert_eq!(got, root.join(format!(".agents/handoffs/{SID}.md")));
        // --session wins over the shell, and the project comes from the cwd without --project.
        let got = resolve(&args(Some("aaaaaaaa-1111-1111-1111-111111111111"), None), &shell, &root.join("sub")).unwrap();
        assert_eq!(got, root.join(".agents/handoffs/aaaaaaaa-1111-1111-1111-111111111111.md"));
    }

    #[test]
    fn a_codex_session_gets_its_derived_member_id_as_the_name() {
        let t = TestDir::at(std::env::temp_dir().join(format!("ways-handoff-codex-{}", std::process::id()))).resolved();
        let root = repo(&t);
        let member = harness_api::MemberId::derive(HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
        let shell = |n: &str| (n == "CODEX_THREAD_ID").then(|| THREAD.to_string());
        let want = root.join(format!(".agents/handoffs/{member}.md"));
        assert_eq!(resolve(&args(None, Some(&root)), &shell, Path::new("/")).unwrap(), want);
        // A thread id passed by hand from that shell is read as Codex's.
        assert_eq!(resolve(&args(Some(THREAD), Some(&root)), &shell, Path::new("/")).unwrap(), want);
        // And --harness names it anywhere.
        let named = PathArgs { harness: Some(HarnessKind::Codex), ..args(Some(THREAD), Some(&root)) };
        assert_eq!(resolve(&named, &|_: &str| None, Path::new("/")).unwrap(), want);
        // A supervisor that holds the member id, as attend lists it, names the same file.
        let by_member = PathArgs { member: Some(member.clone()), ..args(None, Some(&root)) };
        assert_eq!(resolve(&by_member, &|_: &str| None, Path::new("/")).unwrap(), want);
        let bad = PathArgs { member: Some("../x".into()), ..args(None, Some(&root)) };
        assert!(resolve(&bad, &|_: &str| None, Path::new("/")).is_err());
    }

    #[test]
    fn no_session_is_an_error_that_names_the_variables() {
        let t = TestDir::at(std::env::temp_dir().join(format!("ways-handoff-none-{}", std::process::id()))).resolved();
        let root = repo(&t);
        let err = resolve(&args(None, Some(&root)), &|_: &str| None, Path::new("/")).unwrap_err();
        assert!(err.contains("CLAUDE_CODE_SESSION_ID") && err.contains("CODEX_THREAD_ID"), "{err}");
        assert!(resolve(&args(Some("../x"), Some(&root)), &|_: &str| None, Path::new("/")).is_err());
    }

    #[test]
    fn the_project_defaults_to_claude_project_dir() {
        let t = TestDir::at(std::env::temp_dir().join(format!("ways-handoff-env-{}", std::process::id()))).resolved();
        let root = repo(&t);
        let env = |n: &str| match n {
            "CLAUDE_PROJECT_DIR" => Some(root.join("sub").display().to_string()),
            _ => None,
        };
        assert_eq!(resolve(&args(Some(SID), None), &env, Path::new("/")).unwrap(), root.join(format!(".agents/handoffs/{SID}.md")));
    }
}
