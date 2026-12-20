// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What agent-ways reads about the processes on this host.
//!
//! One process: its parent, its command line, the file it runs, when it
//! started and its working directory. Linux reads `/proc` directly; macOS
//! asks libproc and the `KERN_PROCARGS2` sysctl; other Unix systems, and
//! Linux with no `/proc` mounted, ask `ps`; Windows asks PowerShell.
//!
//! Every process: [`list_user_processes`] lists the current user's
//! processes with their command lines, through `/proc` on Linux, libproc on
//! macOS and `ps` on other Unix systems. [`ancestors`] names a process's
//! ancestry, so a caller can leave out the process that started it.
//!
//! This crate knows no harness. A caller that matches a process to a
//! harness passes the harness's program and package as data
//! ([`runs_program`]).
//!
//! References:
//! - ADR-520 item 3: the running-harness rule lists processes through this
//!   crate, and the readers moved here from `attend_presence::process`.

#[cfg(not(windows))]
use std::process::Command;

/// Local process namespace for comparing process identities. On Linux
/// the machine ID and PID namespace distinguish containers and hosts.
pub fn own_pid_domain() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let machine = std::fs::read_to_string("/etc/machine-id").ok()?;
        let ns = std::fs::read_link("/proc/self/ns/pid").ok()?;
        Some(format!("linux:{}:{}", machine.trim(), ns.to_string_lossy()))
    }
    #[cfg(not(target_os = "linux"))]
    None
}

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
pub fn parse_stat_ppid(stat: &str) -> Option<u32> {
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
pub fn parse_stat_start(stat: &str) -> Option<u64> {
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
        return Some(parse_cmdline(&raw));
    }
    argv_by_command(pid)
}

/// The arguments in a `/proc/<pid>/cmdline` buffer: NUL-separated, empty
/// ones dropped.
#[cfg(any(target_os = "linux", test))]
fn parse_cmdline(raw: &[u8]) -> Vec<String> {
    raw.split(|&b| b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect()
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
pub fn parse_procargs2(buf: &[u8]) -> Option<Vec<String>> {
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
pub fn parse_etime(s: &str) -> Option<u64> {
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

/// `s` with Windows separators made `/`.
pub fn unix_path(s: &str) -> String {
    s.replace('\\', "/")
}

/// The file name of `s`, without a Windows `.exe` or `.cmd`.
pub fn base_name(s: &str) -> String {
    let b = std::path::Path::new(&unix_path(s)).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    b.trim_end_matches(".exe").trim_end_matches(".cmd").to_string()
}

/// The script a node, bun or deno command line runs: the first argument
/// that is not an interpreter flag. `None` for any other program.
pub fn interpreted_script(args: &[String]) -> Option<String> {
    if !matches!(base_name(args.first()?).as_str(), "node" | "bun" | "deno") {
        return None;
    }
    args.iter().skip(1).find(|a| !a.starts_with('-')).map(|s| unix_path(s))
}

/// Whether a command line runs `program`, not one that merely mentions
/// it: the program's file name is `program`, or node, bun or deno runs a
/// script named so or one under the npm `package` (`<package>/bin/x.js`).
/// A helper with a longer name, such as `<program>-helper`, is not the
/// program. An empty `package` matches no script by package.
pub fn runs_program(args: &[String], program: &str, package: &str) -> bool {
    let Some(first) = args.first() else { return false };
    if base_name(first) == program {
        return true;
    }
    interpreted_script(args).is_some_and(|script| {
        base_name(&script).trim_end_matches(".js") == program || (!package.is_empty() && script.contains(&format!("{package}/")))
    })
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

/// `pid` and its ancestors, nearest first, up to and not past pid 1, at
/// most 64 of them.
pub fn ancestors(pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    let mut cur = pid;
    while out.len() < 64 && cur > 1 {
        match parent_pid(cur) {
            Some(ppid) if ppid != cur && !out.contains(&ppid) => {
                out.push(ppid);
                cur = ppid;
            }
            _ => break,
        }
    }
    out
}

/// One process whose real user is the current user's: its pid and its
/// command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub pid: u32,
    pub argv: Vec<String>,
}

/// Why the processes could not be listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListError(pub String);

impl std::fmt::Display for ListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ListError {}

/// The processes whose real user id is this process's real user id, with
/// their command lines, in pid order: the processes the user started, a
/// set-user-id program among them. Linux reads each process's real user id
/// from `/proc/<pid>/status` (and asks `ps` when `/proc` is not mounted);
/// macOS asks libproc for every pid and compares `pbi_ruid`; other Unix
/// systems ask `ps -U`, which selects by real user id too. A process whose command line cannot be
/// read, such as one that exited during the listing, is left out. Windows
/// has no listing and answers an error that says so.
pub fn list_user_processes() -> Result<Vec<Process>, ListError> {
    let mut out = list_impl()?;
    out.sort_by_key(|p| p.pid);
    out.dedup_by_key(|p| p.pid);
    Ok(out)
}

#[cfg(target_os = "linux")]
fn list_impl() -> Result<Vec<Process>, ListError> {
    if !proc_mounted() {
        return list_by_ps();
    }
    // SAFETY: getuid reads the caller's real user id and cannot fail.
    let uid = unsafe { libc::getuid() };
    let dir = std::fs::read_dir("/proc").map_err(|e| ListError(format!("reading /proc: {e}")))?;
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if real_uid(pid) != Some(uid) {
            continue;
        }
        let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else { continue };
        let argv = parse_cmdline(&raw);
        if !argv.is_empty() {
            out.push(Process { pid, argv });
        }
    }
    Ok(out)
}

/// The real user id of `pid`: the first number of the `Uid:` line of its
/// `/proc/<pid>/status`.
#[cfg(target_os = "linux")]
fn real_uid(pid: u32) -> Option<libc::uid_t> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    parse_real_uid(&status)
}

#[cfg(target_os = "linux")]
fn parse_real_uid(status: &str) -> Option<libc::uid_t> {
    status.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse().ok()
}

#[cfg(target_os = "macos")]
fn list_impl() -> Result<Vec<Process>, ListError> {
    // SAFETY: a null buffer asks for the number of pids only.
    let n = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if n <= 0 {
        return list_by_ps();
    }
    // Room for processes started between the two calls.
    let mut pids = vec![0 as libc::c_int; usize::try_from(n).unwrap_or(0) + 64];
    let bytes = libc::c_int::try_from(pids.len() * std::mem::size_of::<libc::c_int>()).unwrap_or(libc::c_int::MAX);
    // SAFETY: `pids` is writable for the `bytes` passed.
    let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if n <= 0 {
        return list_by_ps();
    }
    pids.truncate(usize::try_from(n).unwrap_or(0));
    // SAFETY: getuid reads the caller's real user id and cannot fail.
    let uid = unsafe { libc::getuid() };
    let mut out = Vec::new();
    for pid in pids.into_iter().filter_map(|p| u32::try_from(p).ok()).filter(|p| *p > 0) {
        if bsd_info(pid).map(|i| i.pbi_ruid) != Some(uid) {
            continue;
        }
        if let Some(argv) = procargs(pid).filter(|a| !a.is_empty()) {
            out.push(Process { pid, argv });
        }
    }
    Ok(out)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn list_impl() -> Result<Vec<Process>, ListError> {
    list_by_ps()
}

#[cfg(windows)]
fn list_impl() -> Result<Vec<Process>, ListError> {
    Err(ListError("listing processes is not implemented on this platform".into()))
}

/// `ps` for the current user's processes: the pid, then the command line
/// split on whitespace, so an argument holding a space is split too.
#[cfg(unix)]
fn list_by_ps() -> Result<Vec<Process>, ListError> {
    // SAFETY: getuid reads the caller's real user id and cannot fail.
    let uid = unsafe { libc::getuid() };
    let out = Command::new("ps")
        .args(["-ww", "-U", &uid.to_string(), "-o", "pid=", "-o", "args="])
        .output()
        .map_err(|e| ListError(format!("running ps: {e}")))?;
    if !out.status.success() {
        return Err(ListError(format!("ps exited with {}", out.status)));
    }
    Ok(parse_ps_listing(&String::from_utf8_lossy(&out.stdout)))
}

/// `ps -o pid= -o args=` output as processes; a line with no command line
/// is left out.
pub fn parse_ps_listing(text: &str) -> Vec<Process> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse::<u32>().ok()?;
            let argv: Vec<String> = words.map(str::to_string).collect();
            (!argv.is_empty()).then_some(Process { pid, argv })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ps_listing_reads_pid_and_command_line() {
        let text = "  12 /usr/bin/zsh -l\n  400 node /usr/lib/node_modules/x/bin/x.js run\n 7\nnot-a-pid foo\n";
        assert_eq!(
            parse_ps_listing(text),
            vec![
                Process { pid: 12, argv: vec!["/usr/bin/zsh".into(), "-l".into()] },
                Process { pid: 400, argv: vec!["node".into(), "/usr/lib/node_modules/x/bin/x.js".into(), "run".into()] },
            ]
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_status_file_gives_the_real_user_id() {
        assert_eq!(parse_real_uid("Name:\tx\nUid:\t1000\t0\t0\t0\nGid:\t1\n"), Some(1000));
        assert_eq!(parse_real_uid("Name:\tx\n"), None);
    }

    #[test]
    fn a_cmdline_buffer_splits_on_nul() {
        assert_eq!(parse_cmdline(b"/bin/sleep\x0030\x00"), vec!["/bin/sleep", "30"]);
        assert!(parse_cmdline(b"").is_empty());
    }

    #[test]
    fn a_program_is_told_from_a_command_line_that_mentions_it() {
        let v = |s: &[&str]| s.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert!(runs_program(&v(&["/opt/x/bin/tool", "run"]), "tool", "@acme/tool"));
        assert!(runs_program(&v(&["node", "/usr/lib/node_modules/@acme/tool/bin/cli.js"]), "tool", "@acme/tool"));
        assert!(runs_program(&v(&["node", "/usr/bin/tool"]), "tool", "@acme/tool"));
        assert!(!runs_program(&v(&["/opt/x/bin/tool-helper"]), "tool", "@acme/tool"));
        assert!(!runs_program(&v(&["bash", "-c", "tool run"]), "tool", "@acme/tool"));
        assert!(!runs_program(&v(&["node", "/srv/other/cli.js"]), "tool", ""));
        assert!(!runs_program(&[], "tool", "@acme/tool"));
    }

    #[cfg(unix)]
    #[test]
    fn this_process_s_ancestry_starts_with_itself_and_holds_its_parent() {
        let me = std::process::id();
        let chain = ancestors(me);
        assert_eq!(chain.first(), Some(&me));
        assert_eq!(chain.get(1).copied(), parent_pid(me));
    }

    /// The listing finds a child this test starts, by its pid and its
    /// command line, on every platform with a listing.
    #[cfg(unix)]
    #[test]
    fn the_listing_finds_this_test_s_own_child() {
        let mut child = std::process::Command::new("sleep").arg("30").spawn().expect("start sleep");
        let pid = child.id();
        let listed = list_user_processes();
        let _ = child.kill();
        let _ = child.wait();
        let listed = listed.expect("the current user's processes");
        let found = listed.iter().find(|p| p.pid == pid).unwrap_or_else(|| panic!("pid {pid} not listed"));
        assert_eq!(base_name(&found.argv[0]), "sleep", "{:?}", found.argv);
        assert_eq!(found.argv.last().map(String::as_str), Some("30"));
        assert!(listed.iter().any(|p| p.pid == std::process::id()), "this test's own process");
    }

    #[cfg(unix)]
    #[test]
    fn the_ps_fallback_finds_this_test_s_own_child() {
        let mut child = std::process::Command::new("sleep").arg("31").spawn().expect("start sleep");
        let pid = child.id();
        let listed = list_by_ps();
        let _ = child.kill();
        let _ = child.wait();
        let listed = listed.expect("ps lists the current user's processes");
        assert!(listed.iter().any(|p| p.pid == pid && p.argv.last().map(String::as_str) == Some("31")), "pid {pid} not listed");
    }
}
