// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-FileCopyrightText: 2026 Jonathan Muse
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Candidate collection: finding, parsing, and filtering way files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::discard::{self, Discard, Switched};

use super::WayCandidate;

// ── Collection ─────────────────────────────────────────────────

pub(crate) fn collect_candidates(project_dir: &str) -> Vec<WayCandidate> {
    collect(project_dir, &mut Off::Skip)
}

/// [`collect_candidates`] with the switched-off ways beside them, each parsed
/// from its frontmatter alone, for a lane's shadow pass (scan/discard.rs).
pub(crate) fn collect_with_off(project_dir: &str) -> (Vec<WayCandidate>, Switched) {
    let mut off = Switched::default();
    let on = collect(project_dir, &mut Off::Collect(&mut off));
    sort_by_tree_id(&mut off.ways);
    (on, off)
}

/// Every way, switched off by `why`, for a project that is off as a whole.
pub(crate) fn collect_all_off(project_dir: &str, why: &Discard) -> Switched {
    let mut off = Switched::default();
    collect(project_dir, &mut Off::All(&mut off, why));
    sort_by_tree_id(&mut off.ways);
    off
}

/// What a walk does with a switched-off way.
enum Off<'a> {
    /// Drop it before its file is read.
    Skip,
    /// Keep it apart, read from its frontmatter.
    Collect(&'a mut Switched),
    /// Every way is off for this reason.
    All(&'a mut Switched, &'a Discard),
}

fn collect(project_dir: &str, off: &mut Off<'_>) -> Vec<WayCandidate> {
    let mut candidates = Vec::new();

    // Full ADR-143 precedence, by bare id: project > user > core. A higher root
    // shadows a same-named way in every lower root, so what *fires* matches what
    // `resolve_way_file` *renders* (no match/render divergence). `seen`
    // accumulates the claimed bare ids down the chain.
    let mut seen: HashSet<String> = HashSet::new();
    let roots = WayRoots::resolve(project_dir);
    // Canonical paths already collected, across every root (see `WayRoots`).
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    // Roots arrive in precedence order, each shadowing the ids of the ones
    // before it. The project root's ways are namespaced in the corpus as
    // `{encode_project_key(project_dir)}/{id}`; the same prefix is computed
    // here so the embedding lookup (best_en/best_multi) finds them (Bug B fix).
    // Every other root keeps bare ids.
    for root in &roots.all {
        let claimed = seen.clone();
        let prefix = if *root == roots.project { project_corpus_prefix(project_dir) } else { String::new() };
        collect_from_dir(Walk { dir: root, corpus_prefix: &prefix, kind: Kind::Ways, foreign_roots: &roots.foreign_to(root) }, &mut candidates, &claimed, &mut seen, &mut seen_paths, off);
    }

    sort_by_tree_id(&mut candidates);
    candidates
}

/// Put candidates in tree order of their bare id (a parent before its
/// children), so every consumer sees the same order whatever the directory
/// walk returned. Shadowing is already resolved by this point, so the order
/// across roots carries no meaning.
fn sort_by_tree_id(candidates: &mut [WayCandidate]) {
    candidates.sort_by(|a, b| a.id.split('/').cmp(b.id.split('/')));
}

/// The three way roots and their canonical forms.
///
/// The walk follows symlinks. A link inside one root that points at another
/// root — or back at its own root — would otherwise yield the same `.md` a
/// second time under a different id (`ways/softwaredev/...` beside
/// `softwaredev/...`), and both copies would fire, render, and stamp their
/// own markers. Two rules close that: a file that resolves inside a *different*
/// root is skipped here (that root collects it under its proper id), and a file
/// that resolves inside *this* root takes its id from the canonical path, so the
/// second sighting collapses onto the first by path. A link that resolves
/// outside every root (a dotfiles checkout, say) keeps its walked id as before.
struct WayRoots {
    /// Where the project's own ways live (it may not exist).
    project: PathBuf,
    /// Every root that exists, in precedence order: `paths::ways_roots`.
    all: Vec<PathBuf>,
}

impl WayRoots {
    fn resolve(project_dir: &str) -> Self {
        Self {
            project: ways_core::paths::project_ways_dir(Path::new(project_dir)),
            all: match super::scoring::isolated_ways_dir() {
                Some(dir) => vec![dir],
                None => ways_core::paths::ways_roots(Some(Path::new(project_dir))),
            },
        }
    }

    /// Canonical paths of every root other than `own`. Two roots that resolve
    /// to the same directory are one root, so neither is foreign to the other
    /// — otherwise every file in both would be skipped.
    fn foreign_to(&self, own: &Path) -> Vec<PathBuf> {
        let own_canon = canonical(own);
        self.all
            .iter()
            .filter(|r| *r != own)
            .map(|r| canonical(r))
            .filter(|c| *c != own_canon)
            .collect()
    }
}

pub(crate) fn collect_checks(project_dir: &str) -> Vec<WayCandidate> {
    let mut candidates = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let roots = WayRoots::resolve(project_dir);
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    for root in &roots.all {
        let claimed = seen.clone();
        let prefix = if *root == roots.project { project_corpus_prefix(project_dir) } else { String::new() };
        collect_from_dir(Walk { dir: root, corpus_prefix: &prefix, kind: Kind::Checks, foreign_roots: &roots.foreign_to(root) }, &mut candidates, &claimed, &mut seen, &mut seen_paths, &mut Off::Skip);
    }

    sort_by_tree_id(&mut candidates);
    candidates
}

/// Bare ids of all ways under `root` (dirs holding a frontmatter `.md`).
///
/// The user-shadows-core dedup key, shared with the corpus builder so the two
/// enumerations agree. Deliberately by-directory (any user way, semantic or
/// pattern-only, shadows a same-named core way) — this is what makes a
/// non-semantic user override actually suppress the core way for firing.
pub(crate) fn way_ids(root: &Path) -> HashSet<String> {
    let mut ids = HashSet::new();
    if !root.is_dir() {
        return ids;
    }
    for path in crate::scanner::md_files(root, crate::scanner::MdKind::Ways) {
        match std::fs::read_to_string(&path) {
            Ok(c) if crate::frontmatter::opens_with_fence(&c) => {}
            _ => continue,
        }
        let id = way_id_from_path(&path, root);
        if !id.is_empty() {
            ids.insert(id);
        }
    }
    ids
}

/// The corpus-id prefix for project-local ways: `{key}/`, where `key` is the
/// project root's namespace key. Mirrors `ways corpus` exactly.
fn project_corpus_prefix(project_dir: &str) -> String {
    format!("{}/", crate::util::encode_project_key(Path::new(project_dir)))
}

/// Which files a walk collects.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `{way}.md` — everything but `.check.md` files.
    Ways,
    /// `{way}.check.md` post-check files.
    Checks,
}

/// One root's walk: where, what kind of file, how project ways are namespaced,
/// and which other roots' canonical trees to leave alone.
struct Walk<'a> {
    dir: &'a Path,
    corpus_prefix: &'a str,
    kind: Kind,
    foreign_roots: &'a [PathBuf],
}

fn collect_from_dir(
    walk: Walk<'_>,
    out: &mut Vec<WayCandidate>,
    skip: &HashSet<String>,
    written: &mut HashSet<String>,
    seen_paths: &mut HashSet<PathBuf>,
    off: &mut Off<'_>,
) {
    let Walk { dir, corpus_prefix, kind, foreign_roots } = walk;
    let root_canon = canonical(dir);
    let md = match kind {
        Kind::Ways => crate::scanner::MdKind::Ways,
        Kind::Checks => crate::scanner::MdKind::Checks,
    };
    for path in crate::scanner::md_files(dir, md) {
        let path = path.as_path();

        // Identity and shadowing first: a duplicate sighting or a shadowed id
        // is dropped before its body is read.
        let id = match way_identity(path, dir, &root_canon, seen_paths, foreign_roots) {
            Some(id) => id,
            None => continue,
        };
        // Dedup-by-name (ADR-143): a higher-precedence root already claimed this
        // id, so the shadowed candidate is dropped before it can fire.
        if skip.contains(&id) {
            continue;
        }
        // A domain disable, a project toggle (ADR-131) or a project switched
        // off keeps the way out of matching. The id is claimed either way, so
        // a lower root's copy is not collected in its place.
        if kind == Kind::Ways {
            let why = match off {
                Off::All(_, why) => Some((*why).clone()),
                _ => discard::reason(&id),
            };
            if let Some(why) = why {
                let into = match off {
                    Off::Skip => continue,
                    Off::Collect(into) | Off::All(into, _) => into,
                };
                if let Some(candidate) = read_frontmatter(path).and_then(|fm| parse_candidate(&id, corpus_prefix, path, &fm)) {
                    written.insert(id.clone());
                    into.push(candidate, why);
                }
                continue;
            }
        }

        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        if !crate::frontmatter::opens_with_fence(&content) {
            continue;
        }

        if let Some(candidate) = parse_candidate(&id, corpus_prefix, path, &content) {
            written.insert(id.clone());
            out.push(candidate);
        }
    }
}

/// A way file up to the end of its frontmatter block; `None` when it does not
/// open with a fence or the block never closes. The body is not read.
fn read_frontmatter(path: &Path) -> Option<String> {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut out = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let fence = line.trim_end_matches(['\n', '\r']) == "---";
        if out.is_empty() && !fence {
            return None;
        }
        let closes = fence && !out.is_empty();
        out.push_str(&line);
        if closes {
            return Some(out);
        }
    }
}

/// Resolved identity of a way file for cross-root dedup. Falls back to the
/// walked path when the filesystem can't resolve it (then nothing is deduped,
/// which is the pre-existing behaviour).
fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Bare id for a walked way file, or `None` when the file was already collected
/// (by canonical path), resolves inside another root, or has no id. See
/// `WayRoots` for the rules.
fn way_identity(
    path: &Path,
    dir: &Path,
    root_canon: &Path,
    seen_paths: &mut HashSet<PathBuf>,
    foreign_roots: &[PathBuf],
) -> Option<String> {
    let canon = canonical(path);
    if foreign_roots.iter().any(|r| canon.starts_with(r)) {
        return None;
    }
    if !seen_paths.insert(canon.clone()) {
        return None;
    }
    let id = if canon.starts_with(root_canon) {
        way_id_from_path(&canon, root_canon)
    } else {
        way_id_from_path(path, dir)
    };
    (!id.is_empty()).then_some(id)
}

// ── Parsing ────────────────────────────────────────────────────

fn parse_candidate(id: &str, corpus_prefix: &str, path: &Path, content: &str) -> Option<WayCandidate> {
    let (fm, _) = crate::frontmatter::split(content)?;

    Some(WayCandidate {
        id: id.to_string(),
        // Bare id keeps driving session markers, show, and parent-boost; the
        // corpus_id (prefixed for project ways) is used only for embedding lookup.
        corpus_id: format!("{corpus_prefix}{id}"),
        path: path.to_path_buf(),
        pattern: crate::frontmatter::field(&fm, "pattern"),
        // Lenient boolean: authors write `true`/`True`, and a quoted "true"
        // also survives the field scan's trim. Anything else is false.
        pattern_strict: crate::frontmatter::field(&fm, "pattern_strict")
            .is_some_and(|v| v.trim_matches('"').eq_ignore_ascii_case("true")),
        commands: crate::frontmatter::field(&fm, "commands"),
        files: crate::frontmatter::field(&fm, "files"),
        tool_name: crate::frontmatter::field(&fm, "tool_name"),
        tool_event: crate::frontmatter::field(&fm, "tool_event"),
        description: crate::frontmatter::field(&fm, "description").unwrap_or_default(),
        vocabulary: crate::frontmatter::field(&fm, "vocabulary").unwrap_or_default(),
        // threshold: only read for ways with trigger: context-threshold (percentage).
        // Post-ADR-125, no semantic/BM25 meaning; default 0.0 is never compared for other triggers.
        threshold: crate::frontmatter::field(&fm, "threshold")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0.0),
        // config::global() — future migration: ctx.config.default_scope
        scope: crate::frontmatter::field(&fm, "scope")
            .unwrap_or_else(|| crate::config::global().default_scope.clone()),
        when_project: get_when_field(&fm, "project"),
        when_file_exists: get_when_field(&fm, "file_exists"),
        trigger: crate::frontmatter::field(&fm, "trigger"),
        trigger_path: crate::frontmatter::field(&fm, "path"),
    })
}

pub(crate) fn way_id_from_path(path: &Path, base: &Path) -> String {
    let parent = path.parent().unwrap_or(path);
    crate::util::path_to_id(parent.strip_prefix(base).unwrap_or(parent))
}

/// The value of `name` in the `when:` block, without a trailing YAML comment
/// (a `#` after a space).
pub(crate) fn get_when_field(fm: &str, name: &str) -> Option<String> {
    let mut in_when = false;
    let prefix = format!("  {name}:");
    for line in fm.lines() {
        if line == "when:" {
            in_when = true;
            continue;
        }
        if in_when {
            if let Some(val) = line.strip_prefix(&prefix) {
                let val = val.find(" #").map_or(val, |at| &val[..at]);
                return Some(val.trim().to_string());
            }
            if !line.starts_with("  ") && !line.is_empty() {
                break;
            }
        }
    }
    None
}

pub(crate) fn check_when(
    when_project: &Option<String>,
    when_file_exists: &Option<String>,
    project_dir: &str,
) -> bool {
    if when_project.is_none() && when_file_exists.is_none() {
        return true;
    }

    if let Some(ref wp) = when_project {
        // Only a leading `~` names the home directory: Windows short names
        // (`RUNNER~1`) carry one inside the path.
        let expanded = ways_core::config::expand_tilde(wp);
        let resolved = std::fs::canonicalize(&expanded).unwrap_or(expanded);
        let current = std::fs::canonicalize(project_dir)
            .unwrap_or_else(|_| PathBuf::from(project_dir));
        if resolved != current {
            return false;
        }
    }

    if let Some(ref wfe) = when_file_exists {
        if !exists_in_project(wfe, project_dir) {
            return false;
        }
    }

    true
}

/// Whether the `when:` block in a way file's `content` holds in `project_dir`.
pub(crate) fn when_holds(content: &str, project_dir: &str) -> bool {
    let Some((fm, _)) = crate::frontmatter::split(content) else { return true };
    check_when(&get_when_field(&fm, "project"), &get_when_field(&fm, "file_exists"), project_dir)
}

/// Whether `pattern`, a path or a glob relative to the project, names
/// something that exists there. The path is tried as written first, so a file
/// whose name holds a glob character is still found. A leading `/` is the
/// project's root, and a dangling link does not exist.
pub(crate) fn exists_in_project(pattern: &str, project_dir: &str) -> bool {
    // A drive (`C:`) inside the joined path would start it over from there. A
    // Windows file name holds no colon, so such a pattern names nothing here.
    if cfg!(windows) && pattern.contains(':') {
        return false;
    }
    if Path::new(&format!("{project_dir}/{pattern}")).exists() {
        return true;
    }
    let full = format!("{}/{pattern}", glob::Pattern::escape(project_dir));
    glob::glob(&full).is_ok_and(|mut paths| paths.any(|p| p.is_ok_and(|p| p.exists())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_when_value_ends_at_a_trailing_comment() {
        let fm = "when:\n  project: ~/.claude    # only here\n  file_exists: a#b.md\n";
        assert_eq!(get_when_field(fm, "project").as_deref(), Some("~/.claude"));
        assert_eq!(get_when_field(fm, "file_exists").as_deref(), Some("a#b.md"));
    }

    /// A `~` inside the path is part of a name, as in the Windows short name
    /// `RUNNER~1`, and a glob character in the project's own path is literal.
    #[test]
    fn a_when_block_reads_the_project_path_as_written() {
        let base = std::env::temp_dir().join(format!("ways-when-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let project = base.join("run~1").join("a[b]");
        std::fs::create_dir_all(project.join("docs")).unwrap();
        std::fs::write(project.join("docs/a.md"), "").unwrap();
        let dir = project.to_string_lossy().into_owned();
        let file = |p: &str| check_when(&None, &Some(p.to_string()), &dir);
        assert!(check_when(&Some(dir.clone()), &None, &dir));
        assert!(!check_when(&Some("~".to_string()), &None, &dir));
        assert!(file("docs/a.md") && file("docs/*.md") && !file("docs/*.txt"));
        // An absolute path is read from the project, not from the disk's root.
        std::fs::write(base.join("outside.txt"), "").unwrap();
        assert!(!file(&base.join("outside.txt").to_string_lossy()));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("gone", project.join("docs/dangling.lnk")).unwrap();
            assert!(!file("docs/dangling.lnk") && !file("docs/*.lnk"));
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    const LF: &str = "---\ndescription: hello\npattern: foo\n---\n# Body\n";
    const CRLF: &str = "---\r\ndescription: hello\r\npattern: foo\r\n---\r\n# Body\r\n";

    /// An alias link inside a root (`root/alias -> root/dom`) must not yield
    /// the same way file twice under two ids. (A link straight back at the
    /// root is caught by walkdir as a loop and never reaches us.)
    #[cfg(unix)]
    #[test]
    fn alias_link_inside_root_yields_each_way_once() {
        let root = std::env::temp_dir().join(format!("ways-cand-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("dom/alpha")).unwrap();
        std::fs::write(root.join("dom/alpha/alpha.md"), LF).unwrap();
        std::os::unix::fs::symlink(root.join("dom"), root.join("alias")).unwrap();

        let mut out = Vec::new();
        let mut written = HashSet::new();
        let mut seen_paths = HashSet::new();
        collect_from_dir(Walk { dir: &root, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &[] }, &mut out, &HashSet::new(), &mut written, &mut seen_paths, &mut Off::Skip);

        let ids: Vec<&str> = out.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["dom/alpha"], "got {ids:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two roots that resolve to the same directory (user root symlinked to
    /// core) are one root: the ways must still be collected, once.
    #[cfg(unix)]
    #[test]
    fn roots_resolving_to_the_same_dir_are_not_foreign_to_each_other() {
        let base = std::env::temp_dir().join(format!("ways-sameroot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let core = base.join("core");
        let user = base.join("user");
        std::fs::create_dir_all(core.join("dom/alpha")).unwrap();
        std::fs::write(core.join("dom/alpha/alpha.md"), LF).unwrap();
        std::os::unix::fs::symlink(&core, &user).unwrap();
        let roots = WayRoots { project: base.join("absent"), all: vec![user.clone(), core.clone()] };
        assert!(roots.foreign_to(&user).is_empty());
        assert!(roots.foreign_to(&core).is_empty());

        let mut out = Vec::new();
        let mut written = HashSet::new();
        let mut seen_paths = HashSet::new();
        collect_from_dir(Walk { dir: &user, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &roots.foreign_to(&user) }, &mut out, &HashSet::new(), &mut written, &mut seen_paths, &mut Off::Skip);
        let claimed = written.clone();
        collect_from_dir(Walk { dir: &core, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &roots.foreign_to(&core) }, &mut out, &claimed, &mut written, &mut seen_paths, &mut Off::Skip);
        let ids: Vec<&str> = out.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["dom/alpha"], "got {ids:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A link from the user root into the core root: the user root yields
    /// nothing for it, the core root yields it once under its proper id.
    #[cfg(unix)]
    #[test]
    fn link_into_another_root_is_collected_by_that_root_only() {
        let base = std::env::temp_dir().join(format!("ways-xroot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let user = base.join("user");
        let core = base.join("core");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(core.join("dom/alpha")).unwrap();
        std::fs::write(core.join("dom/alpha/alpha.md"), LF).unwrap();
        std::os::unix::fs::symlink(&core, user.join("ways")).unwrap();

        let mut out = Vec::new();
        let mut written = HashSet::new();
        let mut seen_paths = HashSet::new();
        collect_from_dir(Walk { dir: &user, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &[canonical(&core)] }, &mut out, &HashSet::new(), &mut written, &mut seen_paths, &mut Off::Skip);
        assert!(out.is_empty(), "user root must not collect core's files: {:?}", out.iter().map(|c| &c.id).collect::<Vec<_>>());
        let claimed = written.clone();
        collect_from_dir(Walk { dir: &core, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &[canonical(&user)] }, &mut out, &claimed, &mut written, &mut seen_paths, &mut Off::Skip);

        let ids: Vec<&str> = out.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["dom/alpha"], "got {ids:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn fields_parse_identically_across_line_endings() {
        let (lf, _) = crate::frontmatter::split(LF).expect("LF frontmatter");
        let (crlf, _) = crate::frontmatter::split(CRLF).expect("CRLF frontmatter");
        assert_eq!(crate::frontmatter::field(&lf, "pattern").as_deref(), Some("foo"));
        assert_eq!(crate::frontmatter::field(&crlf, "pattern").as_deref(), Some("foo"));
        assert_eq!(crate::frontmatter::field(&crlf, "description").as_deref(), Some("hello"));
    }

    fn write_way(root: &Path, id: &str) {
        let leaf = id.rsplit('/').next().unwrap_or(id);
        let dir = root.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{leaf}.md")), "---\npattern: x\n---\n# w\n").unwrap();
    }

    #[test]
    fn user_candidate_fires_and_shadows_core() {
        // collect_from_dir takes the dir explicitly (no env), so the dedup chain
        // is testable directly. Models the user→core leg of collect_candidates.
        let base =
            std::env::temp_dir().join(format!("ways-cand-{}-{}", std::process::id(), "shadow"));
        let _ = std::fs::remove_dir_all(&base);
        let user = base.join("user");
        let core = base.join("core");
        write_way(&user, "meta/foo"); // shadows core foo
        write_way(&user, "meta/baz"); // unique user way — must still become a candidate
        write_way(&core, "meta/foo");
        write_way(&core, "meta/bar");

        let mut candidates = Vec::new();
        let mut seen = HashSet::new();
        let mut seen_paths = HashSet::new();
        collect_from_dir(Walk { dir: &user, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &[] }, &mut candidates, &HashSet::new(), &mut seen, &mut seen_paths, &mut Off::Skip);
        let claimed = seen.clone();
        collect_from_dir(Walk { dir: &core, corpus_prefix: "", kind: Kind::Ways, foreign_roots: &[] }, &mut candidates, &claimed, &mut seen, &mut seen_paths, &mut Off::Skip);

        let ids: Vec<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
        // The blocker: a unique user way must be a candidate (i.e. can fire).
        assert!(ids.contains(&"meta/baz"), "unique user way must become a candidate: {ids:?}");
        assert!(ids.contains(&"meta/bar"), "core-only way present: {ids:?}");
        // Shadow: foo appears once, and it's the USER file (its gating fields win).
        assert_eq!(ids.iter().filter(|i| **i == "meta/foo").count(), 1, "foo deduped: {ids:?}");
        let foo = candidates.iter().find(|c| c.id == "meta/foo").unwrap();
        assert!(foo.path.starts_with(&user), "the surviving foo candidate is the user's");

        let _ = std::fs::remove_dir_all(&base);
    }
}
