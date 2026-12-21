// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Apply only the selected home. A project cannot nominate a renderer.
use super::{fail, Out};
use activation_core::codec::Doc;
use agent_settings::{
    exit,
    schema::LayerScope,
    writer::{write_atomic, Lock},
    Layer,
};
use harness_api::{activation::Format, HarnessKind, StatusLine};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use ways_core::{
    config::{Config, Target},
    paths, settings,
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long)]
    harness: HarnessKind,
    /// Enabled configuration home. Required when more than one matches.
    #[arg(long)]
    target: Option<PathBuf>,
    /// Write the previewed settings
    #[arg(long)]
    commit: bool,
}

pub fn run(args: Args) -> Out {
    apply(&args).map_err(|e| fail(exit::REJECTED, e.to_string()))
}

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn renderer(target: &Target) -> Result<Option<PathBuf>> {
    let file = settings::FILE;
    let layers = [
        Layer::read(&settings::SCHEMA, "user", file, LayerScope::User, &paths::user_config()),
        Layer::read(&settings::SCHEMA, "target", file, LayerScope::Target, &target.config_path()),
    ];
    for layer in &layers {
        if let Some(problem) = layer.findings.iter().find(|f| {
            f.unit
                .as_deref()
                .is_none_or(|s| s == "ways" || s == format!("harnesses.{}", target.harness_name()))
        }) {
            return Err(problem.to_string().into());
        }
    }
    let registry = super::registry();
    let read = |name: &str| -> Result<String> {
        let key = registry.lookup(name).ok_or("unknown status line setting")?;
        let resolved = agent_settings::load::resolve(key.spec, &key.bound, &layers);
        Ok(resolved
            .value
            .as_ref()
            .and_then(|v| v.as_str())
            .ok_or("invalid status line path")?
            .to_owned())
    };
    let mut choice = read(&format!("harnesses.{}.statusline.path", target.harness_name()))?;
    if choice == "inherit" {
        choice = read("ways.statusline")?;
    }
    let path = match choice.as_str() {
        "native" => return Ok(None),
        "example" => paths::data_root().join("statusline.sh"),
        s if s.starts_with("~/") => ways_core::util::home_dir().join(&s[2..]),
        s => PathBuf::from(s),
    };
    if !path.is_absolute() || !path.is_file() || choice.chars().any(char::is_control) {
        return Err(format!("Expected an absolute status line executable, got {}", path.display()).into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.metadata()?.permissions().mode() & 0o111 == 0 {
            return Err(format!("{} is not executable", path.display()).into());
        }
    }
    Ok(Some(path))
}

fn project(doc: &mut Doc, mode: StatusLine, script: Option<&Path>, adapter: &Path) -> Result<()> {
    match mode {
        StatusLine::Command => {
            if let Some(script) = script {
                doc.set("/statusLine/type", json!("command"));
                doc.set(
                    "/statusLine/command",
                    json!(agent_tui::tree::quote(script.to_str().ok_or("non-UTF8 path")?)),
                );
            } else {
                doc.remove("/statusLine");
            }
        }
        StatusLine::McpResource => {
            if let Some(script) = script {
                doc.set("/features/tui_extensions_statusline", Value::Bool(true));
                doc.set("/mcp_servers/ways-statusline/command", json!(adapter));
                doc.set("/mcp_servers/ways-statusline/args", json!(["statusline", script]));
                doc.set("/mcp_servers/ways-statusline/enabled", Value::Bool(true));
                doc.set(
                    "/tui/status_line_provider",
                    json!({"server":"ways-statusline","tool":"statusline"}),
                );
            } else {
                doc.set("/tui/status_line_provider", json!("default"));
                doc.remove("/mcp_servers/ways-statusline");
            }
        }
    }
    Ok(())
}

fn location(kind: HarnessKind) -> Result<(StatusLine, &'static str, Format)> {
    let mode = kind.registered().statusline.ok_or("No status line adapter")?;
    let (filename, format) = match mode {
        StatusLine::Command => ("settings.json", Format::Json),
        StatusLine::McpResource => ("config.toml", Format::Toml),
    };
    Ok((mode, filename, format))
}

struct Plan {
    script: Option<PathBuf>,
    text: String,
    before: Value,
    doc: Doc,
}

impl Plan {
    fn changed(&self) -> bool {
        self.before != self.doc.view()
    }
}

/// Compare the saved selection with a home's native settings. Neither
/// inspecting the screen nor previewing this change runs the script.
fn plan(target: &Target, path: &Path) -> Result<Plan> {
    let kind = target.harness_kind().ok_or("Unknown harness")?;
    let (mode, _, format) = location(kind)?;
    let script = renderer(target)?;
    let text = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        other => other?,
    };
    let mut doc = Doc::parse(format, &text, path)?;
    let before = doc.view();
    if !before.is_object() {
        return Err("Expected a configuration object".into());
    }
    let adapter = std::env::current_exe()?.with_file_name(format!(
        "{}{}",
        kind.registered().host.ok_or("no adapter")?,
        std::env::consts::EXE_SUFFIX
    ));
    if mode == StatusLine::McpResource && script.is_some() && !adapter.is_file() {
        return Err(format!("Missing status line adapter {}", adapter.display()).into());
    }
    project(&mut doc, mode, script.as_deref(), &adapter)?;
    Ok(Plan {
        script,
        text,
        before,
        doc,
    })
}

pub(super) fn native_path(target: &Target) -> Option<PathBuf> {
    let (_, filename, _) = location(target.harness_kind()?).ok()?;
    Some(target.dir().join(filename))
}

pub(super) fn inspect(target: &Target) -> (&'static str, String) {
    let Some(path) = native_path(target) else {
        return ("unsupported", String::new());
    };
    match plan(target, &path) {
        Ok(plan) => {
            let state = if plan.changed() { "needs apply" } else { "in sync" };
            let script = plan
                .script
                .as_deref()
                .map_or_else(|| "native".into(), |p| p.display().to_string());
            (state, format!("Saved renderer · {script}"))
        }
        Err(e) => ("check setup", e.to_string()),
    }
}

fn apply(args: &Args) -> Result<()> {
    let (_, filename, _) = location(args.harness)?;
    let homes = Config::user_homes(|t| t.dir().join(filename).is_file())?;
    let target_dir = args
        .target
        .as_ref()
        .map(|p| Target::of(p.display().to_string(), args.harness).dir());
    let mut found = homes
        .iter()
        .filter(|t| t.harness_kind() == Some(args.harness) && target_dir.as_ref().is_none_or(|dir| t.matches_dir(dir)));
    let target = found
        .next()
        .ok_or("No matching enabled home. Check ways manage target list.")?;
    if found.next().is_some() {
        return Err("Select one home with --target DIR".into());
    }
    let path = target.dir().join(filename);
    let path = if path.is_symlink() { path.canonicalize()? } else { path };
    let _lock = args.commit.then(|| Lock::acquire(&path)).transpose()?;
    let plan = plan(target, &path)?;
    let changed = plan.changed();
    let Plan {
        script,
        text,
        before,
        doc,
    } = plan;
    println!(
        "{} · {} · {}",
        args.harness,
        path.display(),
        script.as_ref().map_or("native".into(), |s| s.display().to_string())
    );
    if !changed {
        println!("Already configured");
        return Ok(());
    }
    for ptr in [
        "/statusLine/command",
        "/features/tui_extensions_statusline",
        "/tui/status_line_provider",
        "/mcp_servers/ways-statusline/command",
        "/mcp_servers/ways-statusline/args",
        "/mcp_servers/ways-statusline/enabled",
    ] {
        if before.pointer(ptr) != doc.get(ptr).as_ref() {
            println!("  {ptr} -> {}", doc.get(ptr).unwrap_or(Value::Null));
        }
    }
    if args.commit {
        if std::fs::read_to_string(&path).unwrap_or_default() != text {
            return Err("Configuration changed during preview. Retry.".into());
        }
        write_atomic(&path, format!("{}\n", doc.render().trim_end()))?;
        println!("Updated. Restart the harness to load the change.");
    } else {
        println!("Preview only. Apply with --commit.");
    }
    Ok(())
}
