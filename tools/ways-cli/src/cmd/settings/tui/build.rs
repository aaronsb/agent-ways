// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-FileCopyrightText: 2026 Clayton Chancey
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The registry as the screens' tree: a tab per root of ways' dotted names
//! (`ways`, `matching`, `gate`, `install`) and two for attend's (`attend`,
//! and `sensors` for `attend.sensors`), each key a row with its value,
//! the layer and file it resolves from, the file a change writes, and the
//! lint findings of its file. Keys the TUI cannot set (read-only, secret)
//! carry the action commands that change them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use agent_settings::load::{resolve, Finding, Layer};
use agent_settings::{Bound, Kind};
use agent_tui::tree::{quote, Action, Arg, Kind as TKind, Node, Setting};
use serde_yaml::Value;

use super::super::{help_text, layer_label, live_layers, plain, target_file};
use super::{Ctx, Ways};

/// A settings tab: its name, the prefix of the keys it shows, and the
/// prefixes under that one another tab shows instead.
#[derive(Debug, Clone, Copy)]
pub struct Tab {
    pub name: &'static str,
    pub prefix: &'static str,
    pub skip: &'static [&'static str],
    /// Other prefixes whose keys this tab shows too, each under a group
    /// named by its whole name.
    pub also: &'static [&'static str],
}

impl Tab {
    const fn root(name: &'static str) -> Tab {
        Tab { name, prefix: name, skip: &[], also: &[] }
    }

    /// Whether a dotted name or section belongs on this tab.
    pub fn holds(&self, name: &str) -> bool {
        use agent_settings::registry::under;
        (under(name, self.prefix) && !self.skip.iter().any(|s| under(name, s))) || self.also.iter().any(|a| under(name, a))
    }

    /// The prefix a name on this tab is shown under: the tab's own, whose
    /// parts the tab stands for, or empty for a name one of `also` holds.
    fn prefix_of(&self, name: &str) -> &'static str {
        if agent_settings::registry::under(name, self.prefix) {
            self.prefix
        } else {
            ""
        }
    }
}

fn is_statusline(b: &Bound) -> bool {
    matches!(b.spec.name, "ways.statusline" | "harnesses.*.statusline.path")
}

/// The settings tabs, in order; the theme tab follows them. attend's
/// settings are two tabs beside ways': its governor, engagement and
/// cleanup, and its sensors. The mods' section, which ways owns, has a tab
/// of its own after them, with a group per mod, and the harnesses section
/// after the mods: Claude Code's extensions are the mods. The attend mod's
/// group holds its install alone, since what else it reads is attend's own,
/// the same for every agent, and on attend's tab.
///
/// References:
/// - ADR-504 §8: attend's two tabs.
/// - ADR-406, ADR-512: the mods' section, which ways owns.
/// - ADR-520 item 4: the harnesses section, and the mods as Claude Code's
///   extensions.
/// - ADR-521 item 1: attend's options are the same for every agent.
pub const TABS: [Tab; 7] = [
    Tab::root("ways"),
    Tab::root("matching"),
    Tab::root("gate"),
    Tab::root("install"),
    Tab { name: "attend", prefix: "attend", skip: &["attend.sensors", "attend.install"], also: &[] },
    Tab { name: "sensors", prefix: "attend.sensors", skip: &[], also: &[] },
    Tab { name: "mod", prefix: "mods", skip: &[], also: &["harnesses", "attend.install"] },
];

/// The tab named `name`.
pub fn tab_named(name: &str) -> Option<&'static Tab> {
    TABS.iter().find(|t| t.name == name)
}

/// `p` with the home directory as `~` and `/` between parts, as the
/// screens show paths. A canonical `p`, such as a resolved `--project`, is
/// matched against the home as the filesystem resolves it too.
pub fn tilde(p: &Path, home: &Path) -> String {
    let real = || std::fs::canonicalize(home).ok().and_then(|h| p.strip_prefix(h).ok().map(Path::to_path_buf));
    let under = p.strip_prefix(home).map(Path::to_path_buf).ok().or_else(real).ok_or(());
    let s = match under.as_deref() {
        Ok(r) if r.as_os_str().is_empty() => "~".to_string(),
        Ok(r) if !home.as_os_str().is_empty() => format!("~/{}", r.display()),
        _ => p.display().to_string(),
    };
    s.replace('\\', "/")
}

/// Every path in `text` under the home directory, written with `~`, and
/// `/` between parts, as [`tilde`] writes one path.
pub(super) fn tilde_text(text: &str, home: &Path) -> String {
    tilde_home(text, home).replace('\\', "/")
}

/// `text` with home written `~`, both as given and as the filesystem
/// resolves it: a command prints a canonical path, and a home reached
/// through a symlink (macOS's /var is /private/var) is otherwise left whole.
pub(super) fn tilde_home(text: &str, home: &Path) -> String {
    let given = home.display().to_string();
    let text = match std::fs::canonicalize(home).map(|p| p.display().to_string()) {
        Ok(real) if real != given => home_as_tilde(text, &real),
        _ => text.to_string(),
    };
    home_as_tilde(&text, &given)
}

/// `text` with each whole `home` in it written `~`: only where it stands as
/// a path of its own, so with home `/home/al` a `/home/alice` stays as it is.
pub(super) fn home_as_tilde(text: &str, home: &str) -> String {
    if home.is_empty() || home == "/" {
        return text.to_string();
    }
    // A character that would make the match part of a longer name. After
    // it, a `.` joins only when a name goes on past it (`/home/al.bak`); a
    // `.` that ends a sentence, like `,` or `)`, is a boundary.
    let joins = |c: char| c.is_alphanumeric() || "_-~".contains(c);
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(home) {
        let before = rest[..at].chars().last().or_else(|| out.chars().last());
        let mut after = rest[at + home.len()..].chars();
        let continues = match after.next() {
            Some('.') => after.next().is_some_and(|c| joins(c) || c == '.'),
            Some(c) => joins(c),
            None => false,
        };
        out.push_str(&rest[..at]);
        if before.is_some_and(|c| joins(c) || c == '.' || c == '/') || continues {
            out.push_str(home);
        } else {
            out.push('~');
        }
        rest = &rest[at + home.len()..];
    }
    out.push_str(rest);
    out
}

/// A value as the screens show it and as `set` reads it back: text bare,
/// a toggle as true or false, a list in brackets.
pub fn display(v: Option<&Value>, kind: Kind) -> String {
    match (v, kind) {
        (Some(Value::Mapping(m)), Kind::Toggle) => m.get("enabled").and_then(Value::as_bool).unwrap_or(true).to_string(),
        (Some(Value::Sequence(items)), Kind::List | Kind::ChoiceOf { multi: true, .. }) => {
            format!("[{}]", items.iter().map(|i| plain(Some(i))).collect::<Vec<_>>().join(", "))
        }
        // No list and no default: the reader keeps its own built-in list
        // (attend's processes watch), which an empty list would replace.
        (None, Kind::List) => "(built-in)".into(),
        _ => plain(v),
    }
}

/// The screens' kind of a key, its choices read over `layers`. A computed
/// choice whose source cannot answer is edited as text.
pub(crate) fn kind(k: Kind, layers: &[Layer], bound: &[String]) -> TKind {
    match k {
        Kind::Bool | Kind::Toggle => TKind::Bool,
        Kind::Int { min, max } => TKind::Int { min, max },
        Kind::Float { min, max } => TKind::Float { min, max },
        Kind::Choice(_) | Kind::ChoiceOf { .. } => match k.choices(Some(layers), bound) {
            agent_settings::Choices::Of { items, multi } => TKind::Choice { options: items, multi },
            _ => TKind::Text,
        },
        Kind::Text | Kind::Path | Kind::List => TKind::Text,
        Kind::ReadOnly => TKind::ReadOnly,
        Kind::Secret => TKind::Secret,
    }
}

/// The files that do not parse, which fail closed and take no write.
pub fn broken(layers: &[Layer]) -> Vec<(PathBuf, String)> {
    layers
        .iter()
        .filter(|l| l.present)
        .flat_map(|l| l.findings.iter().filter(|f| f.is_parse_failure()).filter_map(|f| Some((f.file.clone()?, f.to_string()))))
        .collect()
}

/// The finding of `layers` that applies to the key at `path` in `section`:
/// its own value, its unit, or its whole section.
fn finding_for(layers: &[Layer], file: &str, section: &str, path: &[String]) -> Option<Finding> {
    let key = path.join(".");
    layers.iter().filter(|l| l.present && l.file == file).flat_map(|l| l.findings.iter()).find(|f| {
        f.section.as_deref() == Some(section)
            && match &f.key {
                None => true,
                Some(k) => key == *k || key.starts_with(&format!("{k}.")) || k.starts_with(&format!("{key}.")),
            }
    }).cloned()
}

/// The path of names under the tab for a key: the fixed parts of its name
/// with each wildcard's binding whole, a way id split at its `/`.
fn segments(b: &Bound) -> Vec<String> {
    let mut it = b.bound.iter();
    let mut out = Vec::new();
    for part in b.spec.name.split('.') {
        if part == "*" {
            let v = it.next().cloned().unwrap_or_default();
            if b.spec.name.starts_with("ways.project.") {
                out.extend(v.split('/').map(str::to_string));
            } else {
                out.push(v);
            }
        } else {
            out.push(part.to_string());
        }
    }
    out
}

/// Where a way's file comes from, highest precedence first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum WayScope {
    Project,
    User,
    Shipped,
    /// Named in a ways.yaml, found in no root.
    Missing,
    /// A toggle key with a wildcard: it matches ways and is no way itself.
    Pattern,
    /// Another project's, listed in the all projects view.
    Other,
}

impl WayScope {
    const ORDER: [WayScope; 5] = [WayScope::Project, WayScope::User, WayScope::Shipped, WayScope::Pattern, WayScope::Missing];

    fn label(self) -> &'static str {
        match self {
            WayScope::Project => "this project",
            WayScope::User => "your ways",
            WayScope::Shipped => "shipped",
            WayScope::Missing => "not found",
            WayScope::Pattern => "patterns",
            WayScope::Other => "another project",
        }
    }

    fn doc(self, ctx: &Ctx) -> String {
        let home = &ctx.home;
        match self {
            WayScope::Project => format!("The ways of this project, in {}/.agents/ways/. They shadow a user or shipped way of the same id.", tilde(&ctx.project, home)),
            WayScope::User => format!("Your own ways, in {}. They survive updates and shadow a shipped way of the same id.", tilde(&ctx.user_ways, home)),
            WayScope::Shipped => "The ways agent-ways ships.".into(),
            WayScope::Missing => "Switches this project's ways.yaml names for ways no root holds any more.".into(),
            WayScope::Pattern => "A switch whose key has a wildcard: `*` matches one id segment and `**` one or more, so `dir/**` covers every way under `dir`. The most specific matching switch wins, and a switch on a way itself beats any pattern.".into(),
            WayScope::Other => "The ways of another project Claude Code knows.".into(),
        }
    }
}

/// A way's scope and its file.
pub(super) struct Located {
    pub(super) scope: WayScope,
    /// The root of its scope, which the detail names its file against.
    pub(super) root: PathBuf,
    /// None when the directory holds no way file sessions would read.
    pub(super) file: Option<PathBuf>,
}

/// A way's file, found as sessions find it: the first `.md` with
/// frontmatter in `<root>/<id>/`, whatever its name.
pub(super) fn way_file(root: &Path, id: &str) -> Option<PathBuf> {
    crate::session::find_way_in_dir(&root.join(id))
}

/// What a way is, for the detail pane: its description, then the fields
/// that decide when it fires, and its macro with the first lines it runs.
pub(super) fn way_about(w: &Located, home: &Path) -> String {
    let row = |k: &str, v: String| format!("{k:<11}{v}");
    let Some(file) = &w.file else {
        return format!("No way file in this way's directory, so sessions skip it.\n\n{}", row("from", w.scope.label().into()));
    };
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let field = |name: &str| ways_core::frontmatter::field_in(&text, name).filter(|v| !v.is_empty());
    let mut out = vec![field("description").unwrap_or_else(|| "(no description)".into()), String::new()];
    out.push(row("from", w.scope.label().into()));
    out.push(row("root", tilde(&w.root, home)));
    out.push(row("file", file.strip_prefix(&w.root).unwrap_or(file).display().to_string()));
    for k in ["vocabulary", "pattern", "files", "commands", "tool_name", "trigger", "scope", "refire"] {
        if let Some(v) = field(k) {
            out.push(row(k, v));
        }
    }
    if let Some(m) = field("macro") {
        let script = file.with_file_name("macro.sh");
        out.push(row("macro", format!("{m} · macro.sh")));
        let body = std::fs::read_to_string(&script).unwrap_or_default();
        let runs = body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).take(3);
        out.extend(runs.map(|l| row("", l.to_string())));
    }
    out.join("\n")
}

/// Each group under `n` sums up its switches, as the files were read:
/// how many ways, how many off. Only a row with a store is a switch.
/// Returns `(ways, off)` for `n`.
pub(super) fn summarize(n: &mut Node) -> (usize, usize) {
    let own = n
        .setting
        .as_ref()
        .filter(|s| s.store.as_ref().is_some_and(|st| !st.key.strip_prefix("ways.project.").is_some_and(ways_core::config::is_toggle_pattern)))
        .map_or((0, 0), |s| (1, usize::from(s.loaded == "false")));
    if n.children.is_empty() {
        return own;
    }
    let (mut ways, mut off) = own;
    for c in &mut n.children {
        let (w, o) = summarize(c);
        ways += w;
        off += o;
    }
    if n.about.is_empty() {
        let noun = if ways == 1 { "way" } else { "ways" };
        n.about_title = "ways".into();
        n.about = format!("{ways} {noun}, {off} switched off as loaded.");
    }
    (ways, off)
}

/// Put `leaf` at `path` under `root`, making the groups between. A node
/// already there keeps its children and takes the leaf's setting: a way
/// with ways under it is both.
pub(super) fn insert(root: &mut Node, path: &[String], leaf: Node, docs: &dyn Fn(&str) -> String, prefix: &str) {
    let (first, rest) = path.split_first().expect("a key has a name");
    let name = if prefix.is_empty() { first.clone() } else { format!("{prefix}.{first}") };
    let at = match root.children.iter().position(|c| c.name == *first) {
        Some(i) => i,
        None => {
            root.children.push(Node::group(first.clone(), docs(&name), vec![]));
            root.children.len() - 1
        }
    };
    let node = &mut root.children[at];
    if rest.is_empty() {
        let children = std::mem::take(&mut node.children);
        let open = node.open;
        *node = leaf;
        node.children.extend(children);
        node.open |= open;
    } else {
        insert(node, rest, leaf, docs, &name);
    }
}

/// Head `g`, a group named `name`, and every group below it, by its whole
/// dotted name, and open them: a handful of rows that say what each
/// harness has. A row that is a setting keeps its own heading.
fn head_groups(g: &mut Node, name: &str) {
    if g.setting.is_none() && g.heading.is_none() {
        g.heading = Some(name.to_string());
        g.open = true;
    }
    for c in g.children.iter_mut() {
        let child = format!("{name}.{}", c.name);
        head_groups(c, &child);
    }
}

/// The targets the user file among `layers` lists, or the default ones.
fn targets_of(layers: &[Layer]) -> Vec<ways_core::config::Target> {
    layers
        .iter()
        .find(|l| l.file == ways_core::settings::FILE && l.scope == agent_settings::LayerScope::User)
        .and_then(|l| l.get(&["targets".into()]).and_then(|v| serde_yaml::from_value(v.clone()).ok()))
        .unwrap_or_else(|| ways_core::config::Config::default().targets())
}

/// The user file and the settings file of the home `dir`, as the agent
/// `kind` there reads them.
///
/// References:
/// - ADR-521 item 1: a value for one agent goes in the settings file of its
///   home.
fn home_layers(kind: harness_api::HarnessKind, dir: &Path, user: &[Layer]) -> Vec<Layer> {
    use agent_settings::LayerScope;
    use ways_core::settings::{FILE, SCHEMA};
    let read = |scope, path: &Path| Layer::read_for(&SCHEMA, "home", FILE, scope, path, Some(kind.as_str()));
    let mut out = Vec::new();
    for l in user.iter().filter(|l| l.file == FILE) {
        let targets: Vec<ways_core::config::Target> = l.get(&["targets".into()]).and_then(|v| serde_yaml::from_value(v.clone()).ok()).unwrap_or_default();
        out.extend(l.path.as_deref().map(|p| read(LayerScope::User, p)));
        out.extend(targets.iter().filter(|t| t.harness_kind() == Some(kind) && t.matches_dir(dir)).map(|t| read(LayerScope::Target, &t.config_path())));
    }
    out
}

impl Ways {
    /// The keys of a tab: every concrete key under it, each sensor's on the
    /// sensors tab, and a toggle for each way of the corpus on the ways tab.
    fn keys_of(&self, tab: &Tab, layers: &[Layer], scopes: &BTreeMap<String, Located>) -> Vec<Bound> {
        if tab.name == "sensors" {
            return super::sensors::keys(&self.reg, layers);
        }
        let mut keys = self.reg.concrete(tab.prefix, layers);
        for a in tab.also {
            keys.extend(self.reg.concrete(a, layers));
        }
        // Keep the renderer edits and the commands that apply them on
        // one tab. Review saves this tab's edits before running its queue.
        keys.retain(|b| tab.holds(&b.name()) && !is_statusline(b));
        if tab.name == "install" {
            keys.extend(self.reg.lookup("ways.statusline"));
            for d in harness_api::REGISTRY.iter().filter(|d| d.statusline.is_some()) {
                keys.extend(self.reg.lookup(&format!("harnesses.{}.statusline.path", d.harness)));
            }
        }
        if tab.name == "ways" {
            if let Some(b) = self.reg.lookup("ways.project.x") {
                // The ways a file names and the ways of the corpus, as one
                // sorted list: the order is the ids', whatever a file holds,
                // so setting a toggle never moves a row.
                let project = |k: &Bound| k.spec.name == b.spec.name;
                let mut ids: BTreeSet<String> = keys.iter().filter(|k| project(k)).filter_map(|k| k.bound.first().cloned()).collect();
                ids.extend(scopes.keys().cloned());
                let at = keys.iter().position(project).unwrap_or(keys.len());
                keys.retain(|k| !project(k));
                let ways: Vec<Bound> = ids.into_iter().map(|id| Bound { bound: vec![id], ..b.clone() }).collect();
                keys.splice(at.min(keys.len())..at.min(keys.len()), ways);
            }
        }
        keys
    }

    /// The layers a tab's settable keys are written to, as its title names
    /// them: `writes user`, `writes project`, or `writes project+user`.
    /// A key the screens keep per project shows the layer it lands in before
    /// it is written; each key's detail names its file.
    pub(super) fn tab_writes(&self, tab: &str) -> String {
        use agent_settings::LayerScope;
        let layers = live_layers(self.ctx.project_layer());
        let mut keys = match tab_named(tab) {
            Some(t) => self.keys_of(t, &layers, &BTreeMap::new()),
            None => self.reg.concrete(tab, &layers),
        };
        if tab == "ways" {
            keys.extend(self.reg.lookup("ways.project.x"));
        }
        let scopes: BTreeSet<&str> = keys
            .iter()
            .filter(|b| !matches!(b.spec.kind, Kind::ReadOnly | Kind::Secret) && b.spec.computed.is_none())
            .filter(|b| self.ctx.in_project || !super::writes_project(b, &self.ctx, &layers))
            .filter_map(|b| target_file(b, super::writes_project(b, &self.ctx, &layers).then_some(self.ctx.project.as_path())).ok())
            .map(|(_, scope)| if scope == LayerScope::Project { "project" } else { "user" })
            .collect();
        match (scopes.contains("project"), scopes.contains("user")) {
            (true, true) => "writes project+user".into(),
            (true, false) => "writes project".into(),
            (false, true) => "writes user".into(),
            (false, false) => String::new(),
        }
    }

    /// The tree: one root per tab.
    pub fn build(&self, layers: &[Layer]) -> Vec<Node> {
        TABS.iter().map(|tab| self.tab(tab, layers)).chain(super::super::approvals::tab(&self.approvals, &self.ctx.home)).collect()
    }

    /// The doc of a group: its section's, or for one mod, a line on it. A
    /// sensor's group has none: its card says what it is.
    pub(super) fn section_doc(&self, name: &str) -> String {
        if let Some(m) = name.strip_prefix("mods.").filter(|m| !m.contains('.')) {
            if let Some((_, doc)) = ways_core::settings::MODS.iter().find(|(n, _)| *n == m) {
                return doc.to_string();
            }
        }
        if let Some(p) = name.strip_prefix("gate.profiles.").filter(|p| !p.contains('.')) {
            // A shipped engine's group is headed by the name setup offers it
            // under.
            if let Some(shown) = ways_agent_core::profile::shipped().get(p).and_then(|p| p.display_name.clone()) {
                return shown;
            }
        }
        self.reg.section(name).map(|(_, s)| s.doc.to_string()).unwrap_or_default()
    }

    fn tab(&self, tab: &Tab, layers: &[Layer]) -> Node {
        let home = &self.ctx.home;
        let broken = broken(layers);
        let mut root = Node::group(tab.name, help_text(Some(tab.name)).unwrap_or_default(), vec![]).opened();
        let docs = |name: &str| self.section_doc(name);
        let mut files: BTreeSet<&'static str> = BTreeSet::new();
        // The parts of a name the tab itself stands for: none for a name
        // under one of the tab's other prefixes.
        let depth_of = |name: &str| match tab.prefix_of(name) {
            "" => 0,
            p => p.split('.').count(),
        };
        let scopes = if tab.name == "ways" { self.way_scopes() } else { BTreeMap::new() };
        // The switches the project's file sets, by id, so a way that sets none
        // can be shown as a session will treat it: off under a disabling pattern.
        let toggles: Vec<(String, bool)> = self
            .reg
            .concrete("ways.project", layers)
            .into_iter()
            .filter(|k| k.spec.name == "ways.project.*")
            .filter_map(|k| {
                let on = display(resolve(k.spec, &k.bound, layers).value.as_ref(), k.spec.kind) != "false";
                Some((k.bound.first()?.clone(), on))
            })
            .collect();
        let mut statusline = Vec::new();
        let targets = targets_of(layers);
        let mut docs_read: BTreeMap<PathBuf, Value> = BTreeMap::new();
        for b in self.keys_of(tab, layers, &scopes) {
            files.insert(b.spec.file);
            let segs = segments(&b);
            let (depth, prefix) = (depth_of(&b.name()), tab.prefix_of(&b.name()));
            let rest = &segs[depth.min(segs.len())..];
            if rest.is_empty() {
                continue;
            }
            if b.spec.name == "install.targets" {
                insert(&mut root, rest, self.targets(&b, layers), &docs, tab.prefix);
                continue;
            }
            // These controls write the shared user defaults. A target's
            // override belongs only to its own home row below.
            let user;
            let layers = if is_statusline(&b) {
                user = layers.iter().filter(|l| l.scope == agent_settings::LayerScope::User).cloned().collect::<Vec<_>>();
                &user[..]
            } else {
                layers
            };
            let r = resolve(b.spec, &b.bound, layers);
            let (layer, file) = layer_label(&r, layers);
            let source = match file {
                Some(f) => format!("{layer} · {}", tilde(Path::new(&f), home)),
                None => layer,
            };
            let mut shown = display(r.value.as_ref(), b.spec.kind);
            let mut source = source;
            if b.spec.name == "ways.project.*" {
                let id = b.bound.first().map(String::as_str).unwrap_or_default();
                let explicit = toggles.iter().any(|(k, _)| k == id);
                if !explicit && ways_core::config::way_toggled_off(toggles.iter().map(|(k, on)| (k.as_str(), *on)), id) {
                    shown = "false".into();
                    source = "off under a pattern switch".into();
                }
            }
            let mut s = Setting::new(kind(b.spec.kind, layers, &b.bound), shown, source);
            if b.spec.name == "gate.engine" {
                s = s.labels(ways_agent_core::settings::engine_labels(layers));
            }
            if let Some(d) = r.default.as_ref().or(b.spec.default_for(&b.bound).as_ref()) {
                s = s.default(display(Some(d), b.spec.kind));
            }
            let settable = !matches!(b.spec.kind, Kind::ReadOnly | Kind::Secret) && b.spec.computed.is_none();
            if b.spec.name == super::super::engine::JUDGE_INSTALL {
                // It follows the engine in the user config (ADR-512 item 4).
                s = s.lock("set with gate.engine on the gate tab: claude-code wants the ways-judge mod, any other engine does not");
            } else if settable && !self.ctx.in_project && super::writes_project(&b, &self.ctx, layers) {
                // No project: the key has no file to go to.
                s = s.lock(format!(
                    "not applicable: no project encloses {}, so a project's file has nowhere to be. Open the screens inside a project, or with --project <dir>",
                    tilde(&self.ctx.project, home)
                ));
            } else if settable {
                let project = super::writes_project(&b, &self.ctx, layers).then_some(self.ctx.project.as_path());
                if let Ok((path, scope)) = target_file(&b, project) {
                    let layer = if scope == agent_settings::LayerScope::Project { "project" } else { "user" };
                    if broken.iter().any(|(f, _)| *f == path) {
                        s = s.lock(format!(
                            "{} does not parse, so it fails closed: it sets nothing and takes no write until its syntax is fixed by hand",
                            tilde(&path, home)
                        ));
                    }
                    let shown = tilde(&path, home);
                    if b.spec.section == ways_core::settings::ATTEND_SECTION {
                        let doc = docs_read.entry(path.clone()).or_insert_with(|| {
                            let text = std::fs::read(&path).map(|t| String::from_utf8_lossy(&t).into_owned()).unwrap_or_default();
                            agent_settings::load::parse_text(&text, None).unwrap_or_default()
                        });
                        if let Some(r) = ways_core::settings::reach(&b.name(), &targets, doc) {
                            let removes = Some(("removes", r.removes_text())).filter(|(_, r)| !r.is_empty());
                            s = s.effects(std::iter::once(("reaches", r.agents)).chain(removes).collect());
                        }
                    }
                    s = s.store(layer, path, b.name()).shown_as(shown);
                }
            }
            let doc = match b.spec.long {
                "" => b.spec.doc.to_string(),
                long => format!("{}\n\n{long}", b.spec.doc),
            };
            let mut node = Node::leaf(rest.last().cloned().unwrap_or_default(), doc, s).with_actions(self.actions_for(&b));
            if tab.name == "mod" {
                // Each mod's section passes no name to its keys: the
                // heading says whose setting it is.
                node = node.headed(b.name());
            }
            if let Some(f) = finding_for(layers, b.spec.file, b.spec.section, &b.path()) {
                node = node.with_finding(tilde_text(&f.to_string(), home));
            }
            if is_statusline(&b) {
                node.heading = Some(b.name());
                let harness = b.bound.first().and_then(|s| s.parse::<harness_api::HarnessKind>().ok());
                node.name = harness.map_or_else(|| "Shared path".to_owned(), |h| format!("{} path", h.registered().name));
                statusline.push(node);
                continue;
            }
            if b.spec.name == "ways.project.*" {
                // A way's switch sits under the scope its file comes from.
                let id = b.bound.first().cloned().unwrap_or_default();
                let found = scopes.get(&id);
                let scope = match found {
                    Some(w) => w.scope,
                    None if ways_core::config::is_toggle_pattern(&id) => WayScope::Pattern,
                    None => WayScope::Missing,
                };
                if let Some(w) = found {
                    node = node.about("way", way_about(w, home));
                }
                let mut at = rest.to_vec();
                at.insert(1, scope.label().to_string());
                insert(&mut root, &at, node, &docs, tab.prefix);
                continue;
            }
            insert(&mut root, rest, node, &docs, prefix);
        }
        if tab.name == "ways" {
            self.scope_sections(&mut root);
            self.other_projects(&mut root);
        }
        self.headers(&mut root, tab.prefix);
        if !statusline.is_empty() {
            root.children.push(self.statusline_group(statusline, layers));
        }
        // A group under one of the tab's other prefixes is headed by its
        // whole name, not by the tab's: `harnesses`, not `mod.harnesses`.
        for g in root.children.iter_mut().filter(|g| tab.also.contains(&g.name.as_str())) {
            let name = g.name.clone();
            head_groups(g, &name);
        }
        if tab.name == "sensors" {
            super::sensors::cards(&mut root, layers, &self.ctx.project, &self.ctx.home, self.described());
        }
        if tab.name == "mod" {
            let (states, read) = self.mod_states();
            super::mods::nodes(&mut root, &states, &read, &self.ctx.home);
            // Keep other harnesses visible beside the Attend mod, before
            // the long list of Claude-specific theme settings.
            if let Some(i) = root.children.iter().position(|n| n.name == "harnesses") {
                let mut group = root.children.remove(i);
                group.columns = Some(("agent".into(), "Ways + Attend".into()));
                group.doc = "Use 4 install to enroll a home or review permissions. Claude Code uses the Attend mod above. Other harnesses bundle Attend with Ways.".into();
                for agent in &mut group.children {
                    let Ok(kind) = agent.name.parse::<harness_api::HarnessKind>() else {continue};
                    let count = self.approvals.iter().filter(|t| t.kind == kind).count();
                    let status = match count {
                        0 => "see 4 install".to_string(),
                        1 => "1 installed home".to_string(),
                        n => format!("{n} installed homes"),
                    };
                    agent.columns = Some((String::new(),status));
                    for extensions in agent.children.iter_mut().filter(|n| n.name == "extensions") {
                        extensions.open = true;
                    }
                    agent.doc = format!("{} · {}\n\nUse 4 install to manage individual homes and permissions.",kind.registered().name,agent.doc);
                }
                root.children.insert(1,group);
            }
        }
        if tab.name == "gate" {
            // Last, so the settings keep their rows.
            root.children.extend((self.ctx.judge)().map(|j| super::judge::section(&j)));
        }
        let mut found = self.findings(tab, &files, layers);
        if !found.children.is_empty() {
            found.open = true;
            root.children.insert(0, found);
        }
        match tab.name {
            "ways" => root.actions = self.ways_actions(),
            "install" => {
                root.actions = vec![
                    activate(),
                    Action::new("repair", "ways manage repair --commit")
                        .confirm()
                        .doc("Rewrites each recorded target's projection to match the settings: hooks, settings.json and the corpus.")
                        .touches("every recorded target directory"),
                    self.lint(),
                ];
            }
            _ => {}
        }
        root
    }

    /// `ways settings lint` over the files the screens read: a pass, or the
    /// findings it prints and a fail.
    fn lint(&self) -> Action {
        let here = super::super::project_dir(None).as_deref() == Some(self.ctx.project.as_path());
        let project = if here { String::new() } else { format!(" --project {}", quote(&self.ctx.project.display().to_string())) };
        Action::new("lint", format!("ways settings lint{project}"))
            .reads()
            .verifies()
            .doc("Checks every settings file the screens read against the schema, and names each file that still holds a retired section: the user config, each target's config and every project `ways projects` knows. Shows what `ways settings lint` prints. Writes nothing.")
    }

    /// Every way a session here can fire, by id: the project's own, the
    /// user's, then the shipped corpus, a higher scope shadowing a lower one
    /// as `ways corpus` does (ADR-143).
    fn way_scopes(&self) -> BTreeMap<String, Located> {
        use agent_settings::item::Origin;
        let project = crate::cmd::ways_roots::project_ways(&self.ctx.project);
        let found = crate::cmd::modules::ways::found(&self.ctx.corpus, &self.ctx.user_ways, project.as_deref());
        found
            .into_iter()
            .filter_map(|(id, mut f)| {
                let top = f.pop()?;
                let scope = match top.origin {
                    Origin::Builtin => WayScope::Shipped,
                    Origin::User => WayScope::User,
                    Origin::Project => WayScope::Project,
                };
                Some((id, Located { scope, root: top.root, file: top.file }))
            })
            .collect()
    }

    /// The ways tab's `project` group, its switches gathered by scope into
    /// sections, in precedence order, each group summing up what it holds.
    /// A project with no ways of its own gets a row saying how to add some.
    fn scope_sections(&self, root: &mut Node) {
        let Some(project) = root.children.iter_mut().find(|n| n.name == "project") else { return };
        let mut sections: Vec<Node> = Vec::new();
        for scope in WayScope::ORDER {
            let at = project.children.iter().position(|c| c.name == scope.label());
            let mut s = match at {
                Some(i) => project.children.remove(i),
                None if scope == WayScope::Project => Node::group(scope.label(), "", vec![self.no_project_ways()]),
                None => continue,
            };
            s.section = true;
            s.open = true;
            s.columns = Some((String::new(), String::new()));
            s.doc = scope.doc(&self.ctx);
            sections.push(s);
        }
        sections.extend(std::mem::take(&mut project.children));
        project.children = sections;
        summarize(project);
    }

    /// The ways tab's actions: the setup flow, and the switch between this
    /// project's ways and every known project's.
    pub(super) fn ways_actions(&self) -> Vec<Action> {
        let view = if self.all_projects.get() {
            Action::new("projects: this one", "view: this project's ways").doc("Lists this project's ways again, beside your own and the shipped ones.")
        } else {
            Action::new("projects: all", "view: every known project's ways")
                .doc("Lists the ways of every project Claude Code knows on this machine, a group per project under this one's. A switch there writes that project's .agents/ways.yaml.")
        };
        vec![
            Action::new("set up", "guided: pick a project, preview what `ways init` writes there").arg(Arg::Flow("setup".into())),
            view.arg(Arg::View("projects".into())),
        ]
    }

    /// The row a project without ways of its own shows: how to start.
    fn no_project_ways(&self) -> Node {
        Node::leaf(
            "(no project ways)",
            "A project's ways are markdown files at .agents/ways/<domain>/<name>/<name>.md in its root. `ways init` sets up .agents/ for a project; `ways author template` writes a way.",
            Setting::new(TKind::ReadOnly, "none · ways init", "project"),
        )
    }

    /// Header rows for a tab's sections: its loose keys gather under one
    /// `settings` section, and each top-level group names its columns as
    /// its section declares them, else `setting` and `value`.
    fn headers(&self, root: &mut Node, prefix: &str) {
        let loose = |n: &Node| n.setting.is_some() && n.children.is_empty();
        if let Some(at) = root.children.iter().position(loose) {
            let (keys, rest): (Vec<Node>, Vec<Node>) = std::mem::take(&mut root.children).into_iter().partition(loose);
            root.children = rest;
            root.children.insert(at.min(root.children.len()), Node::section("settings", "The tab's own keys.", ("", "value"), keys));
        }
        for g in root.children.iter_mut().filter(|g| !g.section && g.columns.is_none()) {
            let declared = self.reg.section(&format!("{prefix}.{}", g.name)).and_then(|(_, s)| s.columns);
            g.columns = Some(declared.map_or(("setting".into(), "value".into()), |(a, b)| (a.into(), b.into())));
        }
    }

    /// The commands that change a key the screens do not set: a provider
    /// key's add, rotate, remove and check.
    fn actions_for(&self, b: &Bound) -> Vec<Action> {
        if b.spec.kind != Kind::Secret || !b.spec.name.starts_with("gate.keys.") {
            return vec![];
        }
        let p = b.bound.first().cloned().unwrap_or_default();
        let present = b.spec.computed.map(|c| c(&b.bound)) == Some(Value::String("present".into()));
        let key = |verb: &str| format!("ways agent key {verb} --provider {p}");
        let mut out = vec![if present {
            Action::new("rotate", key("rotate")).arg(Arg::Secret).doc(format!("Replaces the stored {p} key with the one typed here, checking it first."))
        } else {
            Action::new("set", key("add")).arg(Arg::Secret).doc(format!("Stores the {p} key typed here, read from stdin, so the gate can call that provider."))
        }];
        if present {
            out.push(Action::new("remove", key("remove")).confirm().doc(format!("Deletes the stored {p} key; the gate cannot use that provider until a key is set again.")));
        }
        out.push(Action::new("check", key("check")).reads().verifies().doc(format!("Asks {p} whether the stored key is accepted. Stores only when the key was last checked.")));
        out
    }

    fn statusline_group(&self, mut rows: Vec<Node>, layers: &[Layer]) -> Node {
        let env = self.env(layers);
        let mut homes = Vec::new();
        for target in env.targets.iter().filter(|t| t.enabled) {
            let Some(kind) = target.harness_kind() else { continue };
            let Some(policy) = kind.registered().statusline else { continue };
            let dir = target.dir();
            if !dir.is_dir() || dir.to_str().is_none_or(|s| s.chars().any(char::is_control)) {
                continue;
            }
            let label = tilde(&dir, &env.home);
            let (state, info) = super::super::statusline::inspect(target);
            let cmd = format!("ways config statusline --harness {kind} --target {}", quote(&dir.display().to_string()));
            let native = match policy.mode {
                harness_api::StatusLine::Command => format!("A custom path sets the statusLine command in {}.", policy.file),
                harness_api::StatusLine::McpResource => format!("A custom path enables tui_extensions_statusline and selects the Ways MCP provider in {}.", policy.file),
            };
            let doc = format!("{}\n\n{native}\n\nv previews saved settings. S queues this home. Review with w and apply with a. Path edits are saved first. Restart the agent after applying.", tilde_text(&info, &env.home));
            homes.push(Node::leaf(format!("{} · {label}", kind.registered().name), doc,
                Setting::new(TKind::ReadOnly, state, "saved configuration"))
                .headed(format!("Status line · {label}"))
                .with_actions(vec![
                    Action::new("preview status line", cmd.clone()).key('v').reads().reports()
                        .doc("Compare saved settings with the current configuration of this home."),
                    Action::new("apply status line", format!("{cmd} --commit")).key('S').confirm().touches(&label)
                        .doc("Replace the selected home's status line using the settings saved in this review."),
                ]));
        }
        let help = if homes.is_empty() {
            "Enroll an agent home above to preview and apply the status line."
        } else {
            "Select a home below. v previews the saved choice. S queues application to that home. Press w to review and a to save paths and apply queued changes."
        };
        rows.extend(homes);
        Node::group("status line", format!("Enter edits the shared path or a harness override. Use inherit on a harness to follow the shared path. Choose example, native or an executable path.\n\n{help}"), rows)
            .headed("Status line").opened().columns(("renderer or home", "path or state"))
    }

    /// One inventory for the rows and picker. Setup actions always name
    /// the harness. Approval and paid wakeups are separate choices.
    fn targets(&self, b: &Bound, layers: &[Layer]) -> Node {
        let env = self.env(layers);
        let mut rows = Vec::new();
        let user: Vec<_> = layers.iter().filter(|l| l.scope == agent_settings::LayerScope::User).cloned().collect();
        for row in super::homes::inventory(&env) {
            rows.push(self.home_row(row, &env, &user));
        }
        let searching = self.search.borrow().running();
        let search = Action::new(if searching { "stop search" } else { "search home" }, "Search home and XDG configuration directories recursively")
            .key('s')
            .arg(Arg::View("search-homes".into()));
        if rows.is_empty() {
            rows.push(Node::leaf(
                "No homes found",
                "Launch a supported agent once, search your home, or enter a configuration directory.",
                Setting::new(TKind::ReadOnly, "", "discovery"),
            ));
        }
        let mut g = Node::group("targets", "Select an agent below to install Ways + Attend or manage its permissions. Each configuration home is separate.\n\nt selects multiple homes. Use M to check a path, or s to search your home in the background.\n\nw reviews queued changes. In review, a applies them.", rows)
            .headed("Agent setup").opened().columns(("agent home","Ways + Attend"))
            .with_actions(vec![activate(), Action::new("manual path","Check a configuration directory").arg(Arg::Flow("manual".into())).key('M'),search]);
        if let Some(f) = finding_for(layers, b.spec.file, b.spec.section, &b.path()) {
            g = g.with_finding(tilde_text(&f.to_string(), &self.ctx.home));
        }
        g
    }

    fn home_row(&self, row: super::homes::Home, env: &super::flows::Env, user: &[Layer]) -> Node {
        let mut actions = Vec::new();
        let name = row.name();
        let path = row.dir.strip_prefix(&env.home).ok().map(|p| Path::new("~").join(p)).unwrap_or_else(|| row.dir.clone()).display().to_string();
        let arg = quote(&path);
        let mut doc = format!("{name} · {}\n{}\n", row.source, tilde(&row.dir, &env.home));
        let mut status = row.issue.unwrap_or("available").to_string();
        let change = |label: &str, command: String, why: &str| Action::new(label, command).confirm().doc(why).touches(&path);
        if let Some(kind) = row.kind {
            let d = kind.registered();
            let program = env.discovery.programs.iter().find(|(k, _)| *k == kind);
            if let Some((_, exe)) = program {
                doc.push_str(&format!("Program · {}\n", tilde(exe, &env.home)));
            } else {
                doc.push_str(&format!("{} is missing from PATH. Check the installation before applying.\n", d.program));
            }
            if row.issue.is_none() {
                let preview = format!("ways manage target add {arg} --harness {kind}");
                let allow_running = super::homes::allow_running(kind);
                let slot = allow_running.then(|| super::homes::activation_slot(kind, &row.dir));
                let enroll = |label: &str, command: String, why: &str| {
                    let mut action = change(label, command, why);
                    action.slot = slot.clone();
                    action
                };
                if row.enabled == Some(true) {
                    if let Some(target) = self.approvals.iter().find(|t| t.matches(kind, &row.dir)) {
                        status = "installed".into();
                        actions.push(target.review_action());
                        doc.push_str("\nR reviews hooks and tools. D disables this home. Restart the agent after changes.\n");
                    } else {
                        status = "needs repair".into();
                        doc.push_str("\nEnabled, but registration could not be verified. Close the agent and repair this home.\n");
                    }
                    actions.push(
                        change("disable", format!("ways manage target disable {arg} --commit"), "Withdraw Ways and Attend and keep this home on the list.")
                            .key('D'),
                    );
                    actions.push(enroll("repair", format!("{preview} --commit"), "Reapply the integration for this home."));
                } else {
                    let (label, cmd) = if row.enabled == Some(false) {
                        status = "disabled".into();
                        ("enable", format!("ways manage target enable {arg} --commit"))
                    } else {
                        ("install", format!("{preview} --commit"))
                    };
                    actions.push(enroll(label, cmd, "Enroll this agent home in Ways and Attend.").key('i'));
                    if allow_running {
                        doc.push_str("\nPress i for normal setup. Confirm with y, review with w and apply with a. R reviews permissions after setup.\n");
                    } else {
                        doc.push_str("\nClose the agent. Press i to enroll and y to confirm. Press w to review, then a to apply. Return here and press R to review permissions.\n");
                    }
                }
                if allow_running {
                    let label = match row.enabled {
                        None => "force install",
                        Some(false) => "force enable",
                        Some(true) => "force repair",
                    };
                    let warning = super::homes::force_warning(name);
                    doc.push_str(&format!("\nPress F to {label} while {name} runs.\n{warning}\n"));
                    actions.push(enroll(label, super::homes::force_command(&arg, kind), &warning).key('F'));
                }
                actions.push(Action::new("preview", format!("{preview} --what-if")).reads().reports().key('p').doc("Show what installation would change."));
                let layers = home_layers(kind, &row.dir, user);
                if row.enabled == Some(true) && self.value("attend.enabled", &layers) == Some(Value::Bool(false)) {
                    doc.push_str("\nAttend · switched off in this home (attend.enabled is false). Its messages wait in the inbox.");
                } else if row.enabled == Some(true) {
                    if let Some(Value::String(mode)) = self.value("attend.listening", &layers) {
                        let (label, next) = if mode == "active" { ("pause listening", "dormant") } else { ("start listening", "active") };
                        doc.push_str(&format!("\nAttend · {mode} in this home. L changes it for this home, in the home's own settings. Projects may override it. Active listening can start billable turns."));
                        actions.push(
                            Action::new(label, format!("ways settings set attend.listening {next} --target {arg}"))
                                .key('L')
                                .confirm()
                                .doc(format!("Set Attend to {next} in this {name} home, and in no other. Active listening can start billable turns."))
                                .touches("this home's settings"),
                        );
                    }
                }
            } else if !row.dir.is_dir() {
                doc.push_str("\nLaunch the agent once to initialize its home, then search again.");
            } else {
                doc.push_str("\nCheck this directory before enrolling. Use a separate configuration home for each harness.");
            }
        }
        if row.enabled.is_some() {
            actions.push(change("remove", format!("ways manage target remove {arg} --commit"), "Withdraw the integration and forget the recorded home."));
        }
        Node::leaf(row.label(&env.home), doc, Setting::new(TKind::ReadOnly, status, row.source)).headed(name).with_actions(actions)
    }

    /// The findings of the files a tab's keys live in, as rows: those of the
    /// tab's own sections, and those of the whole file (a file that does not
    /// parse, a key no section owns). A section's finding carries `fix`.
    fn findings(&self, tab: &Tab, files: &BTreeSet<&'static str>, layers: &[Layer]) -> Node {
        let home = &self.ctx.home;
        let mut rows = Vec::new();
        for l in layers.iter().filter(|l| l.present && files.contains(l.file)) {
            for f in &l.findings {
                let mine = match &f.section {
                    Some(s) => tab.holds(s),
                    None => true,
                };
                if !mine {
                    continue;
                }
                let at = match (&f.file, f.line) {
                    (Some(p), Some(n)) => format!("{}:{n}", tilde(p, home)),
                    (Some(p), None) => tilde(p, home),
                    _ => "input".into(),
                };
                let what = if f.is_parse_failure() {
                    "does not parse: the whole file fails closed".to_string()
                } else {
                    match (&f.section, &f.key) {
                        (Some(s), Some(k)) => format!("[{s}] {k}"),
                        (Some(s), None) => format!("[{s}]"),
                        (None, Some(k)) => k.clone(),
                        (None, None) => "finding".into(),
                    }
                };
                let sensor = l.file == attend_config::schema::SENSOR_FILE;
                let doc = if sensor && f.is_parse_failure() {
                    "Fix the file's syntax by hand. Until then its sensor is invalid, and nothing is written to it.".to_string()
                } else if sensor {
                    "attend reads the sensor's file this way; the sensor's card shows the state that leaves it in. Edit the file, or the field's row where it has one.".to_string()
                } else if f.is_parse_failure() {
                    "Fix the file's syntax by hand. Until then it sets nothing, every switch in its scope is off, and nothing is written to it.".to_string()
                } else if let (Some(r), false) = (&f.repair, f.fallback) {
                    format!("The value loads as written, but its list of choices does not name it. {r} repairs it; `fix` does not.")
                } else {
                    "`ways settings lint` lists the findings; `fix` repairs what this section's findings point at, and a switch stays off.".to_string()
                };
                let mut node = Node::leaf(format!("#{}", rows.len() + 1), doc, Setting::new(TKind::ReadOnly, what, at)).with_finding(tilde_text(&f.to_string(), home));
                if let (Some(s), false, None) = (&f.section, f.is_parse_failure(), &f.repair) {
                    let project = (l.scope == agent_settings::LayerScope::Project).then(|| format!(" --project {}", quote(&self.ctx.project.display().to_string())));
                    let fix = Action::new("fix", format!("ways settings fix {s}{}", project.unwrap_or_default()))
                        .confirm()
                        .doc(format!("Repairs what the findings of {s} point at in {}; a switch keeps its closed reading.", tilde(l.path.as_deref().unwrap_or(Path::new("")), home)))
                        .touches(tilde(l.path.as_deref().unwrap_or(Path::new("")), home));
                    node = node.with_actions(vec![fix]);
                }
                rows.push(node);
            }
        }
        Node::group("findings", "What `ways settings lint` finds in the files this tab reads. A section a finding drops falls through to the layers beneath; a file that does not parse fails closed.", rows)
            .with_actions(vec![self.lint()])
    }
}

fn activate() -> Action {
    Action::new("set up agents", "Select agent homes and preview enrollment").key('t').arg(Arg::Flow("activate".into()))
}
