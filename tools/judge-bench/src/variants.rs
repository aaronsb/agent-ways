// SPDX-FileCopyrightText: 2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The input variants I1–I3: D2's engine, model, effort and schema, with
//! the question rearranged and given more to read (#1420).
//!
//! | Variant | Lanes with a call (command, file, tool, post_tool, task) | Prompt and state lanes |
//! |---|---|---|
//! | I1 | the request in `<request>`, the call in `<action>`, an instruction about helping with the action | D2 unchanged |
//! | I2 | I1, with an effect line at the top of `<action>` ([`crate::effect`]) | D2 unchanged |
//! | I3 | I2, with two human turns, each cut to its start and its end | D2's wording over the turn before, the assistant's reply and the prompt |
//! | I4 | I3, with each way's digest in its guidance block ([`crate::corpus::digest`]) | as I3, with the digests |
//! | I5 | I3, with each way's model-written summary in its guidance block ([`crate::summarize`]) | as I3, with the summaries |
//! | I6 | I5; a post-tool call's `<action>` also says what the call did ([`crate::select::Parts::detail`]) | as I5 |
//! | I7 | I6, with a `Proposed because:` line for each candidate with a deterministic trigger ([`crate::triggers`]) | as I6 |
//!
//! Turns are rendered as the gate renders them: whitespace collapsed, `<`
//! made `‹`, `User: ` before a human turn. I1 and I2 keep each turn's last
//! 1200 characters, as the profile does; I3 keeps the first 1000 and the
//! last 1800, and the reply's last 800. A tool lane never gets the
//! assistant's narration.
//!
//! References:
//! - ADR-707: a tool lane's input leaves out the assistant's narration.

use crate::arms::STRUCTURED_SYSTEM;
use crate::select::Request;

/// The system text for a question about an action.
pub const ACTION_SYSTEM: &str = "You are a relevance gate for a coding assistant's guidance system. You are given \
several pieces of guidance, the request the assistant is working on, and the action it is taking. Judge each piece \
of guidance on its own. Give exactly one judgement per piece of guidance, under its id. `relevant` is your yes/no \
answer; `confidence` is your probability, from 0 to 1, that this answer is correct.";

/// [`ACTION_SYSTEM`] for I4, whose guidance shows what it says.
pub const ACTION_DIGEST_SYSTEM: &str = "You are a relevance gate for a coding assistant's guidance system. You are given \
several pieces of guidance, each showing when it applies and what it says, the request the assistant is working on, \
and the action it is taking. Judge each piece of guidance on its own. Give exactly one judgement per piece of guidance, \
under its id. `relevant` is your yes/no answer; `confidence` is your probability, from 0 to 1, that this answer is correct.";

/// `STRUCTURED_SYSTEM` for I4's prompt and state lanes.
pub const DIGEST_SYSTEM: &str = "You are a relevance gate for a coding assistant's guidance system. You are given \
several pieces of guidance, each showing when it applies and what it says, and the most recent turns of a conversation. \
Judge each piece of guidance on its own. Give exactly one judgement per piece of guidance, under its id. `relevant` is \
your yes/no answer; `confidence` is your probability, from 0 to 1, that this answer is correct.";

const ACTION_INSTRUCTION: &str =
    "Decide whether each piece of guidance would help the assistant carry out the action below, given the request it is working on.";

/// The profile's `max_turn_chars`, which I1 and I2 keep.
const TURN_CHARS: usize = 1200;
const HEAD_CHARS: usize = 1000;
const TAIL_CHARS: usize = 1800;
const REPLY_CHARS: usize = 800;

fn clean(text: &str) -> Vec<char> {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('<', "‹").chars().collect()
}

/// The last `max` characters, `…` first when cut (`judge::render_turns`).
fn tail(text: &str, max: usize) -> String {
    let c = clean(text);
    if c.len() > max {
        format!("…{}", c[c.len() - max + 1..].iter().collect::<String>())
    } else {
        c.into_iter().collect()
    }
}

/// The first `head` and the last `tail` characters, ` … ` between when cut.
fn ends(text: &str, head: usize, tail: usize) -> String {
    let c = clean(text);
    if c.len() > head + tail {
        format!("{} … {}", c[..head].iter().collect::<String>(), c[c.len() - tail..].iter().collect::<String>())
    } else {
        c.into_iter().collect()
    }
}

/// The guidance blocks of the live prompt, as the judge saw them; with
/// `says`, each with what its way says after the description (I4's digest,
/// I5's summary).
fn guidance(r: &Request, says: Option<&[String]>, reasons: Option<&[String]>) -> String {
    let after = r.prompt.split_once("\n\n").map_or("", |(_, rest)| rest);
    let blocks = after.rsplit_once("\n\n<conversation>\n").map_or(after, |(g, _)| g);
    annotate(blocks, r.n, says, reasons)
}

/// `blocks`, the `n` guidance blocks of a prompt, each given a `What it
/// says:` line from `says` and a `Proposed because:` line from `reasons`
/// where those are not empty.
pub fn annotate(blocks: &str, n: usize, says: Option<&[String]>, reasons: Option<&[String]>) -> String {
    let line = |list: Option<&[String]>, i: usize| list.and_then(|l| l.get(i)).filter(|t| !t.is_empty()).map(|t| clean(t).into_iter().collect::<String>());
    let mut out = String::new();
    for (i, block) in blocks.split("\n</guidance>").enumerate() {
        out.push_str(block);
        if i < n {
            if let Some(d) = line(says, i) {
                out.push_str(&format!("\nWhat it says: {d}"));
            }
            if let Some(why) = line(reasons, i) {
                out.push_str(&format!("\nProposed because: {why}"));
            }
            out.push_str("\n</guidance>");
        }
    }
    out
}

/// The system text and user message of variant `v` for `r`.
pub fn question(v: &str, r: &Request) -> (&'static str, String) {
    let p = &r.parts;
    let says: Option<&[String]> = match v {
        "I4" => Some(&p.digests),
        "I5" | "I6" | "I7" => Some(&p.summaries),
        _ => None,
    };
    let reasons: Option<&[String]> = (v == "I7").then_some(p.reasons.as_slice());
    let digests = says.is_some();
    let wide = v == "I3" || digests;
    let Some(call) = &p.call else {
        // Prompt and state lanes.
        if !wide {
            return (STRUCTURED_SYSTEM, r.prompt.clone());
        }
        let mut turns = Vec::new();
        if let Some(earlier) = p.requests.get(1) {
            turns.push(format!("User: {}", ends(earlier, HEAD_CHARS, TAIL_CHARS)));
        }
        if let Some(reply) = &p.reply {
            turns.push(format!("Assistant: {}", tail(reply, REPLY_CHARS)));
        }
        if let Some(prompt) = p.requests.first() {
            turns.push(format!("User: {}", ends(prompt, HEAD_CHARS, TAIL_CHARS)));
        }
        let instruction = r.prompt.split_once("\n\n").map_or("", |(i, _)| i);
        let system = if digests { DIGEST_SYSTEM } else { STRUCTURED_SYSTEM };
        return (system, format!("{instruction}\n\n{}\n\n<conversation>\n{}\n</conversation>", guidance(r, says, reasons), turns.join("\n")));
    };
    let asked: Vec<String> = if wide {
        p.requests.iter().rev().map(|t| format!("User: {}", ends(t, HEAD_CHARS, TAIL_CHARS))).collect()
    } else {
        p.requests.first().map(|t| format!("User: {}", tail(t, TURN_CHARS))).into_iter().collect()
    };
    let request = if asked.is_empty() { String::new() } else { format!("<request>\n{}\n</request>\n\n", asked.join("\n")) };
    let effect = match (v, &p.effect) {
        ("I2" | "I3" | "I4" | "I5" | "I6" | "I7", Some(e)) => format!("{}\n", tail(e, TURN_CHARS)),
        _ => String::new(),
    };
    let call = match (&p.detail, v) {
        (Some(d), "I6" | "I7") => format!("{call}\n{d}"),
        _ => call.clone(),
    };
    let system = if digests { ACTION_DIGEST_SYSTEM } else { ACTION_SYSTEM };
    (system, format!("{ACTION_INSTRUCTION}\n\n{}\n\n{request}<action>\n{effect}{}\n</action>", guidance(r, says, reasons), tail(&call, TURN_CHARS)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::select::Parts;

    fn request(parts: Parts) -> Request {
        let prompt = "Decide.\n\n<guidance id=\"g1\">\na › b\nx\n</guidance>\n\n<conversation>\nUser: hi\n</conversation>".to_string();
        Request {
            id: "s".into(),
            lane: "command".into(),
            stratum: "pass".into(),
            ts: String::new(),
            session: String::new(),
            agent: "main".into(),
            project: String::new(),
            ways: vec!["a/b".into()],
            n: 1,
            deadline_ms: 3000,
            recorded_p_yes: vec![],
            recorded_judge_ms: 0,
            recorded_input_tokens: 0,
            recorded_output_tokens: 0,
            system: String::new(),
            json_prompt: prompt.clone(),
            prompt,
            max_tokens: 160,
            parts,
        }
    }

    #[test]
    fn a_call_lane_gets_request_and_action_blocks() {
        let r = request(Parts { requests: vec!["new".into(), "old".into()], call: Some("About to run: x\n$ ls".into()), effect: Some("Effect: reads only".into()), reply: None, digests: vec!["It says <this>.".into()], summaries: vec!["Tells the agent to x.".into()], detail: Some("Ran: ls".into()), reasons: vec!["the command segment `ls` matches".into()], ..Parts::default() });
        let (system, i1) = question("I1", &r);
        assert_eq!(system, ACTION_SYSTEM);
        assert!(i1.contains("<guidance id=\"g1\">\na › b\nx\n</guidance>\n\n<request>\nUser: new\n</request>\n\n<action>\nAbout to run: x $ ls\n</action>"), "{i1}");
        assert!(question("I2", &r).1.contains("<action>\nEffect: reads only\nAbout to run"));
        assert!(question("I3", &r).1.contains("<request>\nUser: old\nUser: new\n</request>"));
        assert!(!ACTION_SYSTEM.contains("tool"));
        let (system, i4) = question("I4", &r);
        assert_eq!(system, ACTION_DIGEST_SYSTEM);
        let (_, i7) = question("I7", &r);
        assert!(i7.contains("What it says: Tells the agent to x.\nProposed because: the command segment `ls` matches\n</guidance>"), "{i7}");
        assert!(!question("I6", &r).1.contains("Proposed because"));
        assert!(question("I6", &r).1.contains("About to run: x $ ls Ran: ls\n</action>"));
        assert!(!question("I5", &r).1.contains("Ran: ls"));
        let (_, i5) = question("I5", &r);
        assert!(i5.contains("x\nWhat it says: Tells the agent to x.\n</guidance>") && !i5.contains("It says"), "{i5}");
        assert!(i4.contains("<guidance id=\"g1\">\na › b\nx\nWhat it says: It says ‹this>.\n</guidance>\n\n<request>\nUser: old\nUser: new"), "{i4}");
    }

    #[test]
    fn a_prompt_lane_keeps_d2_until_i3() {
        let r = request(Parts { requests: vec!["yes do that".into(), "earlier".into()], call: None, effect: None, reply: Some("Shall I fix it?".into()), digests: vec![], summaries: vec![], detail: None, ..Parts::default() });
        assert_eq!(question("I2", &r).1, r.prompt);
        let (_, i3) = question("I3", &r);
        assert!(i3.ends_with("<conversation>\nUser: earlier\nAssistant: Shall I fix it?\nUser: yes do that\n</conversation>"), "{i3}");
    }

    #[test]
    fn i3_keeps_both_ends() {
        let long = format!("{}{}", "a".repeat(2000), "z".repeat(2000));
        let cut = ends(&long, HEAD_CHARS, TAIL_CHARS);
        assert!(cut.starts_with(&"a".repeat(1000)) && cut.ends_with(&"z".repeat(1800)) && cut.contains(" … "));
    }
}
