// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The harness registry: what agent-ways knows about each harness as data.

use crate::capability::{self, Facility, Support, Unsupported};
use crate::HarnessKind;

/// One harness's row in the registry: how to recognise its program, where
/// its home is, how its tool shell names its session, which host serves
/// it, and which facilities it offers. It is data: detection, the generic
/// session resolver and the activation driver read it, so none of them
/// needs the harness's adapter linked.
///
/// References:
/// - ADR-420 item 2, Discover: each installed harness carries a descriptor
///   that declares its binding, read through one generic resolver.
/// - ADR-420 item 3: a Codex tool shell is bound through `CODEX_THREAD_ID`.
/// - ADR-520 items 2 and 7: the home, version and host fields, a
///   descriptor for every harness, and the facility table.
#[derive(Clone, Copy, Debug)]
pub struct Descriptor {
    pub harness: HarnessKind,
    /// The harness's name as a person reads it: `Claude Code`, `Codex`.
    pub name: &'static str,
    /// The environment variable the harness sets in a tool shell, naming
    /// the session's native id.
    pub session_var: &'static str,
    /// How a shared MCP connection identifies the session for each call.
    pub mcp: Option<McpBinding>,
    /// How this harness consumes the common status line executable.
    pub statusline: Option<StatusLinePolicy>,
    /// The user-owned policy for the suite's bundled MCP server.
    pub approvals: Option<ToolPolicy>,
    /// The name of the harness's executable: a process whose program has
    /// this file name runs the harness.
    pub program: &'static str,
    /// The npm package that ships the harness, for a process that runs it
    /// as a script under node, bun or deno.
    pub package: &'static str,
    /// Where the harness keeps its configuration.
    pub home: Home,
    /// Distinctive entries in a user home, in addition to the settings file.
    /// Discovery checks names and types only, never reads credentials.
    pub home_files: &'static [&'static str],
    pub home_dirs: &'static [&'static str],
    /// The arguments that make the program print its version.
    pub version_args: &'static [&'static str],
    /// The hook host the suite ships for this harness, which the
    /// activation driver asks for its spec; `None` while the suite ships
    /// none, and then the harness joins no default target list.
    pub host: Option<&'static str>,
    /// The facility table: each facility's support in this harness. A
    /// function with one exhaustive match, so a new facility forces an
    /// answer from every harness at compile time.
    pub facilities: fn(Facility) -> Support,
    /// The options every agent shares that agent-ways has no reader for in
    /// this harness, each a name or a prefix ending in a dot, with why. The
    /// facility table says what the harness offers; this says what
    /// agent-ways does with it there.
    ///
    /// References:
    /// - ADR-521 item 1: `ways settings` shows whether a harness can honour
    ///   an option.
    pub unread_options: &'static [(&'static str, &'static str)],
}

/// The MCP client's name at initialize and the key in tools/call's
/// params._meta holding a native session id. Tool arguments are model input.
#[derive(Clone, Copy, Debug)]
pub struct McpBinding {
    pub client: &'static str,
    pub meta_key: &'static str,
}

/// Pointers into a native harness document. These settings are edited
/// only at the user's request, never projected from a project or by repair.
#[derive(Clone, Copy, Debug)]
pub struct ToolPolicy {
    pub file: &'static str,
    pub format: crate::activation::Format,
    pub registration: ToolRegistration,
    pub storage: ToolStorage,
    pub hooks: HookReview,
    pub reviewer: Option<ReviewerPolicy>,
    pub modes: &'static [&'static str],
}

/// The setting for a home's default reviewer. Bulk MCP grants never select a reviewer.
#[derive(Clone, Copy, Debug)]
pub struct ReviewerPolicy {
    pub key: &'static str,
    pub modes: &'static [&'static str],
    /// Older names the harness still accepts, each with the mode it means.
    pub aliases: &'static [(&'static str, &'static str)],
    pub help: &'static str,
}

/// Which installation check must pass before offering a grant.
#[derive(Clone, Copy, Debug)]
pub enum ToolRegistration {
    Enabled(&'static str),
    UserServer,
}

/// The shape of an individual user permission in the harness's document.
#[derive(Clone, Copy, Debug)]
pub enum ToolStorage {
    /// `server` is the MCP server's own table, whose `enabled`,
    /// `enabled_tools` and `disabled_tools` decide which tools it offers.
    Fields { server: &'static str, tools: &'static str, field: &'static str },
    Rules { prefix: &'static str, allow: &'static str, ask: &'static str, deny: &'static str },
}

/// Review belongs to one harness home. The adapter host owns any native RPC.
#[derive(Clone, Copy, Debug)]
pub enum HookReview {
    Integrated,
    Host { fallback: &'static str },
}

/// Expose only reviewed tools. A newly shipped tool gets no implicit grant.
pub const MCP_TOOLS: &[(&str, &str)] = &[
    ("attend_reply", "Reply to a peer or person in the parent message's conversation."),
    ("attend_send", "Send a new direct message or post to a channel, including #open."),
    ("attend_peers", "See live peers and their channels."),
    ("attend_inbox", "Read messages addressed to this session and its rooms."),
    ("ways_search", "Search the Ways corpus."),
    ("ways_read", "Read a way by ID."),
    ("ways_neighbors", "List related ways."),
    ("ways_status", "Inspect the current session and loaded server modules."),
];

/// Where a harness keeps its configuration: the variable that names it,
/// the folder under that variable's value where a harness puts its home
/// below the folder the variable names, and the default under the user's
/// home directory. A field the harness's adapter has not declared yet is
/// `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Home {
    pub var: Option<&'static str>,
    pub var_subdir: Option<&'static str>,
    pub default: Option<&'static str>,
}

impl Home {
    /// Inverse of Descriptor::home_dir for a process scoped to a selected home.
    pub fn binding(self, dir: &std::path::Path) -> Option<(&'static str, &std::path::Path)> {
        let base = match self.var_subdir {
            None => dir,
            Some(sub) if dir.ends_with(sub) => dir.ancestors().nth(std::path::Path::new(sub).components().count())?,
            Some(_) => return None,
        };
        Some((self.var?, base))
    }
}

impl Descriptor {
    /// Why agent-ways reads the option `name` nowhere in this harness, where
    /// it does not.
    pub fn unread(&self, name: &str) -> Option<&'static str> {
        self.unread_options.iter().find(|(o, _)| name == *o || o.ends_with('.') && name.starts_with(o)).map(|(_, why)| *why)
    }

    /// This harness's support for `f`.
    pub fn support(&self, f: Facility) -> Support {
        (self.facilities)(f)
    }

    /// Whether this harness offers `f`, wholly or in part. A facility nobody
    /// has checked counts as missing, the quieter reading.
    ///
    /// References:
    /// - ADR-521 item 2: unknown is an answer, and the engine then starts no
    ///   turn.
    pub fn offers(&self, f: Facility) -> bool {
        matches!(self.support(f), Support::Supported | Support::Partial(_))
    }

    /// Whether attend's own sensor host wakes this harness's idle sessions:
    /// a turn can be started from outside, and the harness runs no module of
    /// ours that polls and starts it from inside.
    ///
    /// References:
    /// - ADR-521 item 4: delivery is chosen by feature.
    pub fn wakes_through_host(&self) -> bool {
        self.host.is_some() && self.offers(Facility::IdleWake) && !self.offers(Facility::Mod)
    }

    /// `Ok` unless this harness declares `f` unsupported. An operation that
    /// needs `f` calls this first; a partial or unknown facility proceeds.
    pub fn require(&self, f: Facility) -> Result<(), Unsupported> {
        match self.support(f) {
            Support::Unsupported(reason) => Err(Unsupported { harness: self.harness, facility: f, reason: reason.to_string() }),
            Support::Supported | Support::Partial(_) | Support::Unknown => Ok(()),
        }
    }

    /// The harness's home: the variable's value (with the subfolder where
    /// the harness has one) when `var` reads it set, else the default
    /// under `user_home`; `None` when the descriptor declares neither.
    pub fn home_dir(&self, user_home: &std::path::Path, var: impl Fn(&str) -> Option<String>) -> Option<std::path::PathBuf> {
        if let Some(value) = self.home.var.and_then(&var).filter(|v| !v.trim().is_empty()) {
            let base = std::path::PathBuf::from(value);
            return Some(match self.home.var_subdir {
                Some(sub) => base.join(sub),
                None => base,
            });
        }
        self.home.default.map(|d| user_home.join(d))
    }
}

/// Two descriptors are equal when they describe the same harness: the
/// registry holds one row per harness.
impl PartialEq for Descriptor {
    fn eq(&self, other: &Self) -> bool {
        self.harness == other.harness
    }
}

impl Eq for Descriptor {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLine {
    Command,
    McpResource,
}

/// A harness can use the same renderer protocol as another harness
/// while storing its provider selection in a different document.
#[derive(Clone, Copy, Debug)]
pub struct StatusLinePolicy {
    pub mode: StatusLine,
    pub file: &'static str,
    pub format: crate::activation::Format,
}

const CLAUDE_SETTINGS: &str = "settings.json";
const CODEX_SETTINGS: &str = "config.toml";

const CLAUDE_CODE: Descriptor = Descriptor {
    harness: HarnessKind::ClaudeCode,
    name: "Claude Code",
    session_var: "CLAUDE_CODE_SESSION_ID",
    mcp: None,
    statusline: Some(StatusLinePolicy {
        mode: StatusLine::Command,
        file: CLAUDE_SETTINGS,
        format: crate::activation::Format::Json,
    }),
    approvals: Some(ToolPolicy {
        file: CLAUDE_SETTINGS,
        format: crate::activation::Format::Json,
        registration: ToolRegistration::UserServer,
        storage: ToolStorage::Rules {
            prefix: "mcp__agent-ways__",
            allow: "/permissions/allow",
            ask: "/permissions/ask",
            deny: "/permissions/deny",
        },
        hooks: HookReview::Integrated,
        reviewer: None,
        modes: &["approve", "prompt"],
    }),
    program: "claude",
    home_files: &[".credentials.json"],
    home_dirs: &["projects"],
    package: "@anthropic-ai/claude-code",
    home: Home { var: Some("CLAUDE_CONFIG_DIR"), var_subdir: None, default: Some(".claude") },
    version_args: &["--version"],
    host: Some("ways"),
    facilities: capability::claude_code,
    unread_options: &[],
};

/// attend's options that only the attend mod in Claude Code acts on, or that
/// the wake in Codex never asks for.
const CODEX_UNREAD: &[(&str, &str)] = &[
    ("attend.keepwarm", KEEPWARM_ONLY),
    ("attend.continuity.", KEEPWARM_ONLY),
    ("attend.headless_poll", "only the attend mod in Claude Code polls in a run without a terminal"),
    ("attend.install", "it installs the attend mod in Claude Code; in Codex attend comes with the agent-ways plugin"),
    ("attend.wake_on_cold", "attend's wake in Codex holds nothing back for a cold prompt cache"),
];
const KEEPWARM_ONLY: &str = "only the attend mod in Claude Code keeps a session's prompt cache warm";

const CODEX: Descriptor = Descriptor {
    harness: HarnessKind::Codex,
    name: "Codex",
    session_var: "CODEX_THREAD_ID",
    statusline: Some(StatusLinePolicy {
        mode: StatusLine::McpResource,
        file: CODEX_SETTINGS,
        format: crate::activation::Format::Toml,
    }),
    mcp: Some(McpBinding { client: "codex-mcp-client", meta_key: "threadId" }),
    approvals: Some(ToolPolicy {
        file: CODEX_SETTINGS,
        format: crate::activation::Format::Toml,
        registration: ToolRegistration::Enabled("/plugins/agent-ways@agent-ways/enabled"),
        storage: ToolStorage::Fields {
            server: "/plugins/agent-ways@agent-ways/mcp_servers/agent-ways",
            tools: "/plugins/agent-ways@agent-ways/mcp_servers/agent-ways/tools",
            field: "approval_mode",
        },
        hooks: HookReview::Host { fallback: "/hooks" },
        reviewer: Some(ReviewerPolicy {
            key: "approvals_reviewer",
            modes: &["user", "auto_review"],
            aliases: &[("guardian_subagent", "auto_review")],
            help: "Who reviews eligible requests by default in this Codex home, including commands and MCP tools. Choose user to ask you, auto_review for automatic review, or inherit to remove this setting. A trusted project's own Codex settings, a selected profile, a command-line override or managed policy can replace it. This grants no tool permissions. Restart Codex to load changes.",
        }),
        modes: &["approve", "prompt", "auto", "writes"],
    }),
    program: "codex",
    home_files: &["auth.json"],
    home_dirs: &["sessions"],
    package: "@openai/codex",
    home: Home { var: Some("CODEX_HOME"), var_subdir: None, default: Some(".codex") },
    version_args: &["--version"],
    host: Some("agent-ways-codex"),
    facilities: capability::codex,
    unread_options: CODEX_UNREAD,
};

/// Every harness agent-ways knows, one row each, in [`HarnessKind::ALL`]'s
/// order. A new harness adds its row here.
pub const REGISTRY: &[Descriptor] = &[CLAUDE_CODE, CODEX];

/// The descriptors the generic resolver binds a tool shell through, in the
/// order it asks them. Claude Code is not among them: its adapter binds a
/// shell by walking the process tree to a Claude Code session record.
pub const DESCRIPTORS: &[Descriptor] = &[CODEX];

impl HarnessKind {
    /// The descriptor the generic resolver binds this harness's tool shell
    /// through; `None` for Claude Code, which binds through its adapter.
    pub fn descriptor(self) -> Option<&'static Descriptor> {
        DESCRIPTORS.iter().find(|d| d.harness == self)
    }

    /// This harness's row in the registry.
    pub fn registered(self) -> &'static Descriptor {
        REGISTRY.iter().find(|d| d.harness == self).expect("every harness has a registry row")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn codex_names_its_thread_and_claude_code_has_no_descriptor() {
        assert_eq!(HarnessKind::Codex.descriptor().map(|d| d.session_var), Some("CODEX_THREAD_ID"));
        assert_eq!(HarnessKind::ClaudeCode.descriptor(), None);
        for d in DESCRIPTORS {
            assert_eq!(d.harness.descriptor(), Some(d), "one descriptor per harness");
        }
    }

    #[test]
    fn the_registry_has_one_row_per_harness_in_order() {
        let kinds: Vec<HarnessKind> = REGISTRY.iter().map(|d| d.harness).collect();
        assert_eq!(kinds, HarnessKind::ALL.to_vec());
        for h in HarnessKind::ALL {
            assert_eq!(h.registered().harness, h);
        }
        for d in DESCRIPTORS {
            let row = d.harness.registered();
            assert_eq!((row.session_var, row.program, row.package), (d.session_var, d.program, d.package));
        }
    }

    #[test]
    fn a_home_comes_from_its_variable_then_its_default() {
        let user = Path::new("/home/u");
        let claude = HarnessKind::ClaudeCode.registered();
        assert_eq!(claude.home_dir(user, |_| None), Some(user.join(".claude")));
        assert_eq!(claude.home_dir(user, |v| (v == "CLAUDE_CONFIG_DIR").then(|| "/cfg/c".into())), Some("/cfg/c".into()));
        assert_eq!(claude.home_dir(user, |_| Some("  ".into())), Some(user.join(".claude")), "a blank variable is unset");
        let nested = Descriptor { home: Home { var: Some("X_HOME"), var_subdir: Some(".x"), default: Some(".x") }, ..CODEX };
        assert_eq!(nested.home_dir(user, |_| Some("/srv".into())), Some("/srv/.x".into()));
        assert_eq!(nested.home.binding(Path::new("/srv/.x")), Some(("X_HOME", Path::new("/srv"))));
        assert_eq!(nested.home.binding(Path::new("/srv/other")), None);
        assert_eq!(claude.home.binding(user), Some(("CLAUDE_CONFIG_DIR", user)));
        let codex = HarnessKind::Codex.registered();
        assert_eq!(codex.home_dir(user, |_| None), Some(user.join(".codex")));
        assert_eq!(codex.home_dir(user, |v| (v == "CODEX_HOME").then(|| "/cfg/x".into())), Some("/cfg/x".into()));
    }

    /// attend's host wakes a harness by what its table says, and an answer
    /// nobody has checked wakes nothing.
    #[test]
    fn the_facility_table_decides_who_wakes_an_idle_session() {
        assert!(!HarnessKind::ClaudeCode.registered().wakes_through_host(), "the attend mod wakes it from inside");
        assert_eq!(HarnessKind::Codex.registered().wakes_through_host(), cfg!(target_os = "linux"));
        fn unknown(_: Facility) -> Support {
            Support::Unknown
        }
        fn idle(f: Facility) -> Support {
            if f == Facility::IdleWake { Support::Partial("one terminal") } else { Support::Unknown }
        }
        assert!(!Descriptor { facilities: unknown, ..CODEX }.wakes_through_host());
        assert!(Descriptor { facilities: idle, ..CODEX }.wakes_through_host());
        assert!(!Descriptor { facilities: idle, host: None, ..CODEX }.wakes_through_host());
    }

    #[test]
    fn a_facility_declared_unsupported_answers_unsupported() {
        let declared = |f: Facility| match f {
            Facility::Statusline => Support::Unsupported("no status line command"),
            _ => Support::Unknown,
        };
        let d = Descriptor { facilities: declared, ..CODEX };
        let err = d.require(Facility::Statusline).unwrap_err();
        assert_eq!((err.harness, err.facility, err.reason.as_str()), (HarnessKind::Codex, Facility::Statusline, "no status line command"));
        assert!(d.require(Facility::Mcp).is_ok(), "unknown proceeds");
        assert!(HarnessKind::Codex.registered().require(Facility::HookPreCompact).is_ok(), "partial proceeds");
    }
}
