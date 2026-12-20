// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What attend reads about another process: its parent and its command
//! line. The readers live in `host-process`, which knows no harness, and are
//! re-exported here; this module adds the readers that know Claude Code
//! ([`is_claude`], [`is_claude_argv`], [`claude_ancestor`]) and the match of
//! a process to a harness descriptor ([`described_harness`]).
//!
//! References:
//! - ADR-520 item 3: the harness-neutral readers moved to `host-process`,
//!   and the readers that know Claude Code stay here.

pub use host_process::*;
use harness_api::{Evidence, HarnessKind, Lifecycle, Sighting, TerminalProcess};

/// An adapter that relies on terminal discovery for sightings. Reading
/// the roster checks the lease directly, even without an idle scheduler.
pub struct TerminalSessions(pub HarnessKind);

impl TerminalSessions {
    pub fn stamp(process: &TerminalProcess) -> Option<String> {
        Some(format!("{}#{}|{}", process.pid, process.start, own_pid_domain()?))
    }

    fn inspect(stamp: &str) -> Option<Evidence> {
        let (process, domain) = stamp.split_once('|')?;
        if own_pid_domain()? != domain {
            return None;
        }
        let (pid, start) = process.split_once('#')?;
        let pid = pid.parse::<u32>().ok()?;
        let expected = start.parse::<u64>().ok()?;
        match start_stamp(pid) {
            Some(actual) if actual == expected => Some(Evidence::Running),
            Some(_) => Some(Evidence::Exited),
            None if !is_running(pid) => Some(Evidence::Exited),
            None => None,
        }
    }
}

impl Lifecycle for TerminalSessions {
    fn harness(&self) -> HarnessKind {
        self.0
    }

    fn evidence(&self, _: &str, process: Option<&str>) -> Evidence {
        process.and_then(Self::inspect).unwrap_or(Evidence::Unknown)
    }

    fn exited(&self, process: &str) -> bool {
        Self::inspect(process) == Some(Evidence::Exited)
    }

    fn running(&self) -> Vec<Sighting> {
        Vec::new()
    }
}

/// Whether `pid` is alive and running the Claude Code program itself, by
/// its command line ([`is_claude_argv`]). The full line is read, not `comm`:
/// background sessions exec the versioned binary directly, so `comm` shows
/// the version string rather than `claude`. A process whose command line
/// only holds a path under a `.claude/` folder (a hook, a shell sourcing a
/// snapshot, a test binary in a worktree there) is not Claude Code.
pub fn is_claude(pid: u32) -> bool {
    argv(pid).is_some_and(|args| is_claude_argv(&args))
}

/// Whether a command line runs the Claude Code program itself, not one that
/// merely mentions it. The program (`argv[0]`) is `claude` or a path under a
/// `claude/versions/` install; or it is node, bun or deno and the script is
/// Claude Code's entry point: an npm-global `claude` (`node /usr/bin/claude`),
/// `@anthropic-ai/claude-code/`, or the Agent SDK's bundled
/// `@anthropic-ai/claude-agent-sdk/cli.js`. A script that only lives under a
/// `.claude/` folder (an operator's hook or statusline), a shell sourcing a
/// snapshot under `~/.claude/`, and a wrapper such as `timeout claude` are not.
/// Names compare case-sensitively: the desktop app's own executable,
/// `Claude.app/Contents/MacOS/Claude`, is not Claude Code.
pub fn is_claude_argv(args: &[String]) -> bool {
    let Some(program) = args.first() else { return false };
    if base_name(program) == "claude" || unix_path(program).contains("/claude/versions/") {
        return true;
    }
    let Some(script) = interpreted_script(args) else { return false };
    base_name(&script) == "claude" || script.contains("@anthropic-ai/claude-code/") || script.contains("@anthropic-ai/claude-agent-sdk/cli.js")
}

/// The harness of a [`harness_api::Descriptor`] whose program `pid` runs
/// ([`runs_described_argv`]); `None` for any other process, Claude Code
/// included.
pub fn described_harness(pid: u32) -> Option<harness_api::HarnessKind> {
    let args = argv(pid)?;
    harness_api::DESCRIPTORS.iter().find(|d| runs_described_argv(&args, d)).map(|d| d.harness)
}

/// Whether a command line runs the program descriptor `d` names, not one
/// that merely mentions it: the program's file name is `d.program`
/// (`codex`), or node, bun or deno runs a script named so or one under
/// `d.package` (`@openai/codex/bin/codex.js`). A helper with a longer name,
/// such as `codex-code-mode-host`, is not the harness.
pub fn runs_described_argv(args: &[String], d: &harness_api::Descriptor) -> bool {
    runs_program(args, d.program, d.package)
}

/// The nearest ancestor of `pid` that is the Claude Code program itself,
/// within 15 hops. A shell whose command line merely mentions `claude`
/// (the Bash tool sources a snapshot under `~/.claude/`) is passed over.
pub fn claude_ancestor(pid: u32) -> Option<u32> {
    let mut cur = parent_pid(pid)?;
    for _ in 0..15 {
        if is_claude(cur) {
            return Some(cur);
        }
        cur = parent_pid(cur)?;
    }
    None
}

#[cfg(test)]
mod tests {

    #[cfg(unix)]
    #[test]
    fn ps_elapsed_times_read_as_seconds() {
        assert_eq!(parse_etime("05:07"), Some(307));
        assert_eq!(parse_etime("02:05:07"), Some(7507));
        assert_eq!(parse_etime("3-02:05:07"), Some(3 * 86_400 + 7507));
        assert_eq!(parse_etime("soon"), None);
    }

    #[test]
    fn this_process_started_before_now_and_the_host_has_a_name() {
        let began = started_at(std::process::id()).expect("this process's start");
        assert!(began <= std::time::SystemTime::now());
        assert!(std::time::SystemTime::now().duration_since(began).unwrap() < std::time::Duration::from_secs(3600));
        assert!(!host_name().is_empty() && !host_name().contains('@'));
    }
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn only_the_original_terminal_is_live_and_only_in_its_pid_domain() {
        let Some(domain) = own_pid_domain() else { return };
        let pid = std::process::id();
        let start = start_stamp(pid).unwrap();
        let stamp = TerminalSessions::stamp(&TerminalProcess { pid, start }).unwrap();
        assert_eq!(TerminalSessions::inspect(&stamp), Some(Evidence::Running));
        assert_eq!(TerminalSessions::inspect(&format!("{pid}#{}|{domain}", start + 1)), Some(Evidence::Exited));
        assert_eq!(TerminalSessions::inspect(&format!("{pid}#0|foreign")), None);
        assert_eq!(TerminalSessions::inspect("bad stamp"), None);
    }

    #[test]
    fn procargs_keep_an_argument_with_spaces_whole() {
        let buf = |argc: i32, exec: &str, args: &[&str]| {
            let mut b = argc.to_ne_bytes().to_vec();
            b.extend_from_slice(exec.as_bytes());
            b.extend_from_slice(&[0, 0, 0]);
            for a in args.iter().chain(&["HOME=/Users/u", "PATH=/usr/bin"]) {
                b.extend_from_slice(a.as_bytes());
                b.push(0);
            }
            b
        };
        let bundled = "/Users/u/Library/Application Support/Claude/claude-code/2.1.296/claude";
        let args = parse_procargs2(&buf(2, bundled, &[bundled, "--resume"])).unwrap();
        assert_eq!(args, [bundled, "--resume"]);
        assert!(is_claude_argv(&args), "Claude Code bundled under a path with a space");

        let script = "/Users/u/My Tools/node_modules/@anthropic-ai/claude-code/cli.js";
        let args = parse_procargs2(&buf(2, "/opt/homebrew/bin/node", &["node", script])).unwrap();
        assert_eq!(args, ["node", script]);
        assert!(is_claude_argv(&args), "node running a script under a path with a space");

        let app = "/Applications/Claude.app/Contents/MacOS/Claude";
        let args = parse_procargs2(&buf(1, app, &[app])).unwrap();
        assert_eq!(args, [app]);
        assert!(!is_claude_argv(&args), "the desktop app is not Claude Code");

        assert_eq!(parse_procargs2(&buf(0, "/bin/x", &[])), None, "no arguments");
        assert_eq!(parse_procargs2(&[1, 0]), None, "short");
    }

    /// The Codex CLI, installed natively or from npm, runs Codex; its
    /// helpers, a shell that names it and Claude Code do not.
    #[test]
    fn a_codex_command_line_is_told_from_one_that_mentions_it() {
        let codex = harness_api::HarnessKind::Codex.descriptor().unwrap();
        let v = |s: &[&str]| s.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        for yes in [
            v(&["codex", "resume", "019b"]),
            v(&["/home/u/.codex/packages/app-server-daemon/releases/0.177.4/bin/codex", "app-server", "--listen", "unix://"]),
            v(&["node", "/usr/lib/node_modules/@openai/codex/bin/codex.js", "exec"]),
            v(&["node", "/usr/bin/codex"]),
        ] {
            assert!(runs_described_argv(&yes, codex), "{yes:?}");
        }
        for no in [
            v(&["/home/u/.codex/bin/codex-code-mode-host", "--listen", "grpc+stdio://"]),
            v(&["bash", "-c", "codex exec x"]),
            v(&["python3", "/home/u/attend-codex-poc/attend_mcp.py"]),
            v(&["claude", "--resume"]),
            v(&[]),
        ] {
            assert!(!runs_described_argv(&no, codex), "{no:?}");
        }
    }

    #[test]
    fn stat_parent_survives_a_command_name_with_parens_and_spaces() {
        assert_eq!(parse_stat_ppid("42 (a) b) S 7 42 42 0"), Some(7));
        assert_eq!(parse_stat_ppid("1 (init) S 0 1 1"), None);
        assert_eq!(parse_stat_ppid("garbage"), None);
    }

    /// The start time is the twentieth field after the command name, here
    /// 8828, whatever the name holds.
    #[test]
    fn stat_start_time_survives_a_command_name_with_parens_and_spaces() {
        let stat = "42 (a) b) S 7 42 42 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 8828 1000 50";
        assert_eq!(parse_stat_start(stat), Some(8828));
        assert_eq!(parse_stat_start("42 (x) S 7 42"), None, "too few fields");
        assert_eq!(parse_stat_start("garbage"), None);
    }

    /// A live process has a start time that holds across reads; one that
    /// has exited has none.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_live_process_keeps_its_start_stamp() {
        let own = std::process::id();
        assert!(start_stamp(own).is_some());
        assert_eq!(start_stamp(own), start_stamp(own));
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        assert_eq!(start_stamp(gone), None, "a reaped child");
    }

    #[cfg(unix)]
    #[test]
    fn this_process_has_a_parent_and_a_command_line() {
        let me = std::process::id();
        let parent = parent_pid(me).expect("a test process has a parent");
        assert!(has_ancestor(me, parent));
        assert!(has_ancestor(me, me));
        assert!(!argv(me).expect("own command line").is_empty());
        let started = start_time(me).expect("own start time");
        assert_eq!(start_time(me).as_deref(), Some(started.as_str()), "stable");
        assert_ne!(start_time(parent), Some(started), "another process differs");
    }
}
