// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `ways settings agents`: for each option every agent shares, the value in
//! force in each agent, the layer it came from, and whether that harness
//! can honour it, as its facility table says.
//!
//! References:
//! - ADR-521 item 1: `ways settings` shows, for each agent, the value in
//!   force, where it came from, and whether that harness can honour it.
//! - ADR-520 item 7: the facility table.

use super::*;
use harness_api::{Facility, Support, REGISTRY};

/// The sections of options every agent reads. The others are for the
/// machine, for one harness, or for attend itself.
const SHARED: &[&str] = &["ways", "ways.switch", "ways.subagents", "ways.domains", "ways.project", "matching", ways_core::settings::ATTEND_SECTION];

/// An agent the view has a row for: a harness at an enabled home, or a
/// registered harness with none.
struct Agent {
    harness: HarnessKind,
    home: Option<PathBuf>,
}

fn all() -> Vec<Agent> {
    let homes: Vec<Agent> = retired::targets()
        .iter()
        .filter(|t| t.enabled)
        .filter_map(|t| Some(Agent { harness: t.harness_kind()?, home: Some(t.dir()) }))
        .collect();
    let bare = REGISTRY.iter().filter(|d| !homes.iter().any(|a| a.harness == d.harness)).map(|d| Agent { harness: d.harness, home: None }).collect::<Vec<_>>();
    homes.into_iter().chain(bare).collect()
}

/// Whether a harness can honour an option: `yes`, `partly`, `unknown` or
/// `no`, and why where it is not a plain yes.
#[derive(Debug, PartialEq)]
pub(super) struct Honours {
    pub answer: &'static str,
    pub why: Option<String>,
}

impl Honours {
    /// As the text view says it.
    pub fn text(&self) -> String {
        let said = match self.answer {
            "yes" => "honoured",
            "partly" => "partly honoured",
            "no" => "not honoured",
            other => other,
        };
        self.why.as_ref().map_or(said.to_string(), |w| format!("{said}: {w}"))
    }
}

/// What `harness` can do with the option `name`: nothing where agent-ways
/// has no reader of it there, else the worst answer of its facility table
/// for what the option needs.
pub(super) fn honours(harness: HarnessKind, name: &str) -> Honours {
    let d = harness.registered();
    if let Some(why) = d.unread(name) {
        return Honours { answer: "no", why: Some(why.to_string()) };
    }
    judge(d.name, ways_core::settings::needs(name).iter().map(|f| (*f, d.support(*f))))
}

fn judge(harness: &str, needs: impl Iterator<Item = (Facility, Support)>) -> Honours {
    let rank = |s: &Support| match s {
        Support::Supported => 0,
        Support::Partial(_) => 1,
        Support::Unknown => 2,
        Support::Unsupported(_) => 3,
    };
    // The first of the worst, so the reason is about the need named first.
    let worst = needs.fold(None, |w: Option<(Facility, Support)>, n| match w {
        Some(w) if rank(&w.1) >= rank(&n.1) => Some(w),
        _ => Some(n),
    });
    let (answer, why) = match worst {
        None | Some((_, Support::Supported)) => ("yes", None),
        Some((_, Support::Partial(r))) => ("partly", Some(r.to_string())),
        Some((f, Support::Unknown)) => ("unknown", Some(format!("nobody has checked {harness} for {}, so it has no effect there", f.phrase()))),
        Some((_, Support::Unsupported(r))) => ("no", Some(r.to_string())),
    };
    Honours { answer, why }
}

/// Say on stderr where a value just written for the option `name` does
/// nothing: each harness of an enabled home, or that of the home `target`,
/// that cannot honour it.
///
/// References:
/// - ADR-521, observable: setting an option whose feature a harness lacks
///   reports it with the reason.
pub(super) fn unavailable(name: &str, target: Option<&Path>) {
    let mut said = Vec::new();
    for t in retired::targets().iter().filter(|t| target.map_or(t.enabled, |d| t.matches_dir(d))) {
        let Some(harness) = t.harness_kind().filter(|h| !said.contains(h)) else { continue };
        said.push(harness);
        let h = honours(harness, name);
        if let ("unknown" | "no", Some(why)) = (h.answer, h.why) {
            eprintln!("{name} is not honoured in {}: {why}", harness.registered().name);
        }
    }
}

pub fn agents(prefix: Option<&str>, as_json: bool, project: Option<&Path>) -> Out {
    let reg = registry();
    let asked = Asked::of(&reg, prefix.unwrap_or(""));
    let project = read_project(project);
    let agents: Vec<(Agent, Vec<Layer>)> = all()
        .into_iter()
        .map(|a| {
            let mut layers = ways_core::settings::layers_in(a.harness, a.home.as_deref(), project.as_deref().unwrap_or(Path::new("")));
            if project.is_none() {
                layers.retain(|l| l.scope != LayerScope::Project);
            }
            (a, layers)
        })
        .collect();
    // The agents share files, and a file's findings are said once.
    let mut said = Vec::new();
    for f in agents.iter().flat_map(|(_, l)| l).filter(|l| l.present).flat_map(|l| &l.findings) {
        let line = f.diagnostic("ways");
        if !said.contains(&line) {
            eprintln!("{line}");
            said.push(line);
        }
    }
    let mut keys: Vec<Bound> = Vec::new();
    for b in agents.iter().flat_map(|(_, l)| reg.concrete(&asked.name, l)).filter(|b| SHARED.contains(&b.spec.section)) {
        if !keys.iter().any(|k| k.name() == b.name()) {
            keys.push(b);
        }
    }
    if keys.is_empty() {
        let p = prefix.unwrap_or_default();
        return Err(fail(exit::USAGE, format!("no option every agent shares under {p}; `ways settings list {p}` reads the others")));
    }
    let mut out = serde_json::Map::new();
    for b in &keys {
        let rows = agents.iter().map(|(a, layers)| {
            let r = resolve(b.spec, &b.bound, layers);
            let (layer, file) = layer_label(&r, layers);
            (a, r.value, layer, file, honours(a.harness, &b.name()))
        });
        if as_json {
            let rows: Vec<serde_json::Value> = rows
                .map(|(a, value, layer, file, h)| {
                    json!({
                        "harness": a.harness.as_str(),
                        "home": a.home,
                        "value": value.as_ref().map(to_json),
                        "layer": layer,
                        "file": file,
                        "honours": h.answer,
                        "why": h.why,
                    })
                })
                .collect();
            out.insert(b.name(), json!(rows));
            continue;
        }
        println!("{}", b.name());
        for (a, value, layer, file, h) in rows {
            let home = a.home.as_ref().map_or("no home enrolled".to_string(), |h| h.display().to_string());
            let from = file.map_or(layer.clone(), |f| format!("{layer} {f}"));
            println!("  {} ({home})", a.harness.registered().name);
            println!("    value    {}", plain(value.as_ref()));
            println!("    from     {from}");
            println!("    support  {}", h.text());
        }
    }
    if as_json {
        println!("{}", serde_json::to_string_pretty(&json!({ "options": out })).unwrap_or_default());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer is the worst of what the option needs, and an unknown
    /// facility is no yes.
    #[test]
    fn an_option_is_honoured_as_well_as_its_worst_need() {
        let j = |needs: &[(Facility, Support)]| judge("Other", needs.iter().copied());
        assert_eq!(j(&[]), Honours { answer: "yes", why: None });
        let partial = (Facility::IdleWake, Support::Partial("on Linux only"));
        assert_eq!(j(&[(Facility::Mod, Support::Supported), partial]).answer, "partly");
        let u = j(&[partial, (Facility::PromptCache, Support::Unknown)]);
        assert_eq!((u.answer, u.why.as_deref()), ("unknown", Some("nobody has checked Other for a prompt cache, so it has no effect there")));
        assert_eq!(j(&[(Facility::PromptCache, Support::Unknown), (Facility::Mod, Support::Unsupported("no module API"))]), Honours { answer: "no", why: Some("no module API".into()) });
    }

    /// How Codex honours an option that needs an idle wake: Linux alone has one.
    const IDLE_WAKE: &str = if cfg!(target_os = "linux") { "partly" } else { "no" };

    /// Claude Code honours every option attend has, and Codex the ones an
    /// idle wake and a Stop hook serve.
    #[test]
    fn the_facility_table_answers_for_each_harness() {
        for k in ways_core::settings::SCHEMA.keys_of_section(ways_core::settings::ATTEND_SECTION) {
            assert_eq!(honours(HarnessKind::ClaudeCode, k.name).answer, "yes", "{}", k.name);
        }
        let codex = |n| honours(HarnessKind::Codex, n).answer;
        assert_eq!((codex("attend.listening"), codex("attend.preamble_every_turns"), codex("attend.keepwarm")), (IDLE_WAKE, "yes", "no"));
        for k in ways_core::settings::SCHEMA.keys_of_section(ways_core::settings::ATTEND_SECTION) {
            assert_ne!(codex(k.name), "unknown", "{}: which options agent-ways reads in Codex is known", k.name);
        }
        assert_eq!(codex("ways.enabled"), "yes");
    }
}
