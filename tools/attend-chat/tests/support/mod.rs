// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A fixture home for a test binary that wants one of its own: `HOME` and
//! the XDG directories point into a temp directory set up once, before any
//! test reads them, and removed when the process exits. A test whose
//! frames must not move with other tests' writes lives in its own file,
//! which cargo runs as its own process with its own fixture.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

static ROOT: OnceLock<PathBuf> = OnceLock::new();

/// The fixture's root, made on first call, with `setup` run against the
/// signals base once the environment points at it.
pub fn fixture(name: &str, setup: impl FnOnce(&Path)) -> &'static Path {
    let mut setup = Some(setup);
    ROOT.get_or_init(|| {
        let root = attend_presence::session::fixture_temp_dir().join(format!("attend-chat-{name}-{}", std::process::id()));
        // A project under the fixture home would resolve to a checkout's
        // root if the root sat under a managed worktree: fail here, naming
        // the path, rather than as a screen that shows the wrong agents.
        assert!(
            attend_presence::session::origin_kept(&root.join("home")),
            "fixture root {} sits under a managed worktree (/.claude/worktrees/), so session identity would resolve \
             its projects to the checkout's root; make fixtures under attend_presence::session::fixture_temp_dir() (#902)",
            root.display()
        );
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The chat names its project by the working directory, whose path is
        // resolved. macOS reaches its temporary folder through a link.
        let root = ways_core::util::strip_verbatim(&std::fs::canonicalize(&root).unwrap());
        for d in ["home", "config", "cache", "state", "data"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
        std::env::set_var("XDG_STATE_HOME", root.join("state"));
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        std::env::set_var("USER", "aaron");
        send_at_once(&root);
        remove_at_exit();
        let base = attend_chat::signal::signals_base();
        std::fs::create_dir_all(&base).unwrap();
        (setup.take().expect("set up once"))(&base);
        root
    })
}

/// `attend.chat.send_delay: 0` in the fixture's attend file: Enter sends at
/// once, as it did before the delay. A test of the delay sets its own
/// ([`attend_chat::app::Chat::send_delay`]).
pub fn send_at_once(dir: &Path) {
    attend_chat::settings::set("send_delay", "0", &attend_config::user_path(), dir).expect("the fixture's attend file takes the delay");
}

/// Keep `session` live for the whole run: its heartbeat is dated an hour
/// ahead, which liveness reads as fresh however long the run takes. A test
/// binary with no live session (an empty bus) leaves it unused.
#[allow(dead_code)]
pub fn pin_alive(session: &str) {
    attend_presence::heartbeat::touch(session).unwrap();
    let file = std::fs::File::options().write(true).open(attend_presence::heartbeat::heartbeat_path(session)).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
}

/// Give the session behind `from` a name at `cwd`, as a listening
/// session's sensor host does: a registry row in the fixture's cache, the
/// bare name for the first session there and a suffix for the next. A
/// session with no row shows as its nickname and a short session id, so a
/// test whose agents chat by name gives them rows. A sender that is no
/// Claude session is left alone.
///
/// References:
/// - ADR-129, amendment of 2026-11-24: only a session with a row has a name.
#[allow(dead_code)]
pub fn hold_name(from: &str, cwd: &str) {
    if let Some(sid) = from.strip_prefix("claude:") {
        let registry = attend_instances::Registry::with_liveness(attend_presence::cache::dir().join("instances"), |_| true);
        registry.register(cwd, sid).expect("the fixture's registry takes the row");
    }
}

/// Put Claude Code session `sid` on attend's roster at `cwd`, as its
/// adapter's registration does. Its lease is dated an hour back, so its
/// heartbeat alone says whether it is live, as it did when the chat read
/// session records.
///
/// References:
/// - ADR-420 item 4: attend-chat's sessions read attend's registry.
#[allow(dead_code)]
pub fn seat(sid: &str, cwd: &str) {
    attend_presence::registry::Registry::user()
        .register(harness_api::HarnessKind::ClaudeCode, sid, cwd)
        .expect("the fixture's registry takes the session");
    let lease = attend_presence::cache::dir().join("leases").join(sid);
    let file = std::fs::File::options().write(true).open(lease).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
}

#[cfg(unix)]
fn remove_at_exit() {
    extern "C" fn remove() {
        if let Some(root) = ROOT.get() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    // SAFETY: `remove` is a plain function with no arguments, as atexit
    // takes; it touches only the static set before the process exits.
    unsafe {
        libc::atexit(remove);
    }
}

#[cfg(not(unix))]
fn remove_at_exit() {}
