// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The guided flows of the settings screens: activating agent-ways in harness
//! homes (install tab) and setting it up in a project (ways tab). Both
//! read only until their commands are applied: discovery reads directory
//! listings and file existence, and the activation preview uses the target
//! add command with --what-if, which touches nothing. Finishing queues the commands on the
//! launching tab, so they meet its review like any other pending item.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use agent_tui::flow::{Candidate, Flow, Out, PLine, Tone, Verb};
use agent_tui::tree::quote;

use super::build::tilde;
use super::homes::{activation_slot, allow_running, force_command, force_warning, identity, inventory, Discovery, Home};
use harness_api::HarnessKind;
use crate::config::Target;

type Preview = Rc<dyn Fn(&Path, HarnessKind) -> String>;

/// Where discovery looks and how a plan is fetched, so tests can point both
/// at a fixture.
#[derive(Clone)]
pub struct Env {
    pub home: PathBuf,
    pub xdg_config: PathBuf,
    pub discovery: Discovery,
    pub extra: std::sync::Arc<Vec<PathBuf>>,
    pub targets: Vec<Target>,
    /// The Claude config directory whose `projects/` lists sessions.
    pub claude: PathBuf,
    pub project: PathBuf,
    pub plan: Preview,
}

/// The flow an `Arg::Flow` action names.
pub fn flow(env: &Env, name: &str) -> Option<Flow> {
    match name {
        "activate" => Some(activate_flow(env)),
        "manual" => Some(activate_flow(env).enter_path()),
        "setup" => Some(setup_flow(env)),
        _ => None,
    }
}

/// A typed path: `~` and `~/x` expand, anything else is taken as given.
pub(super) fn expand(text: &str, home: &Path) -> PathBuf {
    match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(text),
    }
}

fn candidate(row: &Home, home: &Path) -> Candidate {
    let (badge, tone, pickable) = match (row.issue, row.enabled) {
        (Some(why), _) => (why, Tone::Err, false),
        (None, Some(true)) => ("enabled", Tone::Ok, false),
        (None, Some(false)) => ("disabled", Tone::Warn, true),
        (None, None) => ("available", Tone::Accent, true),
    };
    let mut c = Candidate::new(identity(&row.dir).display().to_string(), row.label(home), &row.source, badge, tone);
    c.pickable = pickable;
    c
}

/// The path identifies the selection. Keep its verified harness with it
/// throughout the preview and confirmation, including typed paths.
pub fn activate_flow(env: &Env) -> Flow {
    let rows = inventory(env);
    let homes = Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()));
    let remember = {
        let homes = homes.clone();
        let home = env.home.clone();
        move |r: Home| {
            let c = candidate(&r, &home);
            if let Some(k) = r.kind {
                homes.borrow_mut().entry(c.id.clone()).or_insert((k, r.enabled));
            }
            c
        }
    };
    let candidates = rows.into_iter().map(&remember).collect();
    let preview = homes.clone();
    let options = homes.clone();
    let plan = env.plan.clone();
    let home = env.home.clone();
    Flow::new(
        "Install Ways + Attend in agent homes",
        true,
        candidates,
        move |picks| {
            let mut lines = Vec::new();
            for c in picks {
                let (kind, _) = preview.borrow()[&c.id];
                lines.push(PLine::new(Verb::Heading, &c.label));
                lines.extend(parse_plan(&plan(Path::new(&c.id), kind)));
            }
            lines
        },
        move |picks, on| {
            let mut checks = on.iter();
            picks.iter().map(|c| {
                let (kind, enabled) = homes.borrow()[&c.id];
                let force = allow_running(kind) && checks.next() == Some(&true);
                let arg = quote(&c.id);
                let mut out = if force {
                    let label = if enabled == Some(false) { "force enable" } else { "force install" };
                    Out::new(label, force_command(&arg, kind), true)
                } else if enabled == Some(false) {
                    Out::new("enable", format!("ways manage target enable {arg} --commit"), true)
                } else {
                    Out::new("install", format!("ways manage target add {arg} --harness {kind} --commit"), true)
                };
                if allow_running(kind) {
                    out.slot = Some(activation_slot(kind, Path::new(&c.id)));
                }
                out
            }).collect()
        },
    )
    .checks_for(move |picks| {
        let homes = options.borrow();
        let running: Vec<_> = picks.iter().filter(|c| allow_running(homes[&c.id].0)).collect();
        let mut names: Vec<&str> = running.iter().map(|c| homes[&c.id].0.registered().name).collect();
        names.dedup();
        (force_warning(&names.join(" or ")), running.iter().map(|c| format!("Force {}", c.label)).collect())
    })
    .other(move |text| {
        let dir = expand(text.trim(), &home);
        remember(Home::checked(dir, "typed path".into(), None, None))
    })
    .notes(
        "Space selects homes. Use the last row to check a directory.",
        "Read-only preview. Close the selected agents before applying.",
        "Finish queues setup. Press w to review, a to apply, then review permissions.",
    )
}

/// Strip colour sequences, which the table printer adds on a terminal.
fn strip_ansi(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for e in chars.by_ref() {
                if e.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `ways manage target plan` output as styled lines: each root by its verb
/// (linked is kept, link adds, relink replaces, refused is refused), then the
/// settings merge by its verb (kept, add, replace, REMOVE). A refused root
/// carries the note that `--force` moves the real path aside. The text is
/// the lifecycle report shape (ADR-511): a title `<command>: <dir>`, ruled
/// section headers, and a mark before each line, which the verb replaces.
pub fn parse_plan(text: &str) -> Vec<PLine> {
    const MARKS: [&str; 8] = ["=", "+", "↑", "⚠", "-", "·", "*", "→"];
    let mut out: Vec<PLine> = Vec::new();
    let mut refused_root = false;
    let (mut table, mut settings_pending) = (false, false);
    for raw in text.lines() {
        let line = strip_ansi(raw);
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(header) = t.strip_prefix("── ") {
            let name = header.trim_end_matches(|c: char| c == '─' || c.is_whitespace());
            table = name == "Roots";
            settings_pending = name == "settings.json";
            continue;
        }
        if t.starts_with("ways manage target ") {
            if let Some((_, dir)) = t.rsplit_once(": ") {
                out.push(PLine::new(Verb::Heading, format!("plan for {dir}")));
            }
            continue;
        }
        let t = match t.split_once(' ') {
            Some((m, rest)) if MARKS.contains(&m) => rest.trim_start(),
            _ => t,
        };
        let words: Vec<&str> = t.split_whitespace().collect();
        if table {
            let verb = match words.get(1).copied() {
                Some("linked") => Some(Verb::Kept),
                Some("link") => Some(Verb::Added),
                Some("relink") => Some(Verb::Replaced),
                Some("refused") => Some(Verb::Refused),
                Some("unlink") => Some(Verb::Removed),
                Some("kept") => Some(Verb::Kept),
                _ => None,
            };
            if let Some(v) = verb {
                refused_root |= v == Verb::Refused;
                out.push(PLine::new(v, format!("{:<30}{:<8}{}", words[0], words[1], words[2..].join(" "))));
                continue;
            }
            table = false;
        }
        if settings_pending {
            settings_pending = false;
            if t.starts_with("already merged") {
                out.push(PLine::new(Verb::Kept, format!("settings.json: {t}")));
                continue;
            }
            if t.starts_with("the source ships none") {
                out.push(PLine::new(Verb::Plain, format!("settings.json: {t}")));
                continue;
            }
            out.push(PLine::new(Verb::Heading, "settings.json:"));
        }
        let verb = match words[0] {
            "kept" => Verb::Kept,
            "add" | "allow" | "deny" => Verb::Added,
            "refresh" | "replace" => Verb::Replaced,
            "REMOVE" => Verb::Removed,
            "blocked:" | "--force" | "move" => Verb::Refused,
            _ => Verb::Plain,
        };
        out.push(PLine::new(verb, t));
    }
    if refused_root && !out.iter().any(|l| l.text.contains("--force")) {
        out.push(PLine::new(Verb::Refused, "--force moves each real path aside to <name>.ways-backup-<seconds>"));
    }
    out
}

fn project_candidate(dir: &Path, detail: String) -> Candidate {
    let (badge, tone) = match (ways_core::settings::project_file(dir).is_file(), ways_core::paths::project_ways_dir(dir).is_dir()) {
        (true, true) => ("ways.yaml + ways/", Tone::Ok),
        (true, false) => ("ways.yaml", Tone::Ok),
        (false, true) => ("ways/", Tone::Accent),
        (false, false) => ("none", Tone::Muted),
    };
    Candidate::new(dir.display().to_string(), dir.display().to_string(), detail, badge, tone)
}

/// Projects to offer: the current directory, then those with Claude
/// sessions, the most recently used first, keeping paths that still exist.
/// The home directory is never offered: it is never a project.
/// Claude's project directories resolve to their paths through
/// `claude-sessions` (ADR-504 §6).
pub fn projects(env: &Env) -> Vec<Candidate> {
    let home = |p: &Path| ways_core::util::is_home(p, &env.home);
    let mut out: Vec<Candidate> = (!home(&env.project)).then(|| project_candidate(&env.project, "current directory".into())).into_iter().collect();
    let root = claude_sessions::ClaudeDir::at(&env.claude).projects_dir();
    let mut dirs: Vec<(std::time::SystemTime, PathBuf, usize)> = claude_sessions::project_dirs_in(&root)
        .into_iter()
        .filter_map(|d| {
            let name = d.file_name()?.to_string_lossy().into_owned();
            let path = PathBuf::from(claude_sessions::resolve_project_path(&root, &name)?);
            let modified = fs::metadata(&d).ok()?.modified().ok()?;
            let sessions = claude_sessions::transcripts_in(&d).len();
            (path.is_dir() && path != env.project && !home(&path)).then_some((modified, path, sessions))
        })
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
    out.extend(dirs.into_iter().take(60).map(|(_, p, n)| project_candidate(&p, format!("{n} Claude session{}", if n == 1 { "" } else { "s" }))));
    out
}

/// What `ways init --project <dir>` writes, as `cmd/init.rs` does it:
/// nothing in the home directory or without `.agents/` or `.git`; otherwise `.agents/ways/`,
/// `.agents/ways.yaml`, `.agents/.gitignore`, the way template, and the
/// MEMORY.md seed in the project's Claude directory.
pub fn init_preview(dir: &Path, env: &Env) -> Vec<PLine> {
    let agents = ways_core::paths::project_agents_dir(dir);
    let mut out = vec![PLine::new(Verb::Heading, format!("ways init --project {}", dir.display()))];
    if let Some(why) = crate::cmd::init::refusal(dir, &env.home) {
        out.push(PLine::new(Verb::Refused, format!("{why}: init does nothing")));
        return out;
    }
    let memory = claude_sessions::ClaudeDir::at(&env.claude).project_dir(&dir.display().to_string()).join("memory").join("MEMORY.md");
    let item = |path: &Path, what: &str, label: String| {
        if path.exists() {
            PLine::new(Verb::Kept, format!("{label:<44} already there"))
        } else {
            PLine::new(Verb::Added, format!("{label:<44} {what}"))
        }
    };
    out.push(item(&agents.join("ways"), "new directory", ".agents/ways/".into()));
    out.push(item(&agents.join("ways.yaml"), "new file: the project's settings", ".agents/ways.yaml".into()));
    out.push(item(&agents.join(".gitignore"), "new file: local-only files stay out of git", ".agents/.gitignore".into()));
    out.push(item(&agents.join("ways/_template.md"), "new file: a starting point for a way", ".agents/ways/_template.md".into()));
    out.push(item(&memory, "new file: the seed that routes memory (ADR-128)", tilde(&memory, &env.home)));
    out
}

/// Set up agent-ways in a project.
pub fn setup_flow(env: &Env) -> Flow {
    let home = env.home.clone();
    let queue_home = env.home.clone();
    let preview = env.clone();
    Flow::new(
        "set up agent-ways in a project",
        false,
        projects(env),
        move |picks| picks.iter().flat_map(|c| init_preview(Path::new(&c.id), &preview)).collect(),
        move |picks, on| {
            let Some(c) = picks.first() else { return Vec::new() };
            let dir = Path::new(&c.id);
            // `ways init` does nothing in home or without .agents/ or .git, so there is nothing to queue.
            if crate::cmd::init::refusal(dir, &queue_home).is_some() {
                return Vec::new();
            }
            let mut outs = vec![Out::new("init", format!("ways init --project {}", quote(&c.id)), false)];
            if on.first() == Some(&true) {
                outs.push(Out::new("enable", format!("ways settings set ways.enabled true --project {}", quote(&c.id)), false));
            }
            outs
        },
    )
    .other(move |text| {
        let dir = expand(text.trim(), &home);
        if ways_core::util::is_home(&dir, &home) {
            Candidate::new(dir.display().to_string(), dir.display().to_string(), "the home directory is never a project", "home", Tone::Err).unpickable()
        } else if dir.is_dir() {
            project_candidate(&dir, "typed path".into())
        } else {
            Candidate::new(dir.display().to_string(), dir.display().to_string(), "no such directory", "not found", Tone::Err).unpickable()
        }
    })
    .check("also set ways.enabled = true for this project", false)
    .notes(
        "a project to set up: this one, then projects with Claude sessions",
        "what `ways init` writes there; existing files are kept",
        "finishing queues these on the ways tab; its review applies them",
    )
}

#[cfg(test)]
pub mod testkit {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fake home in a temp dir, for discovery tests. Dropped, it removes
    /// itself.
    pub struct Fixture {
        pub root: PathBuf,
    }

    impl Fixture {
        /// `.claude/` with `projects/`, `.claude-work/` with `settings.json`,
        /// a `.claude.json` file, `claude-empty/` and `notes/`, and one
        /// Claude directory under `.config`.
        pub fn home() -> Fixture {
            static N: AtomicUsize = AtomicUsize::new(0);
            // A short root, so paths in a frame are not cut short: under
            // /tmp on Unix (macOS's temp dir is long), the temp dir elsewhere.
            let name = format!("wf-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst));
            #[cfg(unix)]
            let root = PathBuf::from("/tmp").join(name);
            #[cfg(not(unix))]
            let root = std::env::temp_dir().join(name);
            let f = Fixture { root };
            f.dir(".claude/projects");
            f.dir(".claude-work");
            f.file(".claude-work/settings.json", "{}");
            f.file(".claude.json", "{}");
            f.file(".claude.json.bak", "{}");
            f.dir("claude-empty");
            f.dir("notes");
            f.dir(".config/claude-alt/projects");
            f
        }
        pub fn dir(&self, rel: &str) -> PathBuf {
            let p = self.root.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }
        pub fn file(&self, rel: &str, text: &str) {
            let p = self.root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        /// An environment over the fixture; its plan is a fixed sample, never a run.
        pub fn env(&self) -> Env {
            Env {
                home: self.root.clone(),
                xdg_config: self.root.join(".config"),
                discovery: Default::default(),
                extra: Default::default(),
                targets: vec![Target::new(self.root.join(".claude").display().to_string())],
                claude: self.root.join(".claude"),
                project: self.root.join("work/current"),
                plan: Rc::new(|dir, _| sample_plan(&dir.display().to_string())),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// What `ways manage target plan` printed on a terminal, with the
    /// table's colour sequences in.
    pub fn sample_plan(dir: &str) -> String {
        let esc = '\u{1b}';
        format!(
            "{esc}[1mways manage target plan: {dir}{esc}[0m

{esc}[2m──{esc}[0m {esc}[1;36mRoots{esc}[0m {esc}[2m──────────────────────────────────{esc}[0m
  {esc}[2m={esc}[0m skills                        linked  already ours
  {esc}[32m+{esc}[0m agents                        link    absent
  {esc}[32m↑{esc}[0m commands                      relink  points elsewhere
  {esc}[33m⚠{esc}[0m agents                        refused real directory
  {esc}[31m-{esc}[0m bin/ways                      unlink  gen1 link into the app

── settings.json ─────────────────────────
  = kept      2 hook entries of yours
  + add       SessionStart: \"/a/agent-ways/hooks/ways/check-setup.sh\"
  ↑ refresh   Stop: \"${{HOME}}/.claude/hooks/ways/check-response.sh\"  (ours, from a prior version)
  ↑ replace   PreToolUse: \"x\"  (reads as an agent-ways hook)
  - REMOVE    PostToolUse: \"y\"
  + allow     +3 entries
  + deny      +9 entries (secret paths, ADR-152)

── Blocked ───────────────────────────────
  ⚠ blocked: a real path sits at a projection root, or an entry of yours would be removed.
    --force renames each real path to <name>.ways-backup-<seconds> and proceeds;
    move a hook of yours listed under REMOVE or replace out of .claude/hooks/, .claude/bin/ and the app's hooks/ first.
"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    fn labels(cs: &[Candidate]) -> Vec<(&str, &str)> {
        cs.iter().map(|c| (c.label.as_str(), c.badge.as_str())).collect()
    }

    #[test]
    fn discovery_lists_claude_dirs_under_home_and_config_and_skips_files_and_strangers() {
        let fx = Fixture::home();
        let cs: Vec<_> = inventory(&fx.env()).iter().map(|r| candidate(r, &fx.root)).collect();
        assert_eq!(labels(&cs), [("Claude Code · ~/.claude", "enabled"), ("Claude Code · ~/.claude-work", "available"), ("Claude Code · ~/.config/claude-alt", "available")]);
        assert!(!cs[0].pickable && cs[1].pickable, "the default target is already active");
        let all: String = cs.iter().map(|c| c.label.clone()).collect();
        assert!(!all.contains(".claude.json") && !all.contains("notes") && !all.contains("claude-empty"), "{all}");
    }

    #[test]
    fn recorded_targets_come_first_with_their_state_and_claude_config_dir_is_offered() {
        let fx = Fixture::home();
        let off = fx.dir("elsewhere/claude-off");
        let from_env = fx.dir("custom");
        fx.file("custom/settings.json", "{}");
        let mut env = fx.env();
        env.targets = vec![Target { enabled: false, ..Target::new(off.display().to_string()) }, Target::new(format!("{}/.claude-work", fx.root.display()))];
        env.discovery.overrides.push((HarnessKind::ClaudeCode,from_env));
        let cs: Vec<_> = inventory(&env).iter().map(|r| candidate(r, &fx.root)).collect();
        let got: Vec<_> = cs.iter().map(|c| (c.label.rsplit(['/', '\\']).next().unwrap(), c.badge.as_str(), c.pickable)).collect();
        assert_eq!(
            got,
            [("claude-off", "disabled", true), (".claude-work", "enabled", false), (".claude", "available", true), ("custom", "available", true), ("claude-alt", "available", true)]
        );
        assert_eq!(cs[2].detail, "default home");
    }

    #[test]
    fn a_typed_path_is_badged_like_a_candidate() {
        use agent_tui::ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let fx = Fixture::home();
        let mut flow = activate_flow(&fx.env());
        let mut type_path = |text: &str| {
            for k in [KeyCode::End, KeyCode::Enter].into_iter().chain(text.chars().map(KeyCode::Char)).chain([KeyCode::Enter]) {
                flow.key(KeyEvent::new(k, KeyModifiers::NONE));
            }
        };
        type_path("~/notes");
        type_path("~/.claude-work");
        let got: Vec<_> = flow.candidates().iter().skip(3).map(|c| (c.label.as_str(), c.badge.as_str(), c.pickable)).collect();
        assert_eq!(got, [("Unknown · ~/notes", "unrecognized home", false)]);
        assert_eq!(flow.picked_ids().len(), 1, "an existing candidate is picked, not added twice");
    }

    #[test]
    fn plan_output_becomes_lines_styled_by_verb() {
        let lines = parse_plan(&sample_plan("/d"));
        let verbs: Vec<(Verb, &str)> = lines.iter().map(|l| (l.verb, l.text.split_whitespace().next().unwrap())).collect();
        assert_eq!(
            verbs,
            [
                (Verb::Heading, "plan"),
                (Verb::Kept, "skills"),
                (Verb::Added, "agents"),
                (Verb::Replaced, "commands"),
                (Verb::Refused, "agents"),
                (Verb::Removed, "bin/ways"),
                (Verb::Heading, "settings.json:"),
                (Verb::Kept, "kept"),
                (Verb::Added, "add"),
                (Verb::Replaced, "refresh"),
                (Verb::Replaced, "replace"),
                (Verb::Removed, "REMOVE"),
                (Verb::Added, "allow"),
                (Verb::Added, "deny"),
                (Verb::Refused, "blocked:"),
                (Verb::Refused, "--force"),
                (Verb::Refused, "move"),
            ]
        );
        assert!(lines.iter().all(|l| !l.text.contains('\u{1b}')), "colour sequences are stripped");
        assert_eq!(lines[1].text, "skills                        linked  already ours");
    }

    #[test]
    fn a_clean_plan_is_all_kept_and_a_refused_root_without_the_note_gets_it() {
        let clean = parse_plan("ways manage target plan: /d\n\n── Roots ──\n  = skills linked already ours\n\n── settings.json ──\n  = already merged, nothing changes\n");
        assert!(clean.iter().all(|l| matches!(l.verb, Verb::Heading | Verb::Kept)), "{clean:?}");
        assert_eq!(clean.last().unwrap().text, "settings.json: already merged, nothing changes");
        let refused = parse_plan("ways manage target plan: /d\n── Roots ──\n  ⚠ skills refused real directory\n");
        assert_eq!(refused.last().unwrap().verb, Verb::Refused);
        assert!(refused.last().unwrap().text.contains("--force moves each real path aside"));
    }

    #[test]
    fn projects_lead_with_the_current_dir_and_badge_what_each_has() {
        let fx = Fixture::home();
        let cur = fx.dir("work/current");
        let yaml = fx.dir("work/has-yaml");
        fx.file("work/has-yaml/.agents/ways.yaml", "enabled: true\n");
        let dirs = fx.dir("work/has-dir");
        fx.dir("work/has-dir/.agents/ways");
        let bare = fx.dir("work/bare");
        for (i, p) in [&cur, &yaml, &dirs, &bare].into_iter().enumerate() {
            let slug = claude_sessions::project_slug(&p.display().to_string());
            fx.file(&format!(".claude/projects/{slug}/s{i}.jsonl"), &format!("{}\n", serde_json::json!({ "cwd": p.display().to_string() })));
        }
        fx.file(".claude/projects/-gone-away-nowhere/s.jsonl", "{}");
        let cs = projects(&fx.env());
        let got: Vec<_> = cs.iter().map(|c| (c.id.rsplit(['/', '\\']).next().unwrap(), c.badge.as_str())).collect();
        assert_eq!(got[0], ("current", "none"), "the current directory leads and is not repeated");
        assert_eq!(got.len(), 4, "a project whose path is gone is dropped: {got:?}");
        for want in [("has-yaml", "ways.yaml"), ("has-dir", "ways/"), ("bare", "none")] {
            assert!(got.contains(&want), "{want:?} in {got:?}");
        }
        assert!(cs[0].detail == "current directory" && cs[1].detail.ends_with("Claude session"));
    }

    #[test]
    fn init_preview_lists_what_init_writes_and_keeps_what_exists() {
        let fx = Fixture::home();
        let p = fx.dir("work/p");
        fx.dir("work/p/.claude/ways");
        assert_eq!(init_preview(&p, &fx.env())[1].verb, Verb::Refused, "no .agents/ or .git: nothing");
        fx.dir("work/p/.git");
        fx.dir("work/p/.agents/ways");
        fx.file("work/p/.agents/ways.yaml", "enabled: true\n");
        let lines = init_preview(&p, &fx.env());
        let got: Vec<_> = lines.iter().map(|l| (l.verb, l.text.split_whitespace().next().unwrap().to_string())).collect();
        let slug = claude_sessions::project_slug(&p.display().to_string());
        assert_eq!(
            got[1..],
            [
                (Verb::Kept, ".agents/ways/".to_string()),
                (Verb::Kept, ".agents/ways.yaml".into()),
                (Verb::Added, ".agents/.gitignore".into()),
                (Verb::Added, ".agents/ways/_template.md".into()),
                (Verb::Added, format!("~/.claude/projects/{slug}/memory/MEMORY.md")),
            ]
        );
    }

    #[test]
    fn home_is_never_offered_or_set_up_even_with_agents_skills() {
        let fx = Fixture::home();
        fx.dir(".agents/skills/foo");
        let other = fx.dir("work/other");
        for (i, p) in [&fx.root, &other].into_iter().enumerate() {
            let slug = claude_sessions::project_slug(&p.display().to_string());
            fx.file(&format!(".claude/projects/{slug}/s{i}.jsonl"), &format!("{}\n", serde_json::json!({ "cwd": p.display().to_string() })));
        }
        let mut env = fx.env();
        env.project = fx.root.clone();
        let ids: Vec<_> = projects(&env).into_iter().map(|c| c.id).collect();
        assert_eq!(ids, [other.display().to_string()], "home is offered neither as the current directory nor from its sessions");
        let lines = init_preview(&fx.root, &env);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[1].verb, Verb::Refused);
        assert!(lines[1].text.contains("the home directory is never a project"), "{}", lines[1].text);
    }
}
