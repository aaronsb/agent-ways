// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways handoff path` and `ways handoff list`: a session's wrap handoff,
//! and every handoff of a project.
//!
//! The path is `ways_core::handoff`'s, and these verbs are how everything
//! that is not Rust learns it: the wrap skill writes there, the start skill
//! offers the newest handoff in the project, and the attend mod reads there
//! and hands the path to attend. They live in `ways` because every caller
//! has `ways`: the wrap skill runs where attend is not installed, and the
//! ways engine is what every harness's hooks call.
//!
//! `path` names one session: `--member`, a member id as attend names a
//! session, or `--session`, a harness's own session id, else the calling
//! session ([`own_member`]): the harness whose process is nearest above this
//! one owns the call, and its variable names the session, such as Codex's
//! `CODEX_THREAD_ID` or Claude Code's `CLAUDE_CODE_SESSION_ID`. A variable
//! inherited from an outer session of another harness names nothing. Its
//! member id is the session id for Claude
//! Code and derived from the harness and native id for any other harness,
//! as attend's registry derives it.
//!
//! Both verbs key the project by the directory the session started in:
//! `--project`, else `CLAUDE_PROJECT_DIR`, which Claude Code sets for hooks
//! but not in a Bash tool shell, else, for a Claude Code session, the first
//! `cwd` its transcript records, else the working directory. A later `cd`
//! or EnterWorktree moves the working directory but not the transcript's
//! first `cwd`.
//!
//! `list` lists the project's folder newest first, with each session's
//! harness where attend's member record, or the ways runtime folder's
//! marker, names it. A handoff any harness wrote is listed, so a session of
//! one harness can pick up where a session of another left off.
//!
//! References:
//! - ADR-519 item 1 (amended 2026-12-15): one handoff per session in the
//!   state folder, keyed by attend's project key and the member id, so any
//!   harness can pick up another's handoff.
//! - ADR-420 items 2 and 3: how a tool shell names its session, and the
//!   member id of each harness's session.

use harness_api::HarnessKind;
use std::path::{Path, PathBuf};
use ways_core::handoff;

/// What `ways handoff path` was given.
pub struct PathArgs {
    pub session: Option<String>,
    pub member: Option<String>,
    pub harness: Option<HarnessKind>,
    pub project: Option<PathBuf>,
    pub ensure: bool,
}

/// What `ways handoff list` was given.
pub struct ListArgs {
    pub project: Option<PathBuf>,
    pub json: bool,
}

/// Where a verb reads the world: the harness that owns the calling process,
/// with the session a record or attend's registry binds it to
/// ([`crate::session::owner`]), the environment, the working directory, the
/// first `cwd` of a Claude Code session's transcript, and the handoffs root.
/// Tests give their own.
pub struct World<'a> {
    pub owner: Option<(HarnessKind, Option<String>)>,
    pub var: &'a dyn Fn(&str) -> Option<String>,
    pub cwd: PathBuf,
    pub transcript_cwd: &'a dyn Fn(&str) -> Option<PathBuf>,
    pub under: PathBuf,
}

/// The first `cwd` the transcript of Claude Code session `session` records,
/// found by session id as `ways context` finds it.
fn transcript_cwd(session: &str) -> Option<PathBuf> {
    let transcript = claude_sessions::find_transcript_in(&crate::cmd::context::projects_root(), None, session)?;
    claude_sessions::first_cwd(&transcript).filter(|c| !c.is_empty()).map(PathBuf::from)
}

fn live<T>(f: impl FnOnce(&World<'_>) -> T) -> T {
    let var = |name: &str| std::env::var(name).ok();
    f(&World { owner: crate::session::owner(), var: &var, cwd: std::env::current_dir().unwrap_or_default(), transcript_cwd: &transcript_cwd, under: handoff::root() })
}

/// Print the path, or say why there is none and exit 1.
pub fn run_path(args: PathArgs) -> anyhow::Result<()> {
    match live(|w| resolve(&args, w)) {
        Ok(path) => {
            if args.ensure {
                handoff::ensure_dir(&path).map_err(|e| anyhow::anyhow!("creating the folder of {}: {e}", path.display()))?;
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

/// The harness and member id of the calling session. The harness that owns
/// the process decides: its own variable names the session, else the record
/// that binds the process does, and with neither there is no session, whatever
/// another harness's variable says. Where no harness is known to own the
/// process, the shell's variables answer ([`handoff::shell_member`]).
///
/// References:
/// - ADR-420 item 2, Discover: the nearest harness process owns the caller,
///   and conflicting evidence selects no session.
fn own_member(world: &World<'_>) -> Result<(HarnessKind, String), String> {
    let Some((harness, bound)) = &world.owner else {
        return handoff::shell_member(world.var)
            .ok_or_else(|| format!("no session: pass --session, or run it in a tool shell that names one ({})", shell_vars().join(", ")));
    };
    let d = harness.registered();
    let named = (world.var)(d.session_var).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    named.or_else(|| bound.clone()).and_then(|id| handoff::member_id(*harness, &id)).map(|m| (*harness, m)).ok_or_else(|| {
        format!("no session: this shell runs under {}, and {} names no session of it; pass --session <id> --harness {harness}", d.name, d.session_var)
    })
}

/// The handoff path for `args` in `world`.
pub fn resolve(args: &PathArgs, world: &World<'_>) -> Result<PathBuf, String> {
    let given = |v: &Option<String>| v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let (harness, member) = if let Some(member) = given(&args.member) {
        if !handoff::is_member_name(&member) {
            return Err(format!("{member:?} is no member id"));
        }
        (args.harness, member)
    } else if let Some(native) = given(&args.session) {
        let harness = args.harness.unwrap_or_else(|| handoff::harness_of(&native, world.var));
        let member = handoff::member_id(harness, &native).ok_or_else(|| format!("{native:?} is no {harness} session id"))?;
        (Some(harness), member)
    } else {
        let (harness, member) = own_member(world)?;
        (Some(harness), member)
    };
    let start = start_of(args.project.as_deref(), harness.map(|h| (h, member.as_str())), world);
    handoff::path_in(&world.under, &start, &member).ok_or_else(|| format!("{} names no project for session {member}", start.display()))
}

/// The directory the session started in: `project`, else
/// `CLAUDE_PROJECT_DIR`, else, for a Claude Code session, the first `cwd`
/// of its transcript, else the working directory.
fn start_of(project: Option<&Path>, session: Option<(HarnessKind, &str)>, world: &World<'_>) -> PathBuf {
    if let Some(p) = project {
        return absolute(p, &world.cwd);
    }
    if let Some(dir) = (world.var)("CLAUDE_PROJECT_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(dir);
    }
    let claude = session.filter(|(h, _)| *h == HarnessKind::ClaudeCode).map(|(_, id)| id);
    claude.and_then(|id| (world.transcript_cwd)(id)).filter(|p| p.is_absolute()).unwrap_or_else(|| world.cwd.clone())
}

/// The variables a tool shell names its session by, innermost harness first.
fn shell_vars() -> Vec<&'static str> {
    harness_api::DESCRIPTORS.iter().map(|d| d.session_var).chain(std::iter::once(handoff::CLAUDE_SESSION_VAR)).collect()
}

/// `p` made absolute against `cwd` and canonical, without the verbatim
/// prefix `canonicalize` adds on Windows: a harness reports a session's
/// directory as `C:\...`, never `\\?\C:\...`, and the project key hashes
/// the path as written, so `--project` keys the folder the session's own
/// directory does.
fn absolute(p: &Path, cwd: &Path) -> PathBuf {
    let p = if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
    std::fs::canonicalize(&p).map_or(p, |c| ways_core::util::strip_verbatim(&c))
}

/// One listed handoff, as `--json` prints it.
#[derive(serde::Serialize, Debug, PartialEq)]
pub struct Listed {
    pub member: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessKind>,
    pub wrap_id: Option<String>,
    /// When the file last changed, in Unix seconds.
    pub modified: u64,
    pub path: PathBuf,
    /// The handoff is this tool shell's own session's.
    pub current: bool,
}

/// A project's handoffs, as `--json` prints them.
#[derive(serde::Serialize, Debug, PartialEq)]
pub struct Listing {
    /// The project root the key is made from.
    pub project: PathBuf,
    pub key: String,
    pub dir: PathBuf,
    pub handoffs: Vec<Listed>,
}

/// The harness of member `member`: attend's member record, else the ways
/// runtime folder's marker.
fn harness_of_member(member: &str) -> Option<HarnessKind> {
    attend_presence::registry::Registry::user().read(member).map(|r| r.harness).or_else(|| crate::session::recorded_harness(member))
}

/// The project's handoffs for `args` in `world`, naming each session's
/// harness through `harness`.
pub fn listing(args: &ListArgs, world: &World<'_>, harness: &dyn Fn(&str) -> Option<HarnessKind>) -> Result<Listing, String> {
    let mine = own_member(world).ok();
    let start = start_of(args.project.as_deref(), mine.as_ref().map(|(h, m)| (*h, m.as_str())), world);
    let project = handoff::project_root(&start).ok_or_else(|| format!("{} names no project", start.display()))?;
    let key = handoff::project_key(&start).ok_or_else(|| format!("{} names no project", start.display()))?;
    let dir = world.under.join(&key);
    let handoffs = handoff::list_in(&dir)
        .into_iter()
        .map(|e| Listed {
            harness: harness(&e.member),
            current: mine.as_ref().is_some_and(|(_, m)| *m == e.member),
            modified: e.modified.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            member: e.member,
            wrap_id: e.wrap_id,
            path: e.path,
        })
        .collect();
    Ok(Listing { project, key, dir, handoffs })
}

/// The listing as text: a line naming the project, then one line per
/// handoff, newest first.
pub fn render(l: &Listing, now: u64) -> String {
    if l.handoffs.is_empty() {
        return format!("No handoffs for {} ({}).\n", l.project.display(), l.dir.display());
    }
    let mut out = format!("Handoffs for {}, newest first:\n", l.project.display());
    for h in &l.handoffs {
        let age = agent_fmt::when::ago(now.saturating_sub(h.modified));
        let harness = h.harness.map_or("harness unknown", HarnessKind::as_str);
        let wrap = h.wrap_id.as_deref().map_or_else(|| "no wrap id".to_string(), |w| format!("wrap={w}"));
        let current = if h.current { "  (this session)" } else { "" };
        out.push_str(&format!("{}  {age}  {}  {harness}  {wrap}  {}{current}\n", agent_fmt::when::utc_iso(h.modified), h.member, h.path.display()));
    }
    out
}

/// Print the project's handoffs, or say why there is no project and exit 1.
pub fn run_list(args: ListArgs) -> anyhow::Result<()> {
    match live(|w| listing(&args, w, &harness_of_member)) {
        Ok(l) if args.json => {
            println!("{}", serde_json::to_string_pretty(&l)?);
            Ok(())
        }
        Ok(l) => {
            print!("{}", render(&l, agent_fmt::when::now_secs()));
            Ok(())
        }
        Err(why) => {
            eprintln!("ways handoff list: {why}");
            std::process::exit(1)
        }
    }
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

    /// A repository with a subdirectory, under a fresh temp dir.
    fn repo(tag: &str) -> (TestDir, PathBuf) {
        let t = TestDir::at(std::env::temp_dir().join(format!("ways-handoff-{tag}-{}", std::process::id()))).resolved();
        // The verb keys a project by its path as a harness reports it, without
        // the `\\?\` prefix canonicalizing adds on Windows; expect the same.
        let root = ways_core::util::strip_verbatim(&t.join("repo"));
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("sub")).unwrap();
        (t, root)
    }

    fn no_transcript(_: &str) -> Option<PathBuf> {
        None
    }

    fn world<'a>(t: &TestDir, var: &'a dyn Fn(&str) -> Option<String>, cwd: &Path, transcript: &'a dyn Fn(&str) -> Option<PathBuf>) -> World<'a> {
        World { owner: None, var, cwd: cwd.to_path_buf(), transcript_cwd: transcript, under: t.join("state/handoffs") }
    }

    /// The handoff `member` of the project at `root` under `t`'s state.
    fn expected(t: &TestDir, root: &Path, member: &str) -> PathBuf {
        t.join("state/handoffs").join(attend_presence::key::attend_key(&root.to_string_lossy())).join(format!("{member}.md"))
    }

    #[test]
    fn a_claude_session_gets_its_session_id_as_the_name() {
        let (t, root) = repo("claude");
        let shell = |n: &str| (n == "CLAUDE_CODE_SESSION_ID").then(|| SID.to_string());
        let got = resolve(&args(None, Some(&root.join("sub"))), &world(&t, &shell, Path::new("/"), &no_transcript)).unwrap();
        assert_eq!(got, expected(&t, &root, SID));
        // --session wins over the shell, and the project comes from the cwd without --project.
        let other = "aaaaaaaa-1111-1111-1111-111111111111";
        let got = resolve(&args(Some(other), None), &world(&t, &shell, &root.join("sub"), &no_transcript)).unwrap();
        assert_eq!(got, expected(&t, &root, other));
        assert!(!root.join(".agents").exists(), "nothing is planted in the project");
    }

    #[test]
    fn a_codex_session_gets_its_derived_member_id_as_the_name() {
        let (t, root) = repo("codex");
        let member = harness_api::MemberId::derive(HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
        let shell = |n: &str| (n == "CODEX_THREAD_ID").then(|| THREAD.to_string());
        let want = expected(&t, &root, &member);
        assert_eq!(resolve(&args(None, Some(&root)), &world(&t, &shell, Path::new("/"), &no_transcript)).unwrap(), want);
        // A thread id passed by hand from that shell is read as Codex's.
        assert_eq!(resolve(&args(Some(THREAD), Some(&root)), &world(&t, &shell, Path::new("/"), &no_transcript)).unwrap(), want);
        // And --harness names it anywhere.
        let none = |_: &str| None;
        let named = PathArgs { harness: Some(HarnessKind::Codex), ..args(Some(THREAD), Some(&root)) };
        assert_eq!(resolve(&named, &world(&t, &none, Path::new("/"), &no_transcript)).unwrap(), want);
        // A supervisor that holds the member id, as attend lists it, names the same file.
        let by_member = PathArgs { member: Some(member.clone()), ..args(None, Some(&root)) };
        assert_eq!(resolve(&by_member, &world(&t, &none, Path::new("/"), &no_transcript)).unwrap(), want);
        let bad = PathArgs { member: Some("../x".into()), ..args(None, Some(&root)) };
        assert!(resolve(&bad, &world(&t, &none, Path::new("/"), &no_transcript)).is_err());
    }

    /// Codex started from a Claude Code shell inherits
    /// `CLAUDE_CODE_SESSION_ID`: the innermost harness's variable names the
    /// session.
    #[test]
    fn the_innermost_harness_names_the_session() {
        let (t, root) = repo("inner");
        let member = harness_api::MemberId::derive(HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
        let both = |n: &str| match n {
            "CLAUDE_CODE_SESSION_ID" => Some(SID.to_string()),
            "CODEX_THREAD_ID" => Some(THREAD.to_string()),
            _ => None,
        };
        assert_eq!(resolve(&args(None, Some(&root)), &world(&t, &both, Path::new("/"), &no_transcript)).unwrap(), expected(&t, &root, &member));
    }

    /// With both variables set, the harness that owns the process names the
    /// session, by its own variable, else by the record that binds it. With
    /// neither, there is no session, and never the other harness's.
    #[test]
    fn the_owning_harness_names_the_session_whatever_the_shell_inherited() {
        let (t, root) = repo("owner");
        let codex = harness_api::MemberId::derive(HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
        let shell = |claude: bool, thread: bool| {
            move |n: &str| match n {
                "CLAUDE_CODE_SESSION_ID" if claude => Some(SID.to_string()),
                "CODEX_THREAD_ID" if thread => Some(THREAD.to_string()),
                _ => None,
            }
        };
        let named = |owner: HarnessKind, bound: Option<&str>, var: &dyn Fn(&str) -> Option<String>| {
            let w = World { owner: Some((owner, bound.map(str::to_string))), ..world(&t, var, Path::new("/"), &no_transcript) };
            resolve(&args(None, Some(&root)), &w)
        };
        assert_eq!(named(HarnessKind::ClaudeCode, None, &shell(true, true)), Ok(expected(&t, &root, SID)));
        assert_eq!(named(HarnessKind::Codex, None, &shell(true, true)), Ok(expected(&t, &root, &codex)));
        assert_eq!(named(HarnessKind::ClaudeCode, Some(SID), &shell(false, true)), Ok(expected(&t, &root, SID)), "the record names it");
        for (owner, var) in [(HarnessKind::ClaudeCode, shell(false, true)), (HarnessKind::Codex, shell(true, false))] {
            let err = named(owner, None, &var).unwrap_err();
            assert!(err.contains("--session") && err.contains(&format!("--harness {owner}")), "{err}");
        }
    }

    #[test]
    fn no_session_is_an_error_that_names_the_variables() {
        let (t, root) = repo("none");
        let none = |_: &str| None;
        let err = resolve(&args(None, Some(&root)), &world(&t, &none, Path::new("/"), &no_transcript)).unwrap_err();
        assert!(err.contains("CLAUDE_CODE_SESSION_ID") && err.contains("CODEX_THREAD_ID"), "{err}");
        assert!(resolve(&args(Some("../x"), Some(&root)), &world(&t, &none, Path::new("/"), &no_transcript)).is_err());
    }

    /// Without --project, the start directory is CLAUDE_PROJECT_DIR, else a
    /// Claude Code session's transcript's first cwd, else the working
    /// directory. A Bash tool shell has no CLAUDE_PROJECT_DIR, and its
    /// working directory may have moved: the transcript names where the
    /// session started.
    #[test]
    fn the_start_directory_is_the_project_dir_then_the_transcript_then_the_cwd() {
        let (t, root) = repo("start");
        let other = t.join("other");
        std::fs::create_dir_all(other.join(".git")).unwrap();
        let env = |n: &str| match n {
            "CLAUDE_PROJECT_DIR" => Some(root.join("sub").display().to_string()),
            _ => None,
        };
        let started = |sid: &str| (sid == SID).then(|| root.join("sub"));
        assert_eq!(resolve(&args(Some(SID), None), &world(&t, &env, &other, &started)).unwrap(), expected(&t, &root, SID));
        // In a Bash tool shell: no CLAUDE_PROJECT_DIR, a cwd moved to another
        // project, and the transcript's first cwd decides.
        let shell = |n: &str| (n == "CLAUDE_CODE_SESSION_ID").then(|| SID.to_string());
        assert_eq!(resolve(&args(None, None), &world(&t, &shell, &other, &started)).unwrap(), expected(&t, &root, SID));
        // No transcript: the working directory, the last resort.
        assert_eq!(resolve(&args(None, None), &world(&t, &shell, &other, &no_transcript)).unwrap(), expected(&t, &other, SID));
        // A Codex session has no Claude transcript to read.
        let codex = |n: &str| (n == "CODEX_THREAD_ID").then(|| THREAD.to_string());
        let asked = std::cell::Cell::new(false);
        let watch = |_: &str| {
            asked.set(true);
            Some(root.clone())
        };
        let got = resolve(&args(None, None), &world(&t, &codex, &other, &watch)).unwrap();
        assert!(got.starts_with(t.join("state/handoffs").join(attend_presence::key::attend_key(&other.to_string_lossy()))), "{}", got.display());
        assert!(!asked.get());
    }

    /// The listing names the project, its key and folder, and each handoff
    /// newest first, with the harness where one is known and this shell's
    /// own handoff marked.
    #[test]
    fn the_listing_gives_every_handoff_of_the_project_newest_first() {
        let (t, root) = repo("list");
        let codex = harness_api::MemberId::derive(HarnessKind::Codex, &harness_api::NativeId::new(THREAD).unwrap()).to_string();
        let mine = expected(&t, &root, SID);
        let theirs = expected(&t, &root, &codex);
        ways_core::handoff::ensure_dir(&mine).unwrap();
        std::fs::write(&mine, "2026-12-14 abcdef12 wrap=20261214T1200Z-3f9a1c2e\n").unwrap();
        std::fs::File::options().write(true).open(&mine).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(7200)).unwrap();
        std::fs::write(&theirs, "2026-12-15 abcdef12 wrap=20261215T1200Z-019b1f7e\n").unwrap();
        let shell = |n: &str| (n == "CLAUDE_CODE_SESSION_ID").then(|| SID.to_string());
        let harness = |m: &str| (m == codex).then_some(HarnessKind::Codex);
        let l = listing(&ListArgs { project: Some(root.join("sub")), json: true }, &world(&t, &shell, Path::new("/"), &no_transcript), &harness).unwrap();
        assert_eq!((l.project.as_path(), l.dir.as_path()), (root.as_path(), mine.parent().unwrap()));
        let got: Vec<(&str, Option<HarnessKind>, Option<&str>, bool)> =
            l.handoffs.iter().map(|h| (h.member.as_str(), h.harness, h.wrap_id.as_deref(), h.current)).collect();
        assert_eq!(got, [(codex.as_str(), Some(HarnessKind::Codex), Some("20261215T1200Z-019b1f7e"), false), (SID, None, Some("20261214T1200Z-3f9a1c2e"), true)]);
        let v = serde_json::to_value(&l).unwrap();
        assert_eq!(v["handoffs"][0]["harness"], "codex");
        assert!(v["handoffs"][1].get("harness").is_none(), "an unknown harness is left out: {v}");
        let text = render(&l, l.handoffs[0].modified + 60);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], format!("Handoffs for {}, newest first:", root.display()));
        assert!(lines[1].contains(&format!("1m ago  {codex}  codex  wrap=20261215T1200Z-019b1f7e  {}", theirs.display())), "{text}");
        assert!(lines[2].contains("harness unknown") && lines[2].ends_with("(this session)"), "{text}");
        // A project with none says so.
        let empty = ways_core::util::strip_verbatim(&t.join("empty"));
        std::fs::create_dir_all(empty.join(".git")).unwrap();
        let l = listing(&ListArgs { project: Some(empty.clone()), json: false }, &world(&t, &shell, Path::new("/"), &no_transcript), &harness).unwrap();
        assert!(l.handoffs.is_empty());
        assert!(render(&l, 0).starts_with(&format!("No handoffs for {}", empty.display())));
    }
}
