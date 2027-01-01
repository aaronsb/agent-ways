// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Drives the built binary over stdio in the order Claude Code sends.

use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn handshake_list_and_call_over_stdio() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ways-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn ways-mcp");
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ways_status","arguments":{}}}"#,
    ];
    child.stdin.take().unwrap().write_all((input.join("\n") + "\n").as_bytes()).unwrap();
    let out = child.wait_with_output().expect("ways-mcp exits when stdin closes");
    assert!(out.status.success());

    let replies: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("each line is one JSON-RPC message"))
        .collect();
    // Three requests, one notification: three replies, in order.
    let ids: Vec<i64> = replies.iter().map(|r| r["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [1, 2, 3]);
    assert!(replies[0]["result"]["capabilities"]["experimental"]["claude/channel"].is_object());
    let listed: Vec<&str> = replies[1]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(listed, ["ways_status", "ways_search", "ways_read", "ways_neighbors", "attend_reply", "attend_send", "attend_inbox", "attend_peers"]);
    let description = |name: &str| {
        let index = listed.iter().position(|n| *n == name).unwrap();
        replies[1]["result"]["tools"][index]["description"].as_str().unwrap()
    };
    assert!(description("attend_reply").contains("#open posts and DMs go directly to the sender"));
    assert!(description("attend_reply").contains("named channels stay in that channel"));
    assert!(description("attend_send").contains("posts publicly in #open"));
    assert_eq!(replies[2]["result"]["structuredContent"]["server"], "agent-ways");
}

/// A lookup tool over the wire, against a stand-in `ways` named by `WAYS_BIN`:
/// the result is the JSON `ways lookup` printed, as structured content, and a
/// failure comes back as `isError`.
#[cfg(unix)]
#[test]
fn a_lookup_tool_returns_what_ways_lookup_prints() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ways-mcp-stdio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("ways");
    std::fs::write(
        &stub,
        r#"#!/bin/sh
case "$*" in
  *" read "*) printf '{"contract":1,"error":"way d/off is disabled"}\n'; exit 1 ;;
  *) printf '{"contract":1,"lane":"en","candidates":[{"way":"d/w","route":"d > w","cosine":0.5,"share":0.9,"margin":0.1}]}\n' ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ways-mcp"))
        .env("WAYS_BIN", &stub)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn ways-mcp");
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ways_search","arguments":{"query":"commit"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"ways_read","arguments":{"id":"d/off"}}}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ways_read","arguments":{}}}"#,
    ];
    child.stdin.take().unwrap().write_all((input.join("\n") + "\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let replies: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();

    let found = &replies[0]["result"];
    assert_eq!(found["isError"], false);
    assert_eq!(found["structuredContent"]["candidates"][0]["way"], "d/w");
    assert!(found["structuredContent"].get("session").is_some(), "the result says which session it acted for");
    assert_eq!(replies[1]["result"]["isError"], true);
    assert_eq!(replies[1]["result"]["structuredContent"]["error"], "way d/off is disabled");
    assert_eq!(replies[2]["result"]["isError"], true, "a missing id never reaches ways");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Codex client's lookup names Codex to `ways`, for a thread nothing has
/// registered and for a call that names no thread. For another client the
/// nearest agent process decides, though no record names its session and it
/// inherits the other agent's variable. A shell named like the agent stands
/// in for its process.
#[cfg(unix)]
#[test]
fn a_lookup_names_the_agent_that_asked_without_a_session_record() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    let dir = std::env::temp_dir().join(format!("ways-mcp-harness-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("ways");
    std::fs::write(&stub, "#!/bin/sh\nprintf '{\"contract\":1,\"argv\":\"%s\"}\\n' \"$*\"\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ran = |agent: &str, client: &str, meta: &str| {
        let mut child = Command::new("bash")
            .arg0(agent)
            .args(["-c", "\"$0\"; true", env!("CARGO_BIN_EXE_ways-mcp")])
            .env("WAYS_BIN", &stub)
            .env("HOME", &dir)
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("CODEX_THREAD_ID", "thread-outer")
            .env("CLAUDE_CODE_SESSION_ID", "3f9a1c2e-0000-0000-0000-000000000000")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn ways-mcp");
        let input = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"{client}","version":"0"}}}}}}
{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"ways_read","arguments":{{"id":"research"}},"_meta":{meta}}}}}
"#
        );
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
        let reply: Value = serde_json::from_str(out.lines().nth(1).unwrap()).unwrap();
        reply["result"]["structuredContent"]["argv"].as_str().unwrap_or_else(|| panic!("{reply}")).to_string()
    };
    assert_eq!(ran("codex", "codex-mcp-client", r#"{"threadId":"019b1f7e-3c2a-7d41-9e8b-5a6f0c1d2e3f"}"#), "lookup --harness codex read -- research");
    assert_eq!(ran("codex", "codex-mcp-client", "{}"), "lookup --harness codex read -- research");
    assert_eq!(ran("claude", "claude-code", "{}"), "lookup --harness claude-code read -- research");
    assert_eq!(ran("codex", "another-client", "{}"), "lookup --harness codex read -- research");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The installed layout: `bin/ways-mcp` is a link to a binary elsewhere, and
/// `bin/ways` sits beside the link. The server finds `ways` from the path it was
/// launched by; resolving the link would look beside the target, where the
/// build's own real `ways` may sit and answer differently.
#[cfg(unix)]
#[test]
fn ways_is_found_beside_the_launch_link_with_no_override() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ways-mcp-launch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_ways-mcp"), bin.join("ways-mcp")).unwrap();
    let stub = bin.join("ways");
    std::fs::write(&stub, "#!/bin/sh\nprintf '{\"contract\":1,\"lane\":\"en\",\"candidates\":[{\"way\":\"beside/the/link\"}]}\\n'\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut child = Command::new(bin.join("ways-mcp"))
        .env_remove("WAYS_BIN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn ways-mcp through its link");
    let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ways_search","arguments":{"query":"x"}}}"#;
    child.stdin.take().unwrap().write_all(format!("{call}\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let reply: Value = serde_json::from_str(String::from_utf8(out.stdout).unwrap().lines().next().unwrap()).unwrap();
    assert_eq!(reply["result"]["structuredContent"]["candidates"][0]["way"], "beside/the/link", "{reply}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `ways` that never answers must not hold the server past the deadline: the
/// tool call returns an error and a ping sent behind it is answered.
#[cfg(unix)]
#[test]
fn a_hung_lookup_times_out_and_a_ping_behind_it_is_answered() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("ways-mcp-hang-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stub = dir.join("ways");
    std::fs::write(&stub, "#!/bin/sh\nexec sleep 60\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();

    let started = std::time::Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ways-mcp"))
        .env("WAYS_BIN", &stub)
        .env("WAYS_MCP_LOOKUP_TIMEOUT_MS", "500")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn ways-mcp");
    let input = [
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ways_read","arguments":{"id":"d/w"}}}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
    ];
    child.stdin.take().unwrap().write_all((input.join("\n") + "\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "held for {:?}", started.elapsed());
    let replies: Vec<Value> = String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(replies[0]["result"]["isError"], true);
    assert_eq!(replies[0]["result"]["structuredContent"]["error"], "the ways lookup timed out after 0.5s");
    assert_eq!(replies[1]["id"], 2, "the ping behind it was answered");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The server looks for a new Codex terminal when Codex starts it, and not
/// where attend is switched off: a session there joins no roster.
///
/// References:
/// - ADR-521 item 3: attend has its own switch.
#[cfg(target_os = "linux")]
#[test]
fn a_switched_off_attend_looks_for_no_codex_terminal() {
    use std::os::unix::fs::PermissionsExt;
    let home = std::env::temp_dir().join(format!("ways-mcp-discovery-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project = home.join("project");
    std::fs::create_dir_all(project.join(".agents")).unwrap();
    std::fs::create_dir_all(home.join("run")).unwrap();
    let server = home.join("ways-mcp");
    std::fs::copy(env!("CARGO_BIN_EXE_ways-mcp"), &server).unwrap();
    let adapter = home.join("agent-ways-codex");
    std::fs::write(&adapter, "#!/bin/sh\necho \"$1\" >> \"$(dirname \"$0\")/asked\"\necho null\n").unwrap();
    std::fs::set_permissions(&adapter, std::fs::Permissions::from_mode(0o755)).unwrap();
    let asked = |settings: &str| {
        std::fs::write(project.join(".agents/ways.yaml"), settings).unwrap();
        std::fs::remove_file(home.join("asked")).ok();
        let mut child = Command::new(&server)
            .current_dir(&project)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home)
            .env("XDG_RUNTIME_DIR", home.join("run"))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"codex-mcp-client","version":"0"}}}"#;
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, "{hello}").unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#).unwrap();
        let mut found = false;
        for _ in 0..60 {
            found = home.join("asked").exists();
            if found {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        drop(stdin);
        child.wait().unwrap();
        found
    };
    assert!(asked("attend: {listening: active}\n"), "the control: switched on, it looks");
    assert!(!asked("attend: {enabled: false, listening: active}\n"));
    std::fs::remove_dir_all(&home).unwrap();
}
