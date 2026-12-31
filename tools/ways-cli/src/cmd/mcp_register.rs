// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Registration of the agent-ways MCP server with Claude Code (ADR-501).
//!
//! A user-scope MCP server lives in Claude Code's `.claude.json`, which
//! settings.json cannot declare. Running sessions rewrite that file, so every
//! change goes through Claude Code's own CLI (`claude mcp add-json` and
//! `claude mcp remove`, user scope); only the "is it current?" check reads the
//! file directly.
//!
//! The file sits beside the default target, `~/.claude.json` for `~/.claude`,
//! and inside any other target: Claude Code resolves it as
//! `$CLAUDE_CONFIG_DIR/.claude.json` when that variable is set. Every target
//! registers the app's `ways-mcp` by its absolute path
//! ([`crate::paths::bin_root`]), so an update reaches the registration in
//! place, and a registration of a gen1 `<target>/bin/ways-mcp` link is
//! replaced.
//!
//! Registration never fails a reconcile: a missing `claude` binary, a missing
//! `ways-mcp` build, or a failed CLI call is reported and the rest proceeds.
//!
//! References:
//! - ADR-519 item 3: the binaries live at one stable path in the app.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The name Claude Code knows the server by; tools appear as
/// `mcp__agent-ways__<tool>`.
pub const SERVER: &str = "agent-ways";

/// What to do about one target's registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Registered with the command wanted: nothing to do.
    Current,
    Add,
    /// Registered with another `ways-mcp` path (a moved install): replace.
    Replace,
    /// An `agent-ways` entry that runs something other than `ways-mcp`: the
    /// operator's own, left alone.
    Foreign(String),
    Remove,
    /// Nothing registered and nothing to add or remove.
    Absent,
}

fn is_ours(command: &str) -> bool {
    Path::new(command).file_stem().and_then(|s| s.to_str()) == Some("ways-mcp")
}

pub fn plan_converge(existing: Option<&str>, desired: &str) -> Step {
    match existing {
        None => Step::Add,
        Some(cmd) if cmd == desired => Step::Current,
        Some(cmd) if is_ours(cmd) => Step::Replace,
        Some(cmd) => Step::Foreign(cmd.to_string()),
    }
}

pub fn plan_withdraw(existing: Option<&str>) -> Step {
    match existing {
        None => Step::Absent,
        Some(cmd) if is_ours(cmd) => Step::Remove,
        Some(cmd) => Step::Foreign(cmd.to_string()),
    }
}

/// The `CLAUDE_CONFIG_DIR` to run the CLI under, and the directory whose
/// config file it writes. Claude Code reads `$CLAUDE_CONFIG_DIR/.claude.json`,
/// or `~/.claude.json` when the variable is unset. The default target runs
/// without it, unless the operator's own environment already points it at
/// that target.
fn config_for(dest_root: &Path, default_root: &Path, inherited: Option<&Path>) -> (Option<PathBuf>, PathBuf) {
    let same = super::reconcile::same_path;
    if same(dest_root, default_root) && !inherited.is_some_and(|d| same(d, dest_root)) {
        (None, default_root.parent().unwrap_or(default_root).to_path_buf())
    } else {
        (Some(dest_root.to_path_buf()), dest_root.to_path_buf())
    }
}

pub(crate) fn config_dir(dest_root: &Path, default_root: &Path) -> (Option<PathBuf>, PathBuf) {
    let inherited = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    config_for(dest_root, default_root, inherited.as_deref())
}

/// The file Claude Code reads in `dir`: a legacy `.config.json` wins when one
/// exists, as it does for Claude Code.
fn config_file(dir: &Path) -> PathBuf {
    let legacy = dir.join(".config.json");
    if legacy.is_file() {
        legacy
    } else {
        dir.join(".claude.json")
    }
}

/// The command the registered `agent-ways` entry runs, if any.
fn registered_command(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).ok()?;
    json.get("mcpServers")?.get(SERVER)?.get("command")?.as_str().map(str::to_string)
}

fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        p.is_file()
    }
}

/// The `claude` binary: `WAYS_CLAUDE_BIN` when set (tests; none when it
/// names no file), else the first
/// executable `claude` on PATH.
pub(crate) fn claude_bin() -> Option<PathBuf> {
    // Tests name a stand-in; one that is not there means no `claude`.
    if let Some(p) = std::env::var_os("WAYS_CLAUDE_BIN") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    on_path("claude", std::env::var_os("PATH").as_deref())
}

/// The first executable `name` in the directories of `path`, a PATH value.
pub(crate) fn on_path(name: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?).map(|d| d.join(name)).find(|p| is_executable(p))
}

fn run_claude(claude: &Path, config_dir: Option<&Path>, args: &[&str]) -> Result<(), String> {
    claude_stdout(claude, config_dir, args).map(|_| ())
}

/// How long one `claude` call may run before it is killed. The calls are
/// local (the CLI's own config files and a folder marketplace), so a call
/// past this is hung, and a repair must not hang with it.
pub(crate) const CLAUDE_TIMEOUT: Duration = Duration::from_secs(60);

/// Run the `claude` CLI under `config_dir` (unset for the default target) and
/// answer its stdout, or its stderr when it fails or times out.
pub(crate) fn claude_stdout(claude: &Path, config_dir: Option<&Path>, args: &[&str]) -> Result<String, String> {
    // Claude also inspects the caller's project during plugin removal.
    // From $HOME that project includes ~/.claude/settings.json, even
    // when CLAUDE_CONFIG_DIR names another home. Run user operations
    // from the installed binary directory, outside the caller's project.
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin = exe.parent().ok_or("Cannot locate Ways binary directory")?;
    let mut cmd = Command::new(std::path::absolute(claude).map_err(|e| e.to_string())?);
    cmd.current_dir(bin).args(args);
    match config_dir {
        Some(d) => cmd.env("CLAUDE_CONFIG_DIR", d),
        None => cmd.env_remove("CLAUDE_CONFIG_DIR"),
    };
    super::proc::output_within(cmd, CLAUDE_TIMEOUT).map_err(|e| e.to_string())
}

/// Register `server`, the app's `ways-mcp`, for an enabled target. Returns a
/// line to report, or `None` when nothing changed.
pub fn converge(server: &Path, dest_root: &Path, default_root: &Path, dry_run: bool) -> Option<String> {
    if !server.exists() {
        return Some(format!("mcp: {SERVER} not registered: {} is not built", server.display()));
    }
    let desired = server.to_string_lossy().to_string();
    let (config_dir, dir) = config_dir(dest_root, default_root);
    let file = config_file(&dir);
    let step = plan_converge(registered_command(&file).as_deref(), &desired);
    let verb = match &step {
        Step::Current => return None,
        Step::Foreign(cmd) => {
            return Some(format!(
                "mcp: {} already names an `{SERVER}` server running {cmd}; left as it is",
                file.display()
            ))
        }
        Step::Add => "register",
        Step::Replace => "re-register",
        Step::Remove | Step::Absent => unreachable!("converge plans no removal"),
    };
    if dry_run {
        return Some(format!("mcp: would {verb} {SERVER} → {desired}"));
    }
    let Some(claude) = claude_bin() else {
        return Some(format!("mcp: {SERVER} not registered: `claude` is not on PATH; re-run `ways manage repair --commit` once it is"));
    };
    let spec = serde_json::json!({ "type": "stdio", "command": desired, "args": [] }).to_string();
    let result = (|| {
        if step == Step::Replace {
            run_claude(&claude, config_dir.as_deref(), &["mcp", "remove", "--scope", "user", SERVER])?;
        }
        run_claude(&claude, config_dir.as_deref(), &["mcp", "add-json", "--scope", "user", SERVER, &spec])
    })();
    Some(match result {
        Ok(()) => format!("mcp: {verb}ed {SERVER} → {desired}"),
        // Registered in a file this check did not read (a variant name some
        // builds use): Claude Code has it, so there is nothing to do.
        Err(e) if e.contains("already exists") => {
            format!("mcp: {SERVER} is registered in a config file other than {}; left as it is", file.display())
        }
        Err(e) => format!("mcp: ⚠ could not {verb} {SERVER}: {e}"),
    })
}

/// Remove the server's registration from a disabled target, when it is ours.
pub fn withdraw(dest_root: &Path, default_root: &Path, dry_run: bool) -> Option<String> {
    let (config_dir, dir) = config_dir(dest_root, default_root);
    let file = config_file(&dir);
    match plan_withdraw(registered_command(&file).as_deref()) {
        Step::Absent | Step::Foreign(_) => None,
        _ if dry_run => Some(format!("mcp: would remove {SERVER}")),
        _ => {
            let Some(claude) = claude_bin() else {
                return Some(format!(
                    "mcp: ⚠ {SERVER} left registered in {}: `claude` is not on PATH",
                    file.display()
                ));
            };
            Some(match run_claude(&claude, config_dir.as_deref(), &["mcp", "remove", "--scope", "user", SERVER]) {
                Ok(()) => format!("mcp: removed {SERVER}"),
                Err(e) => format!("mcp: ⚠ could not remove {SERVER}: {e}"),
            })
        }
    }
}

/// The command the registration for `dest_root` names once a committed run
/// has converged it to `server` (`Some`) or withdrawn it (`None`): what
/// [`converge`] or [`withdraw`] leaves, read without running either. A step
/// that needs `claude` leaves the registration as it is when there is none.
/// A `claude` that is present is assumed to succeed; when its call fails,
/// the commit leaves the registration as it was and differs from this.
pub fn registered_after(server: Option<&Path>, dest_root: &Path, default_root: &Path) -> Option<String> {
    let existing = status(dest_root, default_root);
    let can_run = claude_bin().is_some();
    match server {
        Some(server) if server.exists() => {
            let desired = server.to_string_lossy().to_string();
            match plan_converge(existing.as_deref(), &desired) {
                Step::Add | Step::Replace if can_run => Some(desired),
                _ => existing,
            }
        }
        Some(_) => existing,
        None => match plan_withdraw(existing.as_deref()) {
            Step::Remove if can_run => None,
            _ => existing,
        },
    }
}

/// For `ways status`: the command registered for `dest_root`, if any.
pub fn status(dest_root: &Path, default_root: &Path) -> Option<String> {
    registered_command(&config_file(&config_dir(dest_root, default_root).1))
}

/// Whether the registered `agent-ways` entry runs a `ways-mcp`, from
/// whichever install.
pub fn runs_ways_mcp(dest_root: &Path, default_root: &Path) -> bool {
    status(dest_root, default_root).as_deref().is_some_and(is_ours)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converge_adds_keeps_replaces_and_respects_foreign_entries() {
        let want = "/t/bin/ways-mcp";
        assert_eq!(plan_converge(None, want), Step::Add);
        assert_eq!(plan_converge(Some(want), want), Step::Current);
        assert_eq!(plan_converge(Some("/old/bin/ways-mcp"), want), Step::Replace);
        assert_eq!(plan_converge(Some("/usr/bin/node"), want), Step::Foreign("/usr/bin/node".into()));
    }

    #[test]
    fn withdraw_removes_only_ours() {
        assert_eq!(plan_withdraw(None), Step::Absent);
        assert_eq!(plan_withdraw(Some("/t/bin/ways-mcp")), Step::Remove);
        assert_eq!(plan_withdraw(Some("/usr/bin/node")), Step::Foreign("/usr/bin/node".into()));
    }

    #[test]
    fn default_target_uses_the_home_file_and_no_config_dir() {
        let home = Path::new("/home/u/.claude");
        assert_eq!(config_for(home, home, None), (None, PathBuf::from("/home/u")));
        let other = Path::new("/work/claude-b");
        assert_eq!(config_for(other, home, None), (Some(other.to_path_buf()), other.to_path_buf()));
    }

    #[test]
    fn an_inherited_config_dir_naming_the_default_target_is_honoured() {
        let home = Path::new("/home/u/.claude");
        assert_eq!(config_for(home, home, Some(home)), (Some(home.to_path_buf()), home.to_path_buf()));
        // One naming somewhere else leaves the default target's file alone.
        assert_eq!(config_for(home, home, Some(Path::new("/elsewhere"))), (None, PathBuf::from("/home/u")));
    }

    #[test]
    fn a_legacy_config_file_is_the_one_read() {
        let dir = std::env::temp_dir().join(format!("ways-mcp-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(config_file(&dir), dir.join(".claude.json"));
        std::fs::write(dir.join(".config.json"), "{}").unwrap();
        assert_eq!(config_file(&dir), dir.join(".config.json"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reads_the_registered_command() {
        let dir = std::env::temp_dir().join(format!("ways-mcp-register-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join(".claude.json");
        assert_eq!(registered_command(&f), None);
        std::fs::write(&f, r#"{"mcpServers":{"agent-ways":{"type":"stdio","command":"/t/bin/ways-mcp","args":[]}}}"#).unwrap();
        assert_eq!(registered_command(&f).as_deref(), Some("/t/bin/ways-mcp"));
        std::fs::write(&f, r#"{"mcpServers":{"other":{"command":"x"}}}"#).unwrap();
        assert_eq!(registered_command(&f), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
