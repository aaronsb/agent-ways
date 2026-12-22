// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The install rows and the guided picker share this inventory. Reading
//! the screen never executes a program discovered on PATH.
use super::{build::tilde, flows::Env};
use activation_core::detect::{find_program, home_matches};
use harness_api::{HarnessKind, REGISTRY};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};

#[derive(Clone, Default, Debug)]
pub struct Discovery {
    pub overrides: Vec<(HarnessKind, PathBuf)>,
    pub programs: Vec<(HarnessKind, PathBuf)>,
}

impl Discovery {
    pub fn live(home: &Path) -> Self {
        let mut found = Self::default();
        let path = std::env::var_os("PATH");
        for d in REGISTRY {
            if let Some(p) = find_program(d.program, path.as_deref()) {
                found.programs.push((d.harness, p));
            }
            let current = d.home_dir(home, |key| std::env::var(key).ok());
            if current != d.home_dir(home, |_| None) {
                if let Some(dir) = current {
                    found.overrides.push((d.harness, dir));
                }
            }
        }
        found
    }
}

#[derive(Clone)]
pub struct Home {
    pub dir: PathBuf,
    pub kind: Option<HarnessKind>,
    pub enabled: Option<bool>,
    pub source: String,
    pub issue: Option<&'static str>,
}

pub fn identity(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())
}

// External activation uses --force only for the running-process check.
// The in-process projection uses it to move real paths aside instead.
pub(super) fn allow_running(kind: HarnessKind) -> bool {
    kind != crate::cmd::reconcile::IN_PROCESS && kind.registered().host.is_some()
}

pub(super) fn activation_slot(kind: HarnessKind, dir: &Path) -> String {
    format!("install:{kind}:{}", identity(dir).display())
}

pub(super) fn force_command(arg: &str, kind: HarnessKind) -> String {
    // add also re-enables a disabled record, preserving its other fields.
    format!("ways manage target add --force {arg} --harness {kind} --commit")
}

/// What forcing an install while `name` runs can cost, and the way back.
pub(super) fn force_warning(name: &str) -> String {
    format!(
        "Open sessions may overwrite changes, and settings or approvals saved in {name} during the install can be lost. \
         Its configuration file is first copied to a .bak beside it. \
         Restart all {name} sessions after applying and check the home again."
    )
}

impl Home {
    pub fn name(&self) -> &'static str {
        self.kind.map_or("Unknown", |k| k.registered().name)
    }

    pub fn label(&self, root: &Path) -> String {
        format!("{} · {}", self.name(), tilde(&self.dir, root))
    }

    pub fn checked(dir: PathBuf, source: String, expected: Option<HarnessKind>, enabled: Option<bool>) -> Self {
        let mut kind = expected;
        let issue = if !dir.is_dir() {
            Some("home missing")
        } else if dir.to_str().is_none_or(|s| s.chars().any(char::is_control)) {
            Some("invalid path")
        } else if enabled.is_some() {
            kind.is_none().then_some("unsupported")
        } else {
            let mut kinds = REGISTRY.iter().filter(|d| home_matches(d, &dir, false)).map(|d| d.harness);
            match (kinds.next(), kinds.next()) {
                (_, Some(_)) => Some("ambiguous home"),
                (Some(found), _) if expected.is_some_and(|k| k != found) => Some("wrong harness"),
                (Some(found), _) => {
                    kind = Some(found);
                    None
                }
                (None, _) if expected.is_some() => None,
                _ => Some("unrecognized home"),
            }
        };
        let issue = issue.or_else(|| kind.filter(|k| k.registered().host.is_none()).map(|_| "unsupported"));
        Self { dir, kind, enabled, source, issue }
    }
}

/// Recorded homes win, including disabled ones. Check both the default and
/// environment-selected home even when they differ. A known program with
/// no home yet gets a read-only first-run hint.
pub fn inventory(env: &Env) -> Vec<Home> {
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |row: Home| {
        if seen.insert(identity(&row.dir)) {
            rows.push(row);
        }
    };
    for t in &env.targets {
        let path = super::flows::expand(&t.path, &env.home);
        add(Home::checked(path, format!("recorded {}", t.harness_name()), t.harness_kind(), Some(t.enabled)));
    }
    for d in REGISTRY {
        let program = env.discovery.programs.iter().any(|(k, _)| *k == d.harness);
        if let Some(path) = d.home_dir(&env.home, |_| None) {
            if path.is_dir() || program {
                add(Home::checked(path, "default home".into(), Some(d.harness), None));
            }
        }
        for (_, path) in env.discovery.overrides.iter().filter(|(k, _)| *k == d.harness) {
            add(Home::checked(path.clone(), format!("from ${}", d.home.var.unwrap_or_default()), Some(d.harness), None));
        }
    }
    for root in [&env.home, &env.xdg_config] {
        let mut dirs = Vec::new();
        for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if REGISTRY.iter().any(|d| name.contains(d.program) && home_matches(d, &entry.path(), false)) {
                dirs.push(entry.path());
            }
        }
        dirs.sort();
        for dir in dirs {
            add(Home::checked(dir, format!("found under {}", tilde(root, &env.home)), None, None));
        }
    }
    for path in env.extra.iter() {
        add(Home::checked(path.clone(), "home search".into(), None, None));
    }
    rows
}

// Only inspect directories containing a registry marker. Avoid a stat per
// harness per directory in large source trees. WalkDir never follows links.
fn scan(roots: Vec<PathBuf>, stop: &AtomicBool) -> (Vec<PathBuf>, usize) {
    let mut dirs = std::collections::BTreeSet::new();
    let mut skipped = 0;
    for root in roots {
        for item in walkdir::WalkDir::new(root).follow_root_links(false).into_iter().filter_entry(|e| e.file_name() != ".git") {
            if stop.load(Ordering::Relaxed) {
                return (Vec::new(), skipped);
            }
            let Ok(entry) = item else {
                skipped += 1;
                continue;
            };
            let Some(name) = entry.file_name().to_str() else { continue };
            let Some(dir) = entry.path().parent() else { continue };
            if entry.depth() > 1 && REGISTRY.iter().any(|d| (d.home_files.contains(&name) || d.home_dirs.contains(&name)) && home_matches(d, dir, true)) {
                dirs.insert(dir.to_path_buf());
            }
        }
    }
    (dirs.into_iter().collect(), skipped)
}

#[derive(Default)]
pub struct Search {
    pub found: Arc<Vec<PathBuf>>,
    pub notice: Option<String>,
    pending: Option<mpsc::Receiver<(Vec<PathBuf>, usize)>>,
    stop: Arc<AtomicBool>,
    pub generation: u64,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Search {
    pub fn running(&self) -> bool {
        self.pending.is_some()
    }

    pub fn toggle(&mut self, home: &Path, xdg: &Path) -> Result<String, String> {
        if self.pending.take().is_some() {
            self.stop.store(true, Ordering::Relaxed);
            return Ok("Search stopped".into());
        }
        let mut roots = vec![identity(home)];
        if xdg.is_dir() && !identity(xdg).starts_with(&roots[0]) {
            roots.push(identity(xdg));
        }
        let (tx, rx) = mpsc::channel();
        self.stop = Arc::default();
        let stop = self.stop.clone();
        std::thread::Builder::new()
            .spawn(move || {
                let _ = tx.send(scan(roots, &stop));
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some(rx);
        Ok("Searching home and configuration directories…".into())
    }

    pub fn poll(&mut self) {
        if let Some(rx) = &self.pending {
            self.notice = Some(match rx.try_recv() {
                Ok((dirs, skipped)) => {
                    self.found = Arc::new(dirs);
                    format!("Search complete · {} matches · {skipped} unreadable", self.found.len())
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => "Search failed".into(),
            });
            self.pending = None;
            self.generation += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cmd::settings::tui::flows::testkit::Fixture;
    use crate::config::Target;
    use HarnessKind::{ClaudeCode, Codex};

    #[test]
    fn defaults_overrides_disabled_and_absent_homes_stay_distinct() {
        let fx = Fixture::home();
        fx.file(".codex/config.toml", "");
        let custom = fx.dir("other profile");
        fx.file("other profile/config.toml", "");
        let mut env = fx.env();
        env.discovery.overrides.push((Codex, custom.clone()));
        let mut disabled = Target::of("~/.codex", Codex);
        disabled.enabled = false;
        env.targets = vec![disabled, Target::of("~/gone", ClaudeCode)];
        let rows = inventory(&env);
        assert_eq!(rows.iter().filter(|r| r.kind == Some(Codex)).count(), 2);
        assert_eq!(rows[0].enabled, Some(false));
        assert_eq!(rows[1].issue, Some("home missing"));
        assert!(rows.iter().any(|r| r.dir == custom && r.enabled.is_none()));
        assert!(rows.iter().any(|r| r.dir == fx.root.join(".claude") && r.enabled.is_none()));
    }

    #[test]
    fn search_is_opt_in_and_skips_projects_and_loops() {
        let fx = Fixture::home();
        fx.file("work/hidden/config.toml", "");
        fx.dir("work/hidden/sessions");
        fx.file("work/another/settings.json", "{}");
        fx.dir("work/another/projects");
        fx.file("work/project/.codex/config.toml", "");
        fx.file("work/project/.claude/settings.json", "{}");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&fx.root, fx.root.join("work/loop")).unwrap();
        let mut env = fx.env();
        assert!(!inventory(&env).iter().any(|r| r.dir.ends_with("hidden")));
        let (found, skipped) = scan(vec![fx.root.clone()], &AtomicBool::new(false));
        assert_eq!(skipped, 0);
        assert!(found.iter().all(|x| !x.starts_with(fx.root.join("work/project"))));
        env.extra = Arc::new(found);
        let rows = inventory(&env);
        assert!(rows.iter().any(|r| r.dir.ends_with("hidden") && r.kind == Some(Codex)));
        assert!(rows.iter().any(|r| r.dir.ends_with("another") && r.kind == Some(ClaudeCode)));
        assert!(scan(vec![fx.root.clone()], &AtomicBool::new(true)).0.is_empty());
    }

    #[test]
    fn manual_paths_require_one_recognizable_home() {
        let fx = Fixture::home();
        let check = || Home::checked(fx.root.join("extra"), String::new(), None, None);
        assert_eq!(check().issue, Some("home missing"));
        fx.dir("extra");
        assert_eq!(check().issue, Some("unrecognized home"));
        fx.file("extra/config.toml", "");
        assert_eq!(check().kind, Some(Codex));
        fx.file("extra/settings.json", "{}");
        assert_eq!(check().issue, Some("ambiguous home"));
    }
}
