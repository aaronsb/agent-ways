// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! How launched commands get their environment and directory, and how roots
//! stay out of each other's sessions. Each test skips when tmux is missing
//! (fails under `TUI_HARNESS_REQUIRE_TMUX=1`).

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use common::{tmux_or_skip, unwrapped, Scratch};
use tui_harness::session::TMUX_SOCKET;
use tui_harness::{Harness, LaunchOptions};

const WAIT: Duration = Duration::from_secs(10);

fn cli(root: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tui-harness"));
    c.arg("--dir").arg(root);
    c
}

fn ok(out: &Output) {
    assert!(
        out.status.success(),
        "exit {:?}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A command that prints a marker and then waits on stdin, using only the
/// shell's builtins, so it needs nothing on PATH. It prints nothing else, so
/// the marker stays on screen however long the working directory is.
fn marker_cmd(marker: &str) -> Vec<String> {
    vec![
        "/bin/sh".into(),
        "-c".into(),
        format!("echo {marker}; read -r line"),
    ]
}

/// Prints only the directory it ran in: a marker printed first would be what
/// a long cwd's wrapped rows scroll off the pane. The line can wrap, so read
/// it back through `unwrapped`.
fn cwd_cmd() -> Vec<String> {
    vec!["/bin/sh".into(), "-c".into(), "echo \"cwd=[$(pwd -P)]\"; read -r line".into()]
}

fn which(prog: &str) -> PathBuf {
    let out = Command::new("sh")
        .args(["-c", &format!("command -v {prog}")])
        .output()
        .unwrap();
    PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
}

#[test]
fn a_bash_readonly_name_in_the_environment_launches() {
    if !tmux_or_skip("a_bash_readonly_name_in_the_environment_launches") {
        return;
    }
    let mut scratch = Scratch::new("uid");
    let name = scratch.name("uid");
    let out = cli(&scratch.root)
        .args(["launch", &name, "--cols", "60", "--rows", "4", "--"])
        .args(marker_cmd("uid-ok"))
        .env("UID", "1000")
        .env("SHELLOPTS", "braceexpand")
        .output()
        .unwrap();
    ok(&out);
    Harness::new(&scratch.root)
        .session(&name)
        .unwrap()
        .wait_for("uid-ok", WAIT)
        .unwrap();
}

#[test]
fn a_path_without_rm_launches() {
    if !tmux_or_skip("a_path_without_rm_launches") {
        return;
    }
    let mut scratch = Scratch::new("norm");
    let name = scratch.name("norm");
    // A PATH holding only what launching itself needs.
    let bin = scratch.path("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    for prog in ["tmux", "setsid"] {
        let real = which(prog);
        if real.as_os_str().is_empty() {
            continue;
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, bin.join(prog)).unwrap();
    }
    let out = cli(&scratch.root)
        .args(["launch", &name, "--cols", "60", "--rows", "4", "--"])
        .args(marker_cmd("norm-ok"))
        .env("PATH", &bin)
        .output()
        .unwrap();
    ok(&out);
    Harness::new(&scratch.root)
        .session(&name)
        .unwrap()
        .wait_for("norm-ok", WAIT)
        .unwrap();
}

#[test]
fn a_cwd_with_tmux_style_syntax_is_entered_exactly() {
    if !tmux_or_skip("a_cwd_with_tmux_style_syntax_is_entered_exactly") {
        return;
    }
    let mut scratch = Scratch::new("cwd");
    let harness = Harness::new(scratch.path("root"));
    for (i, dir) in ["c#[x]", "c##[y]", "c#{session_name}", "c;"]
        .iter()
        .enumerate()
    {
        let name = scratch.name(&format!("cwd{i}"));
        let cwd = scratch.path(dir);
        std::fs::create_dir_all(&cwd).unwrap();
        let opts = LaunchOptions {
            cols: 120,
            rows: 4,
            cwd: Some(cwd.clone()),
            ..LaunchOptions::default()
        };
        let s = harness.launch(&name, &opts, &cwd_cmd()).unwrap();
        let text = s.wait_for("cwd=[", WAIT).unwrap();
        let want = format!("cwd=[{}]", cwd.canonicalize().unwrap().display());
        assert!(
            unwrapped(&text).contains(&want),
            "{dir}: pane was:\n{text}"
        );
    }
}

#[test]
fn a_command_that_cannot_start_fails_the_launch() {
    if !tmux_or_skip("a_command_that_cannot_start_fails_the_launch") {
        return;
    }
    let mut scratch = Scratch::new("nostart");
    let name = scratch.name("nostart");
    let h = Harness::new(&scratch.root);
    let cmd = ["/no/such/program".to_string(), "arg".to_string()];
    let err = h
        .launch(&name, &LaunchOptions::default(), &cmd)
        .unwrap_err();
    assert!(format!("{err:#}").contains("cannot start"), "{err:#}");
    assert!(!h.sessions_dir().join(&name).exists(), "state left behind");
    // A missing program given as one word fails the same way, by name or
    // by path; a real shell string still runs through the shell.
    for word in ["nosuchprog_xyz", "/no/such/path/prog"] {
        let n = scratch.name(&format!("word{}", word.len()));
        let err = h
            .launch(&n, &LaunchOptions::default(), &[word.to_string()])
            .expect_err(&format!("{word} launched"));
        assert!(
            format!("{err:#}").contains("cannot start"),
            "{word}: {err:#}"
        );
    }
    let shell = scratch.name("shellstr");
    let s = h
        .launch(
            &shell,
            &LaunchOptions::default(),
            &["echo shell-ok; read -r x".to_string()],
        )
        .unwrap();
    s.wait_for("shell-ok", WAIT).unwrap();
    // A command that runs and exits at once is not a failure.
    let quick = scratch.name("quick");
    let cmd = [
        "/bin/sh".to_string(),
        "-c".to_string(),
        "exit 0".to_string(),
    ];
    h.launch(&quick, &LaunchOptions::default(), &cmd).unwrap();
}

#[test]
fn send_text_and_shot_refuse_another_roots_session() {
    if !tmux_or_skip("send_text_and_shot_refuse_another_roots_session") {
        return;
    }
    let mut scratch = Scratch::new("foreign");
    let name = scratch.name("foreign");
    let a = Harness::new(scratch.path("a"));
    let b = Harness::new(scratch.path("b"));
    let theirs = b
        .launch(&name, &LaunchOptions::default(), &marker_cmd("b-ok"))
        .unwrap();
    theirs.wait_for("b-ok", WAIT).unwrap();

    // Root A holds stale state under the same name.
    let stale = a.sessions_dir().join(&name);
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::copy(b.sessions_dir().join(&name).join("env"), stale.join("env")).unwrap();
    let mine = a.session(&name).unwrap();

    assert!(
        mine.send(&["-l", "FROM_A"]).is_err(),
        "send reached root B's session"
    );
    assert!(mine.text(false).is_err(), "text read root B's session");
    assert!(
        mine.shot(Some(&scratch.path("x.png"))).is_err(),
        "shot read root B's session"
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(!theirs.text(false).unwrap().contains("FROM_A"));
}

#[test]
fn send_flags_cannot_retarget_another_session() {
    if !tmux_or_skip("send_flags_cannot_retarget_another_session") {
        return;
    }
    let mut scratch = Scratch::new("retarget");
    let attacker = scratch.name("attacker");
    let victim = scratch.name("victim");
    let h = Harness::new(&scratch.root);
    let a = h
        .launch(&attacker, &LaunchOptions::default(), &marker_cmd("a-ok"))
        .unwrap();
    let v = h
        .launch(&victim, &LaunchOptions::default(), &marker_cmd("v-ok"))
        .unwrap();
    a.wait_for("a-ok", WAIT).unwrap();
    v.wait_for("v-ok", WAIT).unwrap();

    let target = format!("=tui-{victim}:");
    let _ = a.send(&["--", "-t", &target, "-l", "HIJACK"]);
    let _ = a.send(&["-t", &target, "-l", "HIJACK"]);
    let _ = a.send(&["-l", "-t", &target, "HIJACK"]);
    std::thread::sleep(Duration::from_millis(300));
    let victim_text = v.text(false).unwrap();
    assert!(
        !victim_text.contains("HIJACK"),
        "victim pane:\n{victim_text}"
    );

    // Literal text may begin with a dash.
    a.send(&["-l", "-dash-text"]).unwrap();
    a.wait_for("-dash-text", WAIT).unwrap();
}

fn alive(tmux_name: &str) -> bool {
    Command::new("tmux")
        .args([
            "-L",
            TMUX_SOCKET,
            "has-session",
            "-t",
            &format!("={tmux_name}"),
        ])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// On a server of its own: `prune --untagged` kills every untagged session it
/// sees, whichever run they belong to.
#[test]
fn prune_and_down_all_never_kill_untagged_sessions() {
    if !tmux_or_skip("prune_and_down_all_never_kill_untagged_sessions") {
        return;
    }
    let mut scratch = Scratch::new("untagged");
    let raw = scratch.name("untagged-raw");
    let unset = scratch.name("untagged-unset");
    let own = OwnServer::new("untagged");
    let run = |args: &[&str]| {
        let out = cli(&scratch.root).args(args).env("TMUX_TMPDIR", &own.0).output().unwrap();
        ok(&out);
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let both = [format!("tui-{raw}"), format!("tui-{unset}")];
    let sessions = || {
        let list = own.tmux(&["list-sessions", "-F", "#{session_name}"]);
        let mut names: Vec<String> = list.lines().map(str::to_string).collect();
        names.sort();
        names
    };

    // One of this root's sessions whose tag was unset.
    let cmd = marker_cmd("u-ok");
    let mut launch = vec!["launch", unset.as_str(), "--"];
    launch.extend(cmd.iter().map(String::as_str));
    run(&launch);
    own.tmux(&["set-option", "-u", "-t", &format!("={}:", both[1]), "@tui_harness_root"]);
    // A tui-* session nobody tagged, as from a manual tmux command.
    own.tmux(&["new-session", "-d", "-s", &both[0], "sleep", "60"]);
    assert_eq!(sessions(), both);

    run(&["prune"]);
    assert_eq!(sessions(), both, "after prune");
    run(&["down", "--all"]);
    assert_eq!(sessions(), both, "after down --all");

    let ls = run(&["ls"]);
    assert!(
        ls.lines()
            .any(|l| l.starts_with(&raw) && l.contains("untagged")),
        "ls was:\n{ls}"
    );

    // Only an explicit opt-in kills them.
    run(&["prune", "--untagged"]);
    assert_eq!(sessions(), Vec::<String>::new(), "after prune --untagged");
}

/// A PATH whose `setsid` waits before starting tmux, so a launch stays in
/// progress (state written, no session yet) long enough to interfere with.
fn slow_setsid_path(scratch: &Scratch) -> std::ffi::OsString {
    held_setsid_path(scratch, "sleep 2")
}

/// A PATH whose `setsid` runs the shell command `hold` before it starts
/// tmux.
fn held_setsid_path(scratch: &Scratch, hold: &str) -> std::ffi::OsString {
    let bin = scratch.path("slowbin");
    std::fs::create_dir_all(&bin).unwrap();
    let real = which("setsid");
    let real = if real.as_os_str().is_empty() {
        // No setsid (macOS): the harness falls back to tmux directly, so
        // slow tmux instead, for the launch's first call only.
        which("tmux")
    } else {
        real
    };
    let name = if which("setsid").as_os_str().is_empty() {
        "tmux"
    } else {
        "setsid"
    };
    let shim = bin.join(name);
    std::fs::write(
        &shim,
        format!("#!/bin/sh\n{hold}\nexec '{}' \"$@\"\n", real.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    std::env::join_paths(paths).unwrap()
}

/// Start a CLI launch that will sit in progress, and wait until its state
/// is on disk.
fn launch_in_progress(scratch: &mut Scratch, base: &str) -> (String, std::process::Child) {
    let name = scratch.name(base);
    let child = cli(&scratch.root)
        .args(["launch", &name, "--cols", "60", "--rows", "4", "--"])
        .args(marker_cmd("inprog-ok"))
        .env("PATH", slow_setsid_path(scratch))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let environ = scratch.root.join("sessions").join(&name).join("environ");
    let deadline = std::time::Instant::now() + WAIT;
    while !environ.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "launch never wrote its state"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    (name, child)
}

fn assert_launch_survived(scratch: &Scratch, name: &str, child: std::process::Child) {
    let out = child.wait_with_output().unwrap();
    ok(&out);
    let s = Harness::new(&scratch.root).session(name).unwrap();
    s.wait_for("inprog-ok", WAIT).unwrap();
}

#[test]
fn prune_spares_a_launch_in_progress() {
    if !tmux_or_skip("prune_spares_a_launch_in_progress") {
        return;
    }
    let mut scratch = Scratch::new("inprog-prune");
    let (name, child) = launch_in_progress(&mut scratch, "inprog-prune");
    let report = Harness::new(&scratch.root).prune(false).unwrap();
    assert!(
        report.removed.is_empty(),
        "prune removed {:?}",
        report.removed
    );
    assert_launch_survived(&scratch, &name, child);
}

#[test]
fn down_all_spares_a_launch_in_progress() {
    if !tmux_or_skip("down_all_spares_a_launch_in_progress") {
        return;
    }
    let mut scratch = Scratch::new("inprog-down");
    let (name, child) = launch_in_progress(&mut scratch, "inprog-down");
    let downed = Harness::new(&scratch.root).down_all().unwrap();
    assert!(downed.is_empty(), "down --all touched {downed:?}");
    assert_launch_survived(&scratch, &name, child);
}

#[test]
fn a_launch_whose_state_is_removed_midway_fails() {
    if !tmux_or_skip("a_launch_whose_state_is_removed_midway_fails") {
        return;
    }
    let mut scratch = Scratch::new("inprog-gone");
    let (name, child) = launch_in_progress(&mut scratch, "inprog-gone");
    // An explicit down of the name removes the state at once.
    Harness::new(&scratch.root).down(&name).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success(), "the launch reported success");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("removed while it launched"),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !alive(&format!("tui-{name}")),
        "the session was left running"
    );
}

/// A tmux server of the test's own, in a directory `TMUX_TMPDIR` names.
/// Dropping it ends the server and removes the directory.
struct OwnServer(PathBuf);

impl OwnServer {
    /// Under `/tmp`, as tmux's own default is: a socket path has a length
    /// limit that a long `TMPDIR` passes. `tag` keeps the servers of tests
    /// that run at once apart.
    fn new(tag: &str) -> OwnServer {
        let dir = PathBuf::from(format!("/tmp/tui-harness-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        OwnServer(dir)
    }

    fn tmux(&self, args: &[&str]) -> String {
        let out = Command::new("tmux")
            .args(["-L", TMUX_SOCKET])
            .args(args)
            .env("TMUX_TMPDIR", &self.0)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[cfg(target_os = "linux")]
    fn pid(&self) -> String {
        self.tmux(&["display-message", "-p", "#{pid}"])
    }

    /// The sockets on this server's path: the one it listens on, and one
    /// per client connected, accepted or not.
    #[cfg(target_os = "linux")]
    fn sockets(&self) -> usize {
        let dir = self.0.display().to_string();
        std::fs::read_to_string("/proc/net/unix")
            .unwrap()
            .lines()
            .filter(|l| l.contains(&dir))
            .count()
    }
}

impl Drop for OwnServer {
    fn drop(&mut self) {
        self.tmux(&["kill-server"]);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "linux")]
fn signal(sig: &str, pid: &str) {
    assert!(!pid.is_empty(), "no server pid");
    let sent = Command::new("sh").args(["-c", &format!("kill -{sig} {pid}")]).status().unwrap();
    assert!(sent.success(), "kill -{sig} {pid}");
}

/// A launch whose tmux client has connected to a server that exits before
/// it accepts the client starts its session on a new server. That is what a
/// launch meets when another run ends the server's last session: here the
/// server is stopped, so that it accepts nothing, until the launch has
/// connected, and is then killed.
#[cfg(target_os = "linux")]
#[test]
fn a_launch_dropped_by_an_exiting_server_starts_on_a_new_one() {
    if !tmux_or_skip("a_launch_dropped_by_an_exiting_server_starts_on_a_new_one") {
        return;
    }
    let mut scratch = Scratch::new("exiting");
    let own = OwnServer::new("own");
    let mut launch = |base: &str, path: std::ffi::OsString| {
        let name = scratch.name(base);
        let child = cli(&scratch.root)
            .args(["launch", &name, "--cols", "60", "--rows", "4", "--"])
            .args(marker_cmd("exiting-ok"))
            .env("TMUX_TMPDIR", &own.0)
            .env("PATH", path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        (name, child)
    };
    let (_, first) = launch("exiting-first", std::env::var_os("PATH").unwrap());
    ok(&first.wait_with_output().unwrap());
    let old = own.pid();

    // The launch asks the server whether the name is taken before it writes
    // its state, so the server stops only once the state is there. Until
    // then the launch's own tmux client waits for the file `go`.
    let bin = Scratch::new("exiting-bin");
    let go = bin.path("go");
    let held = held_setsid_path(&bin, &format!("while [ ! -e '{}' ]; do sleep 0.01; done", go.display()));
    let (name, child) = launch("exiting-second", held);
    let deadline = std::time::Instant::now() + WAIT;
    let environ = scratch.root.join("sessions").join(&name).join("environ");
    while !environ.exists() {
        assert!(std::time::Instant::now() < deadline, "launch never wrote its state");
        std::thread::sleep(Duration::from_millis(10));
    }
    signal("STOP", &old);
    std::fs::write(&go, b"").unwrap();
    // The listening socket, the launch's client, and the launch's question
    // whether its session is up, which it asks once its client has started.
    while own.sockets() < 3 && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let connected = own.sockets();
    // Killed before any assertion: a stopped server would hang the cleanup.
    signal("KILL", &old);
    assert!(connected >= 3, "the launch never connected: {connected} sockets");

    ok(&child.wait_with_output().unwrap());
    assert_ne!(own.pid(), old, "the session runs on a new server");
    let sessions = own.tmux(&["list-sessions", "-F", "#{session_name}"]);
    assert_eq!(sessions, format!("tui-{name}"));
}

/// A tmux that loses its server on every start ends the launch with the
/// reason, after a bounded number of starts when it fails at once, and at the
/// deadline when it is slow, though the newest start has said nothing yet.
#[cfg(unix)]
#[test]
fn a_launch_whose_server_never_stays_up_fails_with_the_reason() {
    use std::os::unix::fs::PermissionsExt;
    for (tag, delay) in [("lost-fast", "0"), ("lost-slow", "0.8")] {
        let mut scratch = Scratch::new(tag);
        let bin = scratch.path("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let starts = scratch.path("starts");
        // Only the launch's command list creates a session; its questions
        // about sessions get tmux's answer for "no server".
        let stub = format!(
            "#!/bin/sh\ncase \"$*\" in\n*new-session*) echo x >> '{}'; sleep {delay}; echo 'server exited unexpectedly' >&2;;\nesac\nexit 1\n",
            starts.display()
        );
        let tmux = bin.join("tmux");
        std::fs::write(&tmux, stub).unwrap();
        std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let name = scratch.name(tag);
        let out = cli(&scratch.root)
            .args(["launch", &name, "--"])
            .args(marker_cmd("never"))
            .env("PATH", std::env::join_paths(paths).unwrap())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && err.contains("server exited unexpectedly"), "{tag}: {err}");
        let n = std::fs::read_to_string(&starts).unwrap().lines().count();
        assert!((2..=11).contains(&n), "{tag}: tmux was started {n} times");
    }
}

/// A launch that lost one server and then fails for its own reason gives
/// that reason alone.
#[cfg(unix)]
#[test]
fn a_restarted_launch_reports_only_its_own_failure() {
    use std::os::unix::fs::PermissionsExt;
    if !tmux_or_skip("a_restarted_launch_reports_only_its_own_failure") {
        return;
    }
    let mut scratch = Scratch::new("restarted");
    let bin = scratch.path("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let lost = scratch.path("lost");
    // The first `new-session` loses its server; the rest is real tmux.
    let stub = format!(
        "#!/bin/sh\ncase \"$*\" in\n*new-session*) if [ ! -e '{0}' ]; then : > '{0}'; echo 'server exited unexpectedly' >&2; exit 1; fi;;\nesac\nexec '{1}' \"$@\"\n",
        lost.display(),
        which("tmux").display()
    );
    let tmux = bin.join("tmux");
    std::fs::write(&tmux, stub).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut paths = vec![bin];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let name = scratch.name("restarted");
    let out = cli(&scratch.root)
        .args(["launch", &name, "--", "/nonexistent/program"])
        .env("PATH", std::env::join_paths(paths).unwrap())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(lost.exists(), "the stub never lost a server");
    assert!(!out.status.success() && err.contains("cannot start"), "{err}");
    assert!(!err.contains("server exited unexpectedly"), "{err}");
}

/// A root spelled through `..`, whose directory does not exist until the
/// launch creates it, owns the session it launched: later commands from the
/// same spelling, and from the plain one, reach it.
#[test]
fn a_root_spelled_through_dotdot_owns_its_session() {
    if !tmux_or_skip("a_root_spelled_through_dotdot_owns_its_session") {
        return;
    }
    let mut scratch = Scratch::new("dotdot");
    let name = scratch.name("dotdot");
    std::fs::create_dir_all(scratch.path("x")).unwrap();
    let spelled = scratch.path("x/../th");
    ok(&cli(&spelled)
        .args(["launch", &name, "--cols", "40", "--rows", "4", "--"])
        .args(marker_cmd("dotdot-ok"))
        .output()
        .unwrap());
    for root in [spelled.clone(), scratch.path("th")] {
        let s = Harness::new(&root).session(&name).unwrap();
        assert!(s.owned(), "{} calls its own session foreign", root.display());
        s.wait_for("dotdot-ok", WAIT).unwrap();
    }
    ok(&cli(&spelled).args(["text", &name]).output().unwrap());
    ok(&cli(&spelled).args(["down", &name]).output().unwrap());
}

/// `Harness::new` stores one spelling of a root: absolute, with `.` and
/// `..` resolved, whether or not the directory exists yet.
#[test]
fn the_root_is_normalised_at_construction() {
    let scratch = Scratch::new("normalise");
    std::fs::create_dir_all(scratch.path("x")).unwrap();
    let plain = scratch.root.canonicalize().unwrap().join("th");
    for spelled in ["x/../th", "./x/./../th", "th/sub/.."] {
        assert_eq!(Harness::new(scratch.path(spelled)).root(), plain, "{spelled}");
    }
    assert!(Harness::new("rel/../th").root().is_absolute());
}
