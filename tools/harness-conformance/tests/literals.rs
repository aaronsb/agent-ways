// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Harness names stay out of the core's code.
//!
//! The test reads the non-test sources of every core crate, and of
//! `ways-cli` outside its composition root (`src/main.rs`), and finds each
//! harness literal: a string literal that holds `.claude`, `.codex`,
//! `.gemini`, `CLAUDE_`, `CODEX_`, `GEMINI_`, `settings.json` or
//! `config.toml`, and a harness's program name in `Command::new`. Comments
//! and test modules are not read. Each hit sits in
//! `tests/literal-allowlist.txt` with its count, the issue that removes it
//! and its reason. A count must equal the hits found: a new hit fails, and
//! so does a hit removed without lowering its count, so the list only
//! shrinks, apart from a decision that adds to it.
//!
//! References:
//! - ADR-520 item 8: the literal test and its allowlist.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const LITERALS: &[&str] = &[".claude", ".codex", ".gemini", "CLAUDE_", "CODEX_", "GEMINI_", "settings.json", "config.toml"];
const PROGRAMS: &[&str] = &["claude", "codex", "gemini"];

/// The crates every harness shares, and ways-cli, whose composition root is
/// left out.
///
/// References:
/// - ADR-520 item 8: which crates count as core.
const SCANNED: &[&str] = &[
    "harness-api",
    "activation-core",
    "host-process",
    "hook-host",
    "ways-core",
    "ways-hooks",
    "judge-core",
    "agent-settings",
    "attend-presence",
    "attend-state",
    "attend-groups",
    "attend-membership",
    "attend-instances",
    "attend-config",
    "ways-cli",
];

const COMPOSITION_ROOTS: &[&str] = &["ways-cli/src/main.rs"];

fn tools() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// A token of Rust source, as far as this test needs: a string literal's
/// contents, an identifier or punctuation; comments and char literals are
/// dropped.
#[derive(Debug, PartialEq)]
enum Tok {
    Str(String),
    Word(String),
    Punct(char),
}

fn lex(src: &str) -> Vec<Tok> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if ch == '"' || ((ch == 'r' || ch == 'b') && starts_raw_or_byte(&c, i)) {
            let (s, next) = string(&c, i);
            out.push(Tok::Str(s));
            i = next;
        } else if ch == '\'' {
            // A char literal or a lifetime.
            if c.get(i + 1) == Some(&'\\') {
                i += 2;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else if ch.is_alphanumeric() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Word(c[start..i].iter().collect()));
        } else {
            if !ch.is_whitespace() {
                out.push(Tok::Punct(ch));
            }
            i += 1;
        }
    }
    out
}

fn starts_raw_or_byte(c: &[char], i: usize) -> bool {
    // An identifier that merely starts with r or b is not a literal.
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return false;
    }
    let mut j = i;
    if c[j] == 'b' {
        j += 1;
    }
    if c.get(j) == Some(&'r') {
        j += 1;
        while c.get(j) == Some(&'#') {
            j += 1;
        }
    }
    j > i && c.get(j) == Some(&'"')
}

/// The contents of the string literal at `i`, and the index after it.
fn string(c: &[char], mut i: usize) -> (String, usize) {
    if c[i] == 'b' {
        i += 1;
    }
    if c[i] == 'r' {
        i += 1;
        let mut hashes = 0;
        while c[i] == '#' {
            hashes += 1;
            i += 1;
        }
        i += 1;
        let start = i;
        loop {
            if i >= c.len() {
                return (c[start..].iter().collect(), i);
            }
            if c[i] == '"' && (0..hashes).all(|k| c.get(i + 1 + k) == Some(&'#')) {
                return (c[start..i].iter().collect(), i + 1 + hashes);
            }
            i += 1;
        }
    }
    i += 1;
    let mut s = String::new();
    while i < c.len() && c[i] != '"' {
        if c[i] == '\\' {
            s.push(c[i]);
            i += 1;
        }
        if i < c.len() {
            s.push(c[i]);
        }
        i += 1;
    }
    (s, i + 1)
}

/// The files of the modules `file` declares as `#[cfg(test)] mod name;`.
fn test_module_files(file: &Path, toks: &[Tok]) -> Vec<PathBuf> {
    let is = |t: Option<&Tok>, w: &str| matches!(t, Some(Tok::Word(x)) if x == w);
    let p = |t: Option<&Tok>, ch: char| matches!(t, Some(Tok::Punct(x)) if *x == ch);
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let dir = file.parent().unwrap_or(Path::new("."));
    // A module's children live beside mod.rs, lib.rs and main.rs, and in a
    // folder named for any other file.
    let base = if matches!(stem, "mod" | "lib" | "main") { dir.to_path_buf() } else { dir.join(stem) };
    let mut out = Vec::new();
    for i in 0..toks.len() {
        let header = [(0, '#'), (1, '['), (3, '('), (5, ')'), (6, ']'), (9, ';')].iter().all(|(k, ch)| p(toks.get(i + k), *ch))
            && is(toks.get(i + 2), "cfg")
            && is(toks.get(i + 4), "test")
            && is(toks.get(i + 7), "mod");
        if let (true, Some(Tok::Word(name))) = (header, toks.get(i + 8)) {
            out.push(base.join(format!("{name}.rs")));
            out.push(base.join(name).join("mod.rs"));
        }
    }
    out
}

/// Each (file, literal) and how often it occurs.
fn hits() -> BTreeMap<(String, String), usize> {
    let root = tools();
    let mut out = BTreeMap::new();
    for krate in SCANNED {
        let mut files = Vec::new();
        rust_files(&root.join(krate).join("src"), &mut files);
        assert!(!files.is_empty(), "{krate} has no sources: the scan would be vacuous");
        let lexed: Vec<(PathBuf, Vec<Tok>)> = files.into_iter().map(|f| {
            let toks = lex(&std::fs::read_to_string(&f).unwrap());
            (f, toks)
        }).collect();
        let tests: Vec<PathBuf> = lexed.iter().flat_map(|(f, t)| test_module_files(f, t)).collect();
        for (f, toks) in lexed {
            let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if COMPOSITION_ROOTS.contains(&rel.as_str()) || tests.contains(&f) {
                continue;
            }
            let toks = strip_tests(toks);
            for (k, t) in toks.iter().enumerate() {
                let Tok::Str(s) = t else { continue };
                for lit in LITERALS {
                    let n = s.matches(lit).count();
                    if n > 0 {
                        *out.entry((rel.clone(), lit.to_string())).or_insert(0) += n;
                    }
                }
                let word = |j: usize, w: &str| matches!(toks.get(j), Some(Tok::Word(x)) if x == w);
                let in_command = k >= 5 && word(k - 5, "Command") && toks[k - 4] == Tok::Punct(':') && toks[k - 3] == Tok::Punct(':') && word(k - 2, "new") && toks[k - 1] == Tok::Punct('(');
                if in_command && PROGRAMS.contains(&s.as_str()) {
                    *out.entry((rel.clone(), format!("Command::new(\"{s}\")"))).or_insert(0) += 1;
                }
            }
        }
    }
    out
}

/// The tokens with every `#[cfg(test)] mod name { ... }` removed.
fn strip_tests(toks: Vec<Tok>) -> Vec<Tok> {
    let is = |t: Option<&Tok>, w: &str| matches!(t, Some(Tok::Word(x)) if x == w);
    let p = |t: Option<&Tok>, ch: char| matches!(t, Some(Tok::Punct(x)) if *x == ch);
    let mut keep = vec![true; toks.len()];
    let mut i = 0;
    while i < toks.len() {
        let header = [(0, '#'), (1, '['), (3, '('), (5, ')'), (6, ']'), (9, '{')].iter().all(|(k, ch)| p(toks.get(i + k), *ch))
            && is(toks.get(i + 2), "cfg")
            && is(toks.get(i + 4), "test")
            && is(toks.get(i + 7), "mod");
        if !header {
            i += 1;
            continue;
        }
        let mut depth = 0;
        let mut j = i + 9;
        while j < toks.len() {
            if p(toks.get(j), '{') {
                depth += 1;
            } else if p(toks.get(j), '}') {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j += 1;
        }
        for k in keep.iter_mut().take((j + 1).min(toks.len())).skip(i) {
            *k = false;
        }
        i = j + 1;
    }
    toks.into_iter().zip(keep).filter(|(_, k)| *k).map(|(t, _)| t).collect()
}

struct Allowed {
    count: usize,
    issue: String,
    reason: String,
}

fn allowlist() -> BTreeMap<(String, String), Allowed> {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/literal-allowlist.txt")).expect("the allowlist");
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split(" | ").map(str::trim).collect();
        assert_eq!(cols.len(), 5, "allowlist line {}: file | literal | count | issue | reason", n + 1);
        let count = cols[2].parse().unwrap_or_else(|_| panic!("allowlist line {}: count {:?}", n + 1, cols[2]));
        assert!(!cols[3].is_empty() && !cols[4].is_empty(), "allowlist line {}: each hit names its issue and reason", n + 1);
        let prev = out.insert((cols[0].to_string(), cols[1].to_string()), Allowed { count, issue: cols[3].into(), reason: cols[4].into() });
        assert!(prev.is_none(), "allowlist line {}: listed twice", n + 1);
    }
    out
}

#[test]
fn the_core_holds_no_harness_literal_outside_the_allowlist() {
    let found = hits();
    let allowed = allowlist();
    if std::env::var_os("LITERALS_PRINT").is_some() {
        for ((f, l), n) in &found {
            let (issue, reason) = allowed.get(&(f.clone(), l.clone())).map_or(("?", "?"), |a| (a.issue.as_str(), a.reason.as_str()));
            println!("{f} | {l} | {n} | {issue} | {reason}");
        }
    }
    let mut problems = Vec::new();
    for ((f, l), n) in &found {
        match allowed.get(&(f.clone(), l.clone())) {
            None => problems.push(format!("{f}: {n} new {l:?} literal(s), outside the allowlist")),
            Some(a) if a.count < *n => problems.push(format!("{f}: {n} {l:?} literal(s), the allowlist has {} ({})", a.count, a.issue)),
            Some(a) if a.count > *n => problems.push(format!("{f}: {n} {l:?} literal(s) left; lower the allowlist's count from {} ({})", a.count, a.issue)),
            Some(_) => {}
        }
    }
    for ((f, l), a) in &allowed {
        if !found.contains_key(&(f.clone(), l.clone())) {
            problems.push(format!("{f}: no {l:?} literal left; remove its allowlist line ({})", a.issue));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The scanner reads string literals only, skips comments and test
/// modules, and finds a program name in a command.
#[test]
fn the_scanner_reads_literals_and_skips_comments_and_tests() {
    let src = r##"
        // a comment naming ".claude" is not read
        /* nor "CLAUDE_X" here */
        fn f() -> &'static str { let _c = 'x'; let _ = Command::new("codex"); r#"raw ".gemini""# }
        const S: &str = "settings.json";
        #[cfg(test)]
        mod tests { const T: &str = ".claude"; }
        const AFTER: &str = "CODEX_HOME";
        #[cfg(test)]
        mod card_tests;
    "##;
    let toks = strip_tests(lex(src));
    let strs: Vec<&str> = toks.iter().filter_map(|t| if let Tok::Str(s) = t { Some(s.as_str()) } else { None }).collect();
    assert_eq!(strs, ["codex", "raw \".gemini\"", "settings.json", "CODEX_HOME"]);
    let declared = test_module_files(Path::new("/c/src/cmd/settings.rs"), &lex(src));
    assert_eq!(declared, [PathBuf::from("/c/src/cmd/settings/card_tests.rs"), PathBuf::from("/c/src/cmd/settings/card_tests/mod.rs")]);
    let toks = lex(src);
    let found = toks.windows(6).any(|w| w[0] == Tok::Word("Command".into()) && w[5] == Tok::Str("codex".into()));
    assert!(found, "a program name in Command::new is seen");
}
