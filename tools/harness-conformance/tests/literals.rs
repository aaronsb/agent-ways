// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Harness names stay out of the core's code.
//!
//! The test reads the non-test sources of every core crate
//! (`harness_conformance::CORE`), and of `ways-cli` outside its composition
//! root (`src/main.rs`), and finds each harness literal: a string literal
//! that holds `.claude`, `.codex`, `.gemini`, `CLAUDE_`, `CODEX_`,
//! `GEMINI_`, `settings.json` or `config.toml`, and a harness's program
//! name in `Command::new`. It also reads the text a `concat!` joins, the
//! file an `include_str!` names, and a program name held in a `const` or
//! `static` that a `Command::new` names. Comments and test modules are not
//! read. Each hit sits in `tests/literal-allowlist.txt` with its count, the
//! issue that removes it and its reason.
//!
//! A count above the allowlist's fails: a new hit takes a decision and a
//! line. A count below it passes, and the test prints a note to lower the
//! count, so the next change that touches the list shrinks it. A line with
//! no hit left fails, since it would allow a hit back unseen.
//!
//! The scan is lexical. It misses a name built at run time, such as
//! `format!` or `String::push_str` over pieces, a program name reached
//! through a variable or a function, and a literal in a macro other than
//! `concat!` and `include_str!`. An `include_str!` whose argument is not a
//! plain string literal fails the test, since the scan cannot read its
//! file.
//!
//! References:
//! - ADR-520 item 8: the literal test and its allowlist.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

const LITERALS: &[&str] = &[".claude", ".codex", ".gemini", "CLAUDE_", "CODEX_", "GEMINI_", "settings.json", "config.toml"];
const PROGRAMS: &[&str] = &["claude", "codex", "gemini"];

/// The crates scanned besides the core: ways-cli, whose composition root
/// is left out.
const ALSO_SCANNED: &[&str] = &["ways-cli"];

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

/// The name a `const` or `static` binds a string literal to: the word
/// after `const` or `static` (and `mut`) in the few tokens before `= "..."`.
fn bound_name(toks: &[Tok], k: usize) -> Option<&str> {
    if k < 2 || toks[k - 1] != Tok::Punct('=') {
        return None;
    }
    let from = k.saturating_sub(10);
    let at = (from..k).rev().find(|&j| matches!(&toks[j], Tok::Word(w) if w == "const" || w == "static"))?;
    let mut n = at + 1;
    if matches!(toks.get(n), Some(Tok::Word(w)) if w == "mut") {
        n += 1;
    }
    match toks.get(n) {
        Some(Tok::Word(w)) => Some(w),
        _ => None,
    }
}

/// The index of the `)` that closes the `(` at `open`.
fn closing(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0;
    for (j, t) in toks.iter().enumerate().skip(open) {
        match t {
            Tok::Punct('(') => depth += 1,
            Tok::Punct(')') => {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
    }
    toks.len()
}

/// The text the scan reads at each string literal: the literal, the text a
/// `concat!` joins (read once, at its first literal), or the file an
/// `include_str!` names. Each comes with the label its hits are listed
/// under.
fn texts(file: &Path, toks: &[Tok]) -> Vec<(usize, String, &'static str)> {
    let word = |j: usize, w: &str| matches!(toks.get(j), Some(Tok::Word(x)) if x == w);
    let mac = |j: usize, w: &str| word(j, w) && toks.get(j + 1) == Some(&Tok::Punct('!')) && toks.get(j + 2) == Some(&Tok::Punct('('));
    let mut out = Vec::new();
    let mut skip_to = 0;
    for k in 0..toks.len() {
        if k < skip_to {
            continue;
        }
        if mac(k, "concat") {
            let end = closing(toks, k + 2);
            let joined: String = toks[k + 3..end].iter().filter_map(|t| if let Tok::Str(s) = t { Some(s.as_str()) } else { None }).collect();
            out.push((k, joined, ""));
            skip_to = end;
        } else if mac(k, "include_str") {
            // Only a plain string literal names a file the scan can read; any
            // other argument, such as `concat!(env!(...), ...)`, fails here
            // rather than go unread.
            let (Some(Tok::Str(rel)), Some(Tok::Punct(')'))) = (toks.get(k + 3), toks.get(k + 4)) else {
                panic!("{}: an include_str! whose argument is not a plain string literal; the scan cannot read the file it names. Name the file with a literal, or teach the scan this form", file.display());
            };
            let text = std::fs::read_to_string(file.parent().unwrap_or(Path::new(".")).join(rel)).unwrap_or_else(|e| panic!("{}: include_str!({rel:?}): {e}", file.display()));
            out.push((k, text, " in include_str!"));
            skip_to = k + 5;
        } else if let Tok::Str(s) = &toks[k] {
            out.push((k, s.clone(), ""));
        }
    }
    out
}

/// The non-test tokens of every file the scan reads.
fn scanned() -> Vec<(PathBuf, Vec<Tok>)> {
    let root = tools();
    let mut scanned: Vec<(PathBuf, Vec<Tok>)> = Vec::new();
    for krate in harness_conformance::CORE.iter().chain(ALSO_SCANNED) {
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
            scanned.push((f, strip_tests(toks)));
        }
    }
    scanned
}

/// Each (file, literal) and how often it occurs.
fn hits() -> BTreeMap<(String, String), usize> {
    let root = tools();
    let mut out = BTreeMap::new();
    let scanned = scanned();
    // A program name a const or static holds, by the name it is bound to.
    let mut programs: BTreeMap<String, String> = BTreeMap::new();
    for (_, toks) in &scanned {
        for (k, t) in toks.iter().enumerate() {
            if let (Tok::Str(s), Some(name)) = (t, bound_name(toks, k)) {
                if PROGRAMS.contains(&s.as_str()) {
                    programs.insert(name.to_string(), s.clone());
                }
            }
        }
    }
    for (f, toks) in &scanned {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        for (_, text, label) in texts(f, toks) {
            for lit in LITERALS {
                let n = text.matches(lit).count();
                if n > 0 {
                    *out.entry((rel.clone(), format!("{lit}{label}"))).or_insert(0) += n;
                }
            }
        }
        let word = |j: usize, w: &str| matches!(toks.get(j), Some(Tok::Word(x)) if x == w);
        for k in 5..toks.len() {
            let in_command = word(k - 5, "Command") && toks[k - 4] == Tok::Punct(':') && toks[k - 3] == Tok::Punct(':') && word(k - 2, "new") && toks[k - 1] == Tok::Punct('(');
            if !in_command {
                continue;
            }
            let program = match &toks[k] {
                Tok::Str(s) if PROGRAMS.contains(&s.as_str()) => Some(s.clone()),
                Tok::Word(w) if toks.get(k + 1) == Some(&Tok::Punct(')')) => programs.get(w).cloned(),
                _ => None,
            };
            if let Some(p) = program {
                *out.entry((rel.clone(), format!("Command::new(\"{p}\")"))).or_insert(0) += 1;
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
            // Written to stderr itself, past the test harness's capture, so
            // the note shows on a passing run.
            Some(a) if a.count > *n => {
                let _ = writeln!(std::io::stderr(), "note: {f}: {n} {l:?} literal(s) left; lower the allowlist's count from {} to {n} ({})", a.count, a.issue);
            }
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

/// The features the shared code asks a session's registry row for are the
/// ones `engine::UNANSWERED` lists, which the stub's borrowed row is held to.
/// `harness-api` holds the rows, and `activation-core` asks for the feature an
/// activation item names.
#[test]
fn unanswered_lists_every_feature_the_engine_asks_for() {
    use harness_conformance::engine::UNANSWERED;
    let tables = ["harness-api", "activation-core"].map(|c| tools().join(c));
    let mut asked = std::collections::BTreeSet::new();
    for (f, toks) in scanned().iter().filter(|(f, _)| !tables.iter().any(|t| f.starts_with(t))) {
        for w in toks.windows(4) {
            if let [Tok::Word(e), Tok::Punct(':'), Tok::Punct(':'), Tok::Word(name)] = w {
                if e == "Facility" && name != "ALL" {
                    let facility = harness_api::Facility::ALL.into_iter().find(|x| format!("{x:?}") == *name);
                    asked.insert(facility.unwrap_or_else(|| panic!("{}: Facility::{name}", f.display())));
                }
            }
        }
    }
    assert_eq!(asked, UNANSWERED.iter().copied().collect());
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

    // concat! is read joined, once; a const program name is bound.
    let src = r#"const P: &str = "claude"; const Q: &str = concat!(".cl", "aude", "/x");"#;
    let toks = lex(src);
    assert_eq!(bound_name(&toks, toks.iter().position(|t| *t == Tok::Str("claude".into())).unwrap()), Some("P"));
    let read: Vec<String> = texts(Path::new("/nowhere/x.rs"), &toks).into_iter().map(|(_, t, _)| t).collect();
    assert_eq!(read, ["claude", ".claude/x"]);
}

/// An include_str! the scan cannot read fails the test, rather than go
/// unread.
#[test]
#[should_panic(expected = "not a plain string literal")]
fn an_include_str_of_a_built_path_fails_the_scan() {
    let toks = lex(r#"const T: &str = include_str!(concat!(env!("OUT_DIR"), "/x.txt"));"#);
    texts(Path::new("/nowhere/x.rs"), &toks);
}
