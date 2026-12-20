// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A thin host asks the installed Attend process for one contribution.
//! It keeps the pipe open until hook-host has flushed the response. EOF
//! without an acknowledgement leaves the batch pending.
//!
//! References:
//! - ADR-420 item 5

use harness_api::{HarnessKind, HookEvent, HookEventKind, HookOutput};
use hook_host::{Deadline, Part};
use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub harness: HarnessKind,
    pub event: HookEvent,
    pub budget: usize,
}

struct Pending(Child);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.stdin.take();
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Pending {
    fn acknowledge(mut self, deadline: Deadline) -> io::Result<()> {
        self.0.stdin.take().unwrap().write_all(b"offered\n")?;
        while !deadline.passed() {
            if let Some(status) = self.0.try_wait()? {
                return if status.success() { Ok(()) } else { Err(io::Error::other(status.to_string())) };
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}

fn request(call: Request, deadline: Deadline) -> io::Result<Part> {
    let bin = std::env::current_exe()?.with_file_name(format!("attend{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Command::new(bin);
    for d in harness_api::REGISTRY {
        cmd.env_remove(d.session_var);
    }
    let mut pending = Pending(cmd.args(["session", "hook"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?);
    writeln!(pending.0.stdin.as_mut().unwrap(), "{}", serde_json::to_string(&call)?)?;
    let mut line = String::new();
    io::BufReader::new(pending.0.stdout.take().unwrap().take(128 * 1024)).read_line(&mut line)?;
    let block_reason: Option<String> = serde_json::from_str(&line)?;
    let mut out = HookOutput::new(call.budget);
    out.block_reason = block_reason;
    Ok(Part::with_commit(out, move || {
        if let Err(e) = pending.acknowledge(deadline) {
            hook_host::log("attend-hooks", e);
        }
    }))
}

pub fn operation(harness: HarnessKind, event: &HookEvent, deadline: &Deadline, budget: usize) -> Part {
    let empty = || Part::new(HookOutput::new(budget));
    if !matches!(event.kind, HookEventKind::SessionStart { .. } | HookEventKind::Stop { .. }) {
        return empty();
    }
    request(Request { harness, event: event.clone(), budget }, *deadline).unwrap_or_else(|e| {
        hook_host::log("attend-hooks", e);
        empty()
    })
}
