// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways manage release-notes`: one component's release notes, read from a
//! commit range and grouped by the update preview's classification
//! (`delta::classify`). `scripts/release.sh tag` writes them into the tag's
//! message, and the release job puts the tag's message on the GitHub Release.

use super::delta::{area_of_path, classify, conventional, merged_pr, squash_pr};
use anyhow::{bail, Context, Result};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The components a release can name.
pub const COMPONENTS: &[&str] = &["ways", "ways-audit", "ways-mcp", "ways-agent", "attend", "attend-chat", "agent-ways-codex", "way-embed"];

/// The delta areas whose changes a component's release carries.
pub fn areas_of(component: &str) -> Option<&'static [&'static str]> {
    Some(match component {
        "ways" => &["ways", "ways corpus", "judge, theme and images mods"],
        "attend" => &["attend", "attend mod"],
        "ways-audit" => &["ways-audit"],
        "ways-mcp" => &["ways-mcp"],
        "ways-agent" => &["ways-agent"],
        "attend-chat" => &["attend-chat"],
        "agent-ways-codex" => &["agent-ways-codex"],
        "way-embed" => &["way-embed"],
        _ => return None,
    })
}

/// A component's notes for one range.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub features: Vec<String>,
    pub fixes: Vec<String>,
    pub prs: Vec<u32>,
}

/// Print the notes of `component` for `from..to` in the repository at the
/// working directory. Without `from`, the range starts at the component's
/// previous tag.
pub fn run(component: &str, from: Option<&str>, to: &str) -> Result<()> {
    let repo = std::env::current_dir().context("reading the working directory")?;
    if areas_of(component).is_none() {
        bail!("unknown component '{component}' ({})", COMPONENTS.join("|"));
    }
    let from = match from {
        Some(f) => f.to_string(),
        None => match previous_tag(&repo, component, to)? {
            Some(t) => t,
            None => {
                println!("The first release of {component}.");
                return Ok(());
            }
        },
    };
    print!("{}", render(&collect(&repo, component, &from, to)?));
    Ok(())
}

/// The newest `<component>-vX.Y.Z` tag, by version, that is an ancestor of
/// `to` and does not point at `to`'s commit.
pub fn previous_tag(repo: &Path, component: &str, to: &str) -> Result<Option<String>> {
    let head = git(repo, &["rev-parse", "--verify", &format!("{to}^{{commit}}")])?;
    let head = head.trim();
    let prefix = format!("{component}-v");
    let list = git(repo, &["tag", "--list", &format!("{prefix}*")])?;
    let mut tags: Vec<((u64, u64, u64), &str)> =
        list.lines().filter_map(|t| Some((semver(t.strip_prefix(&prefix)?)?, t))).collect();
    tags.sort_by_key(|t| std::cmp::Reverse(t.0));
    for (_, tag) in tags {
        let commit = git(repo, &["rev-parse", "--verify", &format!("{tag}^{{commit}}")])?;
        if commit.trim() == head {
            continue;
        }
        let ancestor = Command::new("git")
            .args(["--no-optional-locks", "merge-base", "--is-ancestor", tag, head])
            .current_dir(repo)
            .status()
            .context("running git merge-base")?;
        if ancestor.success() {
            return Ok(Some(tag.to_string()));
        }
    }
    Ok(None)
}

/// `X.Y.Z` as numbers; anything else is not a release version.
fn semver(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    let v = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(v)
}

/// The features and fixes of `from..to` in the component's areas, oldest
/// first, and the pull requests in the range that touched the component. A
/// `release` commit, the version bump, touches nothing here, so a pull
/// request that only bumps versions is left out.
pub fn collect(repo: &Path, component: &str, from: &str, to: &str) -> Result<Notes> {
    let areas = areas_of(component).with_context(|| format!("unknown component '{component}'"))?;
    let range = format!("{from}..{to}");
    let log = git(repo, &["log", "--reverse", "--no-merges", "--format=%x1e%H%x1f%s", "--name-only", &range])?;
    let mut notes = Notes::default();
    let mut touching: BTreeSet<String> = BTreeSet::new();
    let mut prs: BTreeSet<u32> = BTreeSet::new();
    for chunk in log.split('\x1e').filter(|c| !c.trim().is_empty()) {
        let mut lines = chunk.lines();
        let (hash, subject) = lines.next().unwrap_or("").split_once('\x1f').unwrap_or(("", ""));
        let paths: Vec<&str> = lines.map(str::trim).filter(|l| !l.is_empty()).collect();
        let commit = classify(subject.trim(), &paths);
        let ours = areas.contains(&commit.area.as_str());
        let bump = commit.kind.as_deref() == Some("release");
        if !bump && (ours || paths.iter().any(|p| areas.contains(&area_of_path(p)))) {
            touching.insert(hash.to_string());
            if let Some(n) = squash_pr(subject) {
                prs.insert(n);
            }
        }
        if ours {
            let text = conventional(subject.trim()).2;
            match commit.kind.as_deref() {
                Some("feat") => notes.features.push(text),
                Some("fix") => notes.fixes.push(text),
                _ => {}
            }
        }
    }
    let merges = git(repo, &["log", "--merges", "--format=%P%x1f%s", &range])?;
    for line in merges.lines() {
        let Some((parents, subject)) = line.split_once('\x1f') else { continue };
        let Some(n) = merged_pr(subject) else { continue };
        let mut ps = parents.split_whitespace();
        let (Some(first), Some(second)) = (ps.next(), ps.next()) else { continue };
        let merged = git(repo, &["rev-list", "--no-merges", &format!("{first}..{second}")])?;
        if merged.lines().any(|h| touching.contains(h.trim())) {
            prs.insert(n);
        }
    }
    notes.prs = prs.into_iter().collect();
    Ok(notes)
}

/// The notes as markdown: a Features list and a Fixes list, each left out
/// when empty, then the pull requests.
pub fn render(notes: &Notes) -> String {
    let mut out = String::new();
    for (title, items) in [("Features", &notes.features), ("Fixes", &notes.fixes)] {
        if items.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("## {title}\n\n"));
        for item in items {
            out.push_str(&format!("- {item}\n"));
        }
    }
    if out.is_empty() {
        out.push_str("No feature or fix changes in this release.\n");
    }
    if !notes.prs.is_empty() {
        let list: Vec<String> = notes.prs.iter().map(|n| format!("#{n}")).collect();
        out.push_str(&format!("\nPull requests: {}\n", list.join(", ")));
    }
    out
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(repo)
        .output()
        .with_context(|| format!("running git {}", args.join(" ")))?;
    if !out.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// A scratch repository, and a git that runs in it with signing off.
    fn repo() -> (crate::test_dir::TestDir, impl Fn(&[&str]) -> String) {
        let dir = crate::test_dir::TestDir::at(std::env::temp_dir().join(format!(
            "ways-release-notes-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        )));
        let path = dir.to_path_buf();
        let git = move |args: &[&str]| {
            let out = Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
                .args(args)
                .current_dir(&path)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q", "-b", "main"]);
        (dir, git)
    }

    /// Commit `subject` with one line appended to each of `paths`.
    fn commit(dir: &Path, git: &impl Fn(&[&str]) -> String, subject: &str, paths: &[&str]) {
        for p in paths {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            let old = std::fs::read_to_string(&f).unwrap_or_default();
            std::fs::write(&f, format!("{old}{subject}\n")).unwrap();
        }
        git(&["add", "-A"]);
        git(&["commit", "-qm", subject, "--allow-empty"]);
    }

    /// Merge `branch` into main as GitHub does: `Merge pull request #n from …`.
    fn merge_pr(git: &impl Fn(&[&str]) -> String, n: u32, branch: &str) {
        git(&["checkout", "-q", "main"]);
        git(&["merge", "-q", "--no-ff", branch, "-m", &format!("Merge pull request #{n} from o/{branch}")]);
    }

    #[test]
    fn each_component_takes_the_commits_of_its_own_areas() {
        let (dir, git) = repo();
        commit(&dir, &git, "base", &["README.md"]);
        git(&["tag", "start"]);
        commit(&dir, &git, "fix(ways): the cli", &["tools/ways-cli/src/a.rs"]);
        commit(&dir, &git, "fix: the corpus", &["hooks/ways/core.md"]);
        commit(&dir, &git, "feat(plugins): the judge mod", &["plugins/ways-judge/hooks/judge.ts"]);
        commit(&dir, &git, "fix(images): the images mod", &[]);
        commit(&dir, &git, "fix(attend): the daemon", &["tools/attend/src/a.rs"]);
        commit(&dir, &git, "fix(plugins): the attend mod", &["plugins/attend/hooks/lib.ts"]);
        commit(&dir, &git, "fix: a sensor", &["tools/sensor-keepwarm/src/a.rs"]);
        commit(&dir, &git, "fix(chat): the chat", &["tools/attend-chat/src/a.rs"]);
        commit(&dir, &git, "fix(audit): the audit", &["tools/ways-audit/src/a.rs"]);
        commit(&dir, &git, "fix(mcp): the server", &["tools/ways-mcp/src/a.rs"]);
        commit(&dir, &git, "fix(gate): the agent", &["tools/ways-agent/src/a.rs"]);
        commit(&dir, &git, "fix(codex): the host", &["tools/agent-ways-codex/src/main.rs"]);
        commit(&dir, &git, "fix(embed): the embedder", &["tools/way-embed/src/a.cpp"]);
        commit(&dir, &git, "fix(docs): a page", &["docs/x.md"]);
        commit(&dir, &git, "fix: a shared crate", &["tools/agent-theme/src/a.rs"]);

        let notes = |c: &str| {
            let n = collect(&dir, c, "start", "HEAD").unwrap();
            (n.features, n.fixes)
        };
        let none: Vec<String> = Vec::new();
        assert_eq!(notes("ways"), (vec!["the judge mod".to_string()], vec!["the cli".to_string(), "the corpus".into(), "the images mod".into()]));
        assert_eq!(notes("attend"), (none.clone(), vec!["the daemon".to_string(), "the attend mod".into(), "a sensor".into()]));
        assert_eq!(notes("attend-chat"), (none.clone(), vec!["the chat".to_string()]));
        assert_eq!(notes("ways-audit"), (none.clone(), vec!["the audit".to_string()]));
        assert_eq!(notes("ways-mcp"), (none.clone(), vec!["the server".to_string()]));
        assert_eq!(notes("ways-agent"), (none.clone(), vec!["the agent".to_string()]));
        assert_eq!(notes("agent-ways-codex"), (none.clone(), vec!["the host".to_string()]));
        assert_eq!(notes("way-embed"), (none, vec!["the embedder".to_string()]));
        assert!(collect(&dir, "nope", "start", "HEAD").is_err());
    }

    #[test]
    fn the_notes_list_a_components_features_and_fixes_without_the_prefix() {
        let (dir, git) = repo();
        commit(&dir, &git, "base", &["README.md"]);
        git(&["tag", "ways-v1.0.0"]);
        git(&["tag", "attend-v1.0.0"]);
        commit(&dir, &git, "feat(ways): print the notes", &["tools/ways-cli/src/a.rs"]);
        commit(&dir, &git, "fix(attend): read the handoff", &["tools/attend/src/a.rs"]);
        commit(&dir, &git, "fix: word the corpus", &["hooks/ways/core.md"]);
        commit(&dir, &git, "fix(ways-theme): lift a span", &["plugins/ways-theme/x.ts"]);
        commit(&dir, &git, "fix: the mod's drain", &["plugins/attend/hooks/lib.ts"]);
        commit(&dir, &git, "docs(ways): explain the notes", &["docs/x.md"]);
        commit(&dir, &git, "feat!: a breaking change", &["tools/ways-cli/src/b.rs"]);

        let ways = collect(&dir, "ways", "ways-v1.0.0", "HEAD").unwrap();
        assert_eq!(ways.features, vec!["print the notes", "a breaking change"]);
        assert_eq!(ways.fixes, vec!["word the corpus", "lift a span"]);
        let attend = collect(&dir, "attend", "attend-v1.0.0", "HEAD").unwrap();
        assert!(attend.features.is_empty());
        assert_eq!(attend.fixes, vec!["read the handoff", "the mod's drain"]);
        assert_eq!(
            render(&ways),
            "## Features\n\n- print the notes\n- a breaking change\n\n## Fixes\n\n- word the corpus\n- lift a span\n"
        );
        assert_eq!(render(&attend), "## Fixes\n\n- read the handoff\n- the mod's drain\n");
    }

    #[test]
    fn a_range_with_no_feature_or_fix_says_so() {
        let (dir, git) = repo();
        commit(&dir, &git, "base", &["README.md"]);
        git(&["tag", "attend-chat-v1.0.0"]);
        commit(&dir, &git, "docs(attend-chat): a note", &["tools/attend-chat/README.md"]);
        commit(&dir, &git, "feat(attend): not chat's", &["tools/attend/src/a.rs"]);
        let notes = collect(&dir, "attend-chat", "attend-chat-v1.0.0", "HEAD").unwrap();
        assert_eq!(notes, Notes::default());
        assert_eq!(render(&notes), "No feature or fix changes in this release.\n");
    }

    #[test]
    fn the_pull_requests_are_those_that_touched_the_component_save_release_bumps() {
        let (dir, git) = repo();
        commit(&dir, &git, "base", &["README.md"]);
        git(&["tag", "ways-v1.0.0"]);
        git(&["checkout", "-q", "-b", "feat/a"]);
        commit(&dir, &git, "feat(ways): one", &["tools/ways-cli/src/a.rs"]);
        merge_pr(&git, 12, "feat/a");
        git(&["checkout", "-q", "-b", "fix/b"]);
        commit(&dir, &git, "fix(attend): not ways", &["tools/attend/src/a.rs"]);
        merge_pr(&git, 13, "fix/b");
        git(&["checkout", "-q", "-b", "docs/c"]);
        // A docs commit is no item, but its PR touched the corpus.
        commit(&dir, &git, "docs: corpus words", &["hooks/ways/x.md"]);
        merge_pr(&git, 14, "docs/c");
        git(&["checkout", "-q", "-b", "release/x"]);
        // A release bump touches both components' manifests, and its PR is
        // left out.
        commit(&dir, &git, "release: attend v1.0.1, ways v1.0.1", &["tools/attend/Cargo.toml", "tools/ways-cli/Cargo.toml", "tools/Cargo.lock"]);
        merge_pr(&git, 15, "release/x");
        git(&["checkout", "-q", "-b", "release/y"]);
        commit(&dir, &git, "release(ways): bump to 1.0.2", &["tools/ways-cli/Cargo.toml"]);
        merge_pr(&git, 17, "release/y");
        // A squashed PR names its number at the end of its subject.
        commit(&dir, &git, "fix(ways): two (#16)", &["tools/ways-cli/src/b.rs"]);

        let ways = collect(&dir, "ways", "ways-v1.0.0", "HEAD").unwrap();
        assert_eq!(ways.features, vec!["one"]);
        assert_eq!(ways.fixes, vec!["two (#16)"]);
        assert_eq!(ways.prs, vec![12, 14, 16]);
        assert_eq!(render(&ways), "## Features\n\n- one\n\n## Fixes\n\n- two (#16)\n\nPull requests: #12, #14, #16\n");
        let attend = collect(&dir, "attend", "ways-v1.0.0", "HEAD").unwrap();
        assert_eq!(attend.prs, vec![13]);
        let chat = collect(&dir, "attend-chat", "ways-v1.0.0", "HEAD").unwrap();
        assert_eq!(render(&chat), "No feature or fix changes in this release.\n");
    }

    #[test]
    fn the_previous_tag_is_the_newest_ancestor_by_version_that_is_not_the_end() {
        let (dir, git) = repo();
        commit(&dir, &git, "base", &["README.md"]);
        git(&["tag", "-a", "ways-v1.9.0", "-m", "release 1.9.0"]);
        git(&["tag", "ways-v1.9.0-rc1"]);
        commit(&dir, &git, "two", &["a"]);
        git(&["tag", "-a", "ways-v1.10.0", "-m", "release 1.10.0"]);
        git(&["tag", "ways-audit-v9.0.0"]);
        // A tag on another line of history is no ancestor of main.
        git(&["checkout", "-q", "-b", "side"]);
        commit(&dir, &git, "side", &["b"]);
        git(&["tag", "ways-v1.11.0"]);
        git(&["checkout", "-q", "main"]);
        commit(&dir, &git, "three", &["c"]);

        assert_eq!(previous_tag(&dir, "ways", "HEAD").unwrap().as_deref(), Some("ways-v1.10.0"));
        // A range ending at a tag starts at the tag before it.
        assert_eq!(previous_tag(&dir, "ways", "ways-v1.10.0").unwrap().as_deref(), Some("ways-v1.9.0"));
        assert_eq!(previous_tag(&dir, "ways", "ways-v1.9.0").unwrap(), None);
        assert_eq!(previous_tag(&dir, "ways-audit", "HEAD").unwrap().as_deref(), Some("ways-audit-v9.0.0"));
        assert_eq!(previous_tag(&dir, "attend", "HEAD").unwrap(), None);
        assert!(previous_tag(&dir, "ways", "no-such-rev").is_err());
    }
}
