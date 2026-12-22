// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! What a harness's adapter asks the activation driver to do in one target,
//! as data: the activation spec, version 1.
//!
//! An adapter builds an [`ActivationSpec`] for one target: the target's
//! home, the app's root and binary folder, and a list of [`Item`]s from a
//! closed set of kinds, each a mechanism that is the same for every
//! harness. The driver in `activation-core` turns the spec into a plan,
//! applies it and withdraws it; an adapter writes no file and runs no
//! command itself. A host that is not linked into `ways manage` prints its
//! spec as JSON for `<host> activation spec --protocol 1`, which is why
//! every type here is serde data.
//!
//! Paths in a spec are absolute. Strings may name `{bin}` and `{app}`,
//! which the driver renders for the app root it applies: in a hook
//! handler's command as one shell word, quoted
//! ([`HookEntries`]), and elsewhere as the plain path.
//!
//! References:
//! - ADR-520 item 3: the spec, its item kinds, and protocol version 1.

use crate::{Facility, HarnessKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The version of the spec protocol this crate speaks. A host that prints
/// another version blocks its target's apply.
pub const PROTOCOL_VERSION: u32 = 1;

/// One target's activation, as its adapter declares it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivationSpec {
    /// [`PROTOCOL_VERSION`] when the spec was written.
    pub protocol: u32,
    pub harness: HarnessKind,
    /// The target's home folder.
    pub home: String,
    /// The app root `{app}` names.
    pub app: String,
    /// The app's binary folder `{bin}` names.
    pub bin: String,
    pub items: Vec<Item>,
    /// The harness facts the running-harness rule reads.
    #[serde(default)]
    pub running: Running,
    /// Where the harness reviews new hooks, such as `/hooks`; `None` for a
    /// harness that runs a registered hook without a review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

/// The facts the driver's running-harness rule reads: a step that writes a
/// document in `writes` is blocked while a process of the harness runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Running {
    /// How a process of the harness is recognised.
    #[serde(default)]
    pub programs: Vec<Program>,
    /// The documents the harness writes while it runs.
    #[serde(default)]
    pub writes: Vec<String>,
    /// Helper program names to ignore. A name followed by space-separated
    /// arguments excludes only that exact invocation of the program.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// A program whose file name is `program`, or a node, bun or deno script
/// under the npm `package`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub program: String,
    #[serde(default)]
    pub package: String,
}

/// A file the driver reads and writes, in a format `activation-core`
/// provides.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub path: String,
    pub format: Format,
}

/// A document format. JSON keeps key order; TOML keeps the user's comments
/// and layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    Json,
    Toml,
}

/// One thing the spec wants in the target, and the facility it needs, if
/// any. The driver lists an item whose facility the harness declares
/// unsupported as unsupported and applies nothing for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Facility>,
    #[serde(flatten)]
    pub kind: ItemKind,
}

impl From<ItemKind> for Item {
    fn from(kind: ItemKind) -> Item {
        Item { needs: None, kind }
    }
}

/// The closed set of item kinds. A mechanism none of them describes needs a
/// new kind here, decided once for every harness.
// A spec is built once per target and read; boxing the large variants would
// only add noise to every adapter's spec.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ItemKind {
    /// A link at `path` to the app folder `folder` (relative to the app
    /// root).
    Link { path: String, folder: String },
    HookEntries(HookEntries),
    /// Strings in a list at `pointer`.
    StringSet { document: Document, pointer: String, values: Vec<String> },
    /// One key's value. The user's earlier value is kept in the base and
    /// restored on withdrawal. With `only_ours`, the value is one only
    /// agent-ways writes, so withdrawal removes the key when it holds it
    /// even with no base.
    Scalar {
        document: Document,
        pointer: String,
        value: Value,
        #[serde(default)]
        only_ours: bool,
    },
    NamedEntry(NamedEntry),
    Extension(Extension),
    /// A pointer that belongs to the harness and the user: the driver never
    /// writes it, never reverts it, and leaves it out of its audit.
    Protect { document: Document, pointer: String },
}

/// Entries in an event-keyed table of a document. Each entry is a
/// template: a handler's command at [`HookEntries::handlers`] /
/// [`HookEntries::command`] names `{bin}` or `{app}`, rendered for the app
/// root as one quoted shell word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookEntries {
    pub document: Document,
    /// The pointer to the event-keyed table, such as `/hooks`.
    pub pointer: String,
    /// The entries wanted, per event, in order.
    pub events: Vec<EventEntries>,
    /// Earlier forms of agent-ways' entries, already rendered, which
    /// withdrawal removes too.
    #[serde(default)]
    pub earlier: Vec<EventEntries>,
    /// The app root's own copy of the shipped table, read for each root the
    /// base records so withdrawal removes what that root shipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    /// The pointer, inside an entry, to its list of handlers.
    #[serde(default = "default_handlers")]
    pub handlers: String,
    /// The key of a handler's command.
    #[serde(default = "default_command")]
    pub command: String,
    /// The ownership predicate: an entry whose every handler runs an
    /// executable one of these matches is agent-ways'.
    #[serde(default)]
    pub owned: Vec<Owned>,
}

fn default_handlers() -> String {
    "/hooks".into()
}

fn default_command() -> String {
    "command".into()
}

/// One event's entries.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventEntries {
    pub event: String,
    pub entries: Vec<Value>,
}

/// A document under an app root that holds a copy of the shipped table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// Relative to the app root.
    pub path: String,
    pub pointer: String,
}

/// One rule of the ownership predicate, over a command's executable. The
/// templates are rendered for the current app root and every root the base
/// records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Owned {
    /// The executable is exactly this path.
    Exact(String),
    /// The executable is under this path.
    Prefix(String),
    /// The executable's path contains this text.
    Contains(String),
}

/// One named entry, such as an MCP server, reached through a document or
/// through the harness's own command line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedEntry {
    pub name: String,
    /// The value wanted; `{bin}` and `{app}` in its strings are rendered.
    pub value: Value,
    pub via: Registration,
    /// An entry of this name that agent-ways did not record is still its
    /// own when this matches its value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<FileNameAt>,
}

/// The value at `pointer`, inside an entry's value, is a path whose file
/// stem is `stem`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileNameAt {
    pub pointer: String,
    pub stem: String,
}

/// Where a named entry lives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "via", rename_all = "kebab-case")]
pub enum Registration {
    /// At `pointer` / name in `document`.
    Document { document: Document, pointer: String },
    /// Through the harness's command line.
    Command(CommandLine),
}

/// A harness's command line for one named entry. In `add` and `remove`,
/// `{name}` is the entry's name and `{json}` its rendered value as compact
/// JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandLine {
    pub program: String,
    #[serde(default)]
    pub env: Vec<EnvVar>,
    pub read: Read,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// The document these commands write, for the running-harness rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writes: Option<String>,
}

/// An environment variable a harness command runs with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// How the driver reads a named entry's current value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "kebab-case")]
pub enum Read {
    /// The value at `pointer` / name in `document`.
    Document { document: Document, pointer: String },
    /// The value at `pointer` in the JSON the command prints; a command
    /// that fails reads as no entry.
    Command { args: Vec<String>, pointer: String },
}

/// A plugin or extension installed through the harness's command line, with
/// an ownership record, a version floor and the rule that one removed by
/// hand is not installed again until the operator asks for it. In the command arguments, `{id}` is the
/// extension's id, `{marketplace}` the marketplace's name, `{dir}` the
/// marketplace folder, and `{listed}` the name the harness lists the
/// extension under.
///
/// References:
/// - ADR-512: the ownership record, version floor and manual-removal rules
///   Claude Code's mods follow, which every extension follows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Extension {
    /// Hook names to list for operator review when this bundle changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_hooks: Vec<String>,
    pub id: String,
    pub marketplace: String,
    pub bundle: Bundle,
    pub program: String,
    #[serde(default)]
    pub env: Vec<EnvVar>,
    /// The name the harness lists the extension under; default `{id}`.
    #[serde(default = "default_listed")]
    pub listed: String,
    /// The installed extensions: name to version.
    pub list: Listing,
    /// The configured marketplaces: name to source folder.
    pub markets: Listing,
    pub add: Vec<String>,
    pub remove: Vec<String>,
    /// Brings an installed extension to the bundle's version; without it
    /// the driver removes and adds it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<Vec<String>>,
    pub market_add: Vec<String>,
    pub market_remove: Vec<String>,
    /// The document these commands write, for the running-harness rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writes: Option<String>,
    /// The oldest harness that can run the extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<Floor>,
}

fn default_listed() -> String {
    "{id}".into()
}

/// A command that prints a JSON list, read as a map: each element of the
/// array at `array` gives the string at `key` and the string at `value`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    pub args: Vec<String>,
    pub array: String,
    pub key: String,
    pub value: String,
}

/// The harness's version, read from `args`' output, must be at least `min`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub args: Vec<String>,
    pub min: String,
}

/// An extension's files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "bundle", rename_all = "kebab-case")]
pub enum Bundle {
    /// A marketplace folder the app ships (relative to the app root), at a
    /// version the app declares.
    Shipped { folder: String, version: String },
    /// Files the driver renders into the target's base folder, the
    /// marketplace's manifest among them, with `{bin}` and `{app}`
    /// rendered and `{version}` set to the bundle's version: `version`
    /// with `{hash}` replaced by a hash of the rendered files, so the
    /// version changes exactly when a file changes.
    Rendered {
        files: Vec<BundleFile>,
        #[serde(default = "default_version")]
        version: String,
    },
}

fn default_version() -> String {
    "{hash}".into()
}

/// One file of a rendered bundle, relative to the marketplace folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BundleFile {
    pub path: String,
    pub content: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json() -> Document {
        Document { path: "/h/settings.json".into(), format: Format::Json }
    }

    #[test]
    fn a_spec_round_trips_through_json() {
        let spec = ActivationSpec {
            protocol: PROTOCOL_VERSION,
            harness: HarnessKind::Codex,
            home: "/h".into(),
            app: "/a".into(),
            bin: "/a/bin".into(),
            items: vec![
                ItemKind::Link { path: "/h/skills".into(), folder: "skills".into() }.into(),
                Item { needs: Some(Facility::HookPrompt), kind: ItemKind::HookEntries(HookEntries {
                    document: json(),
                    pointer: "/hooks".into(),
                    events: vec![EventEntries { event: "Stop".into(), entries: vec![serde_json::json!({"hooks": [{"command": "{bin}/x stop"}]})] }],
                    earlier: vec![],
                    source: None,
                    handlers: default_handlers(),
                    command: default_command(),
                    owned: vec![Owned::Exact("{bin}/x".into())],
                }) },
                ItemKind::Scalar { document: json(), pointer: "/theme".into(), value: "ours".into(), only_ours: true }.into(),
                ItemKind::Protect { document: Document { path: "/h/c.toml".into(), format: Format::Toml }, pointer: "/state".into() }.into(),
            ],
            running: Running { programs: vec![Program { program: "x".into(), package: String::new() }], writes: vec!["/h/c.toml".into()], exclude: vec![] },
            review: Some("/hooks".into()),
        };
        let text = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<ActivationSpec>(&text).unwrap(), spec);
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["items"][1]["kind"], "hook-entries");
        assert_eq!(v["items"][1]["needs"], "hook:prompt");
        assert_eq!(v["items"][0]["kind"], "link");
    }

    #[test]
    fn defaults_fill_what_a_host_leaves_out() {
        let text = r#"{"protocol":1,"harness":"claude-code","home":"/h","app":"/a","bin":"/a/bin","items":[
            {"kind":"hook-entries","document":{"path":"/h/s.json","format":"json"},"pointer":"/hooks","events":[]}]}"#;
        let spec: ActivationSpec = serde_json::from_str(text).unwrap();
        let ItemKind::HookEntries(h) = &spec.items[0].kind else { panic!("hook entries") };
        assert_eq!((h.handlers.as_str(), h.command.as_str()), ("/hooks", "command"));
        assert_eq!(spec.running, Running::default());
        assert!(serde_json::from_str::<ActivationSpec>(&text.replace("\"items\"", "\"extra\":1,\"items\"")).is_err(), "unknown fields are refused");
    }
}
