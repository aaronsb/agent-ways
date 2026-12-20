// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! End-to-end smoke test for the watcher → channel → parse path.
//!
//! This is the bridge between the writer in `signal::write_broadcast`
//! and the reader in `watcher::spawn_watcher`; it's the one thing that
//! would catch wire-format drift between the two without a human
//! reading both files. We keep everything inside a temp `$HOME` so
//! the real message store stays untouched.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use attend_chat::{signal, watcher};

/// A fresh home, removed when the test ends.
struct TmpHome(PathBuf);

impl std::ops::Deref for TmpHome {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TmpHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn tmp_home() -> TmpHome {
    let p = std::env::temp_dir().join(format!(
        "attend-chat-it-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&p).unwrap();
    TmpHome(p)
}

fn recv_with_timeout(
    rx: &std::sync::mpsc::Receiver<watcher::Delivery>,
    timeout: Duration,
) -> Option<signal::Signal> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(d) => {
                if let Some(sig) = d.signal() {
                    return Some(sig);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
        }
    }
}

#[test]
fn write_broadcast_arrives_through_watcher() {
    let home = tmp_home();
    // Using `set_var` is !Send on some platforms; cargo runs
    // integration tests per file, and we only flip `HOME` here.
    std::env::set_var("HOME", &*home);
    // The attend cache follows XDG_CACHE_HOME and the message store
    // XDG_STATE_HOME: point both into the temp home too, so a runner's
    // own setting never reaches here.
    std::env::set_var("XDG_CACHE_HOME", home.join(".cache"));
    std::env::set_var("XDG_STATE_HOME", home.join(".local").join("state"));

    let (tx, rx) = std::sync::mpsc::channel::<watcher::Delivery>();
    // PR 3 made the watcher recursive over the whole signals base so
    // it picks up focus-group dirs + the directed-send inbox. The
    // integration path stays the same for broadcast, but we now pass
    // the base plus our own cwd's encoded name.
    let own_cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    watcher::spawn_watcher(signal::signals_base(), signal::encode_cwd(&own_cwd), String::new(), tx)
        .expect("watcher must initialise against a fresh temp dir");

    // Drain anything the backfill produced (should be nothing in a
    // fresh temp dir, but be defensive).
    while rx.try_recv().is_ok() {}

    let filename = signal::write_broadcast("hello integration test")
        .expect("write_broadcast must succeed");

    let sig = recv_with_timeout(&rx, Duration::from_secs(2))
        .expect("watcher must surface the write within 2s");
    assert_eq!(sig.message, "hello integration test");
    assert!(sig.from.starts_with("external:"));
    assert!(filename.ends_with(".signal"));
    assert!(sig.id.starts_with(sig.from.trim_start_matches("external:").split('@').next().unwrap_or("")));
}
