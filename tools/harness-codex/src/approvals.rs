// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! User-initiated review only. Use Codex's own hook inventory and config
//! service as its TUI does. No hooks.state file edits or computed hashes.
//! See codex-rs/tui/src/hooks_rpc.rs in Codex 0.179.0.
//!
//! References:
//! - ADR-520 item 4

use crate::activation::EVENTS;
use serde_json::{json, Value};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;

type Result<T> = std::result::Result<T, String>;
const PLUGIN: &str = "agent-ways@agent-ways";

struct Client {
    child: Child,
    replies: Receiver<Value>,
    seq: u64,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Client {
    fn open(home: &Path) -> Result<Self> {
        let mut child = Command::new("codex")
            .arg("app-server")
            .current_dir(home)
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Starting Codex: {e}"))?;
        let stdout = child.stdout.take().unwrap();
        let (send, replies) = sync_channel(8);
        std::thread::spawn(move || {
            for line in io::BufReader::new(stdout).lines().map_while(std::result::Result::ok) {
                let Ok(msg) = serde_json::from_str::<Value>(&line) else { break };
                if msg.get("id").is_some() && send.send(msg).is_err() {
                    break;
                }
            }
        });
        let mut client = Self { child, replies, seq: 0 };
        client.rpc("initialize",json!({"clientInfo":{"name":"agent_ways_review","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}))?;
        client.send(json!({"method":"initialized"}))?;
        Ok(client)
    }

    fn send(&mut self, message: Value) -> Result<()> {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").map_err(|_| "Codex closed the connection".into())
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        self.send(json!({"id":self.seq,"method":method,"params":params}))?;
        let msg =
            self.replies.recv_timeout(Duration::from_secs(15)).map_err(|_| format!("No Codex response to {method}"))?;
        if msg["id"] != self.seq || msg.get("method").is_some() || msg.get("error").is_some() {
            return Err(format!("Codex refused {method}. Check /hooks."));
        }
        msg.get("result").cloned().ok_or_else(|| format!("Missing {method} response"))
    }

    fn snapshot(&mut self, home: &Path, command: &str) -> Result<Snapshot> {
        let config = home.join("config.toml");
        if config.is_symlink() {
            return Err("Review symlinked config in Codex /hooks".into());
        }
        let cfg = self.rpc("config/read", json!({"includeLayers":true}))?;
        let version = cfg["layers"]
            .as_array()
            .and_then(|layers| {
                layers.iter().find(|l| {
                    l["name"]["type"] == "user"
                        && l["name"]["profile"].is_null()
                        && l["name"]["file"].as_str().map(Path::new) == Some(config.as_path())
                })
            })
            .and_then(|l| l["version"].as_str())
            .ok_or("No matching user config version")?
            .to_owned();
        let inventory = self.rpc("hooks/list", json!({"cwds":[home]}))?;
        let hooks = inventory["data"][0]["hooks"].as_array().ok_or("No Codex hook inventory")?;
        Ok(Snapshot { version, hooks: validate(hooks, home, command)? })
    }
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    version: String,
    hooks: Vec<Value>,
}

fn validate(hooks: &[Value], home: &Path, command: &str) -> Result<Vec<Value>> {
    let mut ours: Vec<_> = hooks.iter().filter(|h| h["pluginId"] == PLUGIN).cloned().collect();
    let root = home.join("plugins/cache/agent-ways/agent-ways");
    if ours.len() != EVENTS.len() {
        return Err("Expected the five installed agent-ways hooks. Check /hooks.".into());
    }
    ours.sort_by_key(|h| h["eventName"].as_str().unwrap_or_default().to_owned());
    let mut keys = std::collections::HashSet::new();
    let mut events = std::collections::HashSet::new();
    for h in &ours {
        let event = h["eventName"].as_str().unwrap_or_default();
        let key = h["key"].as_str().unwrap_or_default();
        let source = Path::new(h["sourcePath"].as_str().unwrap_or_default());
        let Some(native) = EVENTS.iter().find(|name| {
            let mut chars = name.chars();
            format!("{}{}", chars.next().unwrap().to_ascii_lowercase(), chars.as_str()) == event
        }) else {
            return Err("Unknown hook event. Check /hooks.".into());
        };
        let name = native.chars().enumerate().fold(String::new(), |mut name, (i, c)| {
            if i > 0 && c.is_ascii_uppercase() {
                name.push('_');
            }
            name.push(c.to_ascii_lowercase());
            name
        });
        let expected_key = format!("{PLUGIN}:hooks/hooks.json:{name}:0:0");
        if !events.insert(event)
            || !keys.insert(key)
            || key != expected_key
            || !source.starts_with(&root)
            || !source.ends_with("hooks/hooks.json")
            || source.parent().and_then(Path::parent).and_then(Path::parent) != Some(root.as_path())
            || h["source"] != "plugin"
            || h["isManaged"] != false
            || h["handlerType"] != "command"
            || h["command"] != command
            || !h["matcher"].is_null()
            || h["async"] != false
            || h["timeoutSec"] != 10
            || h["enabled"] != true
            || !h["currentHash"].as_str().is_some_and(|hash| !hash.is_empty())
            || !matches!(h["trustStatus"].as_str(), Some("trusted" | "untrusted" | "modified"))
        {
            return Err("Unexpected, disabled or managed plugin hook. Inspect it in Codex /hooks.".into());
        }
    }
    Ok(ours)
}

fn edits(before: &Snapshot, now: &Snapshot, selected: &[usize]) -> Result<Value> {
    if before != now {
        return Err("Config or hooks changed during review. Review again.".into());
    }
    let mut values = serde_json::Map::new();
    for &n in selected {
        let hook = before.hooks.get(n).ok_or("Unknown hook")?;
        if hook["trustStatus"] == "trusted" {
            continue;
        }
        values
            .insert(hook["key"].as_str().ok_or("Missing hook key")?.to_owned(), json!({"trusted_hash":hook["currentHash"]}));
    }
    if values.is_empty() {
        return Err("No pending hooks selected".into());
    }
    Ok(json!({"edits":[{"keyPath":"hooks.state","value":values,"mergeStrategy":"upsert"}],
        "expectedVersion":before.version,"reloadUserConfig":true}))
}

/// Reject the entire line on a typo, before opening a client to write trust.
fn selection(line: &str, count: usize) -> Option<Vec<usize>> {
    if line.trim().is_empty() {
        return Some(vec![]);
    }
    let mut selected = Vec::new();
    for group in line.split(',') {
        if group.trim().is_empty() {
            return None;
        }
        for word in group.split_whitespace() {
            let n = word.parse::<usize>().ok()?.checked_sub(1)?;
            if n >= count {
                return None;
            }
            if !selected.contains(&n) {
                selected.push(n);
            }
        }
    }
    Some(selected)
}

fn read_selection(mut input: impl BufRead, mut output: impl Write, count: usize) -> io::Result<Vec<usize>> {
    loop {
        write!(output, "Enter the hook numbers you trust, separated by commas or spaces, or Enter to skip: ")?;
        output.flush()?;
        let mut line = String::new();
        input.read_line(&mut line)?;
        if let Some(selected) = selection(&line, count) {
            return Ok(selected);
        }
        writeln!(output, "Nothing saved. Enter numbers from 1 to {count}, such as 1,3 or 1 3.")?;
    }
}

/// Both input and output must belong to the operator. No bulk approval
/// option, replayable token or CLI argument can stand in for this prompt.
pub fn run(review: bool) -> Result<()> {
    if review && !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        return Err("Hook review requires an interactive terminal".into());
    }
    let home = PathBuf::from(std::env::var_os("CODEX_HOME").ok_or("Missing CODEX_HOME")?)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = exe.parent().and_then(Path::parent).ok_or("Cannot locate app")?;
    let command = activation_core::template::Roots::of_app(app).command(&format!("{{bin}}/{}", crate::HOST_NAME));
    if command.chars().any(char::is_control) {
        return Err("Invalid control character in hook command".into());
    }
    let before = Client::open(&home)?.snapshot(&home, &command)?;
    println!("Codex user hooks in {home:?} for {PLUGIN}");
    for (i, h) in before.hooks.iter().enumerate() {
        println!("  {}. {}  {}  {}", i + 1, h["eventName"].as_str().unwrap(), h["trustStatus"].as_str().unwrap(), command);
        println!("     Source {}", h["sourcePath"]);
        if review {
            println!("     Fingerprint {}", h["currentHash"]);
        }
    }
    if !review || before.hooks.iter().all(|h| h["trustStatus"] == "trusted") {
        return Ok(());
    }
    println!("These commands can run outside the sandbox across projects in this home. Updates can replace the binary at this path.");
    let selected = read_selection(io::stdin().lock(), io::stdout().lock(), before.hooks.len()).map_err(|e| e.to_string())?;
    if selected.is_empty() {
        return Ok(());
    }
    let mut client = Client::open(&home)?;
    let now = client.snapshot(&home, &command)?;
    let params = edits(&before, &now, &selected)?;
    client.rpc("config/batchWrite", params)?;
    drop(client);
    let after = Client::open(&home)?.snapshot(&home, &command)?;
    for n in selected {
        let h = &after.hooks[n];
        if h["key"] != before.hooks[n]["key"]
            || h["currentHash"] != before.hooks[n]["currentHash"]
            || h["trustStatus"] != "trusted"
        {
            return Err("Could not confirm saved trust in a fresh Codex process. Check /hooks.".into());
        }
    }
    println!("Codex confirmed the selected hooks for this user home.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_one_line_with_spaces_commas_or_both() {
        for line in ["1,2,3,4,5", "1 2 3 4 5", " 1, 2 3,4, 5,5\r\n"] {
            assert_eq!(selection(line, 5), Some(vec![0, 1, 2, 3, 4]));
        }
        assert_eq!(selection("4", 5), Some(vec![3]));
        assert_eq!(selection("  ", 5), Some(vec![]));
    }

    #[test]
    fn a_bad_line_retries_without_carrying_over_any_choices() {
        for bad in ["0", "1,6", "1,x", "1-3", "1,,2", "1, ", ",1"] {
            let input = format!("{bad}\n3,5\n");
            let mut output = Vec::new();
            assert_eq!(read_selection(input.as_bytes(), &mut output, 5).unwrap(), vec![2, 4]);
            assert!(String::from_utf8(output).unwrap().contains("Nothing saved"));
        }
        for input in ["", "1,x\n", "1,0\n\n"] {
            assert!(read_selection(input.as_bytes(), io::sink(), 5).unwrap().is_empty());
        }
    }

    fn sample() -> Vec<Value> {
        [
            ("preToolUse", "pre_tool_use"),
            ("postToolUse", "post_tool_use"),
            ("sessionStart", "session_start"),
            ("userPromptSubmit", "user_prompt_submit"),
            ("stop", "stop"),
        ]
        .iter()
        .map(|(event, key)| {
            json!({
                "key":format!("{PLUGIN}:hooks/hooks.json:{key}:0:0"),
                "sourcePath":"/test/plugins/cache/agent-ways/agent-ways/version/hooks/hooks.json",
                "pluginId":PLUGIN, "source":"plugin", "command":"command", "eventName":event,
                "trustStatus":"untrusted","currentHash":format!("snapshot-{event}"),
                "handlerType":"command","enabled":true,"isManaged":false,"async":false,"timeoutSec":10
            })
        })
        .collect()
    }

    #[test]
    fn only_reviewed_entries_of_this_bundle_can_be_submitted() {
        let mut input = sample();
        input.push(json!({"source":"user","key":"personal"}));
        let hooks = validate(&input, Path::new("/test"), "command").unwrap();
        let snapshot = Snapshot { hooks, version: "version-1".into() };
        let write = edits(&snapshot, &snapshot, &[1, 3]).unwrap();
        let map = write["edits"][0]["value"].as_object().unwrap();
        assert_eq!(write["expectedVersion"], "version-1");
        assert_eq!(write["edits"][0]["mergeStrategy"], "upsert");
        assert_eq!(map.len(), 2);
        for n in [1, 3] {
            let h = &snapshot.hooks[n];
            assert_eq!(map[h["key"].as_str().unwrap()]["trusted_hash"], h["currentHash"]);
        }
        assert!(edits(&snapshot, &snapshot, &[]).is_err());
        assert!(edits(&snapshot, &snapshot, &[0, 5]).is_err());
        let mut next = Snapshot { hooks: snapshot.hooks.clone(), version: "version-2".into() };
        assert!(edits(&snapshot, &next, &[1]).is_err());
        next.version = snapshot.version.clone();
        next.hooks[1]["currentHash"] = json!("replaced");
        assert!(edits(&snapshot, &next, &[1]).is_err());
    }

    #[test]
    fn unexpected_commands_keys_sources_and_disabled_hooks_fail_closed() {
        for (field, value) in [
            ("command", json!("different")),
            ("key", json!("user-hook")),
            ("source", json!("user")),
            ("enabled", json!(false)),
            ("isManaged", json!(true)),
            ("eventName", json!("stop")),
            ("matcher", json!("unexpected")),
            ("currentHash", json!(null)),
        ] {
            let mut input = sample();
            input[0][field] = value;
            assert!(validate(&input, Path::new("/test"), "command").is_err(), "{field}");
        }
        assert!(validate(&sample(), Path::new("/other"), "command").is_err());
    }
}
