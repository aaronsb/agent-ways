// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend peer whoami` — print this session's canonical bus identity.
//!
//! The CLI accessor for the `(sessionId ∩ origin_path)` derivation
//! (issue #378), so external consumers — hooks, scripts, the planned
//! drain checkpoint (ADR-171 research) — obtain the stable key by
//! shelling out to attend instead of re-implementing resolution or
//! reading attend-owned state. CLI is the contract.
//!
//! `--machine` emits `key=value` lines of ONLY the stable fields.
//! The display name (nickname + instance suffix) appears in the
//! human table as context, but is deliberately absent from machine
//! output: ordinals are presentation and must never become keys.
//!
//! `--display` prints the display name alone, for status lines and
//! prompts that render it. It is the presentation accessor, kept apart
//! from `--machine` so the key contract stays free of ordinals.

pub(crate) fn cmd_whoami(args: crate::cli::WhoamiArgs) {
    let crate::cli::WhoamiArgs { machine, display, harness, session } = args;
    if let Some(kind) = harness {
        let resolved = attend_presence::registry::Registered::user().resolve_mcp(kind, session.as_deref());
        if matches!(resolved, harness_api::Resolution::Bound(_)) {
            let ident = attend_presence::session::identity_of(&resolved, std::process::id());
            println!("{}", crate::util::display_name(&ident));
        }
        return;
    }
    let ident = crate::util::own_session();

    if machine {
        for line in machine_lines(&ident) {
            println!("{line}");
        }
        return;
    }

    let rendered = crate::util::display_name(&ident);
    if display {
        println!("{rendered}");
        return;
    }

    let mut t = agent_fmt::Table::new(&["", "Value"]);
    t.add(vec!["session", ident.session_id.as_str()]);
    t.add(vec!["origin", ident.origin_path.as_str()]);
    t.add(vec![
        "resolved",
        if ident.resolved() {
            "yes (session record)"
        } else if ident.session_resolved {
            "partial (session record has no cwd; origin is process cwd)"
        } else {
            "no (pid/cwd fallback)"
        },
    ]);
    t.add(vec!["display", rendered.as_str()]);
    t.print();
    // attend keeps two roots. The cache holds presence: heartbeats,
    // instances, leases and enrollment. The state root holds the message
    // store and the seen-sets. Two processes that share the cache but not
    // the state root list each other as live while their messages land
    // where the other never reads, so both roots are printed. Printed
    // whole, outside the table, which would cut a long path to its width.
    println!("cache: {}", attend_presence::cache::dir().display());
    println!("state: {}", attend_presence::cache::durable_dir().display());

    if !ident.resolved() {
        eprintln!(
            "\n[attend] identity is not fully resolved — the instance roster will \
             exclude this process; sends and group membership use the fallback id"
        );
    }
}

/// The `--machine` output contract: `key=value` lines of the stable
/// identity fields, nothing else. Downstream consumers (hooks, the
/// drain checkpoint) key on these; the display name is deliberately
/// absent — ordinals are presentation, never keys.
fn machine_lines(ident: &attend_presence::session::SessionIdentity) -> Vec<String> {
    vec![
        format!("session_id={}", ident.session_id),
        format!("origin_path={}", ident.origin_path),
        format!("resolved={}", ident.resolved()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn machine_output_is_stable_fields_only() {
        let ident = attend_presence::session::SessionIdentity {
            session_id: "sess-x".into(),
            origin_path: "/proj".into(),
            session_resolved: true,
            origin_resolved: true,
            claude_pid: None,
            harness: None,
            unbound: None,
        };
        let lines = machine_lines(&ident);
        assert_eq!(
            lines,
            vec![
                "session_id=sess-x".to_string(),
                "origin_path=/proj".to_string(),
                "resolved=true".to_string(),
            ]
        );
        // Contract guard: no display/ordinal fields may creep in.
        assert!(lines.iter().all(|l| !l.contains("display") && !l.contains("instance")));
    }

    #[test]
    fn display_name_carries_the_instance_suffix_when_present() {
        assert_eq!(attend_instances::session_name("Chaucer", "3fa2c0de", None, &[]), "Chaucer·3fa2");
        assert_eq!(attend_instances::session_name("Chaucer", "3fa2c0de", Some(attend_instances::BARE), &[]), "Chaucer");
        assert_eq!(attend_instances::session_name("Chaucer", "3fa2c0de", Some("2"), &[]), "Chaucer-2");
    }
}
