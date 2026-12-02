// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! Engine profiles and the user layer over them (ADR-196 §5, ADR-502 §5).
//!
//! The shipped profiles live in `profiles.yaml`, compiled in. The user layer at
//! `$XDG_CONFIG_HOME/agent-ways/agent.yaml` names the engine, sets the mode, and
//! patches any profile field; it is the user's file and survives updates.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

const SHIPPED: &str = include_str!("../profiles.yaml");

/// Shipped profiles in the order the agent picks one when the user names none:
/// the first whose provider has a key. `claude-code` holds no key, so it is
/// chosen only by name (ADR-708 §1).
pub const SHIPPED_ORDER: &[&str] = &["anthropic", "openrouter"];

/// A model provider. Each is an adapter behind one judge contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Anthropic,
    Openrouter,
    /// Claude Code's own client, reached through a ways mod module on the
    /// session's signed-in account (ADR-708). It takes no key, and the ways
    /// agent sends it nothing.
    #[serde(rename = "claude-code")]
    ClaudeCode,
}

impl Provider {
    /// The providers that take a key, which the key store and `ways agent
    /// key` cover. `ClaudeCode` is keyless and not among them.
    pub const ALL: [Provider; 2] = [Provider::Anthropic, Provider::Openrouter];

    pub fn as_str(self) -> &'static str {
        match self {
            Provider::Anthropic => "anthropic",
            Provider::Openrouter => "openrouter",
            Provider::ClaudeCode => "claude-code",
        }
    }

    /// The environment variable that overrides this provider's key file.
    /// `None` for a provider that takes no key.
    pub fn key_env(self) -> Option<&'static str> {
        match self {
            Provider::Anthropic => Some("ANTHROPIC_API_KEY"),
            Provider::Openrouter => Some("OPENROUTER_API_KEY"),
            Provider::ClaudeCode => None,
        }
    }

    /// True for a provider that takes no key: it has no key file, no key
    /// variable, and nothing for `ways agent key` to check.
    pub fn keyless(self) -> bool {
        self.key_env().is_none()
    }

    /// The model the shipped profile is tuned for, and the one the picker
    /// recommends: Haiku 5.5 on Anthropic and Claude Code. OpenRouter keeps
    /// Haiku 4.5 until its id and structured-output support for Haiku 5.5
    /// are checked.
    ///
    /// References:
    /// - ADR-713 §1: the model.
    pub fn recommended_model(self) -> &'static str {
        match self {
            Provider::Anthropic => "claude-haiku-5-5",
            Provider::Openrouter => "anthropic/claude-haiku-4.5",
            Provider::ClaudeCode => "claude-haiku-5-5",
        }
    }

    /// True for the recommended model's id, alias or dated snapshot
    /// (`claude-haiku-5-5` and `claude-haiku-5-5-20260101`).
    pub fn is_recommended(self, model: &str) -> bool {
        let rec = self.recommended_model();
        model == rec
            || model
                .strip_prefix(rec)
                .and_then(|rest| rest.strip_prefix('-'))
                .is_some_and(|date| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()))
    }

    pub fn parse(s: &str) -> Result<Provider> {
        match s.to_ascii_lowercase().as_str() {
            "anthropic" => Ok(Provider::Anthropic),
            "openrouter" => Ok(Provider::Openrouter),
            "claude-code" => Ok(Provider::ClaudeCode),
            other => bail!("unknown provider '{other}' (expected anthropic, openrouter or claude-code)"),
        }
    }
}

impl std::fmt::Display for Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a request to `model` may carry `temperature: 0`.
///
/// True only for ids known to accept it: Claude 3.x, 4.0 and 4.1 through 4.6
/// (including dated snapshots and the OpenRouter `anthropic/` forms). Opus 4.7
/// and later, and every Claude 5.x model, return HTTP 400 to any non-default
/// sampling parameter, so those, and any Claude id this function does not
/// recognise, get none. A non-Anthropic model reached through OpenRouter keeps
/// `temperature: 0`: those providers accept it, and the judge wants
/// deterministic verdicts from them.
pub fn accepts_sampling(model: &str) -> bool {
    let id = model.split(':').next().unwrap_or(model);
    let claude = match id.split_once('/') {
        Some(("anthropic", rest)) => rest,
        Some(_) => return true,
        None => id,
    };
    let Some(rest) = claude.strip_prefix("claude-") else { return false };
    // Version numbers are the short all-digit segments; the dotted OpenRouter
    // form (`4.5`) splits on '.' as well. An 8-digit date is not a minor.
    let mut nums = rest
        .split(['-', '.'])
        .filter(|seg| !seg.is_empty() && seg.len() <= 2 && seg.bytes().all(|b| b.is_ascii_digit()));
    match (nums.next(), nums.next()) {
        (Some("3"), _) => true,
        (Some("4"), None) => true,
        (Some("4"), Some(minor)) => minor.parse::<u8>().is_ok_and(|m| m <= 6),
        _ => false,
    }
}

/// A Claude model id's family and version: `claude-haiku-4-5`,
/// `claude-haiku-4-5-20251001` and `anthropic/claude-haiku-4.5:batch` are
/// `("haiku", 4, 5)`; `claude-sonnet-5` is `("sonnet", 5, 0)`. The older
/// form, version before family (`claude-3-5-haiku-latest`), gives its
/// version and an empty family. `None` for an id that is not Claude's.
fn claude_version(model: &str) -> Option<(&str, u8, u8)> {
    let id = model.split(':').next().unwrap_or(model);
    let id = match id.split_once('/') {
        Some(("anthropic", rest)) => rest,
        Some(_) => return None,
        None => id,
    };
    let rest = id.strip_prefix("claude-")?;
    let family = rest.split('-').next().filter(|f| f.bytes().all(|b| b.is_ascii_alphabetic())).unwrap_or("");
    // Version numbers are the short all-digit segments; the dotted
    // OpenRouter form (`4.5`) splits on '.' as well. An 8-digit date is not
    // a minor.
    let mut nums = rest
        .split(['-', '.'])
        .filter(|seg| !seg.is_empty() && seg.len() <= 2 && seg.bytes().all(|b| b.is_ascii_digit()))
        .map(|seg| seg.parse::<u8>().ok());
    let major = nums.next()??;
    let minor = nums.next().flatten().unwrap_or(0);
    Some((family, major, minor))
}

/// Whether a request to `model` may carry `output_config.effort`.
///
/// True for every Claude 5 model, Opus 4.5 and later, and Sonnet 4.6 and
/// later. Haiku 4.5, Sonnet 4.5 and older models return HTTP 400 to it, so
/// they, and any id this function does not recognise, get none: the
/// request then runs at the model's own default. A profile's effort is
/// sent as set; a level a model does not offer (`xhigh` on Opus 4.6) is
/// the provider's error, which the gate logs and fails open on.
pub fn accepts_effort(model: &str) -> bool {
    match claude_version(model) {
        Some((_, major, _)) if major >= 5 => true,
        Some(("opus", 4, minor)) => minor >= 5,
        Some(("sonnet", 4, minor)) => minor >= 6,
        _ => false,
    }
}

/// Whether `model` takes `output_config.format`, the structured output the
/// key engine asks for its verdicts with.
///
/// True for every Claude 5 model, and of Claude 4 for Haiku 4.5 and Opus
/// 4.1, 4.5 and 4.8, the models the API documents it for. Any other id
/// gets the forced tool call instead. Every model that rejects a forced
/// tool call is a Claude 5 model, so none of them falls back to one.
///
/// References:
/// - ADR-713 §3: a model without the format keeps the forced tool call.
pub fn accepts_output_format(model: &str) -> bool {
    match claude_version(model) {
        Some((_, major, _)) if major >= 5 => true,
        Some(("haiku", 4, 5)) => true,
        Some(("opus", 4, minor)) => [1, 5, 8].contains(&minor),
        _ => false,
    }
}

/// Whether `model` accepts the forced `tool_choice` the judge sends.
///
/// Opus 5.5, Sonnet 5.5, Fable 5.1 and 5.2 and Mythos 5.1 and 5.2 return
/// HTTP 400 to a forced tool call; every other model accepts it. Matches
/// both the dashed and the dotted id forms, with or without a date or
/// `:variant` suffix.
pub fn accepts_forced_tool(model: &str) -> bool {
    let id = model.split(':').next().unwrap_or(model).replace('.', "-");
    let rejecting = ["opus-5-5", "sonnet-5-5", "fable-5-1", "mythos-5-1", "fable-5-2", "mythos-5-2"];
    !rejecting.iter().any(|needle| {
        id.match_indices(needle).any(|(i, _)| {
            let before = id[..i].chars().next_back();
            let after = id[i + needle.len()..].chars().next();
            before.is_none_or(|c| c == '-' || c == '/') && after.is_none_or(|c| c == '-')
        })
    })
}

/// What the gate does with a verdict (ADR-196 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Block candidates judged below the threshold. The default: a working key
    /// is the operator's approval to gate.
    #[default]
    Enforce,
    /// Judge and log every candidate; the matcher still decides.
    Shadow,
    /// Do not judge.
    Off,
}

impl Mode {
    pub fn parse(s: &str) -> Result<Mode> {
        match s.to_ascii_lowercase().as_str() {
            "enforce" => Ok(Mode::Enforce),
            "shadow" => Ok(Mode::Shadow),
            "off" => Ok(Mode::Off),
            other => bail!("unknown mode '{other}' (expected enforce, shadow or off)"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Enforce => "enforce",
            Mode::Shadow => "shadow",
            Mode::Off => "off",
        }
    }
}

/// How hard a model thinks before it answers: the request's
/// `output_config.effort`.
///
/// References:
/// - ADR-713 §2: the profile's effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const ALL: [&'static str; 5] = ["low", "medium", "high", "xhigh", "max"];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }
}

impl std::fmt::Display for Effort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The longest judge deadline a profile may set. The prompt lane's hooks
/// (check-prompt.sh, check-queued.sh) run under a 30 s bound in settings.json,
/// and a judged hook waits up to the deadline plus the agent's start and the
/// hook's read grace, about 3 s. A deadline past what the bound holds would
/// have Claude Code kill the hook, dropping its output and the fail-open
/// record with it.
pub const MAX_TIMEOUT_MS: u64 = 25_000;

/// One engine: a provider, a model, and the settings tuned for that model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The name settings and setup show, such as "Claude Code internal".
    /// Every shipped profile has one; a profile of your own has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub provider: Provider,
    pub model: String,
    /// The judge's effort. The key engine sends it only to a model that
    /// takes the parameter ([`accepts_effort`]); the claude-code engine
    /// hands it to `$.model.complete`, which drops it for a model that
    /// does not. Unset: the model's own default. OpenRouter is not sent it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    /// P(yes) below this blocks a candidate in enforce mode.
    pub threshold: f64,
    /// The judge's deadline on the prompt and state lanes, which send one
    /// request per scan. Past it the gate fails open.
    pub timeout_ms: u64,
    /// Conversation turns sent as context, counted back from the last.
    pub turns: usize,
    /// Each turn is cut to its last this-many characters.
    pub max_turn_chars: usize,
    /// Provider calls the agent runs at once, across all sessions.
    pub concurrency: usize,
    /// The most candidates the prompt and state lanes' one request carries,
    /// in the matcher's order. A candidate past it gets no verdict and is
    /// shown as the matcher decided. Judge latency grows with each candidate.
    pub max_candidates: usize,
    /// The judge's deadline on a tool lane (command, file, tool, task,
    /// post-tool), which sends one request per call. The hook cuts it to
    /// what its own bound holds.
    #[serde(default = "default_tool_timeout_ms")]
    pub tool_timeout_ms: u64,
    /// The most candidates a tool lane's one request carries, in the
    /// matcher's order. A candidate past it gets no verdict: a semantic one
    /// is not shown, any other is shown as the matcher decided.
    #[serde(default = "default_tool_candidates")]
    pub tool_candidates: usize,
    /// USD per million input tokens, for pricing a call whose provider does
    /// not report its cost. Unset: the model's list price where agent-ways
    /// ships one ([`crate::cost::list_price`]), else the cost is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_in_per_mtok: Option<f64>,
    /// USD per million output tokens. Prices apply as a pair: one set alone is
    /// ignored, never an error, since a price must not turn the gate off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_out_per_mtok: Option<f64>,
    /// The judgements the profile makes beside disclosure, each with its own
    /// model. The fields above set disclosure, the relevance judge.
    pub judgements: Judgements,
}

/// The judgements a profile makes beside disclosure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Judgements {
    /// The call at a work boundary that chooses whether a session stops,
    /// compacts or continues.
    pub continuance: Judgement,
}

/// One judgement's model and limits, set apart from the profile's disclosure
/// settings. Its model id is in the profile provider's form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Judgement {
    pub model: String,
    /// The call's deadline in milliseconds.
    pub timeout_ms: u64,
    /// The most tokens the reply may hold, thinking included.
    pub max_tokens: u64,
}

/// The longest deadline a judgement beside disclosure may set. No hook waits
/// on such a call, so it is bounded by the session's patience, not a hook's.
pub const MAX_JUDGEMENT_TIMEOUT_MS: u64 = 120_000;

/// The largest output budget a judgement beside disclosure may set.
pub const MAX_JUDGEMENT_TOKENS: u64 = 64_000;

impl Judgement {
    fn validate(&self, profile: &str, purpose: &str) -> Result<()> {
        let at = format!("profile '{profile}': judgements.{purpose}");
        if self.timeout_ms == 0 || self.timeout_ms > MAX_JUDGEMENT_TIMEOUT_MS {
            bail!("{at}.timeout_ms {} is outside 1..{MAX_JUDGEMENT_TIMEOUT_MS}", self.timeout_ms);
        }
        if self.max_tokens == 0 || self.max_tokens > MAX_JUDGEMENT_TOKENS {
            bail!("{at}.max_tokens {} is outside 1..{MAX_JUDGEMENT_TOKENS}", self.max_tokens);
        }
        if !valid_model_id(&self.model) {
            bail!("{at}.model '{}' is not a model id (letters, digits and . _ : / - only)", self.model);
        }
        Ok(())
    }
}

/// The shipped tool-lane deadline. A request takes about 515 ms plus 112 ms
/// per candidate under the claude-code engine, as a week of records measured
/// it (#1372).
pub const DEFAULT_TOOL_TIMEOUT_MS: u64 = 3000;

/// The shipped cap on a tool lane's one request. 16 candidates take about
/// 2.3 s on average, which leaves about 0.7 s of [`DEFAULT_TOOL_TIMEOUT_MS`]
/// for a slow call. 22 would take about 3.0 s, so a scan near that cap would
/// time out about half the time and leave every semantic candidate out.
pub const DEFAULT_TOOL_MAX_CANDIDATES: usize = 16;

fn default_tool_timeout_ms() -> u64 {
    DEFAULT_TOOL_TIMEOUT_MS
}

fn default_tool_candidates() -> usize {
    DEFAULT_TOOL_MAX_CANDIDATES
}

impl Profile {
    fn validate(&self, name: &str) -> Result<()> {
        if !(0.0..=1.0).contains(&self.threshold) {
            bail!("profile '{name}': threshold {} is outside 0..1", self.threshold);
        }
        for (key, ms) in [("timeout_ms", self.timeout_ms), ("tool_timeout_ms", self.tool_timeout_ms)] {
            if ms == 0 || ms > MAX_TIMEOUT_MS {
                bail!("profile '{name}': {key} {ms} is outside 1..{MAX_TIMEOUT_MS}");
            }
        }
        if [self.turns, self.max_turn_chars, self.concurrency, self.max_candidates, self.tool_candidates].contains(&0) {
            bail!("profile '{name}': turns, max_turn_chars, concurrency, max_candidates and tool_candidates must be at least 1");
        }
        if [self.price_in_per_mtok, self.price_out_per_mtok].into_iter().flatten().any(|p| !p.is_finite() || p < 0.0) {
            bail!("profile '{name}': prices must be zero or more");
        }
        if !valid_model_id(&self.model) {
            bail!("profile '{name}': model '{}' is not a model id (letters, digits and . _ : / - only)", self.model);
        }
        self.judgements.continuance.validate(name, "continuance")
    }
}

/// A model id as providers write them: `claude-haiku-4-5`,
/// `anthropic/claude-haiku-4.5`, `…:batch`. It goes into request paths, so
/// nothing else is allowed.
pub fn valid_model_id(model: &str) -> bool {
    model.starts_with(|c: char| c.is_ascii_alphanumeric())
        && model.split('/').all(|seg| !seg.is_empty() && seg != "." && seg != "..")
        && model.chars().all(|c| c.is_ascii_alphanumeric() || "._:/-".contains(c))
}

/// A user's change to one profile. Every field is optional; a profile name the
/// shipped set lacks must name its provider and model. Unknown fields are
/// caught by the settings schema, which falls the section back (ADR-503 §4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfilePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<Provider>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turn_chars: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_candidates: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_candidates: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_in_per_mtok: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_out_per_mtok: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judgements: Option<JudgementsPatch>,
}

/// A user's change to a profile's judgements beside disclosure.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JudgementsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuance: Option<JudgementPatch>,
}

/// A user's change to one judgement. Every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct JudgementPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
}

impl JudgementPatch {
    fn apply(&self, base: &Judgement) -> Judgement {
        Judgement {
            model: self.model.clone().unwrap_or_else(|| base.model.clone()),
            timeout_ms: self.timeout_ms.unwrap_or(base.timeout_ms),
            max_tokens: self.max_tokens.unwrap_or(base.max_tokens),
        }
    }
}

impl ProfilePatch {
    /// The profile's disclosure settings after this patch, over `base`. The
    /// judgements stay `base`'s; [`patched`] applies them on their own.
    fn apply(&self, base: &Profile) -> Profile {
        Profile {
            display_name: base.display_name.clone(),
            provider: self.provider.unwrap_or(base.provider),
            model: self.model.clone().unwrap_or_else(|| base.model.clone()),
            effort: self.effort.or(base.effort),
            threshold: self.threshold.unwrap_or(base.threshold),
            timeout_ms: self.timeout_ms.unwrap_or(base.timeout_ms),
            turns: self.turns.unwrap_or(base.turns),
            max_turn_chars: self.max_turn_chars.unwrap_or(base.max_turn_chars),
            concurrency: self.concurrency.unwrap_or(base.concurrency),
            max_candidates: self.max_candidates.unwrap_or(base.max_candidates),
            tool_timeout_ms: self.tool_timeout_ms.unwrap_or(base.tool_timeout_ms),
            tool_candidates: self.tool_candidates.unwrap_or(base.tool_candidates),
            price_in_per_mtok: self.price_in_per_mtok.or(base.price_in_per_mtok),
            price_out_per_mtok: self.price_out_per_mtok.or(base.price_out_per_mtok),
            judgements: base.judgements.clone(),
        }
    }
}

/// The user layer: `$XDG_CONFIG_HOME/agent-ways/agent.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UserLayer {
    /// The profile the agent uses. Unset: the first shipped profile with a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// The share of candidates the refire curve holds back that are judged
    /// off the hot path for the decision log (`gate.held_sample`). Unset:
    /// [`DEFAULT_HELD_SAMPLE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_sample: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, ProfilePatch>,
}

/// The share of held candidates judged for the record when
/// `gate.held_sample` is unset.
pub const DEFAULT_HELD_SAMPLE: f64 = 0.1;

impl UserLayer {
    /// `gate.held_sample`, clamped to 0..1; a value that is not a number
    /// samples nothing.
    pub fn held_sample(&self) -> f64 {
        let v = self.held_sample.unwrap_or(DEFAULT_HELD_SAMPLE);
        if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
    }
}

pub fn user_layer_path() -> PathBuf {
    ways_core::paths::config_root().join("agent.yaml")
}

impl UserLayer {
    /// Reads the layer through the settings schema. A missing or empty file is
    /// an empty layer. A section that fails the schema, or a file that does
    /// not parse, loads as canonical with a diagnostic on stderr (ADR-503 §4);
    /// only an unreadable file is an error.
    pub fn load(path: &Path) -> Result<UserLayer> {
        let (layer, findings) = Self::load_with_findings(path)?;
        for f in findings {
            eprintln!("{}", f.diagnostic("ways"));
        }
        Ok(layer)
    }

    /// [`UserLayer::load`], returning the findings instead of printing them.
    pub fn load_with_findings(path: &Path) -> Result<(UserLayer, Vec<agent_settings::Finding>)> {
        // Read lossily, as the other settings loaders do: a stray byte in a
        // comment must not make the file unreadable.
        let text = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((UserLayer::default(), Vec::new())),
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        Self::parse(&text, Some(path))
    }

    /// Parse the layer's text, section by section.
    pub fn parse(text: &str, path: Option<&Path>) -> Result<(UserLayer, Vec<agent_settings::Finding>)> {
        use agent_settings::load;
        let doc = match load::parse_text(text, path) {
            Ok(d) => d,
            Err(f) => {
                // Whole file fails closed: nothing it says applies, and the
                // gate is off (`fails_closed` turns it off for the hook too).
                let closed = load::closed_file(
                    &crate::settings::SCHEMA,
                    crate::settings::FILE,
                    agent_settings::LayerScope::User,
                    Some(crate::settings::GATE_SECTIONS),
                );
                let layer = serde_yaml::from_value(serde_yaml::Value::Mapping(closed)).unwrap_or_default();
                return Ok((layer, vec![*f]));
            }
        };
        let checked = load::check(
            &crate::settings::SCHEMA,
            crate::settings::FILE,
            agent_settings::LayerScope::User,
            &doc,
            Some(crate::settings::GATE_SECTIONS),
        );
        let findings = if checked.is_clean() { Vec::new() } else { checked.findings(None, path, text) };
        let layer = serde_yaml::from_value(serde_yaml::Value::Mapping(checked.accepted))
            .with_context(|| format!("parsing {}", path.map(|p| p.display().to_string()).unwrap_or_default()))?;
        Ok((layer, findings))
    }
}

/// The finding that turns the relevance gate off, if any: agent.yaml does
/// not parse, or its `mode` failed the schema. The gate fails closed on
/// either, since off sends nothing anywhere (ADR-503 addendum).
pub fn fails_closed(findings: &[agent_settings::Finding]) -> Option<&agent_settings::Finding> {
    findings.iter().find(|f| f.is_parse_failure() || (f.fallback && f.unit.as_deref() == Some("gate.mode")))
}

/// The settings the gate runs with, from the layer at `path`, as [`resolve`]
/// gives them. A finding that fails closed is returned as the error, so the
/// caller turns the gate off and can log why.
pub fn gate_settings(path: &Path, has_key: impl Fn(Provider) -> bool) -> Result<Option<Settings>> {
    resolve(&gate_layer(path)?, has_key)
}

/// The settings the gate runs with when the session's engine is `engine`
/// (ADR-708 §2): the layer at `path` as [`gate_settings`] reads it, with
/// `engine` in place of its own. The session resolved its engine once, so a
/// later change to `gate.engine` does not move it. `None` reads the layer's.
pub fn gate_settings_as(path: &Path, engine: Option<&str>, has_key: impl Fn(Provider) -> bool) -> Result<Option<Settings>> {
    let mut user = gate_layer(path)?;
    if let Some(e) = engine {
        user.engine = Some(e.to_string());
    }
    resolve(&user, has_key)
}

/// The layer at `path` as the gate reads it: diagnostics said on stderr, and
/// a finding that fails closed returned as the error.
pub fn gate_layer(path: &Path) -> Result<UserLayer> {
    let (user, findings) = load_gate_layer(path)?;
    for f in &findings {
        eprintln!("{}", f.diagnostic("ways"));
    }
    for (name, e) in dropped_profiles(&user) {
        match (shipped().contains_key(&name), user.engine.as_deref() == Some(name.as_str())) {
            (true, _) => eprintln!("ways: agent.yaml: {e:#}; the change is dropped and profile '{name}' runs as shipped"),
            (false, false) => eprintln!("ways: agent.yaml: {e:#}; profile '{name}' is left out"),
            // The engine's own: resolve fails with this reason.
            (false, true) => {}
        }
    }
    for (name, e) in dropped_judgements(&user) {
        eprintln!("ways: agent.yaml: {e:#}; the continuance change is dropped, and profile '{name}' judges disclosure as configured");
    }
    Ok(user)
}

/// [`gate_layer`] with nothing said: the layer and its findings, a finding
/// that fails closed returned as the error.
pub fn load_gate_layer(path: &Path) -> Result<(UserLayer, Vec<agent_settings::Finding>)> {
    let (user, findings) = UserLayer::load_with_findings(path)?;
    if let Some(f) = fails_closed(&findings) {
        bail!("{f}; the gate is off until it is fixed");
    }
    Ok((user, findings))
}

/// The shipped profiles, by name.
pub fn shipped() -> BTreeMap<String, Profile> {
    serde_yaml::from_str(SHIPPED).expect("profiles.yaml is valid; a test parses it")
}

/// Every profile after the user's patches: shipped ones patched, new ones built
/// from the shipped profile of the provider they name. A patch that does not
/// build is dropped and the others load (ADR-503 addendum: each profile is
/// its own unit), as a patch that fails the schema is: a shipped profile
/// falls back to its shipped definition, a profile of your own is left out.
/// The settings' list of profile names agrees. [`dropped_profiles`] says why.
pub fn profiles(user: &UserLayer) -> BTreeMap<String, Profile> {
    let shipped = shipped();
    let mut all = shipped.clone();
    for (name, patch) in &user.profiles {
        if let Ok(p) = patched(name, patch, &shipped) {
            all.insert(name.clone(), p);
        }
    }
    all
}

/// The patches [`profiles`] drops, each with why.
pub fn dropped_profiles(user: &UserLayer) -> Vec<(String, anyhow::Error)> {
    let shipped = shipped();
    user.profiles
        .iter()
        .filter_map(|(name, patch)| patched(name, patch, &shipped).err().map(|e| (name.clone(), e)))
        .collect()
}

/// The continuance patches [`profiles`] drops, each with why, for profiles
/// that build. Each such profile judges continuance as it would with no
/// patch to it, and its disclosure settings load as patched.
pub fn dropped_judgements(user: &UserLayer) -> Vec<(String, anyhow::Error)> {
    let shipped = shipped();
    user.profiles
        .iter()
        .filter_map(|(name, patch)| patched_parts(name, patch, &shipped).ok()?.1.map(|e| (name.clone(), e)))
        .collect()
}

/// One profile after the user's patch `patch`, as [`profiles`] builds it.
pub fn patched(name: &str, patch: &ProfilePatch, shipped: &BTreeMap<String, Profile>) -> Result<Profile> {
    patched_parts(name, patch, shipped).map(|(p, _)| p)
}

/// [`patched`], with why the patch's continuance was dropped, if it was. The
/// continuance falls back on its own: a bad one leaves the profile's
/// unpatched continuance in place and the disclosure settings as patched.
fn patched_parts(name: &str, patch: &ProfilePatch, shipped: &BTreeMap<String, Profile>) -> Result<(Profile, Option<anyhow::Error>)> {
    // A changed provider needs its own model id: the base's id belongs to
    // the base's provider.
    if patch.provider.is_some() && patch.model.is_none() {
        bail!("profile '{name}' sets provider, so it must set model too");
    }
    let mut profile = match shipped.get(name) {
        Some(base) => patch.apply(base),
        None => {
            let (Some(provider), Some(_)) = (patch.provider, patch.model.as_ref()) else {
                bail!("profile '{name}' is not shipped, so it must set provider and model");
            };
            // New profiles inherit the shipped values for their provider,
            // never another user patch, whatever the names sort to.
            let base = shipped
                .get(provider.as_str())
                .cloned()
                .context("every provider has a shipped profile")?;
            // The shipped profile's display name is not this one's.
            Profile { display_name: None, ..patch.apply(&base) }
        }
    };
    // A judgement's model id belongs to the provider as well, so a shipped
    // profile moved to another provider judges as that provider's does.
    if shipped.get(name).is_some_and(|base| base.provider != profile.provider) {
        profile.judgements = shipped
            .get(profile.provider.as_str())
            .context("every provider has a shipped profile")?
            .judgements
            .clone();
    }
    profile.validate(name)?;
    let dropped = match patch.judgements.as_ref().and_then(|j| j.continuance.as_ref()) {
        None => None,
        Some(c) => {
            let continuance = c.apply(&profile.judgements.continuance);
            match continuance.validate(name, "continuance") {
                Ok(()) => {
                    profile.judgements.continuance = continuance;
                    None
                }
                Err(e) => Some(e),
            }
        }
    };
    Ok((profile, dropped))
}

/// The settings the agent runs with.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub engine: String,
    /// Whether agent.yaml names the engine; false when it was picked by
    /// key order.
    pub engine_set: bool,
    pub profile: Profile,
    pub mode: Mode,
}

/// The first shipped profile, in [`SHIPPED_ORDER`], whose provider has a key:
/// the engine an unset `gate.engine` picks. A keyless provider never has one,
/// even when a patch moves a shipped profile onto it.
pub fn first_with_key(all: &BTreeMap<String, Profile>, has_key: impl Fn(Provider) -> bool) -> Option<&'static str> {
    SHIPPED_ORDER
        .iter()
        .copied()
        .find(|n| all.get(*n).is_some_and(|p| !p.provider.keyless() && has_key(p.provider)))
}

/// Why an engine that names no profile cannot run. It is a configuration
/// error wherever it is found: [`resolve`] fails with it and the gate fails
/// closed, and [`crate::engine::resolve_session`] gives it as a `config:`
/// reason.
pub fn names_no_profile(engine: &str) -> String {
    format!("engine '{engine}' names no profile")
}

/// Resolves the engine. `None` means no engine is named and no provider has a
/// key: the gate is off and the hook keeps today's behaviour.
pub fn resolve(user: &UserLayer, has_key: impl Fn(Provider) -> bool) -> Result<Option<Settings>> {
    let all = profiles(user);
    if let Some(name) = user.engine.as_ref().filter(|n| !all.contains_key(*n)) {
        // The engine is a profile of your own that does not build: name
        // why, and the gate is off.
        if let Some((_, e)) = dropped_profiles(user).into_iter().find(|(n, _)| n == name) {
            return Err(e.context(format!("engine '{name}' names a profile that does not build")));
        }
    }
    let engine = match &user.engine {
        Some(name) => name.clone(),
        None => match first_with_key(&all, has_key) {
            Some(name) => name.to_string(),
            None => return Ok(None),
        },
    };
    let profile = all
        .get(&engine)
        .cloned()
        .with_context(|| names_no_profile(&engine))?;
    Ok(Some(Settings { engine, engine_set: user.engine.is_some(), profile, mode: user.mode.unwrap_or_default() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_profiles_parse_validate_and_follow_the_order() {
        let all = shipped();
        for (name, p) in &all {
            p.validate(name).unwrap();
            assert_eq!(p.provider.as_str(), name);
            assert_eq!(p.model, p.provider.recommended_model());
            assert!(p.display_name.is_some(), "{name} has a display name");
        }
        assert_eq!(all.keys().map(String::as_str).collect::<Vec<_>>(), ["anthropic", "claude-code", "openrouter"]);
        // The keyed profiles, in the order an unset engine tries them.
        assert_eq!(SHIPPED_ORDER, ["anthropic", "openrouter"]);
        assert!(SHIPPED_ORDER.iter().all(|n| !all[*n].provider.keyless()));
    }

    #[test]
    fn gate_settings_as_judges_with_the_sessions_engine_over_the_layers() {
        let dir = std::env::temp_dir().join(format!("ways-gate-as-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.yaml");
        std::fs::write(&path, "engine: claude-code\nmode: shadow\n").unwrap();
        let s = gate_settings_as(&path, Some("anthropic"), |_| true).unwrap().unwrap();
        assert_eq!((s.engine.as_str(), s.profile.provider, s.mode), ("anthropic", Provider::Anthropic, Mode::Shadow));
        assert_eq!(gate_settings_as(&path, None, |_| true).unwrap().unwrap().engine, "claude-code");
        // A layer that fails closed fails closed whatever the session holds.
        std::fs::write(&path, "mode: of\n").unwrap();
        assert!(gate_settings_as(&path, Some("anthropic"), |_| true).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn claude_code_is_keyless_outside_all_and_chosen_only_by_name() {
        let p = &shipped()["claude-code"];
        assert_eq!((p.provider, p.model.as_str(), p.effort), (Provider::ClaudeCode, "claude-haiku-5-5", Some(Effort::Low)));
        assert_eq!(p.display_name.as_deref(), Some("Claude Code internal"));
        assert_eq!((p.threshold, p.timeout_ms, p.max_candidates), (0.3, 2800, 14));
        assert!(Provider::ClaudeCode.keyless());
        assert!(!Provider::ALL.contains(&Provider::ClaudeCode));
        assert!(Provider::ALL.iter().all(|p| !p.keyless()));
        assert_eq!(Provider::parse("claude-code").unwrap(), Provider::ClaudeCode);
        assert_eq!(serde_json::to_string(&Provider::ClaudeCode).unwrap(), "\"claude-code\"");
        // An unset engine never picks it, whatever `has_key` says of it.
        assert_eq!(resolve(&UserLayer::default(), |p| p == Provider::ClaudeCode).unwrap(), None);
        assert_eq!(resolve(&UserLayer::default(), |_| true).unwrap().unwrap().engine, "anthropic");
        // Named, it resolves as any profile does.
        let named: UserLayer = serde_yaml::from_str("engine: claude-code\n").unwrap();
        let s = resolve(&named, |_| false).unwrap().unwrap();
        assert_eq!((s.engine.as_str(), s.profile.provider, s.engine_set), ("claude-code", Provider::ClaudeCode, true));
    }

    #[test]
    fn a_profile_of_your_own_takes_no_shipped_display_name() {
        let user: UserLayer = serde_yaml::from_str(
            "profiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n  anthropic:\n    threshold: 0.4\n",
        )
        .unwrap();
        let all = profiles(&user);
        assert_eq!(all["mine"].display_name, None);
        assert_eq!(all["anthropic"].display_name.as_deref(), Some("Anthropic API key"));
    }

    #[test]
    fn the_recommended_model_matches_its_dated_snapshot_only() {
        assert!(Provider::Anthropic.is_recommended("claude-haiku-5-5"));
        assert!(Provider::Anthropic.is_recommended("claude-haiku-5-5-20260101"));
        assert!(!Provider::Anthropic.is_recommended("claude-haiku-4-5"));
        assert!(!Provider::Anthropic.is_recommended("claude-haiku-5-5-beta"));
        assert!(Provider::ClaudeCode.is_recommended("claude-haiku-5-5"));
        assert!(Provider::Openrouter.is_recommended("anthropic/claude-haiku-4.5"));
        assert!(!Provider::Openrouter.is_recommended("anthropic/claude-haiku-4.5:batch"));
    }

    #[test]
    fn only_legacy_models_accept_sampling() {
        for yes in [
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-3-5-haiku-latest",
            "claude-3-haiku-20240307",
            "claude-sonnet-4-20250514",
            "anthropic/claude-haiku-4.5",
            "anthropic/claude-3.5-haiku",
            "anthropic/claude-haiku-4.5:batch",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-opus-4-1-20250805",
            "anthropic/claude-sonnet-4.6",
            "openai/gpt-5",
            "google/gemini-2.5-flash",
        ] {
            assert!(accepts_sampling(yes), "{yes}");
        }
        for no in [
            "claude-haiku-5-5",
            "claude-haiku-5-5-20260101",
            "claude-sonnet-5-5",
            "claude-opus-4-7",
            "claude-opus-4-8-20260301",
            "anthropic/claude-opus-4.7",
            "anthropic/claude-opus-4.8:batch",
            "anthropic/claude-haiku-5.5",
            "anthropic/claude-haiku-5.5:batch",
            "some-new-model",
            "claude-future",
        ] {
            assert!(!accepts_sampling(no), "{no}");
        }
    }

    #[test]
    fn effort_goes_only_to_models_that_take_it() {
        for yes in [
            "claude-haiku-5-5",
            "claude-haiku-5-5-20260101",
            "claude-sonnet-5-5",
            "claude-sonnet-5",
            "claude-opus-5-5",
            "claude-fable-5-2",
            "claude-opus-4-8",
            "claude-opus-4-5-20251101",
            "claude-sonnet-4-6",
            "anthropic/claude-haiku-5.5",
        ] {
            assert!(accepts_effort(yes), "{yes}");
        }
        for no in [
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-5",
            "claude-sonnet-4-20250514",
            "claude-opus-4-1",
            "claude-3-5-haiku-latest",
            "anthropic/claude-haiku-4.5",
            "openai/gpt-5",
            "claude-future",
        ] {
            assert!(!accepts_effort(no), "{no}");
        }
    }

    #[test]
    fn output_format_goes_only_to_models_documented_to_take_it() {
        for yes in [
            "claude-haiku-5-5",
            "claude-haiku-4-5",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-5-5",
            "claude-opus-5-5",
            "claude-fable-5-2",
            "claude-mythos-5-1",
            "claude-opus-4-8",
            "claude-opus-4-1-20250805",
            "anthropic/claude-haiku-4.5",
        ] {
            assert!(accepts_output_format(yes), "{yes}");
        }
        for no in ["claude-3-5-haiku-latest", "claude-sonnet-4-20250514", "claude-opus-4-7", "openai/gpt-5", "claude-future"] {
            assert!(!accepts_output_format(no), "{no}");
        }
        // A model that rejects a forced tool call always takes the format,
        // so the key engine has a request for it.
        for m in ["claude-opus-5-5", "claude-sonnet-5-5", "claude-fable-5-1", "claude-fable-5-2", "claude-mythos-5-1", "claude-mythos-5-2"] {
            assert!(!accepts_forced_tool(m) && accepts_output_format(m), "{m}");
        }
    }

    #[test]
    fn effort_is_a_profile_field_patched_like_the_others() {
        let all = shipped();
        assert_eq!(all["anthropic"].effort, Some(Effort::Low));
        assert_eq!(all["claude-code"].effort, Some(Effort::Low));
        assert_eq!(all["openrouter"].effort, None);
        let user: UserLayer = serde_yaml::from_str("profiles:\n  anthropic:\n    effort: medium\n  openrouter:\n    effort: high\n").unwrap();
        let p = profiles(&user);
        assert_eq!((p["anthropic"].effort, p["openrouter"].effort, p["claude-code"].effort), (Some(Effort::Medium), Some(Effort::High), Some(Effort::Low)));
        // A profile of your own takes its provider's shipped effort.
        let mine: UserLayer = serde_yaml::from_str("profiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n").unwrap();
        assert_eq!(profiles(&mine)["mine"].effort, Some(Effort::Low));
        // A value outside the five levels fails the schema and falls back.
        let (user, findings) = UserLayer::parse("profiles:\n  anthropic:\n    effort: lowest\n", None).unwrap();
        assert!(user.profiles.is_empty() && findings.len() == 1, "{findings:?}");
        assert_eq!(Effort::ALL.map(|e| serde_yaml::from_str::<Effort>(e).unwrap().as_str()), Effort::ALL);
    }

    #[test]
    fn forced_tool_is_rejected_only_by_six_models() {
        for no in [
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "claude-sonnet-5-5-20260101",
            "claude-fable-5-1",
            "claude-mythos-5-1",
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "anthropic/claude-opus-5.5",
            "anthropic/claude-sonnet-5.5:batch",
            "anthropic/claude-fable-5.1",
            "anthropic/claude-mythos-5.1",
        ] {
            assert!(!accepts_forced_tool(no), "{no}");
        }
        for yes in [
            "claude-haiku-5-5",
            "anthropic/claude-haiku-5.5",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-fable-5",
            "claude-opus-4-7",
            "claude-sonnet-4-20250514",
            "claude-haiku-4-5",
            "openai/gpt-5",
        ] {
            assert!(accepts_forced_tool(yes), "{yes}");
        }
    }

    #[test]
    fn no_key_and_no_engine_resolves_to_off() {
        assert_eq!(resolve(&UserLayer::default(), |_| false).unwrap(), None);
    }

    #[test]
    fn the_first_provider_with_a_key_is_picked_and_enforces() {
        let s = resolve(&UserLayer::default(), |p| p == Provider::Openrouter).unwrap().unwrap();
        assert_eq!(s.engine, "openrouter");
        assert_eq!(s.mode, Mode::Enforce);
        assert!(!s.engine_set, "picked by key order");
        let s = resolve(&UserLayer::default(), |_| true).unwrap().unwrap();
        assert_eq!(s.engine, "anthropic");
        let named: UserLayer = serde_yaml::from_str("engine: openrouter\n").unwrap();
        assert!(resolve(&named, |_| true).unwrap().unwrap().engine_set);
    }

    #[test]
    fn a_lone_price_never_turns_the_gate_off() {
        let lone: UserLayer = serde_yaml::from_str("profiles:\n  anthropic:\n    price_in_per_mtok: 3.0\n").unwrap();
        let s = resolve(&lone, |_| true).unwrap().unwrap();
        assert_eq!((s.profile.price_in_per_mtok, s.profile.price_out_per_mtok), (Some(3.0), None));
    }

    #[test]
    fn a_patch_overrides_only_its_fields() {
        let user: UserLayer =
            serde_yaml::from_str("mode: shadow\nprofiles:\n  anthropic:\n    threshold: 0.5\n").unwrap();
        let s = resolve(&user, |_| true).unwrap().unwrap();
        assert_eq!(s.mode, Mode::Shadow);
        assert_eq!(s.profile.threshold, 0.5);
        assert_eq!(s.profile.model, "claude-haiku-5-5");
    }

    #[test]
    fn a_new_profile_needs_provider_and_model() {
        let user: UserLayer = serde_yaml::from_str("profiles:\n  mine:\n    threshold: 0.4\n").unwrap();
        assert!(!profiles(&user).contains_key("mine"));
        assert_eq!(dropped_profiles(&user).len(), 1);
        let user: UserLayer = serde_yaml::from_str(
            "engine: mine\nprofiles:\n  mine:\n    provider: anthropic\n    model: claude-sonnet-5-5\n",
        )
        .unwrap();
        let s = resolve(&user, |_| false).unwrap().unwrap();
        assert_eq!(s.profile.model, "claude-sonnet-5-5");
        assert_eq!(s.profile.threshold, 0.3);
    }

    #[test]
    fn new_profiles_inherit_shipped_values_whatever_their_name() {
        for name in ["a-fast", "mine"] {
            let user: UserLayer = serde_yaml::from_str(&format!(
                "profiles:\n  anthropic:\n    threshold: 0.5\n  {name}:\n    provider: anthropic\n    model: claude-sonnet-5-5\n"
            ))
            .unwrap();
            assert_eq!(profiles(&user)[name].threshold, 0.3, "{name}");
        }
    }

    #[test]
    fn changing_provider_needs_a_model_and_ids_are_checked() {
        let user: UserLayer = serde_yaml::from_str("profiles:\n  anthropic:\n    provider: openrouter\n").unwrap();
        assert_eq!(profiles(&user)["anthropic"], shipped()["anthropic"], "the patch is dropped, the shipped profile kept");
        for bad in ["../messages", "a?b", "a#b", "/x", "", ".", "a/./b", "a//b", "-x"] {
            assert!(!valid_model_id(bad), "{bad}");
        }
        for good in ["claude-haiku-4-5", "anthropic/claude-haiku-4.5", "anthropic/claude-haiku-4.5:batch"] {
            assert!(valid_model_id(good), "{good}");
        }
    }

    #[test]
    fn bad_values_are_refused_by_resolve() {
        let user: UserLayer = serde_yaml::from_str("profiles:\n  anthropic:\n    threshold: 1.5\n").unwrap();
        assert_eq!(profiles(&user)["anthropic"].threshold, 0.3, "the bad patch is dropped");
        let user: UserLayer = serde_yaml::from_str("engine: mine\nprofiles:\n  mine:\n    threshold: 0.4\n").unwrap();
        assert!(resolve(&user, |_| true).is_err(), "the engine is a custom profile that does not build: the gate is off");
        let user: UserLayer = serde_yaml::from_str("engine: nope\n").unwrap();
        assert!(resolve(&user, |_| true).is_err());
    }

    #[test]
    fn an_unknown_field_falls_its_section_back_and_the_other_loads() {
        // ADR-503 §4 replaces the deny_unknown_fields parse: one typo used to
        // reject the whole file and turn the gate off.
        let (user, findings) =
            UserLayer::parse("mode: shadow\nprofiles:\n  anthropic:\n    treshold: 0.4\n", Some(Path::new("/a.yaml"))).unwrap();
        assert_eq!(user.mode, Some(Mode::Shadow));
        assert!(user.profiles.is_empty());
        assert_eq!(findings.len(), 1);
        let f = &findings[0];
        assert_eq!((f.line, f.section.as_deref(), f.fallback), (Some(4), Some("gate.profiles"), true));
        assert!(f.to_string().contains("profiles.anthropic.treshold: unknown key"), "{f}");
        // A bad mode fails closed to off (ADR-503 addendum).
        let (user, findings) = UserLayer::parse("mode: loud\nprofiles:\n  anthropic:\n    threshold: 0.5\n", None).unwrap();
        assert_eq!(user.mode, Some(Mode::Off));
        assert_eq!(user.profiles["anthropic"].threshold, Some(0.5));
        assert_eq!(findings[0].section.as_deref(), Some("gate.mode"));
        // A bad engine never drops `mode: off`, and a typo in one profile
        // never drops another's tuning.
        let (user, _) = UserLayer::parse(
            "engine: 5\nmode: off\nprofiles:\n  anthropic:\n    threshold: 0.4\n  openrouter:\n    treshold: 0.3\n",
            None,
        )
        .unwrap();
        assert_eq!((user.engine, user.mode), (None, Some(Mode::Off)));
        assert_eq!(user.profiles["anthropic"].threshold, Some(0.4));
        assert!(!user.profiles.contains_key("openrouter"));
        // A top-level typo is reported, not silent.
        let (_, findings) = UserLayer::parse("mdoe: off\n", None).unwrap();
        assert_eq!(findings[0].key.as_deref(), Some("mdoe"));
        // An unreadable mode reads closed: off.
        let (user, findings) = UserLayer::parse("mode: [\n", None).unwrap();
        assert_eq!(user, UserLayer { mode: Some(Mode::Off), ..Default::default() });
        assert!(findings[0].message.contains("does not parse"));
    }

    #[test]
    fn a_profile_that_does_not_build_is_left_out_and_the_gate_still_runs() {
        // ADR-503 addendum: each profile is its own unit. A custom profile
        // with no model used to turn the whole gate off.
        let user: UserLayer = serde_yaml::from_str(
            "engine: openrouter\nprofiles:\n  mine:\n    threshold: 0.4\n  openrouter:\n    threshold: 0.5\n",
        )
        .unwrap();
        let s = resolve(&user, |_| true).unwrap().unwrap();
        assert_eq!((s.engine.as_str(), s.profile.threshold), ("openrouter", 0.5));
        assert_eq!(dropped_profiles(&user).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["mine"]);
        // A shipped profile's bad patch is dropped and the shipped profile
        // runs, named engine or picked by key order: with only an Anthropic
        // key the gate still runs on anthropic, never off for want of a key.
        for text in [
            "profiles:\n  anthropic:\n    provider: openrouter\n",
            "engine: anthropic\nprofiles:\n  anthropic:\n    provider: openrouter\n",
        ] {
            let user: UserLayer = serde_yaml::from_str(text).unwrap();
            let s = resolve(&user, |p| p == Provider::Anthropic).unwrap().unwrap();
            assert_eq!((s.engine.as_str(), &s.profile), ("anthropic", &shipped()["anthropic"]), "{text:?}");
            assert_eq!(dropped_profiles(&user).iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["anthropic"]);
        }
    }

    #[test]
    fn the_continuance_model_and_the_disclosure_model_are_set_independently() {
        let shipped_cc = shipped()["claude-code"].clone();
        let cont = |p: &Profile| p.judgements.continuance.model.clone();
        let user: UserLayer =
            serde_yaml::from_str("profiles:\n  claude-code:\n    judgements:\n      continuance:\n        model: claude-haiku-4-5\n")
                .unwrap();
        let p = &profiles(&user)["claude-code"];
        assert_eq!(cont(p), "claude-haiku-4-5");
        assert_eq!(p.model, shipped_cc.model, "the disclosure model is unchanged");
        let user: UserLayer = serde_yaml::from_str("profiles:\n  claude-code:\n    model: claude-sonnet-5-5\n").unwrap();
        let p = &profiles(&user)["claude-code"];
        assert_eq!(p.model, "claude-sonnet-5-5");
        assert_eq!(cont(p), cont(&shipped_cc), "the continuance model is unchanged");
    }

    #[test]
    fn each_shipped_engine_judges_continuance_on_haiku_5_5_in_its_providers_form() {
        let all = shipped();
        let cont = |n: &str| all[n].judgements.continuance.clone();
        assert_eq!(cont("anthropic").model, "claude-haiku-5-5");
        assert_eq!(cont("openrouter").model, "anthropic/claude-haiku-5.5");
        assert_eq!(cont("claude-code").model, "claude-haiku-5-5");
        for n in ["anthropic", "openrouter", "claude-code"] {
            assert_eq!((cont(n).timeout_ms, cont(n).max_tokens), (30_000, 4096), "{n}");
        }
    }

    #[test]
    fn a_malformed_continuance_patch_is_a_finding_and_disclosure_loads_as_written() {
        let cc = "profiles:\n  claude-code:\n    threshold: 0.4\n    judgements:\n      continuance:\n";
        for (bad, key) in [
            ("        max_tokens: lots\n", "profiles.claude-code.judgements.continuance.max_tokens"),
            ("        modle: claude-haiku-4-5\n", "profiles.claude-code.judgements.continuance.modle"),
            ("        timeout_ms: 0\n", "profiles.claude-code.judgements.continuance.timeout_ms"),
        ] {
            let (user, findings) = UserLayer::parse(&format!("{cc}{bad}"), None).unwrap();
            assert_eq!(findings.len(), 1, "{bad:?}: {findings:?}");
            let f = &findings[0];
            assert_eq!((f.key.as_deref(), f.unit.as_deref(), f.line), (Some(key), Some("gate.profiles.claude-code.judgements"), Some(6)), "{bad:?}");
            let p = &profiles(&user)["claude-code"];
            assert_eq!(p.threshold, 0.4, "{bad:?}: disclosure runs as configured");
            assert_eq!(p.judgements, shipped()["claude-code"].judgements, "{bad:?}: continuance falls back alone");
        }
        // The other way round: a bad disclosure patch leaves a good continuance patch in place.
        let (user, findings) = UserLayer::parse(
            "profiles:\n  claude-code:\n    treshold: 0.4\n    judgements:\n      continuance:\n        model: claude-haiku-4-5\n",
            None,
        )
        .unwrap();
        assert_eq!(findings.iter().map(|f| f.unit.as_deref()).collect::<Vec<_>>(), [Some("gate.profiles.claude-code")]);
        let p = &profiles(&user)["claude-code"];
        assert_eq!((p.threshold, p.judgements.continuance.model.as_str()), (0.3, "claude-haiku-4-5"));
    }

    #[test]
    fn a_continuance_patch_that_does_not_build_is_dropped_alone() {
        // Past the schema, as a layer read without it: the profile builds,
        // its disclosure patch applies, and its continuance stays shipped.
        let user: UserLayer = serde_yaml::from_str(
            "profiles:\n  anthropic:\n    threshold: 0.4\n    judgements:\n      continuance:\n        model: bad id!\n",
        )
        .unwrap();
        let p = &profiles(&user)["anthropic"];
        assert_eq!((p.threshold, p.judgements.continuance.model.as_str()), (0.4, "claude-haiku-5-5"));
        assert!(dropped_profiles(&user).is_empty());
        let dropped = dropped_judgements(&user);
        assert_eq!(dropped.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["anthropic"]);
        assert!(format!("{:#}", dropped[0].1).contains("judgements.continuance.model 'bad id!'"), "{:#}", dropped[0].1);
    }

    #[test]
    fn a_profile_moved_to_another_provider_judges_continuance_as_that_provider_does() {
        let user: UserLayer =
            serde_yaml::from_str("profiles:\n  anthropic:\n    provider: openrouter\n    model: x/y\n").unwrap();
        assert_eq!(profiles(&user)["anthropic"].judgements.continuance.model, "anthropic/claude-haiku-5.5");
        let user: UserLayer = serde_yaml::from_str(
            "profiles:\n  mine:\n    provider: openrouter\n    model: x/y\n    judgements:\n      continuance:\n        model: x/z\n",
        )
        .unwrap();
        assert_eq!(profiles(&user)["mine"].judgements.continuance.model, "x/z");
    }

    fn gate_with(text: &str) -> Result<Option<Settings>> {
        let dir = std::env::temp_dir().join(format!("ways-gate-closed-{}-{}", std::process::id(), crate::keys::unique()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("agent.yaml");
        std::fs::write(&path, text).unwrap();
        let r = gate_settings(&path, |_| true);
        std::fs::remove_dir_all(&dir).ok();
        r
    }

    #[test]
    fn the_gate_fails_closed_on_a_broken_file_or_a_bad_mode() {
        // With a key present, each of these used to resolve to enforce.
        assert!(gate_with("mode: off\nengine: anthropic\nprofiles:\n  anthropic: [\n").is_err(), "parse failure is off");
        assert!(gate_with("engine: anthropic\nprofiles: [\n").is_err(), "parse failure with no mode is off too");
        assert!(gate_with("mode: of\n").is_err(), "a mistyped mode is off");
        assert!(matches!(gate_with("mode: off\nengine: 5\n"), Ok(Some(s)) if s.mode == Mode::Off), "a bad engine keeps mode: off");
        // The control: a sound file with a key runs the gate.
        assert!(matches!(gate_with("mode: shadow\n"), Ok(Some(s)) if s.mode == Mode::Shadow));
    }
}
