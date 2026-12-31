// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The ways settings schema (ADR-503 §1): every key of `config.yaml`, of a
//! target's `config.yaml` and of a project's `.agents/ways.yaml`, with its
//! type, range, default, scope and help. [`crate::config::Config`] loads
//! through it, and `ways settings` composes it with the other components'.

use agent_settings::schema::{DefaultValue, FileSpec, Kind, KeySpec, LayerScope, Schema, Scope, SectionSpec};
use agent_settings::Layer;
use serde_yaml::Value;
use std::path::{Path, PathBuf};

/// The file kind: user, target and project files all take these keys.
pub const FILE: &str = "config";

/// The section of attend's options that every agent shares.
pub const ATTEND_SECTION: &str = "attend.session";

/// The sections the hook commands read (ADR-503 §5). `config::global()`
/// serves the hooks and `reconcile` alike, so every ways section but
/// `theme` is read on the hook path; no hook reads a theme (ADR-504 §11).
/// The list is explicit so a hook names each section it loads, through
/// `load-sections`, never a whole-file `load-all`.
pub const HOOK_SECTIONS: &[&str] =
    &["ways", "ways.switch", "ways.subagents", "ways.domains", "matching", "install.targets", "install.secret_path_deny", "ways.project", "ways.log"];

/// The fallback unit is the section (ADR-503 §4), so each switch that turns
/// something off is a section of its own: a bad value elsewhere can never
/// switch it back on. Per-way toggles fall back one entry at a time.
const SECTIONS: &[SectionSpec] = &[
    SectionSpec {
        name: "ways",
        file: FILE,
        top: &["language", "default_scope", "statusline"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "The language ways are written in and the default scope of a way.",
    },
    SectionSpec {
        name: "ways.switch",
        file: FILE,
        top: &["enabled"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Whether ways run at all; false in a project's .agents/ways.yaml switches them off there.",
    },
    SectionSpec {
        name: "ways.subagents",
        file: FILE,
        top: &["subagents"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Whether subagents and teammates get ways; the main agent's ways are unaffected.",
    },
    SectionSpec {
        name: "ways.domains",
        file: FILE,
        top: &["disabled_domains"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Domains switched off everywhere.",
    },
    SectionSpec {
        name: "matching",
        file: FILE,
        top: &[
            "semantic_fire_probability",
            "keyword_floor_probability",
            "parent_threshold_multiplier",
            "parent_boost_floor",
            "near_miss_margin",
            "admission",
            "body_rank",
            "refire_presets",
            "refire_backoff",
        ],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "When a way fires: the calibrated probabilities, the parent boost, and how often a way may fire again.",
    },
    SectionSpec {
        name: "ways.log",
        file: FILE,
        top: &["event_retention_days", "decision_retention_turns"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "How long the event and decision logs keep history.",
    },
    SectionSpec {
        name: "install.targets",
        file: FILE,
        top: &["targets"],
        per_entry: true, units: &[], entry: None,
        repair: Some("`ways manage target add|enable|disable|remove <dir> --commit`"),
        columns: Some(("target", "state")),
        doc: "Where agent-ways is active. Changed by `ways manage target`, which reconciles.",
    },
    SectionSpec {
        name: "install.secret_path_deny",
        file: FILE,
        top: &["secret_path_deny"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Whether the secret-path permissions.deny baseline is merged into settings.json.",
    },
    SectionSpec {
        name: "install.manage_mode",
        file: FILE,
        top: &["manage_mode"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Whether `ways manage update`, `repair` and `target` apply without --commit.",
    },
    SectionSpec {
        name: "ways.project",
        file: FILE,
        top: &["ways"],
        per_entry: true, units: &[], entry: None, repair: None,
        columns: Some(("way", "enabled")),
        doc: "Per-way switches for one project, in its .agents/ways.yaml. Each entry falls back alone.",
    },
    // Not in HOOK_SECTIONS: the hosts of attend read it, each for its own
    // agent, and the attend mod through `ways settings list attend.session`.
    //
    // References:
    // - ADR-521 item 1: one name, one meaning and one default for every agent.
    SectionSpec {
        name: "attend.session",
        file: FILE,
        top: &["attend"],
        per_entry: false, units: &[], entry: None, repair: None,
        columns: None,
        doc: "How attend runs in a session, the same for every agent: listening, the poll timing, keepwarm, the continuity policy and the install.",
    },
    // Not in HOOK_SECTIONS: reconcile reads each mod's `install` per
    // target. Each entry, one per mod, falls back alone.
    //
    // References:
    // - ADR-512 item 1: one wanted state per mod.
    SectionSpec {
        name: "mods",
        file: FILE,
        top: &["mods"],
        per_entry: true, units: &[], entry: None, repair: None,
        columns: None,
        doc: "The Claude Code mods agent-ways ships, one entry per mod: its install and its other settings. The attend mod's are in attend.session.",
    },
    // Not in HOOK_SECTIONS: no hook reads it. One entry per harness, each
    // falling back alone; one set of keys for every harness.
    //
    // References:
    // - ADR-520 item 4: `harnesses.<kind>`, one schema for every kind.
    SectionSpec {
        name: "harnesses",
        file: FILE,
        top: &["harnesses"],
        per_entry: true, units: &[], entry: None, repair: None,
        columns: None,
        doc: "Settings per harness, one entry per harness, with the same keys for every harness: the extensions agent-ways ships it. Claude Code's are the mods, so extensions.<name> in its claude-code entry reads as mods.<name>.",
    },
    // Not in HOOK_SECTIONS: no hook path reads a theme (ADR-504 §11). Declared
    // in agent-theme, so attend reads the same keys (one source).
    agent_theme::settings::SECTION,
];

/// The subtrees of the config file read under two names:
/// `harnesses.claude-code.extensions.<name>` is `mods.<name>`, and where a
/// file sets a leaf under both, the `harnesses` one wins.
///
/// References:
/// - ADR-520 item 4: `mods.<name>` is read as
///   `harnesses.claude-code.extensions.<name>`.
pub const ALIASES: &[agent_settings::Alias] =
    &[agent_settings::Alias { path: &["harnesses", "claude-code", "extensions"], reads_as: &["mods"] }];

/// The options every agent shares, under the names each harness had for
/// them, the winning row first. Read this table through the schema: no
/// reader looks for a former name itself.
///
/// Two options under `mods.attend` were read for every agent, though the
/// name was Claude Code's, and still are.
///
/// References:
/// - ADR-521 item 1: `mods.attend.*` and
///   `harnesses.codex.extensions.attend.*` are read as their core names.
/// - ADR-520 item 4: `harnesses.claude-code.extensions.<name>` is
///   `mods.<name>`, and wins over it.
pub const FORMER: &[agent_settings::Former] = &[
    agent_settings::Former { path: &["harnesses", "claude-code", "extensions", "attend"], core: &["attend"], agent: "claude-code", every: EVERY_AGENT, keys: &[] },
    agent_settings::Former { path: &["harnesses", "codex", "extensions", "attend"], core: &["attend"], agent: "codex", every: &[], keys: CODEX_HAD },
    agent_settings::Former { path: &["mods", "attend"], core: &["attend"], agent: "claude-code", every: EVERY_AGENT, keys: &[] },
];

/// The options Codex had under its name. Another key there made its entry
/// fall back, and does: read now, it could start a Codex that was dormant.
const CODEX_HAD: &[&str] = &["listening", "poll_seconds", "slow_poll_seconds", "quiet_minutes"];

const EVERY_AGENT: &[&str] = &["preamble_every_turns", "wake_on_cold"];

/// The harnesses the `harnesses` section lists with no file setting them:
/// every row of the harness registry, by its stored name.
pub const HARNESSES: &[&str] = &["claude-code", "codex"];

/// `harnesses.<kind>.extensions`: the extensions this build ships to the
/// harness `bound` names. Codex bundles Attend in the agent-ways plugin.
fn shipped_extensions(bound: &[String]) -> Value {
    let names: Vec<&str> = match bound.first().map(String::as_str) {
        Some("claude-code") => MODS.iter().map(|(n, _)| *n).collect(),
        Some("codex") => vec!["agent-ways"],
        _ => Vec::new(),
    };
    Value::String(if names.is_empty() { "none in this build".to_string() } else { names.join(", ") })
}

const RETIRED: &[(&str, &str)] = &[
    ("attend_mod", ATTEND_MOD_RETIRED),
    ("default_embed_threshold", "`default_embed_threshold` was retired by ADR-156 (calibrated scoring) and is ignored; use `semantic_fire_probability` (a probability in [0,1])"),
    ("default_multi_embed_threshold", "`default_multi_embed_threshold` was retired by ADR-156 (calibrated scoring) and is ignored; use `semantic_fire_probability` (a probability in [0,1])"),
    ("keyword_gate_fraction", "`keyword_gate_fraction` was retired by ADR-156 (calibrated scoring) and is ignored; use `keyword_floor_probability` (a probability in [0,1])"),
    ("mods.ways-theme.copy_as", COPY_AS_RETIRED),
];

/// What a file that still holds `mods.ways-theme.copy_as` is told.
pub const COPY_AS_RETIRED: &str = "`mods.ways-theme.copy_as` was retired by ADR-514 and is ignored; a copy control offers each form per press, and `mods.ways-theme.copy_style` sets how the forms are drawn";

/// What a file that still holds `attend_mod` is told: nothing reads it, and
/// the command that moves its values (ADR-512 item 2).
pub const ATTEND_MOD_RETIRED: &str = "`attend_mod` is retired and ignored; `ways settings fix attend.session` removes it, and names each value it held with the command that sets it";

/// The mods agent-ways ships to Claude Code, by the name of their entry
/// under `mods`, with the doc of that entry. The plugins
/// `plugins/.claude-plugin/marketplace.json` lists, in its order.
pub const MODS: &[(&str, &str)] = &[
    ("attend", "The attend mod in Claude Code: whether repair installs it. The rest of what it reads is attend.session, the same for every agent."),
    ("ways-judge", "The ways-judge mod, the relevance gate's Claude Code internal engine (ADR-708): whether repair installs it."),
    ("ways-theme", "The ways-theme mod, which has Claude Code follow theme.active (ADR-514): whether repair installs it, what it draws, and the words it shows."),
    ("images", "The images mod, which draws pictures inline in the terminal transcript (ADR-517): whether repair installs it, and how it draws."),
];

const BASE: KeySpec = KeySpec {
    name: "",
    section: "ways",
    file: FILE,
    path: &[],
    kind: Kind::Text,
    default: DefaultValue::None,
    instances: &[],
    scope: Scope::Both,
    doc: "",
    long: "",
    check: None,
    computed: None,
    fail_closed: None,
    star_instance: false,
    was: None,
};

const PROB: Kind = Kind::Float { min: 0.0, max: 1.0 };

const KEYS: &[KeySpec] = &[
    KeySpec {
        name: "ways.enabled",
        section: "ways.switch",
        fail_closed: Some(closed_off),
        path: &["enabled"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether hooks inject ways at all.",
        long: "Set false in a project's .agents/ways.yaml to switch ways off for that project: hooks inject nothing there.",
        ..BASE
    },
    KeySpec {
        name: "ways.subagents",
        section: "ways.subagents",
        fail_closed: Some(closed_off),
        path: &["subagents"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether subagents and teammates get ways.",
        long: "Set false in a project's .agents/ways.yaml to inject nothing into the agents that project's sessions dispatch; the main agent keeps its ways. `ways session subagents off` does the same for one session (#768).",
        ..BASE
    },
    KeySpec {
        name: "ways.language",
        path: &["language"],
        kind: Kind::ChoiceOf { options: languages, multi: false },
        default: DefaultValue::Yaml("auto"),
        doc: "Output language: en, auto, or a language code.",
        long: "en and auto keep the English corpus. A specific code, set by the ways-localize skill, switches the build, matcher and tuner to that language (ADR-139).",
        ..BASE
    },
    KeySpec {
        name: "ways.default_scope",
        path: &["default_scope"],
        default: DefaultValue::Yaml("agent"),
        doc: "The scope of a way that names none.",
        long: "Ways without a scope: field apply at this scope.",
        ..BASE
    },
    KeySpec {
        name: "ways.disabled_domains",
        section: "ways.domains",
        fail_closed: Some(closed_domains),
        path: &["disabled_domains"],
        kind: Kind::ChoiceOf { options: domains, multi: true },
        default: DefaultValue::Yaml("[]"),
        doc: "Domains switched off everywhere, such as [ea, itops].",
        long: "Every way under a listed domain stays silent. Set as a list, `[ea, itops]` or `ea,itops`.",
        ..BASE
    },
    KeySpec {
        name: "ways.project.*",
        fail_closed: Some(closed_toggle),
        section: "ways.project",
        path: &["ways", "*"],
        kind: Kind::Toggle,
        default: DefaultValue::Yaml("true"),
        scope: Scope::Project,
        doc: "One way on or off in this project.",
        star_instance: true,
        long: "Project scope only (ADR-131). `false` silences the way in this project; absent means on. `ways settings set ways.project.<id> false` turns a way off; `ways settings unset ways.project.<id>` turns it back on. A key is a pattern over way ids: a key with no wildcard names one way, `*` matches one id segment, and `**` one or more, so `documentation/adr/**` covers every way under `documentation/adr` but not `documentation/adr` itself. A segment that mixes text and a wildcard, such as `adr*`, is read literally. The most specific matching key wins whatever the order: an exact id beats any pattern, then more literal segments, then fewer `**`; a tie between `true` and `false` is `false`. `true` turns a way back on under a broader `false`.",
        ..BASE
    },
    KeySpec {
        name: "matching.semantic_fire_probability",
        section: "matching",
        path: &["semantic_fire_probability"],
        kind: PROB,
        default: DefaultValue::Yaml("0.5"),
        doc: "Calibrated probability at which a way fires on relatedness.",
        long: "A way fires when the calibrated probability of its best model lane reaches this value (ADR-156). Lower fires more often.",
        ..BASE
    },
    KeySpec {
        name: "matching.keyword_floor_probability",
        section: "matching",
        path: &["keyword_floor_probability"],
        kind: PROB,
        default: DefaultValue::Yaml("0.15"),
        doc: "Calibrated probability a keyword hit must also reach.",
        long: "A pattern: hit fires only when the calibrated probability reaches this floor (ADR-156). Ways opt out with pattern_strict: true.",
        ..BASE
    },
    KeySpec {
        name: "matching.parent_threshold_multiplier",
        section: "matching",
        path: &["parent_threshold_multiplier"],
        kind: Kind::Float { min: 0.0, max: 2.0 },
        default: DefaultValue::Yaml("0.8"),
        doc: "Multiplier on a child way's fire probability once its parent fired.",
        long: "Below 1.0 children fire more easily once their parent domain is active (progressive disclosure). 1.0 turns the boost off.",
        ..BASE
    },
    KeySpec {
        name: "matching.parent_boost_floor",
        section: "matching",
        path: &["parent_boost_floor"],
        kind: PROB,
        default: DefaultValue::Yaml("0.3"),
        doc: "Lowest fire probability the parent boost may reach.",
        long: "Keeps cascading boosts out of the noise band where generic words collide.",
        ..BASE
    },
    KeySpec {
        name: "matching.near_miss_margin",
        section: "matching",
        path: &["near_miss_margin"],
        kind: PROB,
        default: DefaultValue::Yaml("0.05"),
        doc: "How far below its threshold a score is logged as a near miss.",
        long: "Telemetry only (ADR-134): it never changes firing. The tuning passes read the near-miss events.",
        ..BASE
    },
    KeySpec {
        name: "matching.admission",
        section: "matching",
        path: &["admission"],
        kind: Kind::Choice(&crate::config::Admission::NAMES),
        default: DefaultValue::Yaml("share"),
        doc: "How late interaction admits a way into body confirmation: share or chunk_top.",
        long: "share admits a way whose summed softmax share over the surface's chunks reaches 0.15. chunk_top admits the top-ranked way of every chunk instead. Both also admit a way whose peak chunk cosine reaches 0.50, keep at most 6 by peak, and body-confirm them (ADR-700 §12). chunk_top is under evaluation (ADR-701 increment 6).",
        ..BASE
    },
    KeySpec {
        name: "matching.body_rank",
        section: "matching",
        path: &["body_rank"],
        kind: Kind::Choice(&crate::config::BodyRank::NAMES),
        default: DefaultValue::Yaml("scaled-single"),
        doc: "Whether a way's best body section joins its ranking score: off, on, scaled or scaled-single.",
        long: "on ranks a way by its alias cosine plus 0.25 times its best body section's cosine. scaled divides that by 1.25, keeping the alias scale the calibration was fitted on. scaled-single, the default, applies scaled to one-sentence prompts only and leaves late interaction on alias scores. on and scaled also reach late interaction, where they confirm the body against a section other than the one that contributed (a way with one section or none confirms against its alias). All of it applies only while the body sidecar is complete. off ranks on alias cosines alone (ADR-701 §6).",
        ..BASE
    },
    KeySpec {
        name: "matching.refire_presets.*",
        section: "matching",
        path: &["refire_presets", "*"],
        // frontmatter's REFIRE_NUMERIC_MAX: above 1.0 is valid but rare.
        kind: Kind::Float { min: 0.0, max: 10.0 },
        default: DefaultValue::Fn(refire_default),
        instances: &["once", "rare", "normal", "frequent"],
        doc: "A refire preset: a name a way's refire: may use, for a fraction of the context window.",
        long: "`ways author lint` checks a way's `refire: <name>` against these names. The fraction no longer decides when a way returns: a way is shown once to each agent, and comes back only after the agent reads it (matching.refire_backoff). New names may be added.",
        ..BASE
    },
    KeySpec {
        name: "matching.refire_backoff",
        section: "matching",
        path: &["refire_backoff"],
        kind: Kind::Float { min: 1.0, max: 10.0 },
        default: DefaultValue::Yaml("2"),
        doc: "How much longer a way waits to return after each time an agent reads it again.",
        long: "A way is shown once to each agent: main and each subagent apart, across compactions and resumes. When the agent reads a way it was shown (ways_read) in a later context window, the way may fire again on a match once g^n compactions have passed since, where n counts its reads and g is this factor: 2, then 4, then 8 at the default. 1 keeps every wait at one compaction.",
        ..BASE
    },
    KeySpec {
        name: "ways.event_retention_days",
        section: "ways.log",
        path: &["event_retention_days"],
        kind: Kind::Int { min: 1, max: 3650 },
        scope: Scope::User,
        default: DefaultValue::Yaml("365"),
        doc: "Days an archive file is kept after it is written.",
        long: "Machine-wide, so user scope only: a project file cannot shorten it. The live events.jsonl is bounded by size and by age, and the lines it sheds are written to events-YYYY-MM-DD.jsonl.gz beside it, named for the day of the removal. Archives older than this many days are deleted, at most once a day (ADR-701 §2). Introspection, `ways tune stats` and the tuning passes read the archives as well as the live file. events.jsonl itself is never deleted by this setting. judge_call lines stay in the live file, since `ways agent cost` sums them.",
        ..BASE
    },
    KeySpec {
        name: "ways.decision_retention_turns",
        section: "ways.log",
        path: &["decision_retention_turns"],
        kind: Kind::Int { min: 1, max: 10_000_000 },
        scope: Scope::User,
        default: DefaultValue::Yaml("50000"),
        doc: "Turns of decision records the live decisions.jsonl holds.",
        long: "Machine-wide, so user scope only (ADR-701 §2). A turn is a decision record with turn_start true, together with the records after it up to the next one. Once a day, when the live file holds 10% more turns than this, its oldest turns move whole to decisions-YYYY-MM-DD.jsonl.gz beside it and the newest this many stay. Those archives expire under ways.event_retention_days.",
        ..BASE
    },
    KeySpec {
        name: "install.targets",
        section: "install.targets",
        fail_closed: Some(closed_targets),
        path: &["targets"],
        kind: Kind::ReadOnly,
        scope: Scope::User,
        check: Some(check_targets),
        doc: "The harness homes agent-ways is active in, each naming its harness.",
        long: "Changed by actions: `ways manage target add|enable|disable|remove <dir> --commit`. When the key is absent, the first repair writes the default list. A key that does not parse stops the repair.",
        ..BASE
    },
    agent_theme::settings::ACTIVE,
    agent_theme::settings::SHAPE,
    agent_theme::settings::WAYPOINTS,
    KeySpec {
        name: "attend.enabled",
        section: "attend.session",
        fail_closed: Some(closed_off),
        path: &["attend", "enabled"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether attend runs in an agent's sessions at all.",
        long: "false and attend delivers no message to a session, starts no turn in it and keeps no cache warm. Messages wait unread in the inbox and arrive once it is on again. It is apart from ways.enabled, and either runs without the other. Set it for one agent with --target <home>, or for a project's sessions in its .agents/ways.yaml. Off is more than dormant for attend.listening: a dormant Codex session still gets its messages at the end of a turn.",
        ..BASE
    },
    KeySpec {
        name: "attend.listening",
        section: "attend.session",
        fail_closed: Some(closed_dormant),
        path: &["attend", "listening"],
        kind: Kind::Choice(&["active", "dormant"]),
        default: DefaultValue::Yaml("dormant"),
        doc: "How a session starts: active (listening over attend) or dormant.",
        long: "dormant is the plain agent: attend polls nothing and draws nothing, and a session listens only once the user asks for attend. active listens from session start until the agent exits, and lets an eligible message start a turn while the session is idle, which can be billed: in Claude Code through the attend mod, in Codex through its local app server. Set it in a project's .agents/ways.yaml for the projects where several agents work together, where it holds for every agent, or with --target <home> for one agent. The project wins over an agent home's and the user's file.",
        ..BASE
    },
    KeySpec {
        name: "attend.wake_on_cold",
        section: "attend.session",
        path: &["attend", "wake_on_cold"],
        kind: Kind::Bool,
        fail_closed: Some(closed_keepalive),
        default: DefaultValue::Yaml("false"),
        doc: "Let a qualifying Attend message wake a session after its prompt cache expires.",
        long: "A direct message, a mention in #open or a post in a joined channel can start a billable turn even after a resume or when cache warmth is unknown. This can rewrite the full context. Only listening sessions wake. Ambient #open posts and event reports still wait. This does not schedule keepalives.",
        ..BASE
    },
    KeySpec {
        name: "attend.keepwarm",
        section: "attend.session",
        fail_closed: Some(closed_keepwarm),
        path: &["attend", "keepwarm"],
        kind: Kind::Choice(&["on", "off"]),
        default: DefaultValue::Yaml("on"),
        doc: "Whether the attend mod drives cache wakes: on or off.",
        long: "on keeps the mod's cache wakes in sessions that are listening: one wake after 50 idle minutes while a window is armed, and the three-hour window a paid cold write arms. It also lets the continuity policy (attend.continuity.*) run in every interactive session with the mod, dormant ones included, while autocompact is off. off means no cache wake the mod drives in that project's sessions, the policy included, and arms nothing.",
        ..BASE
    },
    KeySpec {
        name: "attend.install",
        section: "attend.session",
        fail_closed: Some(closed_uninstalled),
        path: &["attend", "install"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        scope: Scope::Machine,
        doc: "Whether `ways manage repair` installs the attend mod in Claude Code.",
        long: "Read per target, from the user file and the target's own file; a project cannot set it. false and a repair uninstall the mod and remove the agent-ways marketplace where no other mod of ours is installed or wanted, and the mod lists nothing where it is still loaded; /attend then says the mod is not loaded and how to enable it.",
        ..BASE
    },
    KeySpec {
        name: "attend.poll_seconds",
        section: "attend.session",
        path: &["attend", "poll_seconds"],
        kind: Kind::Int { min: 1, max: 3600 },
        default: DefaultValue::Yaml("5"),
        doc: "Seconds between polls of attend while an active session is awake.",
        long: "Each poll is one attend process: a drain while no turn runs, and the unread count for the status row.",
        ..BASE
    },
    KeySpec {
        name: "attend.slow_poll_seconds",
        section: "attend.session",
        path: &["attend", "slow_poll_seconds"],
        kind: Kind::Int { min: 1, max: 3600 },
        default: DefaultValue::Yaml("60"),
        doc: "Seconds between polls once an active session has been quiet.",
        long: "After the quiet period the poll slows to this interval and returns to poll_seconds on the next delivery, send or turn. Use a longer interval for a slow mounted directory.",
        ..BASE
    },
    KeySpec {
        name: "attend.quiet_minutes",
        section: "attend.session",
        path: &["attend", "quiet_minutes"],
        kind: Kind::Int { min: 1, max: 1440 },
        default: DefaultValue::Yaml("20"),
        doc: "Minutes with no delivery, send or turn before the poll slows.",
        long: "The session keeps listening; only the interval changes.",
        ..BASE
    },
    KeySpec {
        name: "attend.preamble_every_turns",
        section: "attend.session",
        path: &["attend", "preamble_every_turns"],
        kind: Kind::Int { min: 1, max: 10_000 },
        default: DefaultValue::Yaml("20"),
        doc: "Turns before a delivery carries the preamble line again.",
        long: "The preamble is one line of tool usage, added below the messages. It goes with the first delivery of a session and the first after a compaction or a /clear, then with the first delivery once this many turns have passed. Every other delivery carries the frame alone (ADR-406 item 4).",
        ..BASE
    },
    KeySpec {
        name: "attend.headless_poll",
        section: "attend.session",
        path: &["attend", "headless_poll"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("false"),
        doc: "Whether a claude -p run or an SDK session may poll attend.",
        long: "Such a run exits after one turn, so by default it lists attend_listen and never polls, whatever the project's start state.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.keepalive",
        section: "attend.session",
        fail_closed: Some(closed_keepalive),
        path: &["attend", "continuity", "keepalive"],
        was: Some(&["mods", "attend", "keepalive", "enabled"]),
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the attend mod keeps an idle session warm for a bounded stretch, then asks for a wrap (the idle path).",
        long: "The idle path of the continuity policy runs in an interactive session with the mod while autocompact is off, or whatever autocompact says while relay is on: one keepwarm: turn the margin before the prompt cache lapses, counted from the operator's last prompt, then one wrap: turn. With relay off the cache then lapses or the mod compacts (after_wrap); with relay on the mod compacts and resumes the work. false leaves the project with the cache wakes of attend.keepwarm alone, with relay's fill trigger still running where relay is on. Only an explicit true runs it: a bad value, or settings that cannot be read, leave it off. Was mods.attend.keepalive.enabled, which is still read until `ways settings fix attend.session` moves it.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.max_keepalives",
        section: "attend.session",
        path: &["attend", "continuity", "max_keepalives"],
        was: Some(&["mods", "attend", "keepalive", "max_keepalives"]),
        kind: Kind::Int { min: 0, max: 48 },
        default: DefaultValue::Yaml("8"),
        doc: "Keepalives allowed since the operator's last prompt before the wrap.",
        long: "Each keepalive is one short turn that reads the cached context. With the defaults the keepalives land 50, 100 and on to 400 minutes after the last turn, and the wrap at 450 minutes. 0 wraps at the first due point.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.margin_minutes",
        section: "attend.session",
        path: &["attend", "continuity", "margin_minutes"],
        was: Some(&["mods", "attend", "keepalive", "margin_minutes"]),
        kind: Kind::Int { min: 3, max: 30 },
        default: DefaultValue::Yaml("10"),
        doc: "Minutes before the prompt cache lapses that a keepalive is due.",
        long: "Due at the last request's time plus its cache tier's TTL, less this margin. 10 keeps ADR-182's 50-minute point on the hour tier. The five-minute tier gets no keepalive.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.windows",
        section: "attend.session",
        path: &["attend", "continuity", "windows"],
        was: Some(&["mods", "attend", "keepalive", "windows"]),
        kind: Kind::List,
        default: DefaultValue::Yaml("[\"daily 00:00-24:00\"]"),
        doc: "When keepalives may run: entries of `<days> <HH:MM>-<HH:MM>`.",
        long: "Days are daily, one day (Sat) or a range (Mon-Fri; Fri-Mon wraps the week). 24:00 closes a day; an end before its start crosses midnight and belongs to the start's day. Outside every window the next due point sends the wrap instead. An entry that does not parse is dropped and `attend keepwarm status` names it; an empty list is never inside. Set several with commas: `ways settings set attend.continuity.windows \"Mon-Fri 08:00-19:00, Sat 10:00-14:00\"`.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.timezone",
        section: "attend.session",
        path: &["attend", "continuity", "timezone"],
        was: Some(&["mods", "attend", "keepalive", "timezone"]),
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"\""),
        check: Some(check_zone),
        doc: "The IANA zone the windows and the operator's night are read in; empty for the host's zone.",
        long: "Such as Europe/Berlin or America/Chicago, checked against the system zone database. It overrides the host's zone, for an operator who works in another zone than the host's clock. Empty uses the host's zone; a host that reports UTC or no zone then leaves the zone unknown, and a stop that waits on the operator waits the plain operator_horizon with no morning. `attend keepwarm status --json` and `attend peer list --json` show the zone in use and where it came from. A name the host's time zone database does not know is reported by `attend keepwarm status`, and the host's zone is used.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.operator_horizon",
        section: "attend.session",
        path: &["attend", "continuity", "operator_horizon"],
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"10h\""),
        check: Some(check_horizon),
        doc: "How long after a stop that waits on the operator the operator is likely back, such as 10h or 8h30m.",
        long: "A relay stop on a decision or on doubt, a boundary doubt, and a boundary stop whose handoff lists a one-way decision wait on the operator. keepwarm holds the cache until the operator is likely back: the stop plus this horizon, moved by the local night where the zone is known (morning). The first tick decides once: it holds when the pings to that time fit within the rent-or-buy bound, and otherwise lets the cache lapse at once. From 1h to 48h.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.morning",
        section: "attend.session",
        path: &["attend", "continuity", "morning"],
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"09:00\""),
        check: Some(check_morning),
        doc: "Where the operator's local night ends, HH:MM; a stop that waits on the operator in the night waits until then.",
        long: "The night runs from local midnight to this time, in the zone timezone gives. A stop in the night waits until the morning, and a stop whose operator_horizon would end in the night waits on to the morning: a stop at 01:15 waits to 09:00, one at 21:00 waits to 09:00, and one at 13:00 waits the 10h horizon. With the zone unknown the morning does not apply.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.wrap",
        section: "attend.session",
        path: &["attend", "continuity", "wrap"],
        was: Some(&["mods", "attend", "keepalive", "wrap"]),
        kind: Kind::Choice(&["transcript", "file", "send", "off"]),
        default: DefaultValue::Yaml("transcript"),
        doc: "Where the wrap's final reply goes: transcript, file, send or off.",
        long: "transcript leaves it in the conversation. file has the mod write it to wrap_file. send has the mod send it over attend to wrap_to, opening with a `handoff:` line; a refused send is written to wrap_file instead. off sends no wrap, and the policy stops at the bound. The transcript keeps the reply under every destination.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.wrap_file",
        section: "attend.session",
        path: &["attend", "continuity", "wrap_file"],
        was: Some(&["mods", "attend", "keepalive", "wrap_file"]),
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"{state}/wrap/{session}.md\""),
        doc: "The file the mod writes the wrap's reply to, for file and a refused send.",
        long: "{state} is the ways state root ($XDG_STATE_HOME/agent-ways), {project} the project directory's name, {session} the session id, and {date} the day in the windows' zone. The path must name {session} and resolve under {state}/wrap/ through no symlink; anything else falls back to {state}/wrap/<session>.md, and `attend keepwarm status` names the refusal.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.wrap_to",
        section: "attend.session",
        path: &["attend", "continuity", "wrap_to"],
        was: Some(&["mods", "attend", "keepalive", "wrap_to"]),
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"\""),
        doc: "Who receives the wrap with send: empty for the operator.",
        long: "As `attend message send --to` reads it: a person's member id, a session's name or a project path; #name posts in that channel. Empty sends it to the operator's own member id, so it reaches attend-chat as a direct message. #open is refused, since it reaches every listening session; the reply goes to the operator.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.after_wrap",
        section: "attend.session",
        path: &["attend", "continuity", "after_wrap"],
        was: Some(&["mods", "attend", "keepalive", "after_wrap"]),
        kind: Kind::Choice(&["lapse", "compact"]),
        default: DefaultValue::Yaml("lapse"),
        doc: "What follows the wrap: lapse, or compact the conversation.",
        long: "lapse lets the prompt cache lapse an hour after the wrap. compact has the mod compact the conversation with the focus of the wrap's closing /compact line, leaving a small context for the operator's return; it is one more warm request. Either applies once the wrap has answered, or after after_wrap_keepalives more keepalives when that is set. Handoff mode only: with relay on, every wrap is followed by a compaction and a resume.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.after_wrap_keepalives",
        section: "attend.session",
        path: &["attend", "continuity", "after_wrap_keepalives"],
        was: Some(&["mods", "attend", "keepalive", "after_wrap_keepalives"]),
        kind: Kind::Int { min: 0, max: 48 },
        default: DefaultValue::Yaml("0"),
        doc: "Keepalives after the wrap before after_wrap applies.",
        long: "The session stays warm with its whole context for this many more keepalives after the wrap, so an operator back within that stretch finds the conversation as it was and the handoff already written. Then after_wrap applies: the cache lapses, or the mod compacts the conversation with the wrap's focus. Outside the windows it applies at the next due point. 0 applies it once the wrap has answered. Handoff mode only, as after_wrap.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.wrap_skill",
        section: "attend.session",
        path: &["attend", "continuity", "wrap_skill"],
        was: Some(&["mods", "attend", "keepalive", "wrap_skill"]),
        kind: Kind::Text,
        default: DefaultValue::Yaml("\"wrap stay\""),
        doc: "The skill the wrap turn asks for, with its arguments.",
        long: "Written `<skill> [arguments]`, as `wrap stay` (the shipped wrap skill) or `handoff`; a leading / is allowed. The skill should square the task list, write a continuation prompt and end with a /compact <focus> line, which after_wrap: compact uses, or in relay mode with the relay marker line. The wrap and the compaction run only when the session lists this skill: empty, a skill the session does not have, or a value refused leaves them off, and the keepalives stop at max_keepalives. The text goes into a turn nobody watches, so the name is letters, digits and : _ - . and the arguments plain words; `attend keepwarm status` names a refusal.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.relay",
        section: "attend.session",
        path: &["attend", "continuity", "relay"],
        kind: Kind::Choice(&["on", "off"]),
        default: DefaultValue::Yaml("off"),
        doc: "What follows a wrap: off ends it with a /compact line for the operator; on compacts and resumes the work.",
        long: "off is handoff mode, wrap as it was: the wrap ends with a /compact <focus> line, and the idle path's wrap is followed by after_wrap. on is relay mode: from relay_at_pct the session drains and wraps at its next boundary, and at hard_at_pct the attend mod asks for a wrap mid-work. After a wrap the mod compacts the conversation with the wrap's handoff and submits a turn that reads the session's handoff, the file `ways handoff path` names, and starts its DO NEXT, up to max_relays times since the operator's last prompt. The agent stops the relay in its wrap's closing marker when no work is left, a decision only the operator can make is next, or its doubt is high, and the handoff then goes to the operator over attend. Relay starts turns nobody watches and spends tokens, so it is off unless set. It is its own setting, not Claude Code's autocompact switch; the project's value wins over the user's.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.relay_at_pct",
        section: "attend.session",
        path: &["attend", "continuity", "relay_at_pct"],
        kind: Kind::Int { min: 50, max: 95 },
        default: DefaultValue::Yaml("75"),
        doc: "The context fill, in percent of the model's window, at which relay mode starts the drain.",
        long: "Judged at each main-loop turn's end. At this fill the attend mod submits one drain: turn, and the agent starts nothing new, finishes the work in flight, collects its agents' reports and wraps at the next boundary, where a piece of work lands. The mod submits no wrap here. Where hard_at_pct, after its lowering under Claude Code's autocompact, is not above this value, the drain point is the hard line and no drain runs.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.hard_at_pct",
        section: "attend.session",
        path: &["attend", "continuity", "hard_at_pct"],
        kind: Kind::Int { min: 55, max: 95 },
        default: DefaultValue::Yaml("85"),
        doc: "The context fill, in percent of the model's window, at which relay mode wraps mid-work.",
        long: "Judged at each main-loop turn's end. At this fill the attend mod submits the relay's wrap whatever the work is doing, then compacts with the handoff and resumes. It sits above relay_at_pct, and `ways settings lint` reports a value that is not. With Claude Code's autocompact on, the hard line is lowered to five points of the window under Claude Code's own threshold where that is lower, so the wrap has room to run before Claude Code compacts on its own; the drain and wrap turns then name the lowered line.",
        ..BASE
    },
    KeySpec {
        name: "attend.continuity.max_relays",
        section: "attend.session",
        path: &["attend", "continuity", "max_relays"],
        kind: Kind::Int { min: 0, max: 50 },
        default: DefaultValue::Yaml("5"),
        doc: "Resumes relay mode submits since the operator's last prompt before it stops.",
        long: "Each relay is a context window of work nobody watches. At the cap the next wrap still compacts with its handoff, submits no resume, and sends the handoff to the operator over attend. The operator's next prompt starts the count again. 0 relays nothing: every wrap stops.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-judge.install",
        section: "mods",
        fail_closed: Some(closed_uninstalled),
        path: &["mods", "ways-judge", "install"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("false"),
        scope: Scope::Machine,
        doc: "Whether `ways manage repair` installs the ways-judge mod in Claude Code.",
        long: "The wanted state of the relevance gate's Claude Code internal engine (ADR-512 item 1). Read per target, from the user file and the target's own file, the target winning; a project cannot set it.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.install",
        section: "mods",
        fail_closed: Some(closed_uninstalled),
        path: &["mods", "ways-theme", "install"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("false"),
        scope: Scope::Machine,
        doc: "Whether `ways manage repair` installs the ways-theme mod in Claude Code.",
        long: "Installed, Claude Code follows theme.active: the settings merge selects the custom theme custom:ways in the target's settings.json, keeping the theme it replaces, and the mod rewrites themes/ways.json from theme.active at each session start, Claude Code's own dark for terminal, and frames replies and tool calls in the theme's colours on the terminal. Uninstalled, the earlier theme comes back and themes/ways.json goes; a theme the person chose meanwhile is kept. What it draws is set by the other mods.ways-theme keys, and when ways fails it changes nothing (ADR-514). Read per target, from the user file and the target's own file, the target winning; a project cannot set it.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.rail",
        section: "mods",
        path: &["mods", "ways-theme", "rail"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the ways-theme mod draws the rail beside replies and tool calls.",
        long: "The coloured rail at the left of each reply and tool call, in the theme's accent. Off draws them without it. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.tables",
        section: "mods",
        path: &["mods", "ways-theme", "tables"],
        kind: Kind::Choice(&["on", "text", "off"]),
        default: DefaultValue::Yaml("on"),
        doc: "How the ways-theme mod draws a markdown table: on, text or off.",
        long: "on paints the table in the theme's colours with a ruled frame; text keeps its cells aligned in plain text; off leaves Claude Code's own drawing. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.shimmer",
        section: "mods",
        path: &["mods", "ways-theme", "shimmer"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the spinner's words shimmer in the theme's colours.",
        long: "Off keeps the spinner's words in one colour. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.charts",
        section: "mods",
        path: &["mods", "ways-theme", "charts"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the ways-theme mod draws a fenced chart as a chart.",
        long: "On draws a fenced chart block in the theme's colours; off shows its source. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.markdown",
        section: "mods",
        path: &["mods", "ways-theme", "markdown"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the ways-theme mod styles markdown in replies.",
        long: "On gives headings, emphasis, quotes and code the theme's roles; off leaves Claude Code's own styling. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.icons",
        section: "mods",
        path: &["mods", "ways-theme", "icons"],
        kind: Kind::Choice(&["unicode", "ascii"]),
        default: DefaultValue::Yaml("unicode"),
        doc: "The ways-theme mod's glyphs: unicode or ascii.",
        long: "ascii suits a terminal font that lacks the unicode glyphs. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.frames",
        section: "mods",
        path: &["mods", "ways-theme", "frames"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the ways-theme mod frames replies and tool calls.",
        long: "On draws a frame in the theme's colours around each reply and tool call; off draws none. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.prompt_box",
        section: "mods",
        path: &["mods", "ways-theme", "prompt_box"],
        kind: Kind::Choice(&["off", "frame", "gradient"]),
        default: DefaultValue::Yaml("gradient"),
        doc: "How the ways-theme mod draws the prompt box: off, frame or gradient.",
        long: "gradient paints the box with the theme's gradient, and draws it as frame under a theme with none; frame draws its border in the theme's colours; off leaves Claude Code's own. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.copy",
        section: "mods",
        path: &["mods", "ways-theme", "copy"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Draw the copy controls on blocks, cards and replies.",
        long: "Off draws none. On Claude Code's main screen a row is printed into scrollback, where no control can be pressed, so the terminal draws them only under the fullscreen layout. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.copy_style",
        section: "mods",
        path: &["mods", "ways-theme", "copy_style"],
        kind: Kind::Choice(&["verbose", "compact"]),
        default: DefaultValue::Yaml("verbose"),
        doc: "How a copy control draws its forms: as words, or as glyphs.",
        long: "A press copies one form of a block. markdown is the block as written. native is its own form: a table as CSV, its header row first, a cell holding a comma, a quote or a line break quoted and its quotes doubled (RFC 4180), the cells' inline markdown reduced to text; a fenced block's code exactly as written, with no frame, padding or wrap. text is the text as drawn, with no border glyph or padding: a table's header and rows, its columns padded and two spaces apart. A block offers only the forms whose text differs, so a table offers up to three, two where its CSV and its text are the same, a fence markdown and native, and a `!` or `/` command or a code span too wide for its row one copy, as typed. A diff fence adds new only, its code after the change, and the reply offers markdown and text. Each form is labelled by the format it copies: native reads csv on a table, and on a fence its language, or code where the fence names none. verbose draws the words, `Copy as: markdown · csv · text`, and `Copy` alone for a block with one copy. compact draws a copy glyph, then a glyph per format, a fence's language taking the code glyph; under `icons: unicode` on the terminal they are Nerd Font glyphs, which need a Nerd Font in the terminal, and under `icons: ascii` and on the desktop they are cp, md, csv, code, txt and new, and reply leads the reply's control. It applies while `copy` is on. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.paths",
        section: "mods",
        path: &["mods", "ways-theme", "paths"],
        kind: Kind::Choice(&["wrap", "truncate"]),
        default: DefaultValue::Yaml("wrap"),
        doc: "How a tool row draws a path too long for its line: wrap or truncate.",
        long: "wrap moves the path onto lines of its own under the tool's name, broken after a /, and draws all of it; truncate keeps it on the tool's line, cut short with an ellipsis. The mod reads it at each session start, through `ways settings theme export --mod`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.spinner_words",
        section: "mods",
        path: &["mods", "ways-theme", "spinner_words"],
        kind: Kind::List,
        default: DefaultValue::Yaml("[]"),
        check: Some(check_words),
        doc: "The spinner's words while a turn runs; empty takes the theme's [words].",
        long: "Up to 12 entries of 1 to 24 characters, no control characters. Set, the list wins over the theme's [words]; empty, the theme's list is used, and Claude Code's own where the theme has none. Set several with commas: `ways settings set mods.ways-theme.spinner_words \"Sailing, Docking\"`.",
        ..BASE
    },
    KeySpec {
        name: "mods.ways-theme.done_words",
        section: "mods",
        path: &["mods", "ways-theme", "done_words"],
        kind: Kind::List,
        default: DefaultValue::Yaml("[]"),
        check: Some(check_words),
        doc: "The verbs a turn's done line takes; empty takes the theme's [words].",
        long: "Up to 12 entries of 1 to 24 characters, no control characters. Set, the list wins over the theme's [words]; empty, the theme's list is used, and Claude Code's own where the theme has none. Set several with commas: `ways settings set mods.ways-theme.done_words \"Sailing, Docking\"`.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.install",
        section: "mods",
        fail_closed: Some(closed_uninstalled),
        path: &["mods", "images", "install"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        scope: Scope::Machine,
        doc: "Whether `ways manage repair` installs the images mod in Claude Code.",
        long: "Installed, the terminal transcript draws a picture under each row that would show only an image's path: a SendUserFile, a Read of an image, an image a reply names, an image pasted with a prompt. Other surfaces keep Claude Code's own drawing. It needs ImageMagick on PATH, which `ways manage mod check images` checks (ADR-517). Read per target, from the user file and the target's own file, the target winning; a project cannot set it.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.renderer",
        section: "mods",
        path: &["mods", "images", "renderer"],
        kind: Kind::Choice(&["auto", "image", "halfblock"]),
        default: DefaultValue::Yaml("auto"),
        doc: "How the images mod draws a picture: auto, image or halfblock.",
        long: "auto draws pixels where Claude Code draws kitty graphics and half-block cells elsewhere, asking Claude Code once per session which it is. image always uses Claude Code's Image element, which shows only its alt text where the terminal cannot draw it. halfblock always draws half-block cells. The mod reads it at session start and again before a picture when its last read is over 5 s old.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.scale",
        section: "mods",
        path: &["mods", "images", "scale"],
        kind: Kind::Float { min: 0.25, max: 4.0 },
        default: DefaultValue::Yaml("1"),
        doc: "Picture size against one screen pixel per image pixel, from 0.25 to 4.",
        long: "1 shows an image at its own size, 2 doubles it, 0.5 halves it. A picture still fits the width it is drawn in and 60% of the transcript's height, and none is narrower than 24 columns. On macOS the mod takes 10x20-pixel cells, so this is how a picture's size is corrected there. The mod reads it at session start and again before a picture when its last read is over 5 s old.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.show_captions",
        section: "mods",
        path: &["mods", "images", "show_captions"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether the images mod draws a caption under each picture.",
        long: "The caption gives the file's name, linked to the file where there is one, its size in pixels and the percentage it is shown at. The mod reads it at session start and again before a picture when its last read is over 5 s old.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.show_paths_in_replies",
        section: "mods",
        path: &["mods", "images", "show_paths_in_replies"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether a bare image path in a reply draws its picture.",
        long: "On, a reply's absolute or ~/ image path draws, in prose, inline code or quotes; off, only its markdown images draw. Fenced code is skipped either way. The mod reads it at session start and again before a picture when its last read is over 5 s old.",
        ..BASE
    },
    KeySpec {
        name: "mods.images.steer_to_send_user_file",
        section: "mods",
        path: &["mods", "images", "steer_to_send_user_file"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Whether Read's tool description tells the model the terminal draws images.",
        long: "On, a paragraph after Read's tool description, in a session with a terminal surface, says a request to see an image is answered with SendUserFile where that tool is offered, and that a Read or an absolute path also draws one. Off, Read keeps the description Claude Code gives it. It reaches the model where an organization manages Claude Code too. A change takes effect in a new Claude Code process.",
        ..BASE
    },
    KeySpec {
        name: "install.secret_path_deny",
        section: "install.secret_path_deny",
        fail_closed: Some(closed_deny),
        path: &["secret_path_deny"],
        kind: Kind::Bool,
        default: DefaultValue::Yaml("true"),
        doc: "Merge the secret-path permissions.deny baseline into settings.json.",
        long: "On by default (ADR-152). false suppresses the baseline entirely; a Claude Code deny cannot be reopened by an allow, so this is the one opt-out.",
        ..BASE
    },
    KeySpec {
        name: "ways.statusline",
        section: "ways",
        path: &["statusline"],
        scope: Scope::Machine,
        default: DefaultValue::Yaml("example"),
        doc: "Shared status line executable for harnesses that inherit it.",
        long: "Choose example, native or an executable path. Under Install → Status line select each home and press S to queue it. Projects cannot select an executable.",
        ..BASE
    },
    KeySpec {
        name: "harnesses.*.statusline.path",
        section: "harnesses",
        path: &["harnesses", "*", "statusline", "path"],
        instances: HARNESSES,
        scope: Scope::Machine,
        default: DefaultValue::Yaml("inherit"),
        doc: "Status line executable for this harness.",
        long: "inherit follows the shared path. Choose example for the shipped renderer, native for the harness default or an executable path. Select a home below and press S to queue the change.",
        ..BASE
    },
    KeySpec {
        name: "harnesses.*.extensions",
        section: "harnesses",
        path: &["harnesses", "*", "extensions"],
        kind: Kind::ReadOnly,
        instances: HARNESSES,
        scope: Scope::Machine,
        computed: Some(shipped_extensions),
        doc: "The extensions agent-ways ships to this harness.",
        long: "Claude Code's extensions are the mods. Codex bundles Attend in the agent-ways plugin.",
        ..BASE
    },
    KeySpec {
        name: "harnesses.*.extensions.*.install",
        section: "harnesses",
        path: &["harnesses", "*", "extensions", "*", "install"],
        kind: Kind::Bool,
        scope: Scope::Machine,
        doc: "Whether `ways manage repair` installs this extension in the harness's targets.",
        long: "One key for every harness. For claude-code it is mods.<name>.install under its other name. Read per target, from the user file and the target's own file; a project cannot set it.",
        ..BASE
    },
    KeySpec {
        name: "install.manage_mode",
        section: "install.manage_mode",
        path: &["manage_mode"],
        kind: Kind::Choice(&["whatif", "commit"]),
        default: DefaultValue::Yaml("whatif"),
        scope: Scope::User,
        doc: "What a `ways manage` verb does without a flag: whatif (report only) or commit (apply).",
        long: "whatif, the default, has `ways manage update`, `repair` and `target add|enable|disable|remove` print what they would change and change nothing until --commit is given. commit makes them apply without the flag, as they did before the lifecycle convention. --commit and --what-if on the command line win over this setting. `uninstall` and `reinstall` remove the install and always need --commit. Machine-wide, so user scope only.",
        ..BASE
    },
];

fn refire_default(bound: &[String]) -> Option<Value> {
    let f = match bound.first().map(String::as_str) {
        Some("once") => 1.0,
        Some("rare") => 0.4,
        Some("normal") => 0.15,
        Some("frequent") => 0.05,
        _ => return None,
    };
    Some(Value::Number(f.into()))
}

// ── fail-closed readings (ADR-503 addendum) ─────────────────────
//
// A switch that turns something off keeps it off when its own value is bad
// or its file does not parse. `None` is "no opinion": fall through.

/// `enabled`: anything but `true` reads as off.
fn closed_off(v: &Value) -> Option<Value> {
    (v != &Value::Bool(true)).then_some(Value::Bool(false))
}

/// `disabled_domains`: whatever names can be read stay disabled, from a
/// list or from text such as `ea,itops`.
fn closed_domains(v: &Value) -> Option<Value> {
    let clean = |s: &str| s.trim().to_string();
    let mut names: Vec<Value> = Vec::new();
    let mut add = |s: &str| {
        for part in s.split(',') {
            let n = clean(part);
            if !n.is_empty() && !names.contains(&Value::String(n.clone())) {
                names.push(Value::String(n));
            }
        }
    };
    match v {
        Value::String(s) => add(s),
        Value::Sequence(items) => items.iter().filter_map(|i| i.as_str()).for_each(&mut add),
        _ => {}
    }
    (!names.is_empty()).then_some(Value::Sequence(names))
}

/// The values `ways.language` may take: `en` and `auto`, then the active
/// languages of the registry, the codes a locale file may carry. Read from
/// the registry compiled in, so it never depends on the directory.
fn languages(_layers: &[Layer], _: &[String]) -> Result<Vec<String>, String> {
    let mut out = vec!["en".to_string(), "auto".to_string()];
    out.extend(crate::agents::get_active_languages().into_iter().filter(|l| l != "en" && l != "auto"));
    Ok(out)
}

/// The domains `ways.disabled_domains` may name: the top-level directories
/// of the user, shipped and projected ways roots that hold a way, as the
/// engine counts one (a frontmatter fence; a file- or state-triggered way has
/// no `description:`), and those of
/// each project the layers carry (`<project>/.agents/ways.yaml` names its
/// `.agents/ways/`), since the engine honours a project's own domain there.
/// So the rule is the layers': a write to a project's file, and a write
/// from inside that project, see its domains; from another directory they
/// do not, and a stored item always stays settable.
fn domains(layers: &[Layer], _: &[String]) -> Result<Vec<String>, String> {
    let mut roots = crate::paths::ways_roots(None);
    for l in layers.iter().filter(|l| l.file == FILE && l.scope == LayerScope::Project) {
        if let Some(dir) = l.path.as_deref().and_then(Path::parent) {
            roots.push(dir.join("ways"));
        }
    }
    let mut found = std::collections::BTreeSet::new();
    for root in roots.iter().filter(|r| r.is_dir()) {
        for way in crate::scanner::scan_declared_ways(root) {
            if !way.domain.starts_with('.') {
                found.insert(way.domain);
            }
        }
    }
    Ok(found.into_iter().collect())
}

/// A per-way toggle: anything but an explicit on reads as disabled.
fn closed_toggle(v: &Value) -> Option<Value> {
    let on = match v {
        Value::Bool(b) => *b,
        Value::Mapping(m) => m.get("enabled").is_none_or(|e| e == &Value::Bool(true)),
        _ => false,
    };
    (!on).then_some(Value::Bool(false))
}

/// `attend.listening`: anything but `active` reads as dormant.
fn closed_dormant(v: &Value) -> Option<Value> {
    (v.as_str() != Some("active")).then(|| Value::String("dormant".into()))
}

/// `attend.keepwarm`: anything but `on` reads as off.
fn closed_keepwarm(v: &Value) -> Option<Value> {
    (v.as_str() != Some("on")).then(|| Value::String("off".into()))
}

/// For billable wake settings, anything but true reads as off, the
/// side that starts no turn the operator did not type.
fn closed_keepalive(v: &Value) -> Option<Value> {
    (v != &Value::Bool(true)).then_some(Value::Bool(false))
}

/// `mods.<name>.install`: anything but `true` reads as not installed.
fn closed_uninstalled(v: &Value) -> Option<Value> {
    (v != &Value::Bool(true)).then_some(Value::Bool(false))
}

/// `secret_path_deny`: the closed side is the deny baseline merged, so
/// only a valid `false` opts out.
fn closed_deny(v: &Value) -> Option<Value> {
    (v != &Value::Bool(false)).then_some(Value::Bool(true))
}

/// One `targets` item (as a one-item list): a valid item stays as written;
/// an invalid one with a readable path is kept disabled, so it is withdrawn,
/// never projected into. With no value at all, the list is empty.
fn closed_targets(v: &Value) -> Option<Value> {
    // No value (a file that does not parse): no target, so nothing is
    // projected and the implicit default never applies.
    let Some(items) = v.as_sequence() else { return Some(Value::Sequence(Vec::new())) };
    let item = items.first()?;
    if check_targets(v).is_ok() {
        return Some(v.clone());
    }
    let path = item.get("path")?.as_str()?;
    let mut m = serde_yaml::Mapping::new();
    m.insert("path".into(), path.into());
    m.insert("enabled".into(), Value::Bool(false));
    Some(Value::Sequence(vec![Value::Mapping(m)]))
}

/// A theme name as a theme file names itself: `[a-z0-9-]+`.
/// A word list for the ways-theme mod: empty, or what a theme's `[words]`
/// list takes.
fn check_words(v: &Value) -> Result<(), String> {
    let list: Vec<String> = serde_yaml::from_value(v.clone()).map_err(|_| "expected a list of text".to_string())?;
    if list.is_empty() {
        return Ok(());
    }
    agent_theme::Words::check(&list)
}

/// Where the system zone database may live, in the order the time zone
/// libraries look; `TZDIR` first.
const ZONEINFO_DIRS: &[&str] = &["/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo", "/etc/zoneinfo"];

/// `attend.continuity.timezone`: empty, or an IANA name the system
/// zone database holds as a TZif file. With no database found the name is
/// not held against the value; `attend keepwarm status` reports a zone the
/// host does not know.
fn check_zone(v: &Value) -> Result<(), String> {
    let name = v.as_str().ok_or("expected text")?.trim();
    if name.is_empty() {
        return Ok(());
    }
    let shaped = !name.starts_with('/') && !name.split('/').any(|p| p.is_empty() || p == "." || p == "..");
    if !shaped || !name.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c)) {
        return Err(format!("`{name}` is not an IANA zone name, such as America/Denver"));
    }
    let tzdir = std::env::var_os("TZDIR").map(PathBuf::from);
    let dirs: Vec<PathBuf> = tzdir.into_iter().chain(ZONEINFO_DIRS.iter().map(PathBuf::from)).filter(|d| d.is_dir()).collect();
    let Some(first) = dirs.first() else { return Ok(()) };
    if dirs.iter().any(|d| zone_held(d, name)) {
        Ok(())
    } else {
        Err(format!("`{name}` is not a zone in the system zone database ({})", first.display()))
    }
}

/// Whether the zone database at `dir` holds `name` as a TZif file. Each
/// part of the name is matched in any case, as jiff, which attend reads the
/// zone with, matches it.
fn zone_held(dir: &Path, name: &str) -> bool {
    use std::io::Read;
    let found = name.split('/').try_fold(dir.to_path_buf(), |at, part| {
        let exact = at.join(part);
        if exact.exists() {
            return Some(exact);
        }
        std::fs::read_dir(&at).ok()?.flatten().map(|e| e.path()).find(|p| p.file_name().and_then(|f| f.to_str()).is_some_and(|f| f.eq_ignore_ascii_case(part)))
    });
    let mut magic = [0u8; 4];
    found.is_some_and(|p| std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut magic)).is_ok_and(|_| &magic == b"TZif"))
}

/// `attend.continuity.operator_horizon`: `<h>h`, `<m>m` or `<h>h<m>m`,
/// from 1h to 48h.
fn check_horizon(v: &Value) -> Result<(), String> {
    let t = v.as_str().ok_or("expected text")?.trim();
    let bad = || format!("`{t}` is not a duration from 1h to 48h, such as 10h, 90m or 8h30m");
    let num = |s: &str| (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit())).then(|| s.parse::<u64>().ok()).flatten();
    let (hours, rest) = match t.split_once('h') {
        Some((h, rest)) => (num(h).ok_or_else(bad)?, rest),
        None => (0, t),
    };
    let minutes = match rest {
        "" if t.contains('h') => 0,
        r => num(r.strip_suffix('m').ok_or_else(bad)?).ok_or_else(bad)?,
    };
    let secs = hours * 3600 + minutes * 60;
    if (3600..=48 * 3600).contains(&secs) {
        Ok(())
    } else {
        Err(bad())
    }
}

/// `attend.continuity.morning`: `HH:MM`, from 00:00 to 23:59.
fn check_morning(v: &Value) -> Result<(), String> {
    let t = v.as_str().ok_or("expected text")?.trim();
    let bad = || format!("`{t}` is not a time of day, HH:MM from 00:00 to 23:59");
    let (h, m) = t.split_once(':').ok_or_else(bad)?;
    let two = |s: &str, max: u32| (s.len() == 2 && s.chars().all(|c| c.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten().filter(|n| *n <= max);
    match (two(h, 23), two(m, 59)) {
        (Some(_), Some(_)) => Ok(()),
        _ => Err(bad()),
    }
}

fn check_targets(v: &Value) -> Result<(), String> {
    serde_yaml::from_value::<Vec<crate::config::Target>>(v.clone()).map(|_| ()).map_err(|e| e.to_string())
}

pub static SCHEMA: Schema = Schema {
    component: "ways",
    files: &[FileSpec { id: FILE, retired: RETIRED, explain: None, aliases: ALIASES, former: FORMER }],
    sections: SECTIONS,
    keys: KEYS,
};

/// Keys of both scopes that the settings screens write to the project's
/// `.agents/ways.yaml`, not the user file: how a project's sessions start
/// is decided per project, and so is the continuity policy. `ways settings
/// set` still writes the user file unless `--project` is given.
///
/// References:
/// - ADR-406 item 2: each project decides how its sessions start.
/// - ADR-414 item 8: the keepalive policy is set per project.
/// - ADR-417 item 1: the relay and the other continuity keys are set per project.
pub const SCREENS_WRITE_PROJECT: &[&str] = &[
    "attend.listening",
    "attend.wake_on_cold",
    "attend.keepwarm",
    "attend.continuity.keepalive",
    "attend.continuity.max_keepalives",
    "attend.continuity.margin_minutes",
    "attend.continuity.windows",
    "attend.continuity.timezone",
    "attend.continuity.operator_horizon",
    "attend.continuity.morning",
    "attend.continuity.wrap",
    "attend.continuity.wrap_file",
    "attend.continuity.wrap_to",
    "attend.continuity.after_wrap",
    "attend.continuity.after_wrap_keepalives",
    "attend.continuity.wrap_skill",
    "attend.continuity.relay",
    "attend.continuity.relay_at_pct",
    "attend.continuity.hard_at_pct",
    "attend.continuity.max_relays",
];

/// The continuity findings that relate two keys, which no single key's
/// check sees: a `hard_at_pct` not above the effective `relay_at_pct`. The
/// value loads, and relay mode then runs with no drain, so each is a
/// warning, named in the file that sets `hard_at_pct`, or else in the one
/// that sets `relay_at_pct`.
///
/// References:
/// - ADR-418 item 2: hard_at_pct sits above relay_at_pct.
pub fn continuity_findings(layers: &[Layer]) -> Vec<String> {
    let at = |name: &str| SCHEMA.keys.iter().find(|k| k.name == name).map(|spec| agent_settings::load::resolve(spec, &[], layers));
    let (Some(hard), Some(relay)) = (at("attend.continuity.hard_at_pct"), at("attend.continuity.relay_at_pct")) else {
        return Vec::new();
    };
    let pct = |r: &agent_settings::load::Resolved| r.value.clone().or_else(|| r.default.clone()).and_then(|v| v.as_u64());
    let (Some(h), Some(r)) = (pct(&hard), pct(&relay)) else { return Vec::new() };
    if h > r {
        return Vec::new();
    }
    let file = hard.layer.or(relay.layer).and_then(|i| layers.get(i)).and_then(|l| l.path.as_ref()).map_or_else(|| "<defaults>".to_string(), |p| p.display().to_string());
    vec![format!("{file}: [attend.session] {}: warning: {h} is not above relay_at_pct ({r}), so the hard line is the drain point and no drain runs", hard.name)]
}

/// What the harness has to offer for the option `name` to do anything
/// there. Empty for an option the engine decides by itself.
///
/// References:
/// - ADR-521 item 1: `ways settings` shows whether a harness can honour an
///   option.
pub fn needs(name: &str) -> &'static [harness_api::Facility] {
    use harness_api::Facility::{CompactionControl, HookStop, IdleWake, Mod, PromptCache};
    match name.strip_prefix("attend.") {
        Some("listening" | "poll_seconds" | "slow_poll_seconds" | "quiet_minutes") => &[IdleWake],
        Some("wake_on_cold") => &[IdleWake, PromptCache],
        Some("keepwarm") => &[PromptCache],
        Some("enabled" | "preamble_every_turns") => &[HookStop],
        Some("headless_poll" | "install") => &[Mod],
        Some(k) if k.starts_with("continuity.relay") || k.starts_with("continuity.after_wrap") => &[PromptCache, CompactionControl],
        Some("continuity.hard_at_pct" | "continuity.max_relays") => &[PromptCache, CompactionControl],
        Some(k) if k.starts_with("continuity.") => &[PromptCache],
        _ => &[],
    }
}

/// What writing a core option to a shared file does beyond the one value:
/// the agents it reaches, and the values under former names it takes out.
/// The settings screens and attend-chat show it before they write.
///
/// References:
/// - ADR-521 item 1: a core option holds for every agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    /// The agents, as a person reads them: `Claude Code and Codex`.
    pub agents: String,
    /// Whether it reaches more than one.
    pub several: bool,
    /// Each former name the file holds the option under.
    pub removes: Vec<Replaced>,
}

/// A value a file holds under a former name, which a write under the core
/// name takes out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    pub name: String,
    pub value: String,
    /// The agent that had the name, as a person reads it.
    pub agent: &'static str,
}

impl Reach {
    /// The removed values with their names: `<name>: <value> (<agent>)`, by
    /// commas; empty for none.
    pub fn removes_text(&self) -> String {
        self.removes.iter().map(|r| format!("{}: {} ({})", r.name, r.value, r.agent)).collect::<Vec<_>>().join(", ")
    }
}

/// The [`Reach`] of a write of the option `name` to a file that holds `doc`,
/// for the enabled homes of `targets`; `None` for a key no agent shares.
pub fn reach(name: &str, targets: &[crate::config::Target], doc: &Value) -> Option<Reach> {
    let spec = SCHEMA.keys.iter().find(|k| k.name == name && k.section == ATTEND_SECTION)?;
    let mut kinds: Vec<harness_api::HarnessKind> = Vec::new();
    for k in targets.iter().filter(|t| t.enabled).filter_map(|t| t.harness_kind()) {
        if !kinds.contains(&k) && k.registered().unread(name).is_none() {
            kinds.push(k);
        }
    }
    let several = kinds.len() > 1;
    let agents = harness_list(kinds);
    let core: Vec<String> = spec.path.iter().map(|s| s.to_string()).collect();
    let (_, olds) = SCHEMA.spellings(FILE, &core)?;
    let held = olds.iter().filter_map(|p| {
        let v = agent_settings::yaml_edit::value_at(doc, p)?;
        let agent = FORMER.iter().find(|f| f.core_form(p).is_some())?.agent.parse::<harness_api::HarnessKind>().ok()?;
        let v = v.as_str().map(str::to_string).unwrap_or_else(|| serde_yaml::to_string(v).unwrap_or_default().trim().replace('\n', " "));
        Some(Replaced { name: p.join("."), value: v, agent: agent.registered().name })
    });
    Some(Reach { agents, several, removes: held.collect() })
}

/// The values that let attend start turns nobody asked for, which are billed:
/// each option, and the value of it that does.
pub const STARTS_TURNS: [(&str, &str); 2] = [("attend.listening", "active"), ("attend.continuity.relay", "on")];

/// attend's own switch. A write that turns it on by name may bring a value of
/// [`STARTS_TURNS`] into force.
///
/// References:
/// - ADR-521 item 3: attend has a switch of its own.
pub const ATTEND_SWITCH: &str = "attend.enabled";

/// A value of [`STARTS_TURNS`] in force for an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starts {
    pub harness: harness_api::HarnessKind,
    /// The option and its value.
    pub option: &'static str,
    pub value: &'static str,
    /// The name the file that decides it has it under, that file, and its
    /// layer.
    pub name: String,
    pub file: PathBuf,
    pub scope: LayerScope,
    /// The agent runs attend by a mod, and `attend.install` says false.
    pub mod_off: bool,
}

/// What lets attend start turns for `harness` in its home `home`, read in
/// `project` or in none, with each file `texts` names holding that text.
pub fn starts_turns(harness: harness_api::HarnessKind, home: Option<&Path>, project: Option<&Path>, texts: &[(PathBuf, String)]) -> Vec<Starts> {
    let mut layers = layers_as_if(harness, home, project.unwrap_or(Path::new("")), texts);
    layers.retain(|l| project.is_some() || l.scope != LayerScope::Project);
    let resolved = |name: &str| SCHEMA.keys.iter().find(|k| k.name == name).map(|spec| (spec, agent_settings::load::resolve(spec, &[], &layers)));
    // With attend switched off, none of them starts anything.
    if resolved(ATTEND_SWITCH).is_some_and(|(_, r)| r.value == Some(Value::Bool(false))) {
        return Vec::new();
    }
    let read = |name: &str| harness.registered().unread(name).is_none();
    let mod_off = read("attend.install") && resolved("attend.install").is_some_and(|(_, r)| r.value == Some(Value::Bool(false)));
    let in_force = |&(option, value): &(&'static str, &'static str)| {
        let (spec, r) = resolved(option).filter(|_| read(option))?;
        let layer = r.layer.map(|i| &layers[i]).filter(|_| r.value.as_ref().and_then(Value::as_str) == Some(value))?;
        let file = layer.path.clone()?;
        let text = texts.iter().find(|(p, _)| resolved_file(p) == resolved_file(&file)).map(|(_, t)| t.clone());
        let text = text.unwrap_or_else(|| std::fs::read(&file).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default());
        let doc = agent_settings::load::parse_text(&text, None).unwrap_or_default();
        let core: Vec<String> = spec.path.iter().map(|s| s.to_string()).collect();
        let olds = FORMER.iter().filter(|f| f.agent == harness.as_str()).filter_map(|f| f.former_form(&core));
        let name = std::iter::once(core.clone()).chain(olds).find(|p| agent_settings::yaml_edit::value_at(&doc, p).is_some()).unwrap_or_else(|| core.clone());
        Some(Starts { harness, option, value, name: name.join("."), scope: layer.scope, file, mod_off })
    };
    STARTS_TURNS.iter().filter_map(in_force).collect()
}

/// The values of [`STARTS_TURNS`] that `texts`, each a settings file and the
/// text it is to hold, would bring into force for an agent, each once. Every
/// enabled home counts, and every harness without one. An edit of a
/// project's file is read in `project`, and any other in no project too,
/// since other projects read it.
///
/// A repair, an unset or a write of another option must bring none of them
/// into force; only a write that names the option, or [`ATTEND_SWITCH`], may.
pub fn started_by(texts: &[(PathBuf, String)], project: Option<&Path>) -> Vec<Starts> {
    let user = Layer::read(&SCHEMA, "user", FILE, LayerScope::User, &crate::paths::user_config());
    let targets: Vec<crate::config::Target> = user
        .get(&["targets".into()])
        .and_then(|v| serde_yaml::from_value(v.clone()).ok())
        .unwrap_or_else(|| crate::config::Config::default().targets());
    let mut homes: Vec<(harness_api::HarnessKind, Option<PathBuf>)> = targets.iter().filter(|t| t.enabled).filter_map(|t| Some((t.harness_kind()?, Some(t.dir())))).collect();
    for d in harness_api::REGISTRY {
        if !homes.iter().any(|(h, _)| *h == d.harness) {
            homes.push((d.harness, None));
        }
    }
    let in_project = project.is_some_and(|p| texts.iter().any(|(f, _)| resolved_file(f) == resolved_file(&project_file(p))));
    let places: Vec<Option<&Path>> = if in_project { vec![project] } else { vec![None, project] };
    let mut out: Vec<Starts> = Vec::new();
    for (harness, home) in &homes {
        for place in &places {
            let before = starts_turns(*harness, home.as_deref(), *place, &[]);
            for s in starts_turns(*harness, home.as_deref(), *place, texts) {
                let known = |o: &Starts| (o.harness, o.option, o.mod_off) == (s.harness, s.option, s.mod_off);
                if !before.iter().any(|b| b.option == s.option) && !out.iter().any(known) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// The names of `harnesses`, as a person reads a list.
pub fn harness_list(harnesses: impl IntoIterator<Item = harness_api::HarnessKind>) -> String {
    let names: Vec<&str> = harnesses.into_iter().map(|k| k.registered().name).collect();
    match names.as_slice() {
        [] => "no enrolled agent".to_string(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The key that says whether the mod `name` is installed: the attend mod's
/// is a core option, and each other mod's is under its own entry.
///
/// References:
/// - ADR-521 item 3: attend has a switch of its own.
pub fn mod_install_key(name: &str) -> String {
    match name {
        "attend" => "attend.install".to_string(),
        _ => format!("mods.{name}.install"),
    }
}

fn mod_install_path(name: &str) -> Vec<String> {
    mod_install_key(name).split('.').map(str::to_string).collect()
}

/// Whether the mod `name` (an entry of [`MODS`]) is wanted in a target: its
/// [`mod_install_key`] from the user file, then the target's own file. A
/// project cannot set it.
///
/// References:
/// - ADR-512 item 1: one wanted state per mod.
pub fn mod_install(name: &str, target_config: &Path) -> bool {
    mod_install_in(name, &mod_layers(target_config))
}

/// The finding that decided a mod's [`mod_install_key`] as false, if one did.
/// The deciding file is the highest of the target's file and the user file
/// whose text sets the key; with neither, the default decides. A finding
/// decided it when:
/// - the deciding file does not parse;
/// - the entry or section that holds the key fell back and the key is not written `false`;
/// - with no file setting the key, the user file's whole `mods` section fell
///   back, so an entry it held is not read.
///
/// `install` then takes its fail-closed reading, which repair does not act on
/// to uninstall a mod. A finding in a file that did not decide changes
/// nothing.
pub fn mod_entry_ignored(name: &str, target_config: &Path) -> Option<agent_settings::Finding> {
    let read = mod_layers(target_config).map(|l| {
        let text = l.path.as_deref().and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        (l, text)
    });
    mod_entry_ignored_in(name, &read)
}

/// [`mod_entry_ignored`] over each file's layer and text, lowest first.
fn mod_entry_ignored_in(name: &str, files: &[(Layer, String)]) -> Option<agent_settings::Finding> {
    let key = mod_install_path(name);
    let (_, olds) = SCHEMA.spellings(FILE, &key).unwrap_or_else(|| {
        // The key under its harnesses name wins where the file sets both.
        (key.clone(), ALIASES.iter().find_map(|a| a.new_form(&key)).into_iter().collect())
    });
    let core = !olds.is_empty() && key[0] == "attend";
    let spelled: Vec<&Vec<String>> = if core { std::iter::once(&key).chain(&olds).collect() } else { olds.iter().chain([&key]).collect() };
    let fell_back = |f: &&agent_settings::Finding| {
        let unit = f.unit.as_deref().unwrap_or_default();
        f.fallback && (unit == format!("mods.{name}") || core && unit == ATTEND_SECTION)
    };
    for (layer, text) in files.iter().rev().filter(|(l, _)| l.present) {
        if let Some(f) = layer.findings.iter().find(|f| f.is_parse_failure()) {
            return Some(f.clone());
        }
        let doc = agent_settings::load::parse_text(text, None).ok();
        let raw = doc.as_ref().and_then(|d| spelled.iter().find_map(|p| agent_settings::yaml_edit::value_at(d, p)));
        let Some(raw) = raw else { continue };
        if *raw == Value::Bool(false) {
            return None;
        }
        return layer.findings.iter().find(fell_back).cloned();
    }
    let (user, _) = files.first().filter(|(l, _)| l.present && l.scope == LayerScope::User)?;
    let whole = |u: &str| u == "mods" || u.starts_with("mods[");
    user.findings.iter().find(|f| f.fallback && f.section.as_deref() == Some("mods") && f.unit.as_deref().is_some_and(whole)).cloned()
}

/// The two files a mod's [`mod_install_key`] is read from: the user file, then
/// the target's own.
fn mod_layers(target_config: &Path) -> [Layer; 2] {
    [
        Layer::read(&SCHEMA, "user", FILE, LayerScope::User, &crate::paths::user_config()),
        Layer::read(&SCHEMA, "target", FILE, LayerScope::Target, target_config),
    ]
}

/// What one file sets for a mod's [`mod_install_key`], if anything: the target's
/// config, read alone, to tell a per-target override from the user's
/// setting.
pub fn mod_install_in_file(name: &str, path: &Path) -> Option<bool> {
    let layer = Layer::read(&SCHEMA, "file", FILE, LayerScope::Target, path);
    layer.get(&mod_install_path(name)).and_then(Value::as_bool)
}

/// What the user config sets for a mod's [`mod_install_key`], if anything.
pub fn mod_install_in_user(name: &str) -> Option<bool> {
    let layer = Layer::read(&SCHEMA, "user", FILE, LayerScope::User, &crate::paths::user_config());
    layer.get(&mod_install_path(name)).and_then(Value::as_bool)
}

/// The schema's default for a mod's [`mod_install_key`], with no file setting it.
pub fn mod_install_default(name: &str) -> bool {
    mod_install_in(name, &[])
}

fn mod_install_in(name: &str, layers: &[Layer]) -> bool {
    let key = mod_install_key(name);
    let Some(spec) = SCHEMA.keys.iter().find(|k| k.name == key) else { return false };
    let r = agent_settings::load::resolve(spec, &[], layers);
    r.value.or(r.default).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Whether the user config sets `install.manage_mode: commit`, so a
/// `ways manage` verb that honours it applies without `--commit`. A bad or
/// absent value is whatif.
pub fn manage_mode_commit() -> bool {
    let layers = [Layer::read(&SCHEMA, "user", FILE, LayerScope::User, &crate::paths::user_config())];
    manage_mode_commit_in(&layers)
}

fn manage_mode_commit_in(layers: &[Layer]) -> bool {
    let Some(spec) = SCHEMA.keys.iter().find(|k| k.name == "install.manage_mode") else { return false };
    agent_settings::load::resolve(spec, &[], layers).value.and_then(|v| v.as_str().map(|s| s == "commit")).unwrap_or(false)
}

/// The project overlay file of a project directory: `<project>/.agents/ways.yaml`.
///
/// References:
/// - ADR-519 item 1: a project's agent-ways files live under `.agents/`.
pub fn project_file(project_dir: &Path) -> PathBuf {
    crate::paths::project_agents_dir(project_dir).join("ways.yaml")
}

/// The text a new project overlay starts with.
pub const PROJECT_HEADER: &str = "# Project-scope ways overlay — see ADR-115, ADR-131\n";

/// The project root settings resolve `start` to
/// ([`crate::util::project_root_of`]): the nearest ancestor holding a
/// `.agents/`, else the nearest git checkout, so a fresh repository takes its
/// first project write. An outer project wins over a nested checkout. The
/// home directory is never a project.
pub fn project_root(start: &Path) -> Option<PathBuf> {
    crate::util::project_root_of(start)
}

/// Whether `dir` is the home directory `home`, which is never a project.
pub fn is_home(dir: &Path, home: &Path) -> bool {
    crate::util::is_home(dir, home)
}

/// A `theme` setting (`active`, `shape`) as the layers resolve it for
/// `project_dir`, the highest layer that sets it winning.
pub fn theme_setting(project_dir: &Path, key: &str) -> Option<String> {
    let path = vec!["theme".to_string(), key.to_string()];
    layers(project_dir).iter().rev().find_map(|l| l.get(&path).and_then(|v| v.as_str().map(str::to_string)))
}

/// Every layer a ways key resolves through, lowest first: the user file,
/// the current target's file, and the project overlay, read for the harness
/// whose hook this process serves, else Claude Code.
///
/// References:
/// - ADR-506: no layer for the pre-1.0 `ways.json` and
///   `$XDG_CONFIG_HOME/ways/config.yaml`.
pub fn layers(project_dir: &Path) -> Vec<Layer> {
    layers_for(crate::config::current_harness(), project_dir)
}

/// [`layers`] for the agent `harness`: the settings file of its home, and
/// the former names that were its own.
///
/// References:
/// - ADR-521 item 1: a value for one agent goes in the settings file of
///   that agent's home, under the option's own name.
pub fn layers_for(harness: harness_api::HarnessKind, project_dir: &Path) -> Vec<Layer> {
    let home = crate::config::current_home(harness);
    layers_in(harness, home.as_deref(), project_dir)
}

/// [`layers_for`] an agent whose home is `home`.
pub fn layers_in(harness: harness_api::HarnessKind, home: Option<&Path>, project_dir: &Path) -> Vec<Layer> {
    layers_as_if(harness, home, project_dir, &[])
}

/// A settings file's path with links resolved, also where the file is not
/// there yet, so two paths to one file compare equal.
pub fn resolved_file(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| match (path.parent().and_then(|p| std::fs::canonicalize(p).ok()), path.file_name()) {
        (Some(dir), Some(name)) => dir.join(name),
        _ => path.to_path_buf(),
    })
}

/// [`layers_in`], with each file `texts` names read as holding that text.
fn layers_as_if(harness: harness_api::HarnessKind, home: Option<&Path>, project_dir: &Path, texts: &[(PathBuf, String)]) -> Vec<Layer> {
    let text_of = |path: &Path| texts.iter().find(|(p, _)| resolved_file(p) == resolved_file(path)).map(|(_, t)| t);
    let read = |name: &str, scope, path: &Path| match text_of(path) {
        Some(text) => Layer::from_text_for(&SCHEMA, name, FILE, scope, Some(path), text, Some(harness.as_str())),
        None => Layer::read_for(&SCHEMA, name, FILE, scope, path, Some(harness.as_str())),
    };
    let mut out = Vec::new();
    let user = crate::paths::user_config();
    let user_layer = read("user", LayerScope::User, &user);
    let targets: Option<Vec<crate::config::Target>> =
        user_layer.get(&["targets".into()]).and_then(|v| serde_yaml::from_value(v.clone()).ok());
    out.push(user_layer);
    let list = targets.unwrap_or_else(|| crate::config::Config::default().targets());
    if let Some(t) = home.and_then(|h| crate::config::target_at(&list, harness, h)) {
        let path = t.config_path();
        if path.is_file() || text_of(&path).is_some() {
            out.push(read("target", LayerScope::Target, &path));
        }
    }
    out.push(read("project", LayerScope::Project, &project_file(project_dir)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(name: &str, scope: LayerScope, text: &str) -> Layer {
        Layer::from_text(&SCHEMA, name, FILE, scope, None, text)
    }

    /// The value `name` resolves to through `layers`, a pattern key bound.
    fn resolved_name(name: &str, layers: &[Layer]) -> Option<Value> {
        let reg = agent_settings::Registry::new(vec![&SCHEMA]);
        let b = reg.lookup(name).unwrap_or_else(|| panic!("{name} is a key"));
        agent_settings::load::resolve(b.spec, &b.bound, layers).value
    }

    #[test]
    fn a_mod_and_its_claude_code_extension_read_the_same_and_the_new_key_wins() {
        let old = layer("user", LayerScope::User, "mods:\n  attend:\n    listening: active\n    install: false\n");
        let new = layer("user", LayerScope::User, "harnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: active\n        install: false\n");
        for l in [&old, &new] {
            assert!(l.findings.is_empty(), "{:?}", l.findings);
            let ls = std::slice::from_ref(l);
            assert_eq!(resolved_name("mods.attend.listening", ls), Some(Value::from("active")));
            assert_eq!(resolved_name("mods.attend.install", ls), Some(Value::Bool(false)));
            assert_eq!(resolved_name("harnesses.claude-code.extensions.attend.install", ls), Some(Value::Bool(false)));
            assert!(!mod_install_in("attend", ls));
        }
        // Both in one file: the harnesses name wins, leaf by leaf.
        let both = layer(
            "user",
            LayerScope::User,
            "mods:\n  attend:\n    listening: active\n    keepwarm: 'off'\nharnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: dormant\n",
        );
        let ls = std::slice::from_ref(&both);
        assert_eq!(resolved_name("mods.attend.listening", ls), Some(Value::from("dormant")));
        assert_eq!(resolved_name("mods.attend.keepwarm", ls), Some(Value::from("off")), "a leaf only the old name sets still reads");
        // Across layers the higher file wins, whichever name each uses.
        let user = layer("user", LayerScope::User, "harnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: dormant\n");
        let project = layer("project", LayerScope::Project, "mods:\n  attend:\n    listening: active\n");
        assert_eq!(resolved_name("mods.attend.listening", &[user, project]), Some(Value::from("active")));
        // A bad value under the new name falls its mod's entry back, as under the old.
        let bad = layer("user", LayerScope::User, "harnesses:\n  claude-code:\n    extensions:\n      attend:\n        listening: loud\n");
        assert!(bad.findings.iter().any(|f| f.unit.as_deref() == Some("mods.attend")), "{:?}", bad.findings);
    }

    #[test]
    fn the_harnesses_section_lists_every_registered_harness_with_one_set_of_keys() {
        let names: Vec<&str> = harness_api::REGISTRY.iter().map(|d| d.harness.as_str()).collect();
        assert_eq!(HARNESSES, names.as_slice());
        let reg = agent_settings::Registry::new(vec![&SCHEMA]);
        let shown: Vec<String> = reg.concrete("harnesses", &[]).iter().map(|b| b.name()).collect();
        assert_eq!(shown.len(), 4);
        for name in HARNESSES {
            assert!(shown.contains(&format!("harnesses.{name}.extensions")));
            assert!(shown.contains(&format!("harnesses.{name}.statusline.path")));
        }
        let mods: Vec<&str> = MODS.iter().map(|(n, _)| *n).collect();
        assert_eq!(resolved_name("harnesses.claude-code.extensions", &[]), Some(Value::from(mods.join(", "))));
        assert_eq!(resolved_name("harnesses.codex.extensions", &[]), Some(Value::from("agent-ways")));
        let active = layer("project", LayerScope::Project, "harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n");
        assert!(active.findings.is_empty(), "{:?}", active.findings);
        assert_eq!(resolved_name("mods.attend.listening", &[active]), Some(Value::from("dormant")));
        assert_eq!(resolved_name("attend.listening", &[read_by("codex", "project", LayerScope::Project, CODEX_ACTIVE)]), Some(Value::from("active")));
        // Another harness's extension switch checks and reads under the same key.
        let l = layer("user", LayerScope::User, "harnesses:\n  codex:\n    extensions:\n      agent-ways:\n        install: false\n");
        assert!(l.findings.is_empty(), "{:?}", l.findings);
        assert_eq!(resolved_name("harnesses.codex.extensions.agent-ways.install", std::slice::from_ref(&l)), Some(Value::Bool(false)));
        let bad = layer("user", LayerScope::User, "harnesses:\n  codex:\n    extensions:\n      agent-ways:\n        install: maybe\n");
        assert!(bad.findings.iter().any(|f| f.unit.as_deref() == Some("harnesses.codex")), "{:?}", bad.findings);
    }

    /// By any name the option has or had.
    fn resolved(name: &str, layers: &[Layer]) -> Option<Value> {
        resolved_name(name, layers)
    }

    /// `text` as the file at `scope` reads for `agent`.
    fn read_by(agent: &str, name: &str, scope: LayerScope, text: &str) -> Layer {
        Layer::from_text_for(&SCHEMA, name, FILE, scope, None, text, Some(agent))
    }

    const CODEX_ACTIVE: &str = "harnesses:\n  codex:\n    extensions:\n      attend:\n        listening: active\n";

    /// A former name counts for the harness it was for, so a file from
    /// before the core names gives each agent the value it had.
    ///
    /// References:
    /// - ADR-521 item 1: former names are read as their core names.
    #[test]
    fn a_former_name_counts_for_its_own_agent() {
        let text = "mods:\n  attend:\n    listening: active\n    poll_seconds: 9\n    preamble_every_turns: 3\n    wake_on_cold: true\nharnesses:\n  codex:\n    extensions:\n      attend:\n        poll_seconds: 7\n";
        let at = |agent, name| resolved_name(name, &[read_by(agent, "user", LayerScope::User, text)]);
        assert_eq!((at("claude-code", "attend.listening"), at("codex", "attend.listening")), (Some("active".into()), Some("dormant".into())));
        assert_eq!((at("claude-code", "attend.poll_seconds"), at("codex", "attend.poll_seconds")), (Some(9.into()), Some(7.into())));
        // Read for every agent under Claude Code's name before the core names.
        for agent in HARNESSES {
            assert_eq!(at(agent, "attend.preamble_every_turns"), Some(3.into()), "{agent}");
            assert_eq!(at(agent, "attend.wake_on_cold"), Some(true.into()), "{agent}");
        }
        // In the file of another agent's home, not even those two count.
        let home = "mods:\n  attend:\n    wake_on_cold: true\n    listening: active\n";
        let at = |agent, name| resolved_name(name, &[read_by(agent, "target", LayerScope::Target, home)]);
        assert_eq!((at("claude-code", "attend.wake_on_cold"), at("codex", "attend.wake_on_cold")), (Some(true.into()), Some(false.into())));
        assert_eq!((at("claude-code", "attend.listening"), at("codex", "attend.listening")), (Some("active".into()), Some("dormant".into())));
    }

    /// Within one file the core name wins, for every agent; across files the
    /// layer order wins, whatever the spelling.
    ///
    /// References:
    /// - ADR-521 item 1: the layers are the default, the user's file, the
    ///   agent home's, then the project's.
    #[test]
    fn a_core_name_wins_in_its_file_and_the_higher_file_wins_whatever_the_spelling() {
        let both = format!("attend:\n  listening: dormant\nmods:\n  attend:\n    listening: active\n{CODEX_ACTIVE}");
        let core = "attend:\n  listening: dormant\n";
        let olds = [("claude-code", "mods:\n  attend:\n    listening: active\n"), ("codex", CODEX_ACTIVE)];
        for (agent, old) in olds {
            assert_eq!(resolved_name("attend.listening", &[read_by(agent, "user", LayerScope::User, &both)]), Some("dormant".into()), "{agent}");
            for scope in [LayerScope::Target, LayerScope::Project] {
                let up = |low: &str, high: &str| resolved_name("attend.listening", &[read_by(agent, "user", LayerScope::User, low), read_by(agent, "high", scope, high)]);
                assert_eq!(up(core, old), Some("active".into()), "an old name above a core name, {agent}");
                assert_eq!(up(old, core), Some("dormant".into()), "a core name above an old name, {agent}");
            }
        }
        // A core file sets one part of the policy; the old name's others stay.
        let part = "attend:\n  continuity:\n    max_relays: 2\nmods:\n  attend:\n    continuity:\n      max_relays: 9\n      relay: 'on'\n";
        let l = [layer("user", LayerScope::User, part)];
        assert_eq!((resolved_name("attend.continuity.max_relays", &l), resolved_name("attend.continuity.relay", &l)), (Some(2.into()), Some("on".into())));
        // A core key with nothing under it says nothing.
        let empty = [layer("user", LayerScope::User, "attend:\nmods:\n  attend:\n    listening: active\n")];
        assert_eq!(resolved_name("attend.listening", &empty), Some("active".into()));
    }

    /// Two spellings with different values in one file are reported, and
    /// load; the same value twice, or a value for each agent, is not.
    #[test]
    fn two_spellings_that_disagree_in_one_file_are_a_finding() {
        let found = |text: &str| layer("user", LayerScope::User, text).findings.iter().map(|f| (f.to_string(), f.fallback)).collect::<Vec<_>>();
        let l = found("attend:\n  listening: dormant\nmods:\n  attend:\n    listening: active\n");
        assert_eq!(l, [("<input>:5: [attend.session] mods.attend.listening: is 'active', and attend.listening in the same file is 'dormant', which is the one read".to_string(), false)]);
        let l = found(&format!("mods:\n  attend:\n    listening: active\n{}", CODEX_ACTIVE.replace("active", "dormant")));
        assert!(l.is_empty(), "each agent reads its own: {l:?}");
        assert!(found("attend:\n  listening: active\nmods:\n  attend:\n    listening: active\n").is_empty());
        let l = found("harnesses:\n  claude-code:\n    extensions:\n      attend:\n        keepwarm: 'on'\nmods:\n  attend:\n    keepwarm: 'off'\n");
        assert!(l.len() == 1 && l[0].0.contains("mods.attend.keepwarm: is 'off', and harnesses.claude-code.extensions.attend.keepwarm"), "{l:?}");
        // A hook that loads its own sections hears nothing of it.
        let doc = serde_yaml::from_str("attend: {listening: dormant}\nmods: {attend: {listening: active}}\n").unwrap();
        assert!(agent_settings::load::check(&SCHEMA, FILE, LayerScope::User, &doc, Some(HOOK_SECTIONS)).is_clean());
    }

    /// A bad value under a core name falls attend's section back, each
    /// switch in it off, and leaves the values under a former name alone.
    #[test]
    fn a_bad_core_value_closes_attend_s_switches() {
        let l = [layer("user", LayerScope::User, "attend:\n  listening: active\n  keepwarm: 'on'\n  poll_seconds: 0\nmods:\n  images:\n    scale: 2\n")];
        assert_eq!(l[0].findings[0].unit.as_deref(), Some("attend.session"));
        assert_eq!(resolved_name("attend.listening", &l), Some("dormant".into()));
        assert_eq!(resolved_name("mods.images.scale", &l).and_then(|v| v.as_f64()), Some(2.0));
        let l = [layer("user", LayerScope::User, "attend:\n  keepwarm: maybe\n")];
        assert_eq!(resolved_name("attend.keepwarm", &l), Some("off".into()));
        // A file that does not parse closes them for every agent.
        for agent in HARNESSES {
            assert_eq!(resolved_name("attend.keepwarm", &[read_by(agent, "user", LayerScope::User, "attend: [")]), Some("off".into()));
        }
    }

    /// A write goes to the core name and clears every other name the file
    /// may hold the option under, by whichever name it was given.
    ///
    /// References:
    /// - ADR-521 item 1: new writes use the core name.
    #[test]
    fn a_write_leaves_one_spelling() {
        let path = |s: &str| s.split('.').map(str::to_string).collect::<Vec<_>>();
        let v = Some(Value::Bool(false));
        for given in ["attend.continuity.keepalive", "mods.attend.continuity.keepalive", "harnesses.claude-code.extensions.attend.continuity.keepalive"] {
            let edits = SCHEMA.edits(FILE, &path(given), v.clone());
            assert_eq!(edits[0], (path("attend.continuity.keepalive"), v.clone()), "{given}");
            let cleared: Vec<String> = edits[1..].iter().map(|(p, v)| (p.join("."), v)).inspect(|(_, v)| assert!(v.is_none())).map(|(p, _)| p).collect();
            assert_eq!(
                cleared,
                [
                    "harnesses.claude-code.extensions.attend.continuity.keepalive",
                    "mods.attend.continuity.keepalive",
                    "mods.attend.keepalive.enabled",
                    "harnesses.claude-code.extensions.attend.keepalive.enabled",
                ]
            );
        }
        // Another mod's setting is written as before.
        assert_eq!(SCHEMA.edits(FILE, &path("mods.images.scale"), None)[0].0, path("harnesses.claude-code.extensions.images.scale"));
    }

    /// Every row of the table leads to options, and every option of the
    /// section says what it needs of a harness.
    #[test]
    fn the_table_of_former_names_covers_attend_s_section() {
        let names: Vec<&str> = SCHEMA.keys_of_section("attend.session").map(|k| k.name).collect();
        assert_eq!(names.len(), 27);
        for n in &names {
            assert_eq!(n.split('.').collect::<Vec<_>>(), SCHEMA.keys.iter().find(|k| k.name == *n).unwrap().path, "a core option is named by its path");
            assert!(!needs(n).is_empty(), "{n}");
        }
        assert!(FORMER.iter().all(|f| f.core == ["attend"] && HARNESSES.contains(&f.agent)));
        assert!(EVERY_AGENT.iter().all(|e| names.contains(&format!("attend.{e}").as_str())));
        assert!(SCHEMA.keys.iter().all(|k| !k.name.starts_with("mods.attend") && !k.name.contains("extensions.attend")));
    }

    /// The continuity keys read their old keepalive names during the dual
    /// read. In one file the new name wins; across files a project's old
    /// name beats the user's new one; `enabled` becomes `keepalive`, and a
    /// bad old value still fails closed.
    ///
    /// References:
    /// - ADR-417 item 1: the keepalive keys move under mods.attend.continuity.
    #[test]
    fn continuity_keys_dual_read_their_keepalive_names() {
        let old = layer("user", LayerScope::User, "mods:\n  attend:\n    keepalive:\n      max_keepalives: 2\n      enabled: false\n");
        assert!(old.findings.is_empty(), "{:?}", old.findings);
        assert_eq!(resolved("mods.attend.continuity.max_keepalives", std::slice::from_ref(&old)), Some(Value::Number(2.into())));
        assert_eq!(resolved("mods.attend.continuity.keepalive", &[old]), Some(Value::Bool(false)));
        let both = layer("user", LayerScope::User, "mods:\n  attend:\n    keepalive:\n      max_keepalives: 2\n    continuity:\n      max_keepalives: 3\n");
        assert_eq!(resolved("mods.attend.continuity.max_keepalives", &[both]), Some(Value::Number(3.into())));
        let user_new = layer("user", LayerScope::User, "mods:\n  attend:\n    continuity:\n      max_keepalives: 3\n");
        let project_old = layer("project", LayerScope::Project, "mods:\n  attend:\n    keepalive:\n      max_keepalives: 2\n");
        assert_eq!(resolved("mods.attend.continuity.max_keepalives", &[user_new, project_old]), Some(Value::Number(2.into())));
        let bad = layer("user", LayerScope::User, "mods:\n  attend:\n    keepalive:\n      enabled: maybe\n");
        assert_eq!(resolved("mods.attend.continuity.keepalive", &[bad]), Some(Value::Bool(false)));
    }

    /// Relay is on or off, the project winning, and its threshold and cap
    /// are held to their ranges.
    ///
    /// References:
    /// - ADR-417 item 1: the relay setting, its threshold and its cap.
    #[test]
    fn relay_resolves_with_the_project_winning_and_its_bounds_hold() {
        let user_on = layer("user", LayerScope::User, "mods:\n  attend:\n    continuity:\n      relay: 'on'\n");
        let project_off = layer("project", LayerScope::Project, "mods:\n  attend:\n    continuity:\n      relay: 'off'\n");
        assert_eq!(resolved("mods.attend.continuity.relay", std::slice::from_ref(&user_on)), Some(Value::String("on".into())));
        assert_eq!(resolved("mods.attend.continuity.relay", &[user_on, project_off]), Some(Value::String("off".into())));
        for (key, bad) in [("relay_at_pct", "49"), ("relay_at_pct", "96"), ("max_relays", "51"), ("relay", "yes")] {
            let l = layer("user", LayerScope::User, &format!("mods:\n  attend:\n    continuity:\n      {key}: {bad}\n"));
            assert!(l.findings.iter().any(|f| f.fallback), "{key}: {bad} should fail: {:?}", l.findings);
        }
    }

    /// The operator hold's settings: the horizon is a duration from 1h to
    /// 48h, the morning an `HH:MM`, and the zone an IANA name the system
    /// zone database holds. A bad value falls back to the default.
    ///
    /// References:
    /// - ADR-418 item 6: the operator horizon, the morning and the zone.
    #[test]
    fn the_operator_horizon_the_morning_and_the_zone_are_checked() {
        assert_eq!(resolved("mods.attend.continuity.operator_horizon", &[]), Some(Value::String("10h".into())));
        assert_eq!(resolved("mods.attend.continuity.morning", &[]), Some(Value::String("09:00".into())));
        let good = layer("user", LayerScope::User, "mods:\n  attend:\n    continuity:\n      operator_horizon: 8h30m\n      morning: '07:45'\n      timezone: America/Denver\n");
        assert!(good.findings.is_empty(), "{:?}", good.findings);
        assert_eq!(resolved("mods.attend.continuity.operator_horizon", std::slice::from_ref(&good)), Some(Value::String("8h30m".into())));
        for (key, bad) in [
            ("operator_horizon", "30m"),
            ("operator_horizon", "49h"),
            ("operator_horizon", "soon"),
            ("operator_horizon", "h"),
            ("morning", "'24:00'"),
            ("morning", "9am"),
            ("morning", "'9:00'"),
            ("timezone", "Not/AZone"),
            ("timezone", "../etc/passwd"),
        ] {
            // A well-shaped name is refused only against a zone database;
            // a host with none (Windows) accepts it, as check_zone says.
            let has_db = std::env::var_os("TZDIR").map(PathBuf::from).into_iter().chain(ZONEINFO_DIRS.iter().map(PathBuf::from)).any(|d| d.is_dir());
            if bad == "Not/AZone" && !has_db {
                continue;
            }
            let l = layer("user", LayerScope::User, &format!("mods:\n  attend:\n    continuity:\n      {key}: {bad}\n"));
            assert!(l.findings.iter().any(|f| f.fallback), "{key}: {bad} should fail: {:?}", l.findings);
        }
        for ok in ["10h", "90m", "1h", "48h", "2h30m"] {
            assert!(check_horizon(&Value::String(ok.into())).is_ok(), "{ok}");
        }
        assert!(check_zone(&Value::String(String::new())).is_ok());
    }

    /// A zone name is matched in any case, as attend's zone lookup matches
    /// it, so `america/denver` is the zone `America/Denver` names. A file
    /// that is no TZif file is no zone.
    #[test]
    fn a_zone_name_is_held_in_any_case() {
        let db = std::env::temp_dir().join(format!("ways-core-zoneinfo-{}", std::process::id()));
        std::fs::create_dir_all(db.join("America")).unwrap();
        std::fs::write(db.join("America").join("Denver"), b"TZif2 and the rest").unwrap();
        std::fs::write(db.join("zone.tab"), b"# not a zone").unwrap();
        for name in ["America/Denver", "america/denver", "AMERICA/DENVER"] {
            assert!(zone_held(&db, name), "{name}");
        }
        for name in ["America/Boise", "America", "zone.tab", "Denver"] {
            assert!(!zone_held(&db, name), "{name}");
        }
        std::fs::remove_dir_all(&db).unwrap();
    }

    /// A hard line not above the drain point loads, and the lint names it
    /// against the effective relay_at_pct, whichever file sets each.
    ///
    /// References:
    /// - ADR-418 item 2: hard_at_pct sits above relay_at_pct.
    #[test]
    fn a_hard_line_not_above_the_drain_point_is_a_lint_finding() {
        assert_eq!(resolved("mods.attend.continuity.hard_at_pct", &[]), Some(Value::Number(85.into())));
        assert!(continuity_findings(&[]).is_empty());
        let user = layer("user", LayerScope::User, "mods:\n  attend:\n    continuity:\n      hard_at_pct: 70\n");
        assert!(user.findings.is_empty(), "70 is in range: {:?}", user.findings);
        let f = continuity_findings(std::slice::from_ref(&user));
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].ends_with("[attend.session] attend.continuity.hard_at_pct: warning: 70 is not above relay_at_pct (75), so the hard line is the drain point and no drain runs"), "{}", f[0]);
        let project = layer("project", LayerScope::Project, "mods:\n  attend:\n    continuity:\n      relay_at_pct: 65\n");
        assert!(continuity_findings(&[user.clone(), project]).is_empty(), "the project's relay_at_pct is the effective one");
        let project = layer("project", LayerScope::Project, "mods:\n  attend:\n    continuity:\n      relay_at_pct: 90\n");
        assert_eq!(continuity_findings(&[project]).len(), 1, "against the default hard line");
        for bad in ["54", "96"] {
            let l = layer("user", LayerScope::User, &format!("mods:\n  attend:\n    continuity:\n      hard_at_pct: {bad}\n"));
            assert!(l.findings.iter().any(|f| f.fallback), "{bad} should fail: {:?}", l.findings);
        }
    }

    #[test]
    fn manage_mode_defaults_to_whatif_and_reads_commit_from_the_user_file() {
        assert!(!manage_mode_commit_in(&[layer("user", LayerScope::User, "")]));
        assert!(manage_mode_commit_in(&[layer("user", LayerScope::User, "manage_mode: commit\n")]));
        assert!(!manage_mode_commit_in(&[layer("user", LayerScope::User, "manage_mode: whatif\n")]));
        assert!(!manage_mode_commit_in(&[layer("user", LayerScope::User, "manage_mode: yes\n")]), "a bad value is whatif");
        assert!(!manage_mode_commit_in(&[layer("project", LayerScope::Project, "manage_mode: commit\n")]), "a project cannot set it");
    }

    #[test]
    fn mods_attend_defaults_dormant_keepwarm_on_installed() {
        assert_eq!(resolved("mods.attend.listening", &[]), Some(Value::String("dormant".into())));
        assert_eq!(resolved("mods.attend.keepwarm", &[]), Some(Value::String("on".into())));
        assert_eq!(resolved("mods.attend.install", &[]), Some(Value::Bool(true)));
        assert_eq!(resolved("mods.attend.quiet_minutes", &[]), Some(Value::Number(20.into())));
        assert_eq!(resolved("mods.attend.preamble_every_turns", &[]), Some(Value::Number(20.into())));
        assert_eq!(resolved("mods.attend.headless_poll", &[]), Some(Value::Bool(false)));
        assert!(mod_install_in("attend", &[]));
    }

    /// ADR-414 item 8: the keepalive policy's defaults, and its switch
    /// falling to off when its section does not load.
    #[test]
    fn mods_attend_keepalive_defaults_and_its_switch_fails_closed() {
        assert_eq!(resolved("mods.attend.continuity.keepalive", &[]), Some(Value::Bool(true)));
        assert_eq!(resolved("mods.attend.continuity.max_keepalives", &[]), Some(Value::Number(8.into())));
        assert_eq!(resolved("mods.attend.continuity.margin_minutes", &[]), Some(Value::Number(10.into())));
        assert_eq!(
            resolved("mods.attend.continuity.windows", &[]),
            Some(Value::Sequence(vec![Value::String("daily 00:00-24:00".into())]))
        );
        assert_eq!(resolved("mods.attend.continuity.timezone", &[]), Some(Value::String(String::new())));
        assert_eq!(resolved("mods.attend.continuity.wrap", &[]), Some(Value::String("transcript".into())));
        assert_eq!(resolved("mods.attend.continuity.wrap_file", &[]), Some(Value::String("{state}/wrap/{session}.md".into())));
        assert_eq!(resolved("mods.attend.continuity.wrap_to", &[]), Some(Value::String(String::new())));
        assert_eq!(resolved("mods.attend.continuity.after_wrap", &[]), Some(Value::String("lapse".into())));
        assert_eq!(resolved("mods.attend.continuity.after_wrap_keepalives", &[]), Some(Value::Number(0.into())));
        assert_eq!(resolved("mods.attend.continuity.wrap_skill", &[]), Some(Value::String("wrap stay".into())));
        assert_eq!(resolved("mods.attend.continuity.relay", &[]), Some(Value::String("off".into())));
        assert_eq!(resolved("mods.attend.continuity.relay_at_pct", &[]), Some(Value::Number(75.into())));
        assert_eq!(resolved("mods.attend.continuity.max_relays", &[]), Some(Value::Number(5.into())));
        assert_eq!(closed_keepalive(&Value::Null), Some(Value::Bool(false)));
        assert_eq!(closed_keepalive(&Value::Bool(true)), None);
    }

    #[test]
    fn the_project_wins_for_listening_and_keepwarm() {
        let layers = [
            layer("user", LayerScope::User, "mods:\n  attend:\n    listening: dormant\n    keepwarm: on\n"),
            layer("target", LayerScope::Target, "mods:\n  attend:\n    keepwarm: off\n"),
            layer("project", LayerScope::Project, "mods: { attend: { listening: active } }\n"),
        ];
        assert_eq!(resolved("mods.attend.listening", &layers), Some(Value::String("active".into())));
        assert_eq!(resolved("mods.attend.keepwarm", &layers), Some(Value::String("off".into())));
    }

    #[test]
    fn install_is_read_from_the_user_and_target_files_never_a_project() {
        let user_off = layer("user", LayerScope::User, "mods:\n  attend:\n    install: false\n");
        assert!(!mod_install_in("attend", std::slice::from_ref(&user_off)));
        let target_on = layer("target", LayerScope::Target, "mods:\n  attend:\n    install: true\n");
        assert!(mod_install_in("attend", &[user_off.clone(), target_on]));
        let project_off = layer("project", LayerScope::Project, "mods:\n  attend:\n    install: false\n");
        assert!(!project_off.findings.is_empty(), "a project file may not set install");
        assert!(mod_install_in("attend", &[project_off]));
    }

    #[test]
    fn a_bad_value_keeps_an_off_switch_off() {
        // A bad poll interval fails the attend entry; the switches it held keep
        // their closed reading, so keepwarm stays off and install false.
        let l = layer("user", LayerScope::User, "mods:\n  attend:\n    keepwarm: off\n    install: false\n    poll_seconds: soon\n");
        assert_eq!(resolved("mods.attend.keepwarm", std::slice::from_ref(&l)), Some(Value::String("off".into())));
        assert!(!mod_install_in("attend", std::slice::from_ref(&l)));
        let bad = layer("project", LayerScope::Project, "mods:\n  attend:\n    listening: loud\n");
        assert_eq!(resolved("mods.attend.listening", &[bad]), Some(Value::String("dormant".into())));
    }

    /// ADR-512 item 1: one entry per mod under `mods`, the ways-judge
    /// mod's wanted state false unless a file says otherwise, and each entry
    /// falling back alone.
    /// attend and images install by default (ADR-512, ADR-517); ways-judge
    /// waits for the engine, and ways-theme for the person.
    #[test]
    fn a_mods_default_is_its_schema_default() {
        assert!(mod_install_default("attend"));
        assert!(mod_install_default("images"));
        assert!(!mod_install_default("ways-judge"));
        assert!(!mod_install_default("ways-theme"));
    }

    #[test]
    fn each_mod_has_an_entry_and_one_falls_back_without_the_other() {
        assert_eq!(resolved("mods.ways-judge.install", &[]), Some(Value::Bool(false)));
        assert!(!mod_install_in("ways-judge", &[]));
        let on = layer("target", LayerScope::Target, "mods:\n  ways-judge:\n    install: true\n");
        assert!(mod_install_in("ways-judge", std::slice::from_ref(&on)));
        let l = layer("user", LayerScope::User, "mods:\n  attend:\n    listening: active\n  ways-judge:\n    install: maybe\n");
        assert_eq!(resolved("mods.attend.listening", std::slice::from_ref(&l)), Some(Value::String("active".into())));
        assert!(!mod_install_in("ways-judge", std::slice::from_ref(&l)));
        for (name, _) in MODS {
            assert!(SCHEMA.keys.iter().any(|k| k.name == mod_install_key(name)), "{name} has no install key");
        }
    }

    #[test]
    fn the_theme_mod_s_render_settings_default_on_and_take_a_file_s_value() {
        let s = |v: &str| Some(Value::String(v.into()));
        let defaults = [
            ("rail", Some(Value::Bool(true))),
            ("tables", s("on")),
            ("shimmer", Some(Value::Bool(true))),
            ("charts", Some(Value::Bool(true))),
            ("markdown", Some(Value::Bool(true))),
            ("icons", s("unicode")),
            ("frames", Some(Value::Bool(true))),
            ("prompt_box", s("gradient")),
            ("copy", Some(Value::Bool(true))),
            ("copy_style", s("verbose")),
            ("paths", s("wrap")),
            ("spinner_words", Some(Value::Sequence(vec![]))),
            ("done_words", Some(Value::Sequence(vec![]))),
        ];
        for (k, want) in &defaults {
            assert_eq!(&resolved(&format!("mods.ways-theme.{k}"), &[]), want, "{k}");
        }
        let text = "mods:\n  ways-theme:\n    rail: false\n    tables: text\n    shimmer: false\n    charts: false\n    markdown: false\n    icons: ascii\n    frames: false\n    prompt_box: frame\n    copy: false\n    copy_style: compact\n    paths: truncate\n    spinner_words: [Sailing]\n    done_words: [Docked, Moored]\n";
        let l = [layer("user", LayerScope::User, text)];
        assert!(l[0].findings.is_empty(), "{:?}", l[0].findings);
        let set = [
            ("rail", Some(Value::Bool(false))),
            ("tables", s("text")),
            ("shimmer", Some(Value::Bool(false))),
            ("charts", Some(Value::Bool(false))),
            ("markdown", Some(Value::Bool(false))),
            ("icons", s("ascii")),
            ("frames", Some(Value::Bool(false))),
            ("prompt_box", s("frame")),
            ("copy", Some(Value::Bool(false))),
            ("copy_style", s("compact")),
            ("paths", s("truncate")),
            ("spinner_words", Some(Value::Sequence(vec!["Sailing".into()]))),
            ("done_words", Some(Value::Sequence(vec!["Docked".into(), "Moored".into()]))),
        ];
        for (k, want) in &set {
            assert_eq!(&resolved(&format!("mods.ways-theme.{k}"), &l), want, "{k}");
        }
        // The words take what a theme's [words] list takes.
        assert!(check_words(&serde_yaml::from_str("[]").unwrap()).is_ok());
        assert!(check_words(&serde_yaml::from_str("[\"\"]").unwrap()).is_err());
        assert!(check_words(&serde_yaml::from_str(&format!("[{}]", vec!["a"; 13].join(", "))).unwrap()).is_err());
        assert!(check_words(&Value::String("x".repeat(25))).is_err());
        let bad = layer("user", LayerScope::User, "mods:\n  ways-theme:\n    prompt_box: neon\n");
        assert_eq!(resolved("mods.ways-theme.prompt_box", &[bad]), s("gradient"), "a bad value falls back to the default");
    }

    /// One unknown key in a mod's entry has the entry ignored, and the
    /// finding that did it is named; a clean entry, or another mod's bad
    /// one, names none.
    /// A file's layer with its text, as [`mod_entry_ignored_in`] reads it.
    fn file(name: &str, scope: LayerScope, text: &str) -> (Layer, String) {
        (layer(name, scope, text), text.to_string())
    }

    #[test]
    fn a_finding_in_a_mods_entry_is_named_for_that_mod() {
        let user = file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: true\n    bogus_key: 1\n");
        assert!(!mod_install_in("ways-theme", std::slice::from_ref(&user.0)), "the entry is ignored, so install reads false");
        let f = mod_entry_ignored_in("ways-theme", std::slice::from_ref(&user)).expect("the entry's finding");
        assert_eq!((f.key.as_deref(), f.line), (Some("mods.ways-theme.bogus_key"), Some(4)));
        assert!(mod_entry_ignored_in("attend", std::slice::from_ref(&user)).is_none());
        let clean = file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: true\n");
        assert!(mod_entry_ignored_in("ways-theme", &[clean]).is_none());
        let broken = file("user", LayerScope::User, "mods: [\n");
        assert!(mod_entry_ignored_in("attend", &[broken]).is_some_and(|f| f.is_parse_failure()));
    }

    /// Only the finding that decided the false holds the mod: one in the
    /// lower file under a clean `install: false` above it, or beside an
    /// `install: false` written in the same entry, does not.
    #[test]
    fn only_the_deciding_file_s_finding_holds_the_mod() {
        let bad = || file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: true\n    bogus_key: 1\n");
        let target_off = file("target", LayerScope::Target, "mods:\n  ways-theme:\n    install: false\n");
        assert!(mod_entry_ignored_in("ways-theme", &[bad(), target_off]).is_none(), "the target's clean false decides");
        let target_silent = file("target", LayerScope::Target, "mods:\n  attend:\n    install: true\n");
        assert!(mod_entry_ignored_in("ways-theme", &[bad(), target_silent]).is_some(), "the user file decides, with its finding");
        let written_off = file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: false\n    bogus_key: 1\n");
        assert!(mod_entry_ignored_in("ways-theme", &[written_off]).is_none(), "an uninstall the operator wrote is not held");
        let bad_value = file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: maybe\n");
        assert!(mod_entry_ignored_in("ways-theme", &[bad_value]).is_some());
    }

    /// A user file whose whole `mods` section fell back holds every mod no
    /// file sets; the same in a target's file leaves the user file to decide.
    #[test]
    fn a_whole_mods_section_falling_back_in_the_user_file_holds() {
        let list = "mods:\n  - ways-theme:\n      install: true\n";
        let user = file("user", LayerScope::User, list);
        let f = mod_entry_ignored_in("ways-theme", std::slice::from_ref(&user)).expect("the section's finding");
        assert_eq!(f.section.as_deref(), Some("mods"));
        assert!(mod_entry_ignored_in("ways-theme", &[file("user", LayerScope::User, ""), file("target", LayerScope::Target, list)]).is_none());
    }

    /// `copy_as` was removed by ADR-514: a file that still holds it is told
    /// so, and the rest of the entry loads, `install` with it.
    #[test]
    fn copy_as_is_retired_and_the_entry_still_loads() {
        let (l, text) = file("user", LayerScope::User, "mods:\n  ways-theme:\n    install: true\n    copy_as: markdown\n");
        assert!(mod_install_in("ways-theme", std::slice::from_ref(&l)));
        assert!(mod_entry_ignored_in("ways-theme", &[(l.clone(), text)]).is_none());
        let f: Vec<_> = l.findings.iter().map(|f| (f.key.as_deref(), f.line, f.fallback, f.message.as_str())).collect();
        assert_eq!(f, [(Some("mods.ways-theme.copy_as"), Some(4), false, COPY_AS_RETIRED)]);
    }

    /// ADR-512 item 2: `attend_mod` is retired, so a file holding it
    /// reports it and configures nothing from it.
    #[test]
    fn attend_mod_is_retired_and_read_by_nothing() {
        let l = layer("user", LayerScope::User, "attend_mod:\n  listening: active\n  install: false\n");
        assert_eq!(resolved("mods.attend.listening", std::slice::from_ref(&l)), Some(Value::String("dormant".into())));
        assert!(mod_install_in("attend", std::slice::from_ref(&l)));
        assert!(l.findings.iter().any(|f| f.message == ATTEND_MOD_RETIRED), "{:?}", l.findings);
    }
}
