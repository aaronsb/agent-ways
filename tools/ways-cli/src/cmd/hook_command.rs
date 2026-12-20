// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Map the handlers in Claude Code's settings through the common
//! template renderer. The driver uses these same roots and quoting rules.

pub use activation_core::template::Roots as HookPaths;

pub trait RenderHooks {
    fn installed() -> Self;
    fn render_hooks(&self, hooks: &serde_json::Value) -> serde_json::Value;
}

impl RenderHooks for HookPaths {
    fn installed() -> Self {
        Self::of_app(&crate::paths::data_root())
    }

    /// A settings.json `hooks` block with every command rendered.
    fn render_hooks(&self, hooks: &serde_json::Value) -> serde_json::Value {
        let mut out = hooks.clone();
        if let Some(events) = out.as_object_mut() {
            for entries in events.values_mut().filter_map(|v| v.as_array_mut()) {
                for cmd in entries.iter_mut().filter_map(|e| e.get_mut("hooks")).filter_map(|h| h.as_array_mut()).flatten() {
                    if let Some(c) = cmd.get("command").and_then(|c| c.as_str()).map(|c| self.command(c)) {
                        cmd["command"] = serde_json::Value::String(c);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use activation_core::template::path_key;
    use std::path::Path;

    fn paths(root: &str) -> HookPaths {
        HookPaths::of_app(Path::new(root))
    }

    #[test]
    fn a_placeholder_becomes_the_quoted_absolute_path() {
        let p = paths("/home/u/.local/share/agent-ways");
        assert_eq!(p.command("{bin}/ways hook prompt"), "\"/home/u/.local/share/agent-ways/bin/ways\" hook prompt");
        assert_eq!(p.command("{app}/hooks/ways/check-setup.sh"), "\"/home/u/.local/share/agent-ways/hooks/ways/check-setup.sh\"");
    }

    #[test]
    fn a_path_with_a_space_or_a_dollar_stays_one_literal_word() {
        let p = paths("/Users/A B/$x/agent-ways");
        assert_eq!(p.command("{bin}/ways init"), "\"/Users/A B/\\$x/agent-ways/bin/ways\" init");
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
        assert_eq!(p.command("echo {bin}"), "echo {bin}");
        assert_eq!(p.command("/usr/bin/true"), "/usr/bin/true");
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
