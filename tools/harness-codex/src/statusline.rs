// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Codex footer extension. Only the chosen local executable runs. The
//! resource snapshot supplies display data, never a command or arguments.
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const URI: &str = "ui://ways-statusline/footer";

fn input(state: &Value) -> Value {
    let t = &state["thread"];
    let cwd = &t["workspace"]["cwd"];
    let mut limits = json!({});
    for rate in state["account"]["rate_limits"].as_array().into_iter().flatten() {
        for key in ["primary_limit", "secondary_limit"] {
            let w = &rate[key];
            let name = match w["window_minutes"].as_i64() {
                Some(300) => "five_hour",
                Some(10080) => "seven_day",
                _ => continue,
            };
            if limits[name].is_null() {
                limits[name] = json!({"used_percentage":w["used_percent"],"resets_at":w["resets_at"]});
            }
        }
    }
    json!({"harness":"codex", "session_id":t["id"], "cwd":cwd,
        "workspace":{"current_dir":cwd,"project_dir":cwd}, "model":t["model"],
        "effort":{"level":t["model"]["reasoning_level"]}, "context_window":t["usage"]["context"],
        "rate_limits":limits, "agent":t["agent"], "fast_mode":t["model"]["service_tier"]=="fast"})
}

// The TUI accepts a UI tree, never terminal escape sequences. Keep visible
// text and line breaks, dropping terminal titles, control bytes and link URLs.
#[derive(Default)]
struct Footer(String);
impl vte::Perform for Footer {
    fn print(&mut self, c: char) {
        if !c.is_control() && self.0.len() < 15000 {
            self.0.push(c);
        }
    }
    fn execute(&mut self, byte: u8) {
        if byte == b'\n' {
            self.0.push('\n');
        }
    }
}

fn tree(bytes: &[u8]) -> Value {
    let mut visible = Footer::default();
    vte::Parser::new().advance(&mut visible, bytes);
    let lines: Vec<_> = visible
        .0
        .lines()
        .take(3)
        .filter(|l| !l.trim().is_empty())
        .map(|s| json!({"type":"text","children":[s.trim_end()]}))
        .collect();
    if lines.is_empty() {
        return Value::Null;
    }
    json!({"type":"col","props":{"gap":0},"children":lines})
}

fn render(script: &Path, state: &Value) -> Option<Value> {
    let data = input(state);
    let cwd = Path::new(data["cwd"].as_str()?);
    let id = data["session_id"].as_str()?;
    if !cwd.is_absolute()
        || id.is_empty()
        || id.len() > 128
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return None;
    }
    let mut cmd = Command::new(script);
    cmd.env_remove("CLAUDE_CODE_SESSION_ID")
        .env("CODEX_THREAD_ID", id)
        .env("WAYS_HARNESS", "codex")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    }
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd.spawn().ok()?;
    let stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = vec![];
        if serde_json::to_writer(stdin, &data).is_ok() && stdout.take(65536).read_to_end(&mut bytes).is_ok() {
            let _ = tx.send(bytes);
        }
    });
    let end = std::time::Instant::now() + Duration::from_secs(3);
    let bytes = rx.recv_timeout(Duration::from_secs(3)).ok();
    while bytes.is_some() && std::time::Instant::now() < end {
        if let Ok(Some(status)) = child.try_wait() {
            return status.success().then(|| tree(bytes.as_ref().unwrap()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    #[cfg(target_os = "linux")]
    // SAFETY: only the dedicated child process group created above.
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

fn respond(script: &Path, method: &str, p: &Value) -> Result<Value, i32> {
    Ok(match method {
        "initialize" => json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{},"resources":{}},
            "serverInfo":{"name":"ways-statusline","version":env!("CARGO_PKG_VERSION")}}),
        "ping" => json!({}),
        "tools/list" => json!({"tools":[{"name":"statusline","description":"Display the Ways footer",
            "inputSchema":{"type":"object","properties":{}},
            "_meta":{"openai/ui":{"entrypoints":[{"type":"statusline","resourceUri":URI}]}}}]}),
        "tools/call" if p["name"] == "statusline" => json!({"content":[{"type":"text","text":URI}]}),
        "resources/list" => json!({"resources":[{"name":"footer","uri":URI,"mimeType":"application/json"}]}),
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read" if p["uri"] == URI => {
            let state = &p["_meta"]["com.openai/codex-statusline-state"];
            let footer =
                render(script, state).unwrap_or_else(|| json!({"type":"text","children":["Ways status line unavailable"]}));
            json!({"contents":[{"uri":URI,"mimeType":"application/json","text":footer.to_string()}]})
        }
        "resources/read" | "tools/call" => return Err(-32602),
        _ => return Err(-32601),
    })
}

pub fn serve(script: &Path) -> io::Result<()> {
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let req: Value = serde_json::from_str(&line?).unwrap_or(Value::Null);
        let Some(id) = req.get("id") else { continue };
        let reply = match respond(script, req["method"].as_str().unwrap_or(""), &req["params"]) {
            Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
            Err(code) => json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":"Unsupported status line request"}}),
        };
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn terminal_controls_never_reach_the_footer() {
        use agent_theme::{ColorDepth, Painter, Role};
        let name = Painter::terminal(ColorDepth::Ansi16).paint(Role::Err, "Agent");
        let t = tree(format!("{name}\x1b]0;title\x07\nRepo").as_bytes());
        assert_eq!(t["children"][0]["children"][0], "Agent");
        assert_eq!(t["children"][1]["children"][0], "Repo");
    }
    #[test]
    fn snapshot_selects_native_thread_and_limit_windows() {
        let data = input(
            &json!({"thread":{"id":"native","workspace":{"cwd":"/here"},"model":{"reasoning_level":"high"}},
            "account":{"rate_limits":[{"secondary_limit":{"window_minutes":10080,"used_percent":31}}]}}),
        );
        assert_eq!(data["session_id"], "native");
        assert_eq!(data["workspace"]["current_dir"], "/here");
        assert_eq!(data["rate_limits"]["seven_day"]["used_percentage"], 31);
        assert_eq!(data["effort"]["level"], "high");
    }
}
