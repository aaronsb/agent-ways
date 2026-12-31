// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The agent daemon's settings schema (ADR-503 §1): `agent.yaml`, the user
//! layer over the shipped engine profiles, and the provider keys, which the
//! schema shows as present or absent and never reads (§12).

use agent_settings::schema::{DefaultValue, FileSpec, Kind, KeySpec, LayerScope, Schema, Scope, SectionSpec};
use agent_settings::Layer;
use serde_yaml::Value;

use crate::profile::{self, Provider};

/// The file kind of `agent.yaml`.
pub const FILE: &str = "agent";

/// The sections the relevance gate reads on the hook path (ADR-503 §5).
pub const GATE_SECTIONS: &[&str] = &["gate", "gate.mode", "gate.profiles", "gate.held_sample"];

/// `mode` is a section of its own, so a bad `engine` never turns a gate the
/// operator switched off back on; profiles fall back one profile at a time,
/// so a typo in one never drops another's tuning.
const SECTIONS: &[SectionSpec] = &[
    SectionSpec { name: "gate", file: FILE, top: &["engine"], per_entry: false, units: &[], entry: None, repair: None, columns: None, doc: "The engine profile the relevance gate uses." },
    SectionSpec { name: "gate.mode", file: FILE, top: &["mode"], per_entry: false, units: &[], entry: None, repair: None, columns: None, doc: "What the gate does with a verdict: enforce, shadow or off." },
    SectionSpec { name: "gate.profiles", file: FILE, top: &["profiles"], per_entry: true, units: &[&["judgements"]], entry: None, repair: None, columns: None, doc: "Changes to the shipped engine profiles, and profiles of your own. Each profile falls back alone." },
    SectionSpec { name: "gate.keys", file: "keys", top: &[], per_entry: false, units: &[], entry: None, repair: None, columns: Some(("provider", "key")), doc: "Provider API keys, shown present or absent. `ways agent key` adds, rotates, checks and removes them." },
    SectionSpec { name: "gate.held_sample", file: FILE, top: &["held_sample"], per_entry: false, units: &[], entry: None, repair: None, columns: None, doc: "The share of held candidates judged off the hot path for the record." },
];

/// The profiles a tuning key is listed for with no file setting it: every
/// shipped profile. Each takes the key, the keyless `claude-code` included.
const PROFILES: &[&str] = &["anthropic", "openrouter", "claude-code"];

/// The profiles whose provider takes a key: the keys under `gate.keys`, and
/// the tuning only the ways agent reads (its concurrency, the price of a
/// provider call). A `claude-code` profile judges inside Claude Code, on the
/// account's own usage, so it has neither.
const KEYED: &[&str] = &["anthropic", "openrouter"];

/// The profiles whose engine sends an effort: the Anthropic API and
/// Claude Code's `$.model.complete`. The agent sends none to OpenRouter.
const EFFORTED: &[&str] = &["anthropic", "claude-code"];

const BASE: KeySpec = KeySpec {
    name: "",
    section: "gate.profiles",
    file: FILE,
    path: &[],
    kind: Kind::Text,
    default: DefaultValue::None,
    instances: PROFILES,
    scope: Scope::User,
    doc: "",
    long: "",
    check: None,
    computed: None,
    fail_closed: None,
    star_instance: false,
    was: None,
};

const POSITIVE: Kind = Kind::Int { min: 1, max: i64::MAX };
const PRICE: Kind = Kind::Float { min: 0.0, max: 1000.0 };

const KEYS: &[KeySpec] = &[
    KeySpec {
        name: "gate.engine",
        section: "gate",
        path: &["engine"],
        kind: Kind::ChoiceOf { options: profile_names, multi: false },
        instances: &[],
        doc: "The profile the gate uses.",
        long: "A shipped profile or one of your own under gate.profiles. The shipped ones are anthropic (Anthropic API key), openrouter (OpenRouter API key) and claude-code (Claude Code internal), which judges inside Claude Code through the ways-judge mod and takes no key. Unset: the first shipped profile whose provider has a key (anthropic, then openrouter), never claude-code; adding a key never switches it, and `ways agent status` says which applies. `ways agent key check` checks a key engine's key against the profile's model.",
        ..BASE
    },
    KeySpec {
        name: "gate.mode",
        section: "gate.mode",
        // Fails closed: a bad mode turns the gate off, which sends nothing
        // anywhere (ADR-503 addendum).
        fail_closed: Some(closed_mode),
        path: &["mode"],
        kind: Kind::Choice(&["enforce", "shadow", "off"]),
        default: DefaultValue::Yaml("enforce"),
        instances: &[],
        doc: "What the gate does with a verdict: enforce, shadow or off.",
        long: "enforce blocks candidates judged irrelevant; shadow judges and logs every candidate while the matcher decides; off judges nothing (ADR-196 §6).",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.provider",
        path: &["profiles", "*", "provider"],
        kind: Kind::Choice(&["anthropic", "openrouter", "claude-code"]),
        default: DefaultValue::Fn(|b| shipped_field(b, "provider")),
        doc: "The provider a profile calls.",
        long: "A profile that changes provider must name its model too, since a model id belongs to its provider.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.model",
        path: &["profiles", "*", "model"],
        kind: Kind::ChoiceOf { options: model_ids, multi: false },
        default: DefaultValue::Fn(|b| shipped_field(b, "model")),
        check: Some(check_model),
        doc: "The model a profile calls.",
        long: "The anthropic and claude-code profiles judge on Claude Haiku 5.5 and openrouter on Claude Haiku 4.5; the threshold of 0.3 holds for both, and another model scores on its own scale. `ways agent models` lists what a provider serves and keeps the list this key offers; until it has run for the profile's provider the key takes any model id, and a list that has aged is still offered.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.effort",
        path: &["profiles", "*", "effort"],
        kind: Kind::Choice(&profile::Effort::ALL),
        default: DefaultValue::Fn(|b| shipped_field(b, "effort")),
        doc: "How hard the judge's model thinks before it answers: low, medium, high, xhigh or max.",
        long: "The shipped anthropic and claude-code profiles set low: Claude Haiku 5.5 thinks at its default, medium, and a reply that thinks can run past the deadline. The anthropic engine sends it only to a model that takes it, and not to Claude Haiku 4.5; the claude-code engine hands it to Claude Code, which drops it for such a model. OpenRouter is not sent it. Removing the setting restores the shipped level; for a model's own default, set that level: medium on Claude Haiku 5.5 and Claude Opus 5.5, high on the other current models.",
        instances: EFFORTED,
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.threshold",
        path: &["profiles", "*", "threshold"],
        kind: Kind::Float { min: 0.0, max: 1.0 },
        default: DefaultValue::Fn(|b| shipped_field(b, "threshold")),
        doc: "P(yes) below which enforce mode blocks a candidate.",
        long: "Per engine, because each model's confidence sits on its own scale (ADR-195).",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.timeout_ms",
        path: &["profiles", "*", "timeout_ms"],
        kind: Kind::Int { min: 1, max: crate::profile::MAX_TIMEOUT_MS as i64 },
        default: DefaultValue::Fn(|b| shipped_field(b, "timeout_ms")),
        doc: "The judge's deadline in milliseconds on the prompt and state lanes; past it the gate fails open.",
        long: "These lanes send one request per scan. A request takes about 0.5 s plus 0.11 s per candidate, and the shipped 14 max_candidates leave about 0.7 s of the 2,800 ms for a slow call. The tool lanes use tool_timeout_ms.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.turns",
        path: &["profiles", "*", "turns"],
        kind: POSITIVE,
        default: DefaultValue::Fn(|b| shipped_field(b, "turns")),
        doc: "Conversation turns sent as context, counted back from the last.",
        long: "The hook offers at most two turns: Claude's last reply, then the prompt. A value above 2 sends those two.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.max_turn_chars",
        path: &["profiles", "*", "max_turn_chars"],
        kind: POSITIVE,
        default: DefaultValue::Fn(|b| shipped_field(b, "max_turn_chars")),
        doc: "Each turn is cut to its last this-many characters.",
        long: "",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.concurrency",
        path: &["profiles", "*", "concurrency"],
        kind: POSITIVE,
        default: DefaultValue::Fn(|b| shipped_field(b, "concurrency")),
        doc: "Provider calls the agent runs at once, across all sessions.",
        long: "",
        instances: KEYED,
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.max_candidates",
        path: &["profiles", "*", "max_candidates"],
        kind: POSITIVE,
        default: DefaultValue::Fn(|b| shipped_field(b, "max_candidates")),
        doc: "The most candidates the prompt and state lanes' one request carries.",
        long: "Taken in the matcher's order. A candidate past it gets no verdict and passes as the matcher decided. Each candidate adds about 0.11 s to a request; the shipped 14 cover about 97% of prompt scans. Raise it together with timeout_ms. The tool lanes use tool_candidates.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.tool_timeout_ms",
        path: &["profiles", "*", "tool_timeout_ms"],
        kind: Kind::Int { min: 1, max: crate::profile::MAX_TIMEOUT_MS as i64 },
        default: DefaultValue::Fn(|b| shipped_field(b, "tool_timeout_ms")),
        doc: "The judge's deadline in milliseconds on a tool lane, which sends one request per call.",
        long: "The command, file, tool, task and post-tool lanes. The hook cuts it to what its own bound holds, 3,000 ms. A request takes about 0.5 s plus 0.11 s per candidate.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.tool_candidates",
        path: &["profiles", "*", "tool_candidates"],
        kind: POSITIVE,
        default: DefaultValue::Fn(|b| shipped_field(b, "tool_candidates")),
        doc: "The most candidates a tool lane's one request carries.",
        long: "Taken in the matcher's order. A candidate past it gets no verdict: a semantic one is not shown, and a commands:, files:, pattern: or check candidate is shown as the matcher decided. Each candidate adds about 0.11 s to a request, and the shipped 16 leave about 0.7 s of the 3,000 ms tool_timeout_ms for a slow call. Raise it together with tool_timeout_ms.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.price_in_per_mtok",
        path: &["profiles", "*", "price_in_per_mtok"],
        kind: PRICE,
        doc: "USD per million input tokens, for pricing judge calls.",
        long: "For a provider that does not report a call's cost, as Anthropic does not. Unset: the list price of Claude Haiku 5.5 or 4.5 for that model and its dated ids, else the call's cost is unknown. Applies only with price_out_per_mtok set too. `ways agent cost` reports the spend.",
        instances: KEYED,
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.price_out_per_mtok",
        path: &["profiles", "*", "price_out_per_mtok"],
        kind: PRICE,
        doc: "USD per million output tokens, for pricing judge calls.",
        long: "Set with price_in_per_mtok; see it for the default.",
        instances: KEYED,
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.judgements.continuance.model",
        path: &["profiles", "*", "judgements", "continuance", "model"],
        kind: Kind::ChoiceOf { options: model_ids, multi: false },
        default: DefaultValue::Fn(|b| shipped_field(b, "judgements.continuance.model")),
        check: Some(check_model),
        doc: "The model that judges at a work boundary whether a session stops, compacts or continues.",
        long: "The continuance judgement is set apart from disclosure: changing it never changes the profile's model, and changing the profile's model never changes it. gate.mode does not govern it. The shipped profiles name Claude Haiku 5.5. The key offers the list of the profile's provider, as the model key does. A profile that changes provider takes that provider's shipped continuance model unless it sets its own. A bad value under judgements falls back alone, and the profile's other settings load as written.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.judgements.continuance.timeout_ms",
        path: &["profiles", "*", "judgements", "continuance", "timeout_ms"],
        kind: Kind::Int { min: 1, max: crate::profile::MAX_JUDGEMENT_TIMEOUT_MS as i64 },
        default: DefaultValue::Fn(|b| shipped_field(b, "judgements.continuance.timeout_ms")),
        doc: "The continuance judgement's deadline in milliseconds.",
        long: "No hook waits on this call, so the deadline leaves room for a model that thinks before it answers.",
        ..BASE
    },
    KeySpec {
        name: "gate.profiles.*.judgements.continuance.max_tokens",
        path: &["profiles", "*", "judgements", "continuance", "max_tokens"],
        kind: Kind::Int { min: 1, max: crate::profile::MAX_JUDGEMENT_TOKENS as i64 },
        default: DefaultValue::Fn(|b| shipped_field(b, "judgements.continuance.max_tokens")),
        doc: "The most tokens the continuance judgement's reply may hold, thinking included.",
        long: "",
        ..BASE
    },
    KeySpec {
        name: "gate.keys.*",
        section: "gate.keys",
        file: "keys",
        path: &["*"],
        kind: Kind::Secret,
        computed: Some(key_presence),
        doc: "Whether a provider key is present.",
        long: "Never shown and never passed as an argument (ADR-503 §12). Add or rotate one with `ways agent key add --provider <p>`, which reads it from stdin or a prompt that shows a dot per character.",
        instances: KEYED,
        ..BASE
    },
    KeySpec {
        name: "gate.held_sample",
        section: "gate.held_sample",
        path: &["held_sample"],
        kind: Kind::Float { min: 0.0, max: 1.0 },
        default: DefaultValue::Yaml("0.1"),
        instances: &[],
        doc: "The share of candidates already shown to the agent that the judge scores off the hot path.",
        long: "A held candidate is never injected and never waits on the judge. A sampled one is judged by a detached process and logged to the decision log as held_refire with its verdict and judge_ms, so the judge's accuracy on what is held back can be measured. 0 samples none; 1 judges every held candidate.",
        ..BASE
    },
];

fn closed_mode(v: &Value) -> Option<Value> {
    match v.as_str() {
        Some("enforce" | "shadow") => None,
        _ => Some(Value::String("off".into())),
    }
}

/// A shipped profile's field, named by its dotted path below the profile:
/// `model`, `judgements.continuance.model`.
fn shipped_field(bound: &[String], field: &str) -> Option<Value> {
    let p = profile::shipped().get(bound.first()?)?.clone();
    field.split('.').try_fold(serde_yaml::to_value(p).ok()?, |v, k| v.get(k).cloned())
}

/// The profiles `gate.engine` may name: the shipped ones, the keyed ones in
/// [`profile::SHIPPED_ORDER`] first, then each the user layer adds under
/// `profiles:`, in the file's order. A profile of your own whose patch does
/// not build, such as one with no model, names nothing the gate could run,
/// so it is left out. A shipped one stays: its bad patch is dropped and it
/// runs as shipped ([`profile::profiles`]).
fn profile_names(layers: &[Layer], _: &[String]) -> Result<Vec<String>, String> {
    let shipped = profile::shipped();
    let mut out: Vec<String> = profile::SHIPPED_ORDER.iter().map(|n| n.to_string()).collect();
    out.extend(shipped.keys().filter(|n| !profile::SHIPPED_ORDER.contains(&n.as_str())).cloned());
    for l in layers.iter().filter(|l| l.file == FILE) {
        let Some(Value::Mapping(m)) = l.accepted.get("profiles") else { continue };
        for (k, v) in m {
            let Some(name) = k.as_str() else { continue };
            let builds = serde_yaml::from_value::<profile::ProfilePatch>(v.clone())
                .ok()
                .is_some_and(|p| profile::patched(name, &p, &shipped).is_ok());
            if builds && !out.iter().any(|o| o == name) {
                out.push(name.to_string());
            }
        }
    }
    Ok(out)
}

/// What each profile `gate.engine` may name is called, as (profile, name):
/// the shipped profiles' display names. A profile of your own has none.
pub fn engine_labels(layers: &[Layer]) -> Vec<(String, String)> {
    let shipped = profile::shipped();
    profile_names(layers, &[])
        .unwrap_or_default()
        .into_iter()
        .filter_map(|n| Some((n.clone(), shipped.get(&n)?.display_name.clone()?)))
        .collect()
}

/// The models a profile may name: the cached list of the profile's
/// provider, which `ways agent models` writes. No network I/O: a settings
/// load must not wait on a provider. A profile whose provider is not known
/// yet names no list, and the key takes text.
fn model_ids(layers: &[Layer], bound: &[String]) -> Result<Vec<String>, String> {
    model_ids_in(&crate::models::cache_dir(), layers, bound)
}

fn model_ids_in(dir: &std::path::Path, layers: &[Layer], bound: &[String]) -> Result<Vec<String>, String> {
    if bound.is_empty() {
        return Err("the list depends on the profile's provider".into());
    }
    let provider = profile_provider(layers, bound).ok_or("no provider known for this profile")?;
    if provider.keyless() {
        // No provider list to fetch: Claude Code resolves the model id as it
        // resolves a `--model` value.
        return Err("Claude Code resolves the model itself; any model id it accepts".into());
    }
    crate::models::options_in(dir, provider)
}

/// The provider a profile calls: the user layer's, else the shipped profile's.
fn profile_provider(layers: &[Layer], bound: &[String]) -> Option<Provider> {
    let name = bound.first()?;
    let stored = layers
        .iter()
        .filter(|l| l.file == FILE)
        .filter_map(|l| l.accepted.get("profiles")?.get(name.as_str())?.get("provider")?.as_str().map(str::to_string))
        .next_back();
    let provider = stored.or_else(|| shipped_field(bound, "provider")?.as_str().map(str::to_string))?;
    Provider::parse(&provider).ok()
}

fn check_model(v: &Value) -> Result<(), String> {
    match v.as_str() {
        Some(m) if profile::valid_model_id(m) => Ok(()),
        _ => Err("not a model id (letters, digits and . _ : / - only)".into()),
    }
}

fn key_presence(bound: &[String]) -> Value {
    let present = bound
        .first()
        .and_then(|p| Provider::parse(p).ok())
        // The key file, which hooks read; a key only in the variable is absent to them.
        .is_some_and(|p| crate::keys::locate_file(p).is_some());
    Value::String(if present { "present" } else { "absent" }.into())
}

pub static SCHEMA: Schema = Schema {
    component: "ways-agent",
    files: &[FileSpec { id: FILE, retired: &[], explain: None, aliases: &[], former: &[] }, FileSpec { id: "keys", retired: &[], explain: None, aliases: &[], former: &[] }],
    sections: SECTIONS,
    keys: KEYS,
};

/// The layers the agent's keys resolve through: the user layer.
pub fn layers() -> Vec<Layer> {
    vec![Layer::read(&SCHEMA, "user", FILE, LayerScope::User, &profile::user_layer_path())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_settings::Choices;

    fn user(text: &str) -> Vec<Layer> {
        vec![Layer::from_text(&SCHEMA, "user", FILE, LayerScope::User, None, text)]
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ways-settings-models-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_profile_s_models_are_its_providers_cached_list() {
        use crate::models::{write_in, ModelInfo};
        let m = |id: &str| ModelInfo { id: id.into(), name: id.into(), input_per_mtok: None, output_per_mtok: None };
        let dir = scratch("opts");
        let b = |n: &str| vec![n.to_string()];
        let layers = user("profiles:\n  mine:\n    provider: openrouter\n    model: x/y\n");
        // Absent: the reason names the provider's fetch command.
        assert_eq!(
            model_ids_in(&dir, &layers, &b("anthropic")).unwrap_err(),
            "model list not fetched; run `ways agent models --provider anthropic`"
        );
        write_in(&dir, Provider::Anthropic, &[m("claude-sonnet-5-5"), m("claude-haiku-4-5")], 1).unwrap();
        write_in(&dir, Provider::Openrouter, &[m("x/y")], 1).unwrap();
        // The shipped profile's provider, and a user profile's own.
        assert_eq!(model_ids_in(&dir, &layers, &b("anthropic")).unwrap(), ["claude-haiku-4-5", "claude-sonnet-5-5"]);
        assert_eq!(model_ids_in(&dir, &layers, &b("mine")).unwrap(), ["x/y"]);
        // A patch that moves a shipped profile to another provider follows it.
        let moved = user("profiles:\n  anthropic:\n    provider: openrouter\n    model: x/y\n");
        assert_eq!(model_ids_in(&dir, &moved, &b("anthropic")).unwrap(), ["x/y"]);
        // No profile named, or one with no provider: text.
        assert!(model_ids_in(&dir, &layers, &[]).is_err());
        assert!(model_ids_in(&dir, &layers, &b("nosuch")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_engine_choices_carry_the_shipped_display_names() {
        let layers = user("profiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n");
        let labels = engine_labels(&layers);
        assert_eq!(
            labels,
            vec![
                ("anthropic".to_string(), "Anthropic API key".to_string()),
                ("openrouter".to_string(), "OpenRouter API key".to_string()),
                ("claude-code".to_string(), "Claude Code internal".to_string()),
            ],
            "a profile of your own has no display name"
        );
    }

    #[test]
    fn the_claude_code_profile_lists_its_tuning_and_no_key_or_price() {
        let listed = |name: &str| KEYS.iter().find(|k| k.name == name).unwrap().instances.contains(&"claude-code");
        for k in ["provider", "model", "effort", "threshold", "timeout_ms", "turns", "max_turn_chars", "max_candidates", "tool_timeout_ms", "tool_candidates"] {
            assert!(listed(&format!("gate.profiles.*.{k}")), "{k}");
        }
        for k in ["gate.profiles.*.concurrency", "gate.profiles.*.price_in_per_mtok", "gate.profiles.*.price_out_per_mtok", "gate.keys.*"] {
            assert!(!listed(k), "{k}: the ways agent's, or a key's, and claude-code has neither");
        }
        // Its model takes any id: there is no list to fetch, and no
        // `ways agent models --provider claude-code` to point at.
        let why = model_ids_in(&scratch("cc"), &user(""), &["claude-code".to_string()]).unwrap_err();
        assert!(!why.contains("--provider claude-code"), "{why}");
    }

    #[test]
    fn every_shipped_profile_lists_its_continuance_model() {
        let k = KEYS.iter().find(|k| k.name == "gate.profiles.*.judgements.continuance.model").unwrap();
        assert_eq!(k.instances, ["anthropic", "openrouter", "claude-code"]);
        let DefaultValue::Fn(default) = k.default else { panic!("the default is the shipped profile's") };
        let shipped = |n: &str| default(&[n.to_string()]).and_then(|v| v.as_str().map(str::to_string));
        assert_eq!(shipped("anthropic").as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(shipped("openrouter").as_deref(), Some("anthropic/claude-haiku-5.5"));
        assert_eq!(shipped("claude-code").as_deref(), Some("claude-haiku-5-5"));
        // The disclosure model's default is its own.
        let m = KEYS.iter().find(|k| k.name == "gate.profiles.*.model").unwrap();
        let DefaultValue::Fn(model) = m.default else { panic!() };
        assert_eq!(model(&["claude-code".to_string()]).and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("claude-haiku-5-5"));
        // Its name binds the continuance key, not the disclosure model of a
        // profile named `claude-code.judgements.continuance`.
        let r = agent_settings::Registry::new(vec![&SCHEMA]);
        for field in ["model", "timeout_ms"] {
            let b = r.lookup(&format!("gate.profiles.claude-code.judgements.continuance.{field}")).unwrap();
            assert_eq!(b.path(), ["profiles", "claude-code", "judgements", "continuance", field]);
        }
        // A file that sets it loads clean.
        let layers = user("profiles:\n  claude-code:\n    judgements:\n      continuance:\n        model: claude-haiku-4-5\n        timeout_ms: 20000\n        max_tokens: 2048\n");
        assert!(layers[0].findings.is_empty(), "{:?}", layers[0].findings);
    }

    #[test]
    fn the_model_key_checks_the_shape_when_no_list_is_read() {
        let k = KEYS.iter().find(|k| k.name == "gate.profiles.*.model").unwrap();
        let b = vec!["anthropic".to_string()];
        assert!(k.check_value_in(&Value::from("claude-x-1"), None, &b).is_ok());
        assert!(k.check_value_in(&Value::from("bad id!"), None, &b).is_err());
        assert!(k.check_value_in(&Value::from(3), None, &[]).is_err());
    }

    #[test]
    fn the_engine_is_a_profile_the_shipped_file_or_the_user_layer_names() {
        let engine = KEYS.iter().find(|k| k.name == "gate.engine").unwrap();
        assert_eq!(
            engine.kind.choices(Some(&user("")), &[]),
            Choices::Of { items: vec!["anthropic".into(), "openrouter".into(), "claude-code".into()], multi: false }
        );
        let layers = user("profiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n  anthropic:\n    threshold: 0.4\n");
        assert_eq!(engine.kind.describe(&layers, &[]), "one of anthropic, openrouter, claude-code, mine");
        assert!(engine.parse_cli("mine", &layers, &[]).is_ok());
        assert!(engine.parse_cli("openrouter", &layers, &[]).is_ok());
        assert!(engine.parse_cli("claude-code", &layers, &[]).is_ok());
        let e = engine.parse_cli("open-router", &layers, &[]).unwrap_err();
        assert_eq!(e, "expected one of anthropic, openrouter, claude-code, mine, found 'open-router'");
        // A profile of your own the gate could not build is no choice. A
        // shipped one switched to another provider without a model stays:
        // the bad patch is dropped and it runs as shipped.
        let layers = user("profiles:\n  half:\n    provider: openrouter\n  anthropic:\n    provider: openrouter\n  ok:\n    provider: openrouter\n    model: x/y\n");
        assert_eq!(engine.kind.describe(&layers, &[]), "one of anthropic, openrouter, claude-code, ok");
        // A profile of your own may judge through Claude Code.
        let layers = user("profiles:\n  cc:\n    provider: claude-code\n    model: sonnet\n");
        assert!(layers[0].findings.is_empty(), "{:?}", layers[0].findings);
        assert!(engine.parse_cli("cc", &layers, &[]).is_ok());
        // The hook path loads one file on its own and keeps the value.
        assert!(user("engine: nope\n")[0].findings.is_empty());
    }
}
