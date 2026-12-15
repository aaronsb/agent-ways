// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What attend reads about another process: its parent and its command
//! line. Linux reads `/proc` directly; other Unix systems ask `ps`, and
//! Windows asks PowerShell.

#[cfg(not(windows))]
use std::process::Command;

/// Whether `/proc` is mounted. Without it (a minimal container), Linux
/// asks `ps` like the other Unix systems.
#[cfg(target_os = "linux")]
fn proc_mounted() -> bool {
    std::path::Path::new("/proc/self/stat").exists()
}

/// The parent pid of `pid`, or `None` when it cannot be read.
pub fn parent_pid(pid: u32) -> Option<u32> {
    #[cfg(target_os = "linux")]
    if proc_mounted() {
        return parse_stat_ppid(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?);
    }
    parent_pid_by_command(pid)
}

/// The fourth field of `/proc/<pid>/stat`. The second field, the command
/// name, is in parentheses and may itself hold spaces or `)`, so the
/// fields are counted from the last `)`.
#[cfg(any(target_os = "linux", test))]
fn parse_stat_ppid(stat: &str) -> Option<u32> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse::<u32>().ok().filter(|&p| p > 0)
}

/// When `pid` started, as a number that stays the same for the process's
/// life and differs for a later process given the same pid, read without
/// starting a process: field 22 of `/proc/<pid>/stat` on Linux (clock
/// ticks since boot), and the start time in microseconds from
/// `proc_pidinfo` on macOS. `None` when the process is gone, `/proc` is
/// not mounted, or the platform has no reader. [`start_time`] is the
/// string form a process key holds, read the same way on Linux.
pub fn start_stamp(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        parse_stat_start(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        bsd_info(pid).map(|i| i.pbi_start_tvsec * 1_000_000 + i.pbi_start_tvusec)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// The twenty-second field of `/proc/<pid>/stat`, the start time in clock
/// ticks since boot, counted from the last `)` as [`parse_stat_ppid`]
/// counts.
#[cfg(any(target_os = "linux", test))]
fn parse_stat_start(stat: &str) -> Option<u64> {
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse::<u64>().ok()
}

#[cfg(not(windows))]
fn parent_pid_by_command(pid: u32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    if let Some(info) = bsd_info(pid) {
        return Some(info.pbi_ppid).filter(|&p| p > 0);
    }
    let output = Command::new("ps").args(["-p", &pid.to_string(), "-o", "ppid="]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout).trim().parse::<u32>().ok().filter(|&p| p > 0)
}

#[cfg(windows)]
fn parent_pid_by_command(pid: u32) -> Option<u32> {
    let script = format!("(Get-CimInstance Win32_Process -Filter 'ProcessId={pid}').ParentProcessId");
    let output = powershell(&script)?;
    output.trim().parse::<u32>().ok().filter(|&p| p > 0)
}

/// The `proc_bsdinfo` of `pid`, read with `proc_pidinfo`, which needs no
/// child process.
#[cfg(target_os = "macos")]
fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
    // SAFETY: `info` is a zeroed proc_bsdinfo, and its size is passed, so
    // the call writes within it.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let n = unsafe { libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, std::ptr::from_mut(&mut info).cast(), size) };
    (n == size).then_some(info)
}

/// The file name of the executable `pid` runs, or `None` when it cannot be
/// read: `/proc/<pid>/exe` on Linux, `proc_pidpath` on macOS. A binary
/// replaced since it started still names its old file.
pub fn exe_name(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(name.strip_suffix(" (deleted)").unwrap_or(&name).to_string())
    }
    #[cfg(target_os = "macos")]
    {
        let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: `buf` is writable for the length passed.
        let n = unsafe { libc::proc_pidpath(pid as libc::c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        let path = std::path::PathBuf::from(String::from_utf8_lossy(&buf).into_owned());
        Some(path.file_name()?.to_string_lossy().into_owned())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// The command line of `pid` as arguments, or `None` when the process is
/// gone or cannot be read. Linux reads `/proc/<pid>/cmdline` and macOS the
/// `KERN_PROCARGS2` sysctl, both exactly, so an argument holding a space
/// stays whole. Other Unix systems, and macOS for a process the sysctl
/// refuses (another user's), split `ps -ww` output on whitespace. On
/// Windows the one argument is the executable's path.
pub fn argv(pid: u32) -> Option<Vec<String>> {
    #[cfg(target_os = "linux")]
    if proc_mounted() {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        return Some(
            raw.split(|&b| b == 0)
                .filter(|s| !s.is_empty())
                .map(|s| String::from_utf8_lossy(s).into_owned())
                .collect(),
        );
    }
    argv_by_command(pid)
}

#[cfg(not(windows))]
fn argv_by_command(pid: u32) -> Option<Vec<String>> {
    #[cfg(target_os = "macos")]
    if let Some(args) = procargs(pid) {
        return Some(args);
    }
    let out = Command::new("ps").args(["-ww", "-p", &pid.to_string(), "-o", "args="]).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).split_whitespace().map(str::to_string).collect())
}

/// The `KERN_PROCARGS2` buffer of `pid`, sized by `KERN_ARGMAX` as `ps`
/// sizes it. The kernel refuses another user's process unless the caller
/// is root.
#[cfg(target_os = "macos")]
fn procargs(pid: u32) -> Option<Vec<String>> {
    let mut argmax: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: `argmax` is writable for the `size` bytes passed, and no new
    // value is set.
    let ret = unsafe { libc::sysctl(mib.as_mut_ptr(), 2, std::ptr::from_mut(&mut argmax).cast(), &mut size, std::ptr::null_mut(), 0) };
    if ret != 0 {
        return None;
    }
    let mut buf = vec![0u8; usize::try_from(argmax).ok()?];
    let mut size = buf.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, libc::c_int::try_from(pid).ok()?];
    // SAFETY: `buf` is writable for the `size` bytes passed, and no new
    // value is set.
    let ret = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, buf.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    if ret != 0 {
        return None;
    }
    parse_procargs2(buf.get(..size)?)
}

/// The arguments in a `KERN_PROCARGS2` buffer: `argc` as a native `int`,
/// the executable's path, NUL padding, then `argc` NUL-terminated arguments,
/// with the environment after them.
#[cfg(any(target_os = "macos", test))]
fn parse_procargs2(buf: &[u8]) -> Option<Vec<String>> {
    let argc = usize::try_from(i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &buf[4..];
    let rest = &rest[rest.iter().position(|&b| b == 0)?..];
    let rest = &rest[rest.iter().position(|&b| b != 0)?..];
    let args: Vec<String> = rest.split(|&b| b == 0).take(argc).map(|s| String::from_utf8_lossy(s).into_owned()).collect();
    (!args.is_empty()).then_some(args)
}

#[cfg(windows)]
fn argv_by_command(pid: u32) -> Option<Vec<String>> {
    let path = powershell(&format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).Path"))?;
    let path = path.trim();
    (!path.is_empty()).then(|| vec![path.to_string()])
}

#[cfg(windows)]
fn powershell(script: &str) -> Option<String> {
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The working directory of `pid`, or `None` when it cannot be read.
/// Linux reads the `/proc/<pid>/cwd` link; other Unix systems ask `lsof`.
pub fn cwd(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    if proc_mounted() {
        return std::fs::read_link(format!("/proc/{pid}/cwd")).ok().map(|p| p.to_string_lossy().into_owned());
    }
    cwd_by_command(pid)
}

#[cfg(not(windows))]
fn cwd_by_command(pid: u32) -> Option<String> {
    // `-b` skips the kernel calls that can block on a hung network mount;
    // `-w` drops the warnings `-b` then prints.
    let out = Command::new("lsof").args(["-b", "-w", "-a", "-p", &pid.to_string(), "-d", "cwd", "-Fn"]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().find_map(|l| l.strip_prefix('n').map(str::to_string))
}

#[cfg(windows)]
fn cwd_by_command(_pid: u32) -> Option<String> {
    None
}

/// This host's name, as a process key records it: the characters a file
/// name takes everywhere (letters, digits, `.`, `-`, `_`), others made `_`.
/// `unknown` where the name cannot be read.
pub fn host_name() -> String {
    use std::sync::OnceLock;
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let raw = read_host_name().unwrap_or_default();
        let name: String = raw.trim().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
        if name.is_empty() { "unknown".into() } else { name }
    })
    .clone()
}

#[cfg(unix)]
fn read_host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: the buffer is writable for its whole length, and the name is
    // read up to the first NUL inside it.
    let ret = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if ret != 0 {
        return None;
    }
    let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
    Some(String::from_utf8_lossy(&buf[..end]).into_owned())
}

#[cfg(not(unix))]
fn read_host_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok()
}

/// When `pid` started, as a time, or `None` when it cannot be read. Linux
/// reads `/proc`; other Unix systems ask `ps` for the elapsed time, to the
/// second; Windows answers `None`.
pub fn started_at(pid: u32) -> Option<std::time::SystemTime> {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    #[cfg(target_os = "linux")]
    if proc_mounted() {
        let ticks: u64 = start_time(pid)?.parse().ok()?;
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let boot: u64 = stat.lines().find_map(|l| l.strip_prefix("btime "))?.trim().parse().ok()?;
        // SAFETY: sysconf reads a constant of the system.
        let hz = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        let hz = u64::try_from(hz).ok().filter(|h| *h > 0)?;
        return Some(UNIX_EPOCH + Duration::from_secs(boot) + Duration::from_millis(ticks * 1000 / hz));
    }
    #[cfg(unix)]
    {
        let out = Command::new("ps").args(["-p", &pid.to_string(), "-o", "etime="]).output().ok()?;
        let elapsed = parse_etime(String::from_utf8_lossy(&out.stdout).trim())?;
        SystemTime::now().checked_sub(Duration::from_secs(elapsed))
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, SystemTime::now(), UNIX_EPOCH, Duration::ZERO);
        None
    }
}

/// `ps -o etime` as seconds: `[[dd-]hh:]mm:ss`.
#[cfg(unix)]
fn parse_etime(s: &str) -> Option<u64> {
    let (days, rest) = match s.split_once('-') {
        Some((d, r)) => (d.parse::<u64>().ok()?, r),
        None => (0, s),
    };
    let parts: Vec<u64> = rest.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let secs = match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => return None,
    };
    Some(days * 86_400 + secs)
}

/// Whether a process holds `pid`. A cheap test before [`start_time`]: on Unix
/// a signal-0 `kill`, which asks `ps` nothing; elsewhere the start time is
/// read.
pub fn is_running(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
        // SAFETY: signal 0 delivers nothing; the call only checks the pid.
        let ret = unsafe { libc::kill(pid, 0) };
        ret == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(not(unix))]
    {
        start_time(pid).is_some()
    }
}

/// When `pid` started, as an opaque string that differs between two
/// processes that had the same pid. `None` when the process is gone.
pub fn start_time(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")]
    if proc_mounted() {
        return start_stamp(pid).map(|t| t.to_string());
    }
    start_time_by_command(pid)
}

#[cfg(not(windows))]
fn start_time_by_command(pid: u32) -> Option<String> {
    let out = Command::new("ps").args(["-p", &pid.to_string(), "-o", "lstart="]).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join("_");
    (out.status.success() && !s.is_empty()).then_some(s)
}

#[cfg(windows)]
fn start_time_by_command(pid: u32) -> Option<String> {
    let s = powershell(&format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).StartTime.Ticks"))?;
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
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

fn unix_path(s: &str) -> String {
    s.replace('\\', "/")
}

/// The file name of `s`, without a Windows `.exe` or `.cmd`.
fn base_name(s: &str) -> String {
    let b = std::path::Path::new(&unix_path(s)).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    b.trim_end_matches(".exe").trim_end_matches(".cmd").to_string()
}

/// The script a node, bun or deno command line runs: the first argument
/// that is not an interpreter flag. `None` for any other program.
fn interpreted_script(args: &[String]) -> Option<String> {
    if !matches!(base_name(args.first()?).as_str(), "node" | "bun" | "deno") {
        return None;
    }
    args.iter().skip(1).find(|a| !a.starts_with('-')).map(|s| unix_path(s))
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
    let Some(program) = args.first() else { return false };
    if base_name(program) == d.program {
        return true;
    }
    interpreted_script(args).is_some_and(|script| {
        base_name(&script).trim_end_matches(".js") == d.program || script.contains(&format!("{}/", d.package))
    })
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

/// Whether `ancestor` is in `pid`'s ancestry, `pid` itself included,
/// within 15 hops.
pub fn has_ancestor(pid: u32, ancestor: u32) -> bool {
    let mut cur = pid;
    for _ in 0..15 {
        if cur == ancestor {
            return true;
        }
        if cur <= 1 {
            break;
        }
        match parent_pid(cur) {
            Some(ppid) if ppid != cur => cur = ppid,
            _ => break,
        }
    }
    false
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
