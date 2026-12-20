// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! `attend session register` and `end`: the verbs are in
//! `verbs::session`; this renders them.

use crate::cli::{SessionEndArgs, SessionRegisterArgs};

pub(crate) fn cmd_register(a: SessionRegisterArgs) {
    match crate::verbs::session::register(&a.harness, &a.session, &a.cwd) {
        Ok(r) if a.json => crate::cmd::print_json(&r),
        Ok(r) => println!("{} {} ({} {}, {}, generation {})", r.member_id, r.name, r.harness, r.native_id, r.origin, r.generation),
        Err(e) => refuse("register", a.json, &e),
    }
}

pub(crate) fn cmd_end(a: SessionEndArgs) {
    match crate::verbs::session::end(&a.harness, &a.session, a.generation) {
        Ok(r) if a.json => crate::cmd::print_json(&r),
        Ok(r) if r.ended => println!("{} ended (generation {})", r.member_id, r.generation),
        Ok(r) => println!("{} not ended: generation {} has registered since", r.member_id, r.generation),
        Err(e) => refuse("end", a.json, &e),
    }
}

fn refuse(verb: &str, json: bool, e: &crate::verbs::session::SessionError) -> ! {
    if json {
        crate::cmd::print_json_error(&serde_json::json!({ "kind": "rejected" }), &e.to_string());
    }
    eprintln!("attend session {verb}: {e}");
    std::process::exit(agent_settings::exit::REJECTED);
}
