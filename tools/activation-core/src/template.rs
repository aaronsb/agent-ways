// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `{bin}` and `{app}` in a spec's strings, rendered for one app root.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// The two roots a template names: `{app}` and `{bin}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roots {
    pub app: PathBuf,
    pub bin: PathBuf,
}

impl Roots {
    /// The roots of an app installed at `app`, whose binaries are in
    /// `app/bin`.
    pub fn of_app(app: &Path) -> Roots {
        Roots { app: app.to_path_buf(), bin: app.join("bin") }
    }

    /// A command template as one shell word: a leading `{bin}` or `{app}`
    /// and the rest of the first word become the absolute path, double
    /// quoted so a space or a `$` in it stays literal; the arguments after
    /// the first word are kept. A command with no leading placeholder is
    /// returned as written.
    pub fn command(&self, template: &str) -> String {
        let (root, rest) = if let Some(rest) = template.strip_prefix("{bin}") {
            (&self.bin, rest)
        } else if let Some(rest) = template.strip_prefix("{app}") {
            (&self.app, rest)
        } else {
            return template.to_string();
        };
        let (tail, args) = match rest.find(char::is_whitespace) {
            Some(i) => rest.split_at(i),
            None => (rest, ""),
        };
        format!("\"{}\"{args}", double_quoted(&format!("{}{tail}", portable(root))))
    }

    /// `{bin}` and `{app}` anywhere in `s`, replaced by the plain paths.
    pub fn plain(&self, s: &str) -> String {
        s.replace("{bin}", &portable(&self.bin)).replace("{app}", &portable(&self.app))
    }

    /// Every string in `v` rendered with [`Roots::plain`].
    pub fn plain_value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.plain(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.plain_value(x)).collect()),
            Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), self.plain_value(x))).collect()),
            other => other.clone(),
        }
    }
}

/// A path with `/` separators and an upper-case drive letter, the form
/// every comparison uses.
pub fn path_key(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    if s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic() {
        s[..1].make_ascii_uppercase();
    }
    s
}

fn portable(path: &Path) -> String {
    let s = path.to_string_lossy();
    if cfg!(windows) {
        path_key(&s)
    } else {
        s.into_owned()
    }
}

fn double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `cmd` with its first word quoted, the form the merge writes, so a path
/// that later expands to one holding a space stays one word.
pub fn quote_first_token(cmd: &str) -> String {
    if cmd.starts_with('"') {
        return cmd.to_string();
    }
    match cmd.find(' ') {
        None => format!("\"{cmd}\""),
        Some(i) => format!("\"{}\"{}", &cmd[..i], &cmd[i..]),
    }
}

/// The executable of a command: the leading double-quoted span read as a
/// shell reads double quotes, else the run up to the first whitespace.
pub fn exe_token(cmd: &str) -> String {
    if let Some(rest) = cmd.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' if matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) => out.extend(chars.next()),
                c => out.push(c),
            }
        }
        out
    } else {
        cmd.split_whitespace().next().unwrap_or(cmd).to_string()
    }
}

/// The root a command `template` names if its executable rendered to
/// `exe`: `exe` less the template's path after `{app}`, or after `{bin}`
/// together with the `/bin` an app root holds its binaries under.
pub fn root_for(template: &str, exe: &str) -> Option<String> {
    let (tail, under_bin) = match template.strip_prefix("{bin}") {
        Some(rest) => (rest, true),
        None => (template.strip_prefix("{app}")?, false),
    };
    let tail = tail.split(char::is_whitespace).next().unwrap_or(tail);
    let suffix = if under_bin { format!("/bin{tail}") } else { tail.to_string() };
    path_key(exe).strip_suffix(&suffix).filter(|r| !r.is_empty()).map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_template_becomes_one_quoted_word() {
        let r = Roots::of_app(Path::new("/Users/A B/$x/app"));
        assert_eq!(r.command("{bin}/tool init"), "\"/Users/A B/\\$x/app/bin/tool\" init");
        assert_eq!(r.command("{app}/hooks/x.sh"), "\"/Users/A B/\\$x/app/hooks/x.sh\"");
        assert_eq!(r.command("echo {bin}"), "echo {bin}");
        assert_eq!(exe_token(&r.command("{bin}/tool init")), "/Users/A B/$x/app/bin/tool");
        assert_eq!(root_for("{bin}/tool init", "/Users/A B/$x/app/bin/tool").as_deref(), Some("/Users/A B/$x/app"));
        assert_eq!(root_for("{app}/hooks/x.sh", "/a/hooks/x.sh").as_deref(), Some("/a"));
        assert_eq!(root_for("/usr/bin/true", "/usr/bin/true"), None);
    }

    #[test]
    fn plain_rendering_replaces_every_placeholder() {
        let r = Roots { app: "/a".into(), bin: "/b".into() };
        assert_eq!(r.plain_value(&serde_json::json!({"command": "{bin}/srv", "args": ["{app}/x", 1]})), serde_json::json!({"command": "/b/srv", "args": ["/a/x", 1]}));
        assert_eq!(quote_first_token("/x/y run"), "\"/x/y\" run");
        assert_eq!(quote_first_token("\"/x/y\" run"), "\"/x/y\" run");
        assert_eq!(path_key("c:\\U\\a"), "C:/U/a");
    }
}
