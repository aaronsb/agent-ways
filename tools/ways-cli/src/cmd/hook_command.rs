// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The hook commands activation writes into a harness's configuration.
//!
//! The app ships each hook command as a template whose executable starts
//! with a placeholder: `{bin}/ways hook prompt` runs a binary from the app's
//! `bin/`, and `{app}/hooks/ways/check-setup.sh` runs a script from the app.
//! [`HookPaths::render`] fills the placeholder with the absolute path, in
//! double quotes, so the command runs under any shell without an expansion
//! of its own and a path holding a space stays one word. Claude Code's
//! settings.json merge renders through here, and a Codex plan renders its
//! hook commands the same way.
//!
//! References:
//! - ADR-519 item 3: the binaries live at one stable path in the app.

use std::path::{Path, PathBuf};

/// The two directories a hook command names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookPaths {
    /// What `{bin}` stands for: the app's `bin/`.
    pub bin: PathBuf,
    /// What `{app}` stands for: the app itself.
    pub app: PathBuf,
}

impl HookPaths {
    /// The installed app's: [`crate::paths::bin_root`] and
    /// [`crate::paths::data_root`].
    pub fn installed() -> Self {
        Self { bin: crate::paths::bin_root(), app: crate::paths::data_root() }
    }

    /// The app at `app`'s: its `bin/` and itself. For the installed app this
    /// is [`HookPaths::installed`].
    pub fn of_app(app: &Path) -> Self {
        Self { bin: app.join("bin"), app: app.to_path_buf() }
    }

    /// `template` with its leading `{bin}` or `{app}` replaced by that path
    /// and the executable quoted, as in `"/home/u/.local/share/agent-ways/bin/ways" hook prompt`.
    /// A template without a placeholder comes back unchanged.
    pub fn render(&self, template: &str) -> String {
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

    /// A settings.json `hooks` block with every command rendered.
    pub fn render_hooks(&self, hooks: &serde_json::Value) -> serde_json::Value {
        let mut out = hooks.clone();
        if let Some(events) = out.as_object_mut() {
            for entries in events.values_mut().filter_map(|v| v.as_array_mut()) {
                for cmd in entries.iter_mut().filter_map(|e| e.get_mut("hooks")).filter_map(|h| h.as_array_mut()).flatten() {
                    if let Some(c) = cmd.get("command").and_then(|c| c.as_str()).map(|c| self.render(c)) {
                        cmd["command"] = serde_json::Value::String(c);
                    }
                }
            }
        }
        out
    }
}

/// `path` as a rendered hook command names it, a shell reading it: on
/// Windows, where Claude Code runs hooks under Git Bash, in the form
/// [`path_key`] gives. A test that expects a rendered path builds it here.
pub(crate) fn portable(path: &Path) -> String {
    let s = path.to_string_lossy();
    if cfg!(windows) {
        path_key(&s)
    } else {
        s.into_owned()
    }
}

/// `path` in the one form two spellings of a Windows path share:
/// `/`-separated, and a leading drive letter upper case. Hook ownership
/// compares a command's executable with an app root in this form, so
/// `C:\Users\a` and `c:/Users/a` name the same root.
pub(crate) fn path_key(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    if s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic() {
        s[..1].make_ascii_uppercase();
    }
    s
}

/// `s` escaped for the inside of a shell's double quotes.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &str) -> HookPaths {
        HookPaths::of_app(Path::new(root))
    }

    #[test]
    fn a_placeholder_becomes_the_quoted_absolute_path() {
        let p = paths("/home/u/.local/share/agent-ways");
        assert_eq!(p.render("{bin}/ways hook prompt"), "\"/home/u/.local/share/agent-ways/bin/ways\" hook prompt");
        assert_eq!(p.render("{app}/hooks/ways/check-setup.sh"), "\"/home/u/.local/share/agent-ways/hooks/ways/check-setup.sh\"");
    }

    #[test]
    fn a_path_with_a_space_or_a_dollar_stays_one_literal_word() {
        let p = paths("/Users/A B/$x/agent-ways");
        assert_eq!(p.render("{bin}/ways init"), "\"/Users/A B/\\$x/agent-ways/bin/ways\" init");
    }

    #[test]
    fn a_path_key_is_slash_separated_with_an_upper_case_drive() {
        assert_eq!(path_key("c:\\Users\\a b\\agent-ways"), "C:/Users/a b/agent-ways");
        assert_eq!(path_key("C:/Users/a"), "C:/Users/a");
        assert_eq!(path_key("/home/u/.local/share/agent-ways"), "/home/u/.local/share/agent-ways");
        assert_eq!(path_key(""), "");
    }

    #[test]
    fn the_installed_app_s_bin_is_bin_root() {
        assert_eq!(HookPaths::of_app(&crate::paths::data_root()), HookPaths::installed());
    }

    #[test]
    fn a_command_without_a_placeholder_is_unchanged() {
        let p = paths("/a");
        assert_eq!(p.render("echo {bin}"), "echo {bin}");
        assert_eq!(p.render("/usr/bin/true"), "/usr/bin/true");
    }

    #[test]
    fn every_command_of_a_hooks_block_is_rendered_and_the_rest_kept() {
        let p = paths("/a");
        let hooks = serde_json::json!({ "Stop": [ { "hooks": [
            { "type": "command", "command": "{bin}/ways hook stop", "timeout": 10 },
            { "type": "command", "command": "{app}/hooks/ways/attend-drain-stop.sh" } ] } ] });
        let got = p.render_hooks(&hooks);
        assert_eq!(got["Stop"][0]["hooks"][0]["command"], "\"/a/bin/ways\" hook stop");
        assert_eq!(got["Stop"][0]["hooks"][0]["timeout"], 10);
        assert_eq!(got["Stop"][0]["hooks"][1]["command"], "\"/a/hooks/ways/attend-drain-stop.sh\"");
    }
}
