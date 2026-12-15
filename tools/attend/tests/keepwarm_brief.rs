// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend keepwarm brief` through the CLI: the conditions the continuance
//! judge reads, measured in a temp repository. A stand-in `ways` serves the
//! transcript reading and the settings, and a PATH built for each test
//! holds `gh` absent, failing, hanging or answering, so no test touches the
//! network.

mod common;
use common::Fixture;

/// A build without the keepwarm sensor refuses the brief, as it refuses
/// the other verbs that are not `check`.
#[cfg(not(feature = "sensor-keepwarm"))]
#[test]
fn without_the_sensor_the_brief_refuses() {
    let f = Fixture::new("kw-brief-no-sensor");
    assert_eq!(f.attend(&["keepwarm", "brief"]).status.code(), Some(1));
}

#[cfg(feature = "sensor-keepwarm")]
mod measured {
    use super::*;
    use serde_json::Value;
    use std::path::{Path, PathBuf};
    use std::process::Output;
    use std::time::{Duration, Instant};
    use ways_agent_core::continuance::{Conditions, Measured, Relays};

    /// The key set of #1393's fixture, which the output must match exactly.
    const FIXTURE: &str = include_str!("../../ways-agent-core/tests/fixtures/conditions.json");

    const WRAP_ID: &str = "20261127T000000Z-abcdef12";

    fn now() -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
    }

    fn on_path(name: &str) -> PathBuf {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|d| d.join(name))
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("no {name} on PATH"))
    }

    fn script(path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A fixture whose project is a git repository, and a PATH of the
    /// tools the brief may run and nothing else: no `gh` unless a test
    /// writes one.
    struct Repo {
        f: Fixture,
        shims: PathBuf,
        path: std::ffi::OsString,
        /// The repository's root: the fixture's project, where a session
        /// in a subdirectory did not start.
        top: PathBuf,
    }

    impl Repo {
        fn new(tag: &str) -> Self {
            let f = Fixture::new(tag);
            let shims = f.home.join("shims");
            let tools = f.home.join("tools");
            std::fs::create_dir_all(&shims).unwrap();
            std::fs::create_dir_all(&tools).unwrap();
            for t in ["git", "sh", "cat", "sleep"] {
                std::os::unix::fs::symlink(on_path(t), tools.join(t)).unwrap();
            }
            let reading = f.home.join("brief-reading.json");
            let settings = f.home.join("brief-settings.json");
            std::fs::write(
                &reading,
                r#"{"tokens_used":250000,"tokens_total":1000000,"window_source":"model_table","model":"claude-opus-5-5","usage_tail":[]}"#,
            )
            .unwrap();
            std::fs::write(&settings, r#"{"view":"effective","keys":{"mods.attend.continuity.max_relays":{"value":4}}}"#).unwrap();
            script(
                &shims.join("ways"),
                &format!("if [ \"$1\" = settings ]; then exec cat '{}'; fi\nexec cat '{}'\n", settings.display(), reading.display()),
            );
            let path = std::env::join_paths([&shims, &tools]).unwrap();
            let top = PathBuf::from(&f.origin);
            let r = Repo { f, shims, path, top };
            r.git(&["init", "-q", "-b", "main"]);
            r
        }

        /// A fixture whose session started in `sub`, a directory under the
        /// repository's root: the session record names `<project>/<sub>`.
        fn in_subdir(tag: &str, sub: &str) -> Self {
            let mut r = Self::new(tag);
            r.f.origin = r.top.join(sub).to_string_lossy().into_owned();
            std::fs::create_dir_all(&r.f.origin).unwrap();
            r.f.set_session_id(&r.f.sid.clone());
            r
        }

        /// The session's project directory.
        fn origin(&self) -> &Path {
            Path::new(&self.f.origin)
        }

        /// `git args` at the repository's root.
        fn git(&self, args: &[&str]) -> String {
            self.git_in(&self.top, args)
        }

        /// `git args` in `dir`, such as a linked worktree.
        fn git_in(&self, dir: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new(on_path("git"))
                .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir)
                .env("HOME", &self.f.home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }

        /// Commit `file`, a path under the repository's root.
        fn commit(&self, file: &str, msg: &str) -> String {
            std::fs::write(self.top.join(file), msg).unwrap();
            self.git(&["add", file]);
            self.git(&["commit", "-q", "-m", msg]);
            self.git(&["rev-parse", "--short", "HEAD"])
        }

        /// The handoff, whose first line names `head`.
        fn handoff(&self, head: &str) -> PathBuf {
            self.handoff_in(self.origin(), head, "Continue work on the brief.")
        }

        /// The handoff of session `member` that started in `dir`, in the
        /// fixture's state folder, as `ways handoff path` names it.
        fn handoff_path(&self, dir: &Path, member: &str) -> PathBuf {
            let path = ways_core::handoff::path_in(&self.f.home.join("state/agent-ways/handoffs"), dir, member).unwrap();
            ways_core::handoff::ensure_dir(&path).unwrap();
            path
        }

        /// A session record whose cwd is `dir`, as Claude Code writes it for
        /// a session started there or moved there by EnterWorktree. For a
        /// `dir` under `/.claude/worktrees/` attend names the main checkout
        /// as the session's origin.
        fn session_in(&mut self, dir: &Path) {
            self.f.origin = dir.to_string_lossy().into_owned();
            self.f.set_session_id(&self.f.sid.clone());
        }

        /// A linked worktree at `<root>/.claude/worktrees/<name>`, on a new
        /// branch of that name.
        fn worktree(&self, name: &str) -> PathBuf {
            let dir = self.top.join(".claude").join("worktrees").join(name);
            self.git(&["worktree", "add", "-q", "-b", name, dir.to_str().unwrap()]);
            dir
        }

        /// The handoff of the session that started in `dir`, naming
        /// `head`, whose second line is `text`.
        fn handoff_in(&self, dir: &Path, head: &str, text: &str) -> PathBuf {
            let path = self.handoff_path(dir, &self.f.sid);
            std::fs::write(&path, format!("2026-11-27 {head} wrap={WRAP_ID}\n{text}\n")).unwrap();
            path
        }

        /// `keepwarm judged --json` for a compact, with `extra` flags; the
        /// compaction's instructions it prints.
        fn judged_instructions(&self, extra: &[&str]) -> String {
            let out = self
                .f
                .command()
                .env("PATH", &self.path)
                .env("GIT_CEILING_DIRECTORIES", &self.f.home)
                .args(["keepwarm", "judged", "--json", "--wrap", WRAP_ID, "--verdict", "compact", "--handoff", "sufficient", "--own", "compact", "--move", "compact"])
                .args(extra)
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
            let v: Value = serde_json::from_slice(&out.stdout).unwrap();
            v["instructions"].as_str().unwrap_or_else(|| panic!("no instructions: {v}")).to_string()
        }

        fn gh(&self, body: &str) {
            script(&self.shims.join("gh"), body);
        }

        fn brief_with(&self, args: &[&str], stdin: Option<&str>) -> (Output, Duration) {
            let mut cmd = self.f.command();
            // git looks for no repository above the fixture's home.
            cmd.env("PATH", &self.path).env("GIT_CEILING_DIRECTORIES", &self.f.home).args(["keepwarm", "brief"]).args(args);
            let started = Instant::now();
            let out = match stdin {
                None => cmd.output().unwrap(),
                Some(text) => {
                    use std::io::Write;
                    let mut child = cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
                    child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
                    child.wait_with_output().unwrap()
                }
            };
            (out, started.elapsed())
        }

        /// The brief's JSON, which must exit 0, parse as the judge's
        /// `Conditions` and hold exactly the fixture's keys.
        fn brief(&self, args: &[&str]) -> (Value, Conditions, Duration) {
            let (out, took) = self.brief_with(args, None);
            parsed(out, took)
        }
    }

    fn parsed(out: Output, took: Duration) -> (Value, Conditions, Duration) {
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8(out.stdout).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        let c: Conditions = serde_json::from_value(v.clone()).unwrap_or_else(|e| panic!("not Conditions: {e}: {text}"));
        let want: Value = serde_json::from_str(FIXTURE).unwrap();
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&v), keys(&want), "{text}");
        (v, c, took)
    }

    fn lines(v: &Value, key: &str) -> Vec<String> {
        v[key].as_array().unwrap_or_else(|| panic!("{key}: {v}")).iter().map(|l| l.as_str().unwrap().to_string()).collect()
    }

    /// Acceptance: in a repo whose handoff names an older head, the commits
    /// and merges since it are listed, and the older head is not.
    #[test]
    fn the_commits_since_the_handoffs_head_are_listed() {
        let r = Repo::new("kw-brief-commits");
        let wrapped = r.commit("a.txt", "before the wrap");
        r.handoff(&wrapped);
        r.commit("b.txt", "after the wrap");
        r.git(&["switch", "-q", "-c", "side"]);
        r.commit("c.txt", "on the side branch");
        r.git(&["switch", "-q", "main"]);
        r.git(&["merge", "-q", "--no-ff", "-m", "Merge branch side", "side"]);
        std::fs::write(r.origin().join("b.txt"), "changed").unwrap();

        let (v, _, _) = r.brief(&[]);
        let commits = lines(&v, "commits_since_wrap");
        assert_eq!(commits.len(), 3, "{commits:?}");
        assert!(commits[0].ends_with(" Merge branch side"), "{commits:?}");
        assert!(commits.iter().any(|c| c.ends_with(" after the wrap")), "{commits:?}");
        assert!(commits.iter().any(|c| c.ends_with(" on the side branch")), "{commits:?}");
        assert!(!commits.iter().any(|c| c.contains("before the wrap")), "{commits:?}");
        let merges = lines(&v, "merges_since_wrap");
        assert_eq!(merges.len(), 1, "{merges:?}");
        assert!(merges[0].ends_with(" Merge branch side"), "{merges:?}");
        let status = v["git_status"].as_str().unwrap();
        assert_eq!(status.lines().collect::<Vec<_>>(), [" M b.txt"], "the handoff is not in the project: {status:?}");

        // The handoff passed by path gives the same; a head the repo does
        // not hold, or a handoff that is not there, gives unknown.
        let other = r.f.home.join("elsewhere.md");
        std::fs::write(&other, format!("2026-11-27 {wrapped} wrap={WRAP_ID}\n")).unwrap();
        let (v, _, _) = r.brief(&["--handoff", other.to_str().unwrap()]);
        assert_eq!(lines(&v, "commits_since_wrap"), commits);
        std::fs::write(&other, format!("2026-11-27 deadbeef wrap={WRAP_ID}\n")).unwrap();
        let (v, _, _) = r.brief(&["--handoff", other.to_str().unwrap()]);
        assert_eq!((&v["commits_since_wrap"], &v["merges_since_wrap"]), (&"unknown".into(), &"unknown".into()));
        let (v, _, _) = r.brief(&["--handoff", r.f.home.join("missing.md").to_str().unwrap()]);
        assert_eq!(v["commits_since_wrap"], "unknown");
        // At the head itself nothing has landed since.
        r.handoff(&r.git(&["rev-parse", "--short", "HEAD"]));
        let (v, _, _) = r.brief(&[]);
        assert_eq!(v["commits_since_wrap"], serde_json::json!([]));
    }

    /// A session started in a subdirectory of the repository, a role
    /// directory that holds no `.agents/` of its own, counts what landed
    /// there since the wrap. A commit in a sibling directory, another
    /// session's, is left out. A merge counts when it brings a change into
    /// the directory, which path limiting alone would drop as the same as
    /// its side branch. A merge that brings only a sibling's change does
    /// not count, even where the directory changed on the main line before
    /// it. The status names only the directory's changes. The session's
    /// handoff shares its project's folder with the conductor's, at the
    /// root, and the brief reads its own.
    ///
    /// References:
    /// - ADR-418 §10 (amended 2026-12-10, #1453): git is measured in the
    ///   directory the session started in.
    #[test]
    fn a_subdirectory_session_counts_what_landed_in_its_directory() {
        let r = Repo::in_subdir("kw-brief-subdir", "engineering");
        std::fs::create_dir_all(r.top.join("comms")).unwrap();
        let wrapped = r.commit("engineering/a.txt", "before the wrap");
        r.handoff(&wrapped);
        r.commit("engineering/b.txt", "engineering after the wrap");
        r.commit("comms/c.txt", "comms after the wrap");
        r.git(&["switch", "-q", "-c", "side"]);
        r.commit("engineering/d.txt", "engineering on the side branch");
        r.git(&["switch", "-q", "main"]);
        r.commit("comms/e.txt", "comms on main");
        r.git(&["merge", "-q", "--no-ff", "-m", "Merge branch side", "side"]);
        r.git(&["switch", "-q", "-c", "comms-side"]);
        r.commit("comms/f.txt", "comms on its side branch");
        r.git(&["switch", "-q", "main"]);
        r.commit("engineering/g.txt", "engineering on main");
        r.git(&["merge", "-q", "--no-ff", "-m", "Merge branch comms-side", "comms-side"]);
        // The conductor's handoff, in the same project's folder, names the
        // current head.
        let conductor = r.handoff_path(&r.top, "conductor");
        std::fs::write(&conductor, format!("2026-11-27 {} wrap={WRAP_ID}\n", r.git(&["rev-parse", "--short", "HEAD"]))).unwrap();
        assert_eq!(conductor.parent(), r.handoff_path(r.origin(), &r.f.sid).parent(), "one folder for the project");
        assert!(!r.top.join("engineering/.agents").exists() && !r.top.join(".agents").exists());
        std::fs::write(r.top.join("engineering/b.txt"), "changed").unwrap();
        std::fs::write(r.top.join("comms/c.txt"), "changed").unwrap();

        let want = ["Merge branch side", "engineering after the wrap", "engineering on main", "engineering on the side branch"];
        let (v, _, _) = r.brief(&[]);
        assert_eq!(subjects(&v, "commits_since_wrap"), want);
        assert_eq!(subjects(&v, "merges_since_wrap"), ["Merge branch side"]);
        let status = v["git_status"].as_str().unwrap();
        assert!(status.contains(" M engineering/b.txt"), "{status:?}");
        assert!(!status.contains("comms"), "{status:?}");
        // The mod names the directory and the file, as it does when the
        // session record has moved elsewhere.
        let file = r.handoff_path(r.origin(), &r.f.sid);
        let (v, _, _) = r.brief(&["--dir", &r.f.origin, "--handoff", file.to_str().unwrap()]);
        assert_eq!(subjects(&v, "commits_since_wrap"), want);
    }

    /// The commits since the wrap, by subject, sorted.
    fn subjects(v: &Value, key: &str) -> Vec<String> {
        let mut s: Vec<String> = lines(v, key).iter().map(|l| l.split_once(' ').unwrap().1.to_string()).collect();
        s.sort();
        s
    }

    /// A `claude --worktree x` session starts in the worktree, and attend's
    /// session record names the main checkout as its origin. Both key the
    /// handoff by the main checkout, so `judged` and the brief read one
    /// file. The mod passes the worktree with `--dir`, and the brief counts
    /// the worktree branch's commits; without it, the main checkout's.
    ///
    /// References:
    /// - ADR-418 §10 (amended 2026-12-10): git is measured in the directory
    ///   the session started in.
    /// - ADR-519 item 1 (amended 2026-12-15): a managed worktree's handoff
    ///   is keyed by its main checkout, as attend keys it.
    #[test]
    fn a_worktree_session_s_git_is_measured_where_the_mod_says() {
        let mut r = Repo::new("kw-brief-worktree");
        let wrapped = r.commit("a.txt", "before the wrap");
        let wt = r.worktree("x");
        r.session_in(&wt);
        let file = r.handoff_in(&wt, &wrapped, "Continue the worktree's work.");
        assert_eq!(file, r.handoff_path(&r.top, &r.f.sid), "the worktree keys by its main checkout");
        std::fs::write(wt.join("w.txt"), "w").unwrap();
        r.git_in(&wt, &["add", "w.txt"]);
        r.git_in(&wt, &["commit", "-q", "-m", "worktree after the wrap"]);
        r.commit("m.txt", "main after the wrap");

        let (given, dir) = (file.to_str().unwrap(), wt.to_str().unwrap());
        let (v, _, _) = r.brief(&["--handoff", given, "--dir", dir]);
        assert_eq!(subjects(&v, "commits_since_wrap"), ["worktree after the wrap"]);
        assert!(r.judged_instructions(&["--handoff-file", given]).contains("Continue the worktree's work."));
        // The fallback, for a hand-run verb: the session record's origin,
        // the main checkout, with the same handoff.
        let (v, _, _) = r.brief(&[]);
        assert_eq!(subjects(&v, "commits_since_wrap"), ["main after the wrap"]);
        assert!(r.judged_instructions(&[]).contains("Continue the worktree's work."));
    }

    /// A role session started in `engineering/` that moved into a worktree:
    /// the session record follows it, so attend's origin is the main
    /// checkout's root. The mod keeps the directory the session started in
    /// and passes it with its handoff, and the brief counts only
    /// `engineering/`; without it, the whole checkout.
    #[test]
    fn a_subdirectory_session_that_moved_into_a_worktree_keeps_its_directory() {
        let mut r = Repo::in_subdir("kw-brief-moved", "engineering");
        std::fs::create_dir_all(r.top.join("comms")).unwrap();
        let wrapped = r.commit("engineering/a.txt", "before the wrap");
        let role = r.top.join("engineering");
        let file = r.handoff_in(&role, &wrapped, "Continue engineering's work.");
        r.commit("engineering/b.txt", "engineering after the wrap");
        r.commit("comms/c.txt", "comms after the wrap");
        let wt = r.worktree("w");
        r.session_in(&wt);

        let (given, dir) = (file.to_str().unwrap(), role.to_str().unwrap());
        let (v, _, _) = r.brief(&["--handoff", given, "--dir", dir]);
        assert_eq!(subjects(&v, "commits_since_wrap"), ["engineering after the wrap"]);
        assert!(r.judged_instructions(&["--handoff-file", given]).contains("Continue engineering's work."));
        let (v, _, _) = r.brief(&[]);
        assert_eq!(subjects(&v, "commits_since_wrap"), ["comms after the wrap", "engineering after the wrap"]);
        assert!(r.judged_instructions(&[]).contains("Continue engineering's work."), "one handoff for the session");
    }

    /// A git older than 2.31 refuses `--diff-merges`: in a subdirectory
    /// session the commits and merges since the wrap are then unknown, and
    /// the brief still answers.
    #[test]
    fn a_git_without_diff_merges_leaves_the_subdirectory_counts_unknown() {
        let r = Repo::in_subdir("kw-brief-oldgit", "engineering");
        let wrapped = r.commit("engineering/a.txt", "before the wrap");
        r.handoff(&wrapped);
        r.commit("engineering/b.txt", "engineering after the wrap");
        let tools = r.f.home.join("tools");
        std::fs::remove_file(tools.join("git")).unwrap();
        script(
            &tools.join("git"),
            &format!("for a in \"$@\"; do case \"$a\" in --diff-merges*) echo \"fatal: unrecognized argument: $a\" >&2; exit 128;; esac; done\nexec '{}' \"$@\"\n", on_path("git").display()),
        );
        let (v, _, _) = r.brief(&[]);
        assert_eq!((&v["commits_since_wrap"], &v["merges_since_wrap"]), (&"unknown".into(), &"unknown".into()));
        assert!(v["git_status"].is_string() && v["git_status"] != "unknown", "{v}");
    }

    /// The commits and the merges are each listed up to 50, newest first,
    /// and a last line counts the rest.
    #[test]
    fn the_commits_and_merges_listed_are_capped() {
        let r = Repo::new("kw-brief-cap");
        r.handoff(&r.commit("a.txt", "the wrapped head"));
        for n in 0..52 {
            r.git(&["commit", "-q", "--allow-empty", "-m", &format!("commit {n}")]);
        }
        // Merge commits, each with HEAD and its parent as parents.
        for n in 0..51 {
            let sha = r.git(&["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-p", "HEAD~1", "-m", &format!("merge {n}")]);
            r.git(&["update-ref", "refs/heads/main", &sha]);
        }
        let (v, _, _) = r.brief(&[]);
        let commits = lines(&v, "commits_since_wrap");
        assert_eq!(commits.len(), 51, "{commits:?}");
        assert!(commits[0].ends_with(" merge 50"), "{commits:?}");
        assert_eq!(commits[50], "… 53 more");
        let merges = lines(&v, "merges_since_wrap");
        assert_eq!(merges.len(), 51, "{merges:?}");
        assert!(merges[49].ends_with(" merge 1"), "{merges:?}");
        assert_eq!(merges[50], "… 1 more");
        // At exactly the cap there is no last line.
        r.handoff(&r.git(&["rev-parse", "--short", "HEAD~50"]));
        let (v, _, _) = r.brief(&[]);
        let merges = lines(&v, "merges_since_wrap");
        assert_eq!(merges.len(), 50, "{merges:?}");
        assert!(merges.iter().all(|m| !m.starts_with('…')), "{merges:?}");
    }

    /// A `ways settings` that hangs is killed at the brief's deadline: the
    /// relays are unknown, the verb is done within 5 s, and the stand-in
    /// does not outlive it.
    #[test]
    fn a_hanging_settings_read_is_killed_at_the_deadline() {
        let r = Repo::new("kw-brief-settings-hang");
        let pid = r.f.home.join("settings.pid");
        let reading = r.f.home.join("brief-reading.json");
        script(
            &r.shims.join("ways"),
            &format!("if [ \"$1\" = settings ]; then echo $$ > '{}'; exec sleep 30; fi\nexec cat '{}'\n", pid.display(), reading.display()),
        );
        // A ledger, so only the settings stand between the brief and the relays.
        let keepwarm = r.f.cache().join("keepwarm");
        std::fs::create_dir_all(&keepwarm).unwrap();
        std::fs::write(
            keepwarm.join(format!("{}.ledger.json", r.f.sid)),
            r#"{"misses":[],"last_ping":null,"stopped":null,"pinged_at":null,"updated_at":0,"policy":{"operator_at":1}}"#,
        )
        .unwrap();
        let (v, _, took) = r.brief(&[]);
        assert!(took < Duration::from_secs(5), "took {took:?}");
        assert_eq!(v["relays"], "unknown", "{v}");
        assert_eq!(v["fill_tokens"], 250_000);
        let pid: i32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap();
        // SAFETY: kill(2) with signal 0 sends nothing; it asks whether the
        // process exists.
        let alive = unsafe { libc::kill(pid, 0) } == 0;
        if alive {
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        assert!(!alive, "ways settings outlived the brief");
    }

    /// Acceptance: with `gh` absent, failing as it does offline, or
    /// hanging, `open_prs` is unknown and the verb exits 0 within 5 s.
    #[test]
    fn without_gh_open_prs_is_unknown_within_five_seconds() {
        let r = Repo::new("kw-brief-nogh");
        r.commit("a.txt", "first");
        for case in ["absent", "offline", "hanging"] {
            match case {
                "absent" => {}
                "offline" => r.gh("echo 'error connecting to api.github.com' >&2\nexit 1\n"),
                _ => r.gh("exec sleep 30\n"),
            }
            let (v, _, took) = r.brief(&[]);
            assert_eq!(v["open_prs"], "unknown", "{case}: {v}");
            assert!(took < Duration::from_secs(5), "{case}: took {took:?}");
            // The other probes still measured.
            assert!(v["git_status"].is_string() && v["git_status"] != "unknown", "{case}: {v}");
        }
    }

    /// `gh` answering: the branch's open PRs, each with its checks rolled
    /// up to one state.
    #[test]
    fn open_prs_come_from_gh_for_the_current_branch() {
        let r = Repo::new("kw-brief-gh");
        r.commit("a.txt", "first");
        r.git(&["switch", "-q", "-c", "card/1396"]);
        let args = r.f.home.join("gh-args");
        r.gh(&format!(
            "echo \"$@\" > '{}'\ncat <<'EOF'\n{}\nEOF\n",
            args.display(),
            r#"[{"number":7,"title":"one","statusCheckRollup":[{"__typename":"CheckRun","status":"COMPLETED","conclusion":"SUCCESS"},{"__typename":"CheckRun","status":"COMPLETED","conclusion":"FAILURE"}]},
{"number":8,"title":"two","statusCheckRollup":[{"__typename":"CheckRun","status":"IN_PROGRESS","conclusion":""},{"__typename":"StatusContext","state":"SUCCESS"}]},
{"number":9,"title":"three","statusCheckRollup":[{"__typename":"CheckRun","status":"COMPLETED","conclusion":"SKIPPED"},{"__typename":"StatusContext","state":"SUCCESS"}]},
{"number":10,"title":"four","statusCheckRollup":[]}]"#
        ));
        let (v, _, _) = r.brief(&[]);
        assert_eq!(
            v["open_prs"],
            serde_json::json!([
                {"number": 7, "title": "one", "checks": "fail"},
                {"number": 8, "title": "two", "checks": "pending"},
                {"number": 9, "title": "three", "checks": "pass"},
                {"number": 10, "title": "four", "checks": "none"},
            ])
        );
        let called = std::fs::read_to_string(&args).unwrap();
        assert!(called.contains("pr list --head card/1396 --state open"), "{called}");
    }

    /// The keepwarm reading, the ledger and the settings: the fill, the
    /// price of a ping, the minutes since the operator's prompt, the relays.
    #[test]
    fn the_keepwarm_measures_come_from_the_reading_and_the_ledger() {
        let r = Repo::new("kw-brief-keepwarm");
        let ledger = r.f.cache().join("keepwarm").join(format!("{}.ledger.json", r.f.sid));
        std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
        let at = now() - 42 * 60 - 10;
        std::fs::write(
            &ledger,
            format!(r#"{{"misses":[],"last_ping":null,"stopped":null,"pinged_at":null,"updated_at":0,"policy":{{"operator_at":{at},"relays":2}}}}"#),
        )
        .unwrap();
        let (v, c, _) = r.brief(&[]);
        assert_eq!(v["fill_tokens"], 250_000);
        assert_eq!(v["fill_pct"], 25.0);
        assert_eq!(v["price_per_ping_usd"], 0.05);
        assert_eq!(v["minutes_since_operator_prompt"], 42);
        assert_eq!(c.relays, Measured::Known(Relays { n: 2, max: 4 }));

        // The window the mod passes wins over the one ways resolved.
        let (out, took) = r.brief_with(&[], Some(r#"{"window": 400000}"#));
        let (v, _, _) = parsed(out, took);
        assert_eq!(v["fill_pct"], 62.5);
    }

    /// Without a ledger the policy's measures are unknown, and without a
    /// repository so are git's; the verb still exits 0.
    #[test]
    fn what_cannot_be_read_is_unknown() {
        let r = Repo::new("kw-brief-unknown");
        std::fs::remove_dir_all(r.origin().join(".git")).unwrap();
        let (v, _, _) = r.brief(&[]);
        for key in ["minutes_since_operator_prompt", "relays", "git_status", "commits_since_wrap", "merges_since_wrap", "open_prs"] {
            assert_eq!(v[key], "unknown", "{key}: {v}");
        }
        // The mod's own measures are unknown when it passes none.
        for key in ["tasks_open", "tasks_in_progress", "tasks_closed_since_wrap"] {
            assert_eq!(v[key], "unknown", "{key}: {v}");
        }
        // No Stop record is a last Stop with nothing in flight.
        for key in ["agents_in_flight", "shells_in_flight", "watchers_in_flight"] {
            assert_eq!(v[key], serde_json::json!([]), "{key}: {v}");
        }
        assert_eq!(v["fill_tokens"], 250_000);
    }

    /// What only the mod sees comes in on stdin and is merged: the agents
    /// and the task list. A key attend measures itself is not taken from
    /// stdin, and a value of the wrong shape is unknown.
    #[test]
    fn the_mods_measures_are_merged_from_stdin() {
        let r = Repo::new("kw-brief-stdin");
        r.commit("a.txt", "first");
        let stdin = r#"{"agents_in_flight":["card-1395 (running)"],"tasks_open":["[gh#1396] the brief"],"tasks_in_progress":[],
            "tasks_closed_since_wrap":"unknown","git_status":"from the mod","fill_tokens":1,"threads_awaiting_reply":9,"shells_in_flight":7}"#;
        let (out, took) = r.brief_with(&[], Some(stdin));
        let (v, _, _) = parsed(out, took);
        assert_eq!(v["agents_in_flight"], serde_json::json!(["card-1395 (running)"]));
        assert_eq!(v["tasks_open"], serde_json::json!(["[gh#1396] the brief"]));
        assert_eq!(v["tasks_in_progress"], serde_json::json!([]));
        assert_eq!(v["tasks_closed_since_wrap"], "unknown");
        // A list of another shape is not the mod's: the Stop record, empty here, stands.
        assert_eq!(v["shells_in_flight"], serde_json::json!([]));
        assert_ne!(v["git_status"], "from the mod");
        assert_eq!(v["fill_tokens"], 250_000);
        assert_eq!(v["threads_awaiting_reply"], 0);
        // Input that is not JSON leaves the mod's measures unknown, and the
        // work in flight to the Stop record, empty here.
        let (out, took) = r.brief_with(&[], Some("not json"));
        let (v, _, _) = parsed(out, took);
        assert_eq!(v["tasks_open"], "unknown");
        assert_eq!(v["agents_in_flight"], serde_json::json!([]));
    }

    /// The work in flight the last Stop recorded: its shells and watchers,
    /// and its agents by kind. A list the mod gives of shells or watchers
    /// wins over the record. A list the mod gives of agents comes from
    /// `$.agent.list()`, which covers subagents and teammates, so the record
    /// adds only its workflows and cloud sessions to it.
    ///
    /// References:
    /// - ADR-418 item 5: agents, shells and watchers in flight are pending.
    #[test]
    fn the_stop_record_fills_the_work_in_flight() {
        let r = Repo::new("kw-brief-background");
        r.commit("a.txt", "first");
        let payload = r#"{"hook_event_name":"Stop","stop_hook_active":false,"background_tasks":[
            {"id":"b1","type":"shell","status":"running","command":"cargo test --all"},
            {"id":"m1","type":"monitor","status":"running","description":"watch CI on #1403"},
            {"id":"t1","type":"MCP task","status":"running","description":"index the docs"},
            {"id":"a1","type":"subagent","status":"running","description":"review the diff"},
            {"id":"w1","type":"workflow","status":"running","name":"wave3"},
            {"id":"d1","type":"dream","status":"running","description":"consolidate"}]}"#;
        r.f.drain_hook_with(payload);
        let (v, _, _) = r.brief(&[]);
        assert_eq!(v["shells_in_flight"], serde_json::json!(["cargo test --all"]));
        assert_eq!(v["watchers_in_flight"], serde_json::json!(["watch CI on #1403", "index the docs"]));
        assert_eq!(v["agents_in_flight"], serde_json::json!(["subagent: review the diff", "workflow: wave3"]));

        let stdin = r#"{"agents_in_flight":["card-1395 (running)"],"shells_in_flight":[],"watchers_in_flight":["watch the deploy"]}"#;
        let (out, took) = r.brief_with(&[], Some(stdin));
        let (v, _, _) = parsed(out, took);
        assert_eq!(v["shells_in_flight"], serde_json::json!([]), "the mod's list wins, empty included");
        assert_eq!(v["watchers_in_flight"], serde_json::json!(["watch the deploy"]));
        assert_eq!(v["agents_in_flight"], serde_json::json!(["card-1395 (running)", "workflow: wave3"]));

        // A Stop that lists nothing leaves nothing in flight.
        r.f.drain_hook_with(r#"{"hook_event_name":"Stop","stop_hook_active":false,"background_tasks":[]}"#);
        let (v, _, _) = r.brief(&[]);
        for key in ["agents_in_flight", "shells_in_flight", "watchers_in_flight"] {
            assert_eq!(v[key], serde_json::json!([]), "{key}: {v}");
        }
    }

    /// The operator's last prompt as the mod saw it wins over the ledger's,
    /// which hears of a prompt only while the autocompact gate reads off.
    #[test]
    fn the_mods_prompt_time_wins_over_the_ledgers() {
        let r = Repo::new("kw-brief-operator");
        let ledger = r.f.cache().join("keepwarm").join(format!("{}.ledger.json", r.f.sid));
        std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
        let at = now() - 90 * 60 - 10;
        std::fs::write(
            &ledger,
            format!(r#"{{"misses":[],"last_ping":null,"stopped":null,"pinged_at":null,"updated_at":0,"policy":{{"operator_at":{at}}}}}"#),
        )
        .unwrap();
        let (v, _, _) = r.brief(&[]);
        assert_eq!(v["minutes_since_operator_prompt"], 90);
        let (out, took) = r.brief_with(&[], Some(&format!(r#"{{"operator_prompt_at": {}}}"#, now() - 3 * 60 - 10)));
        let (v, _, _) = parsed(out, took);
        assert_eq!(v["minutes_since_operator_prompt"], 3);
    }

    /// The compaction's measures come from the mod alone: whether the
    /// operator is in the turn, whether the session compacted, the turns
    /// since the last compaction, the minutes from when it saw that
    /// compaction, and the focus the agent gave. Without them each is
    /// unknown.
    ///
    /// References:
    /// - ADR-418 §13 (amended 2026-12-03): the judge reads the focus, the
    ///   turns and minutes since the last compaction, and whether the
    ///   operator is in the turn.
    #[test]
    fn the_mods_turn_compaction_and_focus_are_merged() {
        let r = Repo::new("kw-brief-compaction");
        let stdin = format!(
            r#"{{"operator_in_turn":true,"compacted_this_session":true,"turns_since_compaction":14,"compacted_at":{},"focus":"keep the parser plan; drop the log reading"}}"#,
            now() - 25 * 60 - 10
        );
        let (out, took) = r.brief_with(&[], Some(&stdin));
        let (v, c, _) = parsed(out, took);
        assert_eq!(v["operator_in_turn"], true);
        assert_eq!(v["compacted_this_session"], true);
        assert_eq!(c.compacted_this_session, Measured::Known(true));
        assert_eq!(v["turns_since_compaction"], 14);
        assert_eq!(v["minutes_since_compaction"], 25);
        assert_eq!(v["focus"], "keep the parser plan; drop the log reading");
        assert_eq!(c.focus, Measured::Known("keep the parser plan; drop the log reading".to_string()));
        let (v, _, _) = r.brief(&[]);
        for key in ["operator_in_turn", "compacted_this_session", "turns_since_compaction", "minutes_since_compaction", "focus"] {
            assert_eq!(v[key], "unknown", "{key}: {v}");
        }
    }

    /// The two counts come from one read of `attend message awaiting`: a
    /// question to the operator counts there, and not as a peer thread.
    #[test]
    fn an_operator_question_is_not_a_peer_thread() {
        let r = Repo::new("kw-brief-awaiting");
        let (v, _, _) = r.brief(&[]);
        assert_eq!((&v["threads_awaiting_reply"], &v["operator_questions"]), (&0.into(), &0.into()));
        r.f.ok(&["message", "send", "--to", "fixture-human", "--", "which way do we lean?"]);
        let awaiting: Value = serde_json::from_str(&r.f.ok(&["message", "awaiting", "--json"])).unwrap();
        assert_eq!((&awaiting["count"], &awaiting["operator"]), (&1.into(), &1.into()), "{awaiting}");
        let (v, _, _) = r.brief(&[]);
        assert_eq!((&v["threads_awaiting_reply"], &v["operator_questions"]), (&0.into(), &1.into()), "{v}");
    }
}
