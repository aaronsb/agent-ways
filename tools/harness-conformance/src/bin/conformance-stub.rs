// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! A stub harness program for the conformance suite. It records each call
//! and answers from a state file, as a harness's own command line would:
//! marketplaces, extensions and named entries. `serve` runs until killed,
//! as a running harness session does; `spawn` runs a command as its child,
//! so that command has a harness process among its ancestors; and
//! `activation spec` prints a test subject's spec, as a host does.
//!
//! The state lives in `$STUB_STATE/state.json` and each call is appended to
//! `$STUB_STATE/calls.log`. With `$STUB_CONFIG` set, adding an extension
//! also records an approval of its hook in that TOML file, as a harness
//! that writes its own configuration while it runs would.

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn state_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("STUB_STATE").unwrap_or_else(|| ".".into()))
}

fn load() -> Map<String, Value> {
    std::fs::read_to_string(state_dir().join("state.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save(state: &Map<String, Value>) {
    std::fs::write(state_dir().join("state.json"), Value::Object(state.clone()).to_string()).expect("write the stub's state");
}

fn table<'a>(state: &'a mut Map<String, Value>, name: &str) -> &'a mut Map<String, Value> {
    state.entry(name).or_insert_with(|| json!({})).as_object_mut().expect("an object")
}

fn listing(state: &Map<String, Value>, name: &str, key: &str, value: &str) -> String {
    let items: Vec<Value> = state.get(name).and_then(Value::as_object).into_iter().flatten().map(|(k, v)| json!({ key: k, value: v })).collect();
    json!({ "items": items }).to_string()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap_or_else(|e| fail(&format!("reading {}: {e}", p.display())))).unwrap_or_else(|e| fail(&format!("parsing {}: {e}", p.display())))
}

fn fail(msg: &str) -> ! {
    eprintln!("conformance-stub: {msg}");
    std::process::exit(1)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if std::env::var_os("STUB_STATE").is_some() {
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(state_dir().join("calls.log")).expect("open the call log");
        use std::io::Write;
        let _ = writeln!(log, "{}", args.join(" "));
    }
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut state = load();
    match a.as_slice() {
        ["--version"] => println!("conformance-stub 9.9.9"),
        ["serve"] => loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
        },
        ["spawn", cmd, rest @ ..] => {
            let status = std::process::Command::new(cmd).args(rest).status().unwrap_or_else(|e| fail(&e.to_string()));
            std::process::exit(status.code().unwrap_or(1));
        }
        ["activation", "spec", "--protocol", p, "--subject", subject, "--root", root] => {
            if *p != "1" {
                eprintln!("conformance-stub speaks protocol 1, not {p}");
                std::process::exit(2);
            }
            // The name this stub was run by, which a test's spec names, and
            // not the file a link resolves to.
            let me = PathBuf::from(std::env::args_os().next().expect("a program name"));
            let env = harness_conformance::Env::at(Path::new(root), &me);
            let s = harness_conformance::subjects().into_iter().find(|s| s.name() == *subject).unwrap_or_else(|| fail("no such subject"));
            println!("{}", serde_json::to_string(&s.spec(&env, harness_conformance::Variant::Base)).expect("a spec serializes"));
        }
        ["market", "list"] => println!("{}", listing(&state, "markets", "name", "path")),
        ["market", "add", dir] => {
            let name = read_json(&Path::new(dir).join("market.json"))["name"].as_str().unwrap_or_else(|| fail("no marketplace name")).to_string();
            table(&mut state, "markets").insert(name, json!(dir));
            save(&state);
        }
        ["market", "remove", name] => {
            table(&mut state, "markets").shift_remove(*name);
            save(&state);
        }
        ["ext", "list"] => println!("{}", listing(&state, "exts", "id", "version")),
        ["ext", "add" | "update", listed] => {
            let (id, market) = listed.split_once('@').unwrap_or_else(|| fail("an extension is id@marketplace"));
            let dir = state.get("markets").and_then(|m| m.get(market)).and_then(Value::as_str).unwrap_or_else(|| fail("no such marketplace")).to_string();
            let version = read_json(&Path::new(&dir).join(id).join("plugin.json"))["version"].clone();
            table(&mut state, "exts").insert(listed.to_string(), version);
            save(&state);
            if let Some(config) = std::env::var_os("STUB_CONFIG") {
                let mut text = std::fs::read_to_string(&config).unwrap_or_default();
                let header = format!("[hooks.state.\"{listed}:Stop:0:0\"]");
                if !text.contains(&header) {
                    text.push_str(&format!("\n{header}\ntrusted_hash = \"stub\"\n"));
                    std::fs::write(&config, text).expect("record the approval");
                }
            }
        }
        ["ext", "remove", listed] => {
            table(&mut state, "exts").shift_remove(*listed);
            save(&state);
        }
        ["mcp", "get", name] => match state.get("named").and_then(|m| m.get(*name)) {
            Some(v) => println!("{}", json!({ "server": v })),
            None => fail("not found"),
        },
        ["mcp", "add", name, value] => {
            let v: Value = serde_json::from_str(value).unwrap_or_else(|e| fail(&e.to_string()));
            table(&mut state, "named").insert(name.to_string(), v);
            save(&state);
        }
        ["mcp", "remove", name] => {
            table(&mut state, "named").shift_remove(*name);
            save(&state);
        }
        other => fail(&format!("unexpected call {other:?}")),
    }
}
