// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend peer resolve <target>` through the CLI: a session id, an agent
//! name (full or a bare nickname, as `attend message send --to` takes it),
//! or a path, which resolves to its repository root. Every result names
//! the operator's member id.

mod common;
use common::Fixture;
use std::path::Path;
use std::process::Output;

/// `attend peer resolve <args>` run from `dir`.
fn resolve_in(f: &Fixture, dir: &Path, args: &[&str]) -> Output {
    f.command().current_dir(dir).args(["peer", "resolve"]).args(args).output().expect("run attend")
}

/// `attend peer resolve <target> --json` from the fixture's project, its
/// exit code and its JSON.
#[cfg_attr(not(feature = "sensor-peers"), allow(dead_code))]
fn resolve_json(f: &Fixture, target: &str) -> (Option<i32>, serde_json::Value) {
    json_of(resolve_in(f, Path::new(&f.origin), &[target, "--json"]))
}

fn json_of(out: Output) -> (Option<i32>, serde_json::Value) {
    let v = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {} / {}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)));
    (out.status.code(), v)
}

/// The session ids in a result, in order.
#[cfg_attr(not(feature = "sensor-peers"), allow(dead_code))]
fn ids(v: &serde_json::Value) -> Vec<String> {
    v["sessions"].as_array().unwrap().iter().map(|s| s["session_id"].as_str().unwrap().to_string()).collect()
}

/// A git repository at `<home>/<name>`, its canonical path.
#[cfg_attr(not(feature = "sensor-peers"), allow(dead_code))]
fn repo(f: &Fixture, name: &str) -> String {
    let dir = f.home.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let init = std::process::Command::new("git").args(["init", "-q"]).current_dir(&dir).status().unwrap();
    assert!(init.success());
    std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned()
}

/// An empty target is a usage error: exit 2.
#[test]
fn an_empty_target_exits_2() {
    let f = Fixture::new("resolve-empty");
    let out = resolve_in(&f, Path::new(&f.origin), &["", "--json"]);
    assert_eq!(out.status.code(), Some(2), "{}", String::from_utf8_lossy(&out.stderr));
    let out = resolve_in(&f, Path::new(&f.origin), &["  "]);
    assert_eq!(out.status.code(), Some(2), "{}", String::from_utf8_lossy(&out.stderr));
}

/// The operator's member id is the one attend writes to a person's tray:
/// `USER` with each `.` as `-` and each run of other characters as one `_`.
#[test]
fn the_operator_is_the_member_id_attend_derives_from_user() {
    let f = Fixture::new("resolve-operator");
    let out = f.command().env("USER", "Ada.Lovelace x").args(["peer", "resolve", "nobody-at-all", "--json"]).output().unwrap();
    let (code, v) = json_of(out);
    assert_eq!(code, Some(3));
    assert_eq!(v["operator"], "Ada-Lovelace_x", "{v}");
    assert_eq!(v["sessions"], serde_json::json!([]), "{v}");
}

// Live sessions are found by the peers sensor's process scan.
#[cfg(feature = "sensor-peers")]
mod live {
    use super::*;
    use common::Peer;

    fn nickname(cwd: &str) -> String {
        agent_identity::Identity::for_cwd(cwd, agent_theme::ColorDepth::NoColor).nickname.to_string()
    }

    /// A full session id names that session.
    #[test]
    fn a_session_id_resolves_by_id() {
        let f = Fixture::new("resolve-id");
        let peer = Peer::start(&f, "4d1c0de0-0000-4000-8000-000000000001", "elsewhere");
        let _other = Peer::start(&f, "4d1c0de0-0000-4000-8000-000000000002", "elsewhere");
        let (code, v) = resolve_json(&f, "4d1c0de0-0000-4000-8000-000000000001");
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "id", "{v}");
        assert_eq!(v["target"], "4d1c0de0-0000-4000-8000-000000000001");
        assert_eq!(ids(&v), ["4d1c0de0-0000-4000-8000-000000000001"]);
        let s = &v["sessions"][0];
        assert_eq!(s["cwd"].as_str(), Some(peer.cwd.as_str()), "{v}");
        assert_eq!(s["nickname"].as_str(), Some(nickname(&peer.cwd).as_str()), "{v}");
        assert_eq!(s["live"], true, "{v}");
        assert_eq!(s["finished"], serde_json::Value::Null, "{v}");
        assert!(s["status"].is_string(), "{v}");
        assert_eq!(v["operator"], "fixture-human", "{v}");
    }

    /// Two sessions in one directory, the first holding the bare name and
    /// the second `-alpha`. The full name `-alpha` names the second.
    #[test]
    fn a_full_name_resolves_by_name() {
        let f = Fixture::new("resolve-full");
        let a = Peer::start(&f, "peer-a", "twin");
        let _b = Peer::start(&f, "peer-b", "twin");
        // The registry takes every session here for live, so the second takes `-alpha`.
        let registry = attend_instances::Registry::with_liveness(f.cache().join("instances"), |_| true);
        assert_eq!(registry.register(&a.cwd, "peer-a").unwrap(), attend_instances::BARE);
        assert_eq!(registry.register(&a.cwd, "peer-b").unwrap(), "alpha");
        let full = format!("{}-alpha", nickname(&a.cwd));
        let (code, v) = resolve_json(&f, &full);
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "name", "{v}");
        assert_eq!(ids(&v), ["peer-b"]);
        assert_eq!(v["sessions"][0]["name"].as_str(), Some(full.as_str()), "{v}");
    }

    /// The bare nickname names the session that holds the bare name, as a
    /// send to it does, not its `-alpha` sibling.
    #[test]
    fn a_bare_nickname_resolves_to_the_bare_holder() {
        let f = Fixture::new("resolve-bare");
        let a = Peer::start(&f, "peer-a", "twin");
        let _b = Peer::start(&f, "peer-b", "twin");
        // The registry takes every session here for live, so the second takes `-alpha`.
        let registry = attend_instances::Registry::with_liveness(f.cache().join("instances"), |_| true);
        assert_eq!(registry.register(&a.cwd, "peer-a").unwrap(), attend_instances::BARE);
        assert_eq!(registry.register(&a.cwd, "peer-b").unwrap(), "alpha");
        let (code, v) = resolve_json(&f, &nickname(&a.cwd).to_lowercase());
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "name", "{v}");
        assert_eq!(ids(&v), ["peer-a"]);
    }

    /// A nickname no session holds bare names every session that carries
    /// it, where a send would be refused as ambiguous: resolve lists them
    /// for the operator to choose.
    #[test]
    fn a_nickname_with_no_bare_holder_lists_every_session_carrying_it() {
        let f = Fixture::new("resolve-nick-many");
        let _a = Peer::start(&f, "3fa2c0de-0000-4000-8000-000000000001", "twin");
        let b = Peer::start(&f, "77e1c0de-0000-4000-8000-000000000002", "twin");
        let (code, v) = resolve_json(&f, &nickname(&b.cwd));
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "name", "{v}");
        let mut got = ids(&v);
        got.sort();
        assert_eq!(got, ["3fa2c0de-0000-4000-8000-000000000001", "77e1c0de-0000-4000-8000-000000000002"]);
    }

    /// A path at a repository's root names the session working there, and
    /// says it matched by path under that root.
    #[test]
    fn a_path_at_the_repo_root_resolves_by_path() {
        let f = Fixture::new("resolve-root");
        let root = repo(&f, "work");
        let peer = Peer::start_at(&f, "peer-root", &root);
        let _away = Peer::start(&f, "peer-away", "elsewhere");
        let (code, v) = resolve_json(&f, &root);
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "path", "{v}");
        assert_eq!(v["root"].as_str(), Some(root.as_str()), "{v}");
        assert_eq!(v["repo"], true, "{v}");
        assert_eq!(ids(&v), ["peer-root"]);
        assert_eq!(v["sessions"][0]["cwd"].as_str(), Some(peer.cwd.as_str()));
    }

    /// A path in a repository's subdirectory resolves to the repository's
    /// root, so it names a session working at the root.
    #[test]
    fn a_path_in_a_subdirectory_resolves_to_the_repo_root() {
        let f = Fixture::new("resolve-sub");
        let root = repo(&f, "work");
        let deep = Path::new(&root).join("src").join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        let _peer = Peer::start_at(&f, "peer-root", &root);
        let (code, v) = resolve_json(&f, &deep.to_string_lossy());
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "path", "{v}");
        assert_eq!(v["root"].as_str(), Some(root.as_str()), "{v}");
        assert_eq!(ids(&v), ["peer-root"]);
    }

    /// A path no live session works under exits 3 with no sessions, and
    /// still names the operator.
    #[test]
    fn a_path_no_session_works_under_exits_3() {
        let f = Fixture::new("resolve-none");
        let root = repo(&f, "quiet");
        let _away = Peer::start(&f, "peer-away", "elsewhere");
        let (code, v) = resolve_json(&f, &root);
        assert_eq!(code, Some(3), "{v}");
        assert_eq!(v["sessions"], serde_json::json!([]), "{v}");
        assert_eq!(v["operator"], "fixture-human", "{v}");
    }

    /// A directory outside any repository is its own root: the sessions
    /// working there or under it match, and `repo` is false.
    #[test]
    fn a_directory_outside_any_repo_is_its_own_root() {
        let f = Fixture::new("resolve-plain");
        let dir = f.home.join("plain");
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned();
        let _in = Peer::start_at(&f, "peer-inner", &format!("{dir}/inner"));
        let _away = Peer::start(&f, "peer-away", "elsewhere");
        let (code, v) = resolve_json(&f, &dir);
        assert_eq!(code, Some(0), "{v}");
        assert_eq!((v["root"].as_str(), v["repo"].as_bool()), (Some(dir.as_str()), Some(false)), "{v}");
        assert_eq!(ids(&v), ["peer-inner"]);
    }

    /// A file is no directory: nothing matches, and there is no root.
    #[test]
    fn a_file_target_exits_3_with_no_root() {
        let f = Fixture::new("resolve-file");
        let root = repo(&f, "work");
        let _peer = Peer::start_at(&f, "peer-root", &root);
        let file = Path::new(&root).join("README.md");
        std::fs::write(&file, "hello\n").unwrap();
        let (code, v) = resolve_json(&f, &file.to_string_lossy());
        assert_eq!(code, Some(3), "{v}");
        assert_eq!((v["root"].clone(), v["matched_by"].clone()), (serde_json::Value::Null, serde_json::Value::Null), "{v}");
        assert_eq!(v["sessions"], serde_json::json!([]), "{v}");
    }

    /// A symlink to a repository resolves to the repository's canonical
    /// root, which matches the session recorded there.
    #[test]
    fn a_symlinked_target_is_canonicalized() {
        let f = Fixture::new("resolve-link");
        let root = repo(&f, "work");
        let _peer = Peer::start_at(&f, "peer-root", &root);
        let link = f.home.join("link-to-work");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let (code, v) = resolve_json(&f, &link.to_string_lossy());
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["root"].as_str(), Some(root.as_str()), "{v}");
        assert_eq!(ids(&v), ["peer-root"]);
    }

    /// A linked worktree nested in the checkout, whose `.git` is a file, is
    /// a repository of its own. A resolve of the main checkout leaves out
    /// the session in it, and a resolve of a path in it names only the
    /// sessions working there. A Claude Code worktree under
    /// `.claude/worktrees/` is the exception: attend records a session
    /// there at the checkout's root, as the peer list and `message send`
    /// see it, so it resolves with the checkout.
    ///
    /// References:
    /// - ADR-171: a session's identity is anchored at its root, with the
    ///   managed-worktree suffix stripped.
    #[test]
    fn a_linked_worktree_is_its_own_repository() {
        let f = Fixture::new("resolve-worktree");
        let root = repo(&f, "work");
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=fixture", "-c", "user.email=fixture@example.invalid"])
                .args(args)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(ok.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&ok.stderr));
        };
        git(&["commit", "-q", "--allow-empty", "-m", "start"]);
        git(&["worktree", "add", "-q", "-b", "side", "trees/x"]);
        git(&["worktree", "add", "-q", "-b", "managed", ".claude/worktrees/y"]);
        let wt = format!("{root}/trees/x");
        assert!(Path::new(&wt).join(".git").is_file(), "a linked worktree's .git is a file");
        std::fs::create_dir_all(format!("{wt}/src")).unwrap();
        let _main = Peer::start_at(&f, "peer-main", &root);
        let _side = Peer::start_at(&f, "peer-side", &wt);
        let _managed = Peer::start_at(&f, "peer-managed", &format!("{root}/.claude/worktrees/y"));
        let (code, v) = resolve_json(&f, &root);
        assert_eq!(code, Some(0), "{v}");
        let mut got = ids(&v);
        got.sort();
        assert_eq!(got, ["peer-main", "peer-managed"], "the nested worktree's session is left out: {v}");
        let (code, v) = resolve_json(&f, &format!("{wt}/src"));
        assert_eq!(code, Some(0), "{v}");
        assert_eq!((v["root"].as_str(), v["repo"].as_bool()), (Some(wt.as_str()), Some(true)), "{v}");
        assert_eq!(ids(&v), ["peer-side"]);
    }

    /// Two sessions in one repository, one at its root and one in a
    /// subdirectory: `.` and `~/<repo>` each name both, and a sibling
    /// directory that shares the root's name as a prefix names neither.
    #[test]
    fn two_sessions_in_one_repo_both_resolve() {
        let f = Fixture::new("resolve-two");
        let root = repo(&f, "work");
        let tools = Path::new(&root).join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        let _a = Peer::start_at(&f, "peer-at-root", &root);
        let _b = Peer::start_at(&f, "peer-in-tools", &tools.to_string_lossy());
        let _c = Peer::start(&f, "peer-prefix", "work-other");
        let (code, v) = json_of(resolve_in(&f, &tools, &[".", "--json"]));
        assert_eq!(code, Some(0), "{v}");
        assert_eq!(v["matched_by"], "path", "{v}");
        assert_eq!(v["target"], ".", "the target as given: {v}");
        let mut got = ids(&v);
        got.sort();
        assert_eq!(got, ["peer-at-root", "peer-in-tools"]);
        let (code, v) = resolve_json(&f, "~/work");
        assert_eq!(code, Some(0), "{v}");
        let mut got = ids(&v);
        got.sort();
        assert_eq!(got, ["peer-at-root", "peer-in-tools"]);
    }

    /// Without `--json`, one line per session with its name, short id,
    /// status, liveness and cwd, then the operator's member id.
    #[test]
    fn the_text_form_lists_each_session_then_the_operator() {
        let f = Fixture::new("resolve-text");
        let root = repo(&f, "work");
        let _peer = Peer::start_at(&f, "5e55c0de-0000-4000-8000-000000000001", &root);
        let out = resolve_in(&f, Path::new(&f.origin), &[&root]);
        assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(lines[0].contains(&nickname(&root)) && lines[0].contains("5e55c0de") && lines[0].contains("live") && lines[0].ends_with(&root), "{text}");
        assert!(!lines[0].contains("5e55c0de-0000"), "a short id: {text}");
        assert_eq!(lines[1], "operator: fixture-human", "{text}");
    }
}
