// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! The armed exit over fixed ledgers and a fixed clock, at Claude Opus 5.5
//! list prices: the judge's `stop` arms it, and each due point pings or
//! finishes by the ski-rental bound. Each test steps the judgment as the
//! mod's checks would, the ledger crossing serde between them.
//!
//! References:
//! - ADR-418 items 5, 6, 9 and 13: the bound, how long to stay warm, the
//!   states, and the handoff as the exit flag.

use super::*;
use crate::background::Background;
use crate::policy::armed::{self as exit, bound, judged, Given, Judgement, Pending, Sufficiency, Verdict};
use crate::policy::hold;

pub(super) const OPUS: &str = "claude-opus-5-5";
pub(super) const WRAP: &str = "20261127T0900Z-3f9a1c2e";
const HANDOFF: &str = "/state/agent-ways/handoffs/-work-agent-ways-srwilh/3f9a1c2e-0000-0000-0000-000000000000.md";

pub(super) fn handoff(id: &str) -> Handoff {
    Handoff {
        path: PathBuf::from(HANDOFF),
        wrap_id: Some(id.into()),
        instructions: String::new(),
        text: format!("2026-11-27 e6bbfbdd wrap={id}\nContinue the demo.\n\nDO NEXT — start #1."),
    }
}

/// The site with the handoff whose first line carries `id`, or none.
pub(super) fn carrying(id: Option<&str>) -> Site {
    Site { handoff: id.map(handoff), ..site() }
}

pub(super) fn judgement(verdict: Verdict, h: Sufficiency) -> Judgement {
    Judgement { wrap_id: WRAP.into(), verdict, handoff: h, own: Verdict::Stop, moved: verdict, reason: Some("the release landed".into()) }
}

/// An Opus 5.5 session at `ctx` tokens whose boundary the judge called.
fn judged_session(ctx: u64, verdict: Verdict, h: Sufficiency) -> Session {
    let mut s = Session::on(OPUS, MONDAY, ctx);
    judged(&mut s.state.policy, judgement(verdict, h), Some(&handoff(WRAP)), MONDAY).unwrap();
    s
}

fn awaiting(n: u32) -> Config {
    let mut c = cfg();
    c.pending = Pending { awaiting: n, ..Pending::default() };
    c
}

/// Runs the stretch left alone from `start`: each check at the `next_at`
/// the last one gave, each ping's turn landing at once. Each action with
/// its time in minutes after `start`.
pub(super) fn ride(s: &mut Session, cfg: &Config, site: &Site, start: u64) -> Vec<(Action, u64)> {
    let mut seen = Vec::new();
    let mut now = start + MIN;
    for _ in 0..200 {
        let d = s.check_at(cfg, Gate::Off, site, now);
        if d.action != Action::None {
            seen.push((d.action, (now - start) / MIN));
        }
        if d.action == Action::Keepalive {
            s.turn(now);
        }
        match d.next_at {
            Some(t) if t > now => now = t,
            Some(_) => now += MIN,
            None => break,
        }
    }
    seen
}

pub(super) fn count(seen: &[(Action, u64)], a: Action) -> usize {
    seen.iter().filter(|(x, _)| *x == a).count()
}

/// The card's own test: Opus 5.5 at 350k tokens, a sufficient handoff and
/// nothing pending. The first due point finishes the session and sends no
/// ping.
#[test]
fn a_sufficient_handoff_with_nothing_pending_finishes_at_the_first_due_point() {
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let site = carrying(Some(WRAP));
    let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + MIN);
    assert_eq!((d.action, d.state, d.next_at), (Action::None, "armed", Some(MONDAY + 50 * MIN)), "{d:?}");
    let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 50 * MIN);
    assert_eq!((d.action, d.state), (Action::Finish, "finished"), "{d:?}");
    assert_eq!(d.text, None, "a finish sends no turn");
    assert_eq!(s.state.pinged_at, None, "no ping went out");
    assert!(d.reason.contains("nothing is pending and the handoff is sufficient"), "{}", d.reason);
    let x = d.exit.unwrap();
    assert_eq!((x.state, x.pings), ("finished", 0));
    // An hour on, the session stays finished and nothing is due.
    let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 110 * MIN);
    assert_eq!((d.action, d.state, d.next_at), (Action::None, "finished", None));
}

/// The bound at Opus 5.5 list prices: a ping at 350k is $0.07, a fresh
/// start is 171k × $8/M = $1.368, so 19 pings; a cold reload of the whole
/// context buys 40 pings at any fill.
#[test]
fn the_bound_is_forty_times_the_purchase_over_the_context() {
    let price = crate::price_of(OPUS).unwrap();
    let b = bound(Sufficiency::Sufficient, 350_000, price);
    assert!((b.rent - 0.07).abs() < 1e-12 && (b.purchase - 1.368).abs() < 1e-12, "{b:?}");
    assert_eq!(b.worth, 19);
    assert_eq!(bound(Sufficiency::Sufficient, 200_000, price).worth, 34);
    assert_eq!(bound(Sufficiency::Sufficient, 700_000, price).worth, 9);
    for ctx in [60_000, 200_000, 350_000, 350_320, 700_000, 999_999] {
        assert_eq!(bound(Sufficiency::HoldsDetail, ctx, price).worth, 40, "{ctx}");
    }
}

/// One thread awaiting a reply at 350k: 19 pings, then `finish` at the next
/// due point.
#[test]
fn one_thread_awaiting_pings_nineteen_times_then_finishes() {
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let seen = ride(&mut s, &awaiting(1), &carrying(Some(WRAP)), MONDAY);
    assert_eq!(count(&seen, Action::Keepalive), 19, "{seen:?}");
    assert_eq!(seen.last(), Some(&(Action::Finish, 20 * 50)), "the twentieth due point finishes: {seen:?}");
    assert_eq!(count(&seen, Action::Finish), 1);
    assert_eq!(s.state.policy.count, 0, "the armed exit's pings are not the keepalive count");
    let x = exit::view(&s.state).unwrap();
    assert_eq!((x.state, x.pings, x.pings_left), ("finished", 19, Some(0)));
    assert!((x.rent_usd.unwrap() - 19.0 * 0.070064).abs() < 1e-9, "{x:?}");
}

/// A handoff that holds detail stays warm for 40 pings whatever is
/// pending, then finishes.
#[test]
fn a_handoff_that_holds_detail_pings_forty_times_then_finishes() {
    for ctx in [350_000, 700_000] {
        let mut s = judged_session(ctx, Verdict::Stop, Sufficiency::HoldsDetail);
        let seen = ride(&mut s, &cfg(), &carrying(Some(WRAP)), MONDAY);
        assert_eq!(count(&seen, Action::Keepalive), 40, "{ctx}: {seen:?}");
        assert_eq!(seen.last().map(|(a, _)| *a), Some(Action::Finish), "{ctx}: {seen:?}");
    }
}

/// A handoff whose first line carries another id, or no handoff at all,
/// means the tick pings as today: the keepalive count's first wake.
#[test]
fn a_stale_or_missing_handoff_pings_as_today() {
    for site in [carrying(Some("20261127T1000Z-0badc0de")), carrying(None)] {
        let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
        let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 50 * MIN);
        assert_eq!((d.action, d.state, d.count), (Action::Keepalive, "running", 1), "{d:?}");
        assert_eq!(d.exit.map(|x| x.state), Some("armed"), "the exit stays armed for a fresh handoff");
    }
}

/// A move of `continue` or `compact` is recorded and arms nothing.
#[test]
fn a_move_other_than_stop_or_doubt_is_recorded_and_arms_nothing() {
    for v in [Verdict::Continue, Verdict::Compact] {
        let mut s = judged_session(350_000, v, Sufficiency::Sufficient);
        let d = s.check_at(&cfg(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
        assert_eq!((d.action, d.state, d.count), (Action::Keepalive, "running", 1), "{v:?}: {d:?}");
        let x = d.exit.unwrap();
        assert_eq!((x.state, x.verdict, x.handoff, x.own), (v.as_str(), v.as_str(), "sufficient", "stop"));
    }
}

/// The judgment is refused, and changes nothing, when the handoff is
/// missing, carries another id, or the id is no wrap id.
#[test]
fn a_judgment_without_the_wrap_s_handoff_is_refused() {
    let mut p = Policy::default();
    let j = || judgement(Verdict::Stop, Sufficiency::Sufficient);
    assert!(judged(&mut p, j(), None, MONDAY).unwrap_err().contains("missing"));
    let other = handoff("20261127T1000Z-0badc0de");
    assert!(judged(&mut p, j(), Some(&other), MONDAY).unwrap_err().contains(&format!("does not carry wrap={WRAP}")));
    let bad = Judgement { wrap_id: "short".into(), ..j() };
    assert!(judged(&mut p, bad, Some(&handoff("short")), MONDAY).is_err());
    assert_eq!(p, Policy::default(), "a refusal changes nothing");
    judged(&mut p, j(), Some(&handoff(WRAP)), MONDAY).unwrap();
    let x = p.exit.as_ref().unwrap();
    assert!(x.armed());
    assert_eq!((x.reason.as_deref(), p.last_wrap_id.as_deref()), (Some("the release landed"), Some(WRAP)));
}

/// An operator prompt clears both `armed` and `finished`: the next due
/// point pings as today.
#[test]
fn an_operator_prompt_clears_armed_and_finished() {
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let site = carrying(Some(WRAP));
    assert_eq!(s.check_at(&cfg(), Gate::Off, &site, MONDAY + 50 * MIN).action, Action::Finish);
    reset(&mut s.state.policy, MONDAY + 60 * MIN);
    assert_eq!(s.state.policy.exit, None);
    s.turn(MONDAY + 61 * MIN);
    let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 111 * MIN);
    assert_eq!((d.action, d.state, d.count), (Action::Keepalive, "running", 1), "{d:?}");
    // Armed and not yet finished, a prompt disarms as well.
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::HoldsDetail);
    reset(&mut s.state.policy, MONDAY + MIN);
    assert_eq!(s.state.policy.exit, None);
}

/// A prompt's reset may land after the prompt's own turn recorded a stop:
/// the stop stays, whatever armed it, and the counts start again.
#[test]
fn a_late_reset_keeps_an_exit_judged_after_the_prompt() {
    for verdict in [Verdict::Stop, Verdict::Doubt] {
        let mut s = judged_session(350_000, verdict, Sufficiency::Sufficient);
        let exit = s.state.policy.exit.clone();
        let judged_at = exit.as_ref().unwrap().judged_at;
        s.state.policy.relays = 3;
        late_reset(&mut s.state.policy, judged_at - 1, judged_at);
        assert_eq!(s.state.policy.exit, exit, "{verdict:?}");
        assert_eq!((s.state.policy.operator_at, s.state.policy.relays), (Some(judged_at - 1), 0));
        // In the prompt's own second the stop reads as the older.
        late_reset(&mut s.state.policy, judged_at, judged_at + 1);
        assert_eq!(s.state.policy.exit, None, "{verdict:?}");
    }
}

/// A session whose policy `before` left as it stood at the prompt, at
/// `MONDAY + 10 * MIN`, and which then recorded `after`: once with the
/// prompt's reset on time, once with the reset landing last.
fn on_time_and_late(ctx: u64, before: impl Fn(&mut Policy), after: impl Fn(&mut Policy)) -> [Session; 2] {
    [true, false].map(|on_time| {
        let mut s = Session::on(OPUS, MONDAY, ctx);
        let p = &mut s.state.policy;
        before(p);
        if on_time {
            reset(p, MONDAY + 10 * MIN);
        }
        after(p);
        if !on_time {
            late_reset(p, MONDAY + 10 * MIN, MONDAY + 13 * MIN);
        }
        s
    })
}

fn relay_on() -> Config {
    Config { relay: true, ..cfg() }
}

/// `attend keepwarm judged` for a boundary `minute` minutes in.
fn boundary(p: &mut Policy, moved: Verdict, c: &Config, minute: u64) -> exit::Recorded {
    exit::record(p, judgement(moved, Sufficiency::Sufficient), Some(&handoff(WRAP)), c, false, false, MONDAY + minute * MIN).unwrap()
}

/// A doubt judged after the prompt stops the relay by itself. An older
/// relay stop, or a stop by hand, goes with the late reset as with one on
/// time, so the ledger, the next check and the next `compact` come out the
/// same.
#[test]
fn a_late_reset_leaves_a_later_doubt_its_own_relay_stop() {
    type Record = fn(&mut Policy);
    let older: [(&str, Record); 4] = [
        ("none", |_| {}),
        ("a relay stop", |p| stop_relay(p, "compaction failed", "the compaction failed: skipped")),
        ("attend keepwarm off", stop_by_operator),
        ("a doubt", |p| {
            boundary(p, Verdict::Doubt, &relay_on(), 5);
        }),
    ];
    for (name, before) in older {
        for (c, relay_stop) in [(relay_on(), Some("doubt")), (cfg(), None)] {
            let [on_time, late] = on_time_and_late(350_000, before, |p| {
                boundary(p, Verdict::Doubt, &c, 12);
            });
            assert_eq!(late.state.policy, on_time.state.policy, "{name}");
            assert_eq!((late.state.policy.relay_stop.as_deref(), late.state.policy.handed), (relay_stop, relay_stop.is_some()), "{name}");
            let next = |mut s: Session| {
                let d = s.check_at(&c, Gate::Off, &carrying(Some(WRAP)), MONDAY + 13 * MIN);
                let moved = boundary(&mut s.state.policy, Verdict::Compact, &c, 14).moved;
                (d.state, d.action, d.send_handoff, d.reason, moved)
            };
            let (on_time, late) = (next(on_time), next(late));
            assert_eq!(late, on_time, "{name}");
            assert_eq!((late.0, late.1, late.2), ("armed", Action::None, false), "{name}");
            assert_eq!(late.4, if c.relay { Verdict::Stop } else { Verdict::Compact }, "{name}");
        }
    }
}

/// A stop judged after the prompt keeps no relay stop from before it, and
/// its own wait on a one-way decision stays with it. The relay's own waits,
/// which a check read from a marker, go.
#[test]
fn a_late_reset_keeps_a_later_stop_with_its_own_wait_alone() {
    let one_way = Handoff { text: format!("{}\n\nDECISIONS\n1. Drop the table? — blocks: #3 — lean: yes — reversible: no\n", handoff(WRAP).text), ..handoff(WRAP) };
    for (h, cause) in [(one_way, Some(hold::Cause::Decisions)), (handoff(WRAP), None)] {
        let relay_wait = |p: &mut Policy| p.wait = Some(hold::begin(hold::Cause::RelayDoubt, &relay_on(), MONDAY + 11 * MIN));
        let [on_time, late] = on_time_and_late(
            350_000,
            |p| {
                boundary(p, Verdict::Doubt, &relay_on(), 5);
                relay_wait(p);
            },
            |p| {
                exit::record(p, judgement(Verdict::Stop, Sufficiency::Sufficient), Some(&h), &relay_on(), false, false, MONDAY + 12 * MIN).unwrap();
            },
        );
        assert_eq!(late.state.policy, on_time.state.policy);
        assert!(late.state.policy.exit.is_some());
        assert_eq!(late.state.policy.wait.map(|w| w.cause), cause);
    }
    // Without a later boundary the wait of an older one goes.
    let mut p = Policy::default();
    boundary(&mut p, Verdict::Doubt, &relay_on(), 5);
    reset(&mut p, MONDAY + 10 * MIN);
    assert_eq!((p.exit, p.wait, p.relay_stop), (None, None, None));
}

/// A `/wrap` in the prompt's own turn is reported with its marker before a
/// late reset lands: the next check judges it as it does after a reset on
/// time, whatever an earlier wrap left behind.
#[test]
fn a_late_reset_keeps_a_wrap_reported_after_the_prompt() {
    let marker = format!("relay: continue tasks=2 goal=none wrap={WRAP} head=e6bbfbdd");
    let old_wrap = |p: &mut Policy| {
        *p = Policy { count: 4, relays: 2, wrapped_at: Some(MONDAY + 5 * MIN), floor_wrap: true, compact_focus: Some("the old plan".into()), wrap_outcome: Some("sent".into()), stopped: Some("the keepalive hours have ended".into()), ..Policy::default() }
    };
    let report = |p: &mut Policy| wrapped(p, WrapOutcome::Transcript, "in the transcript".into(), None, Some(marker.clone()), MONDAY + 12 * MIN);
    for before in [&old_wrap as &dyn Fn(&mut Policy), &|_: &mut Policy| {}] {
        let [on_time, late] = on_time_and_late(350_000, before, report);
        assert_eq!(late.state.policy, on_time.state.policy);
        let next = |mut s: Session| {
            let d = s.check_at(&relay_on(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 13 * MIN);
            (d.action, d.state, d.reason, d.resume)
        };
        let (on_time, late) = (next(on_time), next(late));
        assert_eq!(late, on_time);
        assert_eq!((late.0, late.1), (Action::Compact, "compacted"), "{}", late.2);
    }
    // Reported in the prompt's own second, it goes.
    let mut p = Policy::default();
    report(&mut p);
    late_reset(&mut p, MONDAY + 12 * MIN, MONDAY + 13 * MIN);
    assert_eq!(p, Policy { operator_at: Some(MONDAY + 12 * MIN), ..Policy::default() });
}

/// A prompt in the second a wrap's turn ended or later is after it. One
/// dated in the future, from before the clock was set back, is not, or no
/// wrap would be recorded until the clock caught up.
#[test]
fn a_prompt_is_since_a_turn_only_up_to_now() {
    let p = Policy { operator_at: Some(MONDAY + 12 * MIN), ..Policy::default() };
    let now = MONDAY + 20 * MIN;
    assert!(prompted_since(&p, MONDAY + 11 * MIN, now) && prompted_since(&p, MONDAY + 12 * MIN, now));
    assert!(!prompted_since(&p, MONDAY + 12 * MIN + 1, now));
    assert!(!prompted_since(&p, MONDAY + 10 * MIN, MONDAY + 11 * MIN));
    assert!(!prompted_since(&Policy::default(), MONDAY, now));
}

/// A `/wrap`'s marker may join a relay wrap that was sent before the prompt
/// and never answered. The late reset keeps it as the `/wrap` it is, so the
/// next check compacts as after a reset on time. A marker reported before
/// the prompt goes with its wrap.
#[test]
fn a_late_reset_keeps_a_marker_that_joined_an_older_wrap() {
    let marker = format!("relay: continue tasks=2 goal=none wrap={WRAP} head=e6bbfbdd");
    let pending = |p: &mut Policy| {
        *p = Policy { relay: true, trigger: Some("idle".into()), wrap_id: Some("20261127T0500Z-3f9a1c2e".into()), wrapped_at: Some(MONDAY + 5 * MIN), ..Policy::default() };
    };
    let report = |p: &mut Policy, minute: u64| wrapped(p, WrapOutcome::Transcript, "in the transcript".into(), None, Some(marker.clone()), MONDAY + minute * MIN);
    let next = |s: &mut Session| {
        let d = s.check_at(&relay_on(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 13 * MIN);
        (d.action, d.state, d.reason, d.resume)
    };
    let [mut on_time, mut late] = on_time_and_late(350_000, pending, |p| report(p, 12));
    let (want, got) = (next(&mut on_time), next(&mut late));
    assert_eq!(got, want);
    assert_eq!((got.0, got.1), (Action::Compact, "compacted"), "{}", got.2);
    assert_eq!(late.state.policy, on_time.state.policy);

    let mut p = Policy::default();
    pending(&mut p);
    report(&mut p, 8);
    late_reset(&mut p, MONDAY + 10 * MIN, MONDAY + 13 * MIN);
    assert_eq!(p, Policy { operator_at: Some(MONDAY + 10 * MIN), ..Policy::default() });
}

/// A ledger from before `marker_at` still reads. A late reset keeps a
/// `/wrap` in it, whose `wrapped_at` is when its marker was reported, and
/// clears a marker on a wrap the policy sent, which has no time of its own.
#[test]
fn a_late_reset_reads_a_marker_without_its_time() {
    for (trigger, kept) in [("wrap", true), ("idle", false)] {
        let old = format!(r#"{{"wrapped_at":{},"relay":true,"trigger":"{trigger}","marker":"relay: continue tasks=2 goal=none wrap={WRAP} head=e6bbfbdd"}}"#, MONDAY + 12 * MIN);
        let mut p: Policy = serde_json::from_str(&old).unwrap();
        late_reset(&mut p, MONDAY + 10 * MIN, MONDAY + 13 * MIN);
        assert_eq!((p.marker.is_some(), p.wrapped_at.is_some()), (kept, kept), "{trigger}");
    }
}

/// The clock is set back an hour after a session finished, or after a
/// `/wrap` was reported. Both are then dated in the future, and the
/// operator's next prompt still clears them, so the next due point pings.
#[test]
fn a_prompt_after_the_clock_is_set_back_clears_a_stop_and_a_wrap() {
    let marker = format!("relay: continue tasks=2 goal=none wrap={WRAP} head=e6bbfbdd");
    let mut finished = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    assert_eq!(finished.check_at(&cfg(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN).action, Action::Finish);
    let mut wrap = Session::on(OPUS, MONDAY, 350_000);
    wrapped(&mut wrap.state.policy, WrapOutcome::Transcript, "in the transcript".into(), None, Some(marker), MONDAY + 50 * MIN);
    for (name, s, c) in [("a stop", finished, cfg()), ("a /wrap", wrap, relay_on())] {
        let prompt = MONDAY - 10 * MIN;
        let mut back = Session::on(OPUS, prompt, 350_000);
        back.state.policy = s.state.policy;
        reset(&mut back.state.policy, prompt);
        let d = back.check_at(&c, Gate::Off, &carrying(Some(WRAP)), prompt + 50 * MIN);
        assert_eq!((d.action, d.state, d.count), (Action::Keepalive, "running", 1), "{name}: {d:?}");
    }
}

/// A check that was running when the operator prompted may send a wrap in a
/// later second than the prompt's. The mod submits no turn a prompt
/// overtook and reports the wrap unfinished, so it goes with the prompt's
/// reset: the keepalives go on, and a boundary may compact.
#[test]
fn a_reset_clears_a_wrap_a_running_check_sent_after_the_prompt() {
    for (c, name) in [(Config { max: 0, ..cfg() }, "handoff mode"), (Config { max: 0, ..relay_on() }, "relay, idle"), (Config { fill: Some(Fill { tokens: 860_000, window: 1_000_000, native_at: None }), ..relay_on() }, "relay, fill")] {
        let mut s = Session::on(OPUS, MONDAY, 350_000);
        let sent = MONDAY + 50 * MIN;
        let d = s.check_at(&c, Gate::Off, &site(), sent);
        assert_eq!(d.action, Action::Wrap, "{name}: {d:?}");
        wrapped(&mut s.state.policy, WrapOutcome::Unfinished, "a turn started before the wrap went in".into(), None, None, sent + 1);
        late_reset(&mut s.state.policy, sent - 1, sent + 2);
        s.turn(sent + MIN);
        let c = Config { max: 8, fill: None, ..c };
        let d = s.check_at(&c, Gate::Off, &site(), sent + 51 * MIN);
        assert_eq!((d.action, d.state, d.count, d.send_handoff), (Action::Keepalive, "running", 1, false), "{name}: {d:?}");
        let r = exit::record(&mut s.state.policy, judgement(Verdict::Compact, Sufficiency::Sufficient), Some(&handoff(WRAP)), &c, false, false, sent + 52 * MIN).unwrap();
        assert_eq!((r.moved, r.compact_refused), (Verdict::Compact, None), "{name}");
    }
}

/// A relay stop that a check read from a marker after the prompt goes with
/// the prompt's reset, and so does its wait on the operator.
#[test]
fn a_reset_clears_a_relay_stop_a_running_check_recorded_after_the_prompt() {
    let marker = format!("relay: stop decision tasks=2 goal=none wrap={WRAP} head=e6bbfbdd");
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    wrapped(&mut s.state.policy, WrapOutcome::Transcript, "in the transcript".into(), None, Some(marker), MONDAY + MIN);
    let d = s.check_at(&relay_on(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 3 * MIN);
    assert!(s.state.policy.wait.is_some() && s.state.policy.relay_stop.is_some(), "{d:?}");
    late_reset(&mut s.state.policy, MONDAY + 2 * MIN, MONDAY + 4 * MIN);
    assert_eq!((&s.state.policy.wait, &s.state.policy.stopped, &s.state.policy.relay_stop), (&None, &None, &None));
    s.turn(MONDAY + 4 * MIN);
    let d = s.check_at(&relay_on(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 54 * MIN);
    assert_eq!((d.action, d.state, d.count), (Action::Keepalive, "running", 1), "{d:?}");
}

/// Outside the keepalive hours an armed exit sends no ping, so it finishes
/// at the tick.
#[test]
fn outside_the_keepalive_hours_an_armed_exit_finishes() {
    let mut c = windows(&["daily 00:00-00:30"]);
    c.pending = Pending { agents: 1, ..Pending::default() };
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&c, Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Finish, "{d:?}");
    assert!(d.reason.contains("the keepalive hours have ended"), "{}", d.reason);
}

/// The mod's `--pending agents=N,shells=N,watchers=N`.
#[test]
fn pending_parses_the_mod_s_counts() {
    let counts = |s: &str| Given::parse(s).map(|g| g.counts);
    assert_eq!(counts("agents=2,shells=0,watchers=1"), Ok(Pending { awaiting: 0, agents: 2, shells: 0, watchers: 1 }));
    assert_eq!(counts("shells=3"), Ok(Pending { shells: 3, ..Pending::default() }));
    assert_eq!(counts(""), Ok(Pending::default()));
    assert!(!Pending::default().any());
    for bad in ["agents", "agents=x", "pets=1", "agents=1,agents=2", "agents=-1"] {
        assert!(Given::parse(bad).is_err(), "{bad}");
    }
}

/// Agents, shells and watchers the host does not name come from the last
/// Stop's record; a count the host gives wins, zero included.
#[test]
fn the_stop_s_record_fills_the_shells_and_watchers_the_host_left_out() {
    let bg = Background { shells: vec!["cargo test".into()], watchers: vec!["watch CI".into(), "watch logs".into()], agents: vec!["workflow: wave3".into()], at: 1, ..Background::default() };
    let g = Given::parse("agents=2").unwrap();
    assert_eq!(g.with(Some(&bg)), Pending { awaiting: 0, agents: 2, shells: 1, watchers: 2 }, "the host's agents win over the recorded ones");
    assert_eq!(g.with(None), Pending { agents: 2, ..Pending::default() });
    let g = Given::parse("shells=0").unwrap();
    assert_eq!(g.with(Some(&bg)), Pending { agents: 1, shells: 0, watchers: 2, ..Pending::default() });
    assert_eq!(Given::default().with(Some(&bg)), Pending { agents: 1, shells: 1, watchers: 2, ..Pending::default() });
}

/// A workflow the Stop listed running orchestrates agents: it keeps an
/// armed exit pinging as an agent does.
#[test]
fn a_recorded_workflow_keeps_an_armed_exit_pinging() {
    let mut c = cfg();
    let payload = r#"{"background_tasks":[{"id":"w1","type":"workflow","status":"running","description":"build","name":"wave3"}]}"#;
    c.pending = Given::default().with(crate::background::from_stop_payload(payload, MONDAY * 1000).as_ref());
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&c, Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Keepalive, "{d:?}");
    assert!(d.reason.contains("1 agent"), "{}", d.reason);
}

/// Where the host names no agents (its list could not be read), the
/// subagents, teammates and cloud sessions the Stop listed are agents in
/// flight; a count the host names still wins.
#[test]
fn recorded_subagents_teammates_and_cloud_sessions_count_where_the_host_names_no_agents() {
    let payload = r#"{"background_tasks":[
        {"type":"subagent","status":"running","description":"review"},
        {"type":"teammate","status":"running","description":"scout@crew"},
        {"type":"cloud session","status":"running","description":"port"}]}"#;
    let bg = crate::background::from_stop_payload(payload, MONDAY * 1000);
    assert_eq!(Given::default().with(bg.as_ref()).agents, 3);
    assert_eq!(Given::parse("agents=0").unwrap().with(bg.as_ref()).agents, 0, "the host's count wins");
    let mut c = cfg();
    c.pending = Given::default().with(bg.as_ref());
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&c, Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Keepalive, "{d:?}");
    assert!(d.reason.contains("3 agents"), "{}", d.reason);
}

/// A Stop that listed a running shell keeps the armed exit pinging with no
/// `--pending` from the host; one that listed nothing lets it finish.
#[test]
fn a_recorded_shell_pings_and_an_empty_record_finishes() {
    let stop = |payload: &str| {
        let mut c = cfg();
        c.pending = Given::default().with(crate::background::from_stop_payload(payload, MONDAY * 1000).as_ref());
        c
    };
    let shell = stop(r#"{"background_tasks":[{"id":"b1","type":"shell","status":"running","description":"suite","command":"cargo test"}]}"#);
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&shell, Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Keepalive, "{d:?}");
    assert!(d.reason.contains("1 shell"), "{}", d.reason);
    let empty = stop(r#"{"background_tasks":[]}"#);
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&empty, Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Finish, "{d:?}");
}

/// A compaction the boundary tool starts counts one relay once its resume
/// goes in. A failed one, or a resume report with none behind it, counts
/// nothing.
#[test]
fn a_boundary_compaction_counts_toward_max_relays() {
    let mut p = Policy::default();
    drained(&mut p, MONDAY);
    assert!(boundary_compacted(&mut p, None, MONDAY + MIN));
    assert_eq!((p.drained_at, p.trigger.as_deref()), (None, Some("boundary")));
    assert!(boundary_resumed(&mut p, MONDAY + 2 * MIN));
    assert_eq!(p.relays, 1);
    assert!(!boundary_resumed(&mut p, MONDAY + 3 * MIN), "one resume per compaction");
    boundary_compacted(&mut p, Some("a turn was running".into()), MONDAY + 4 * MIN);
    assert!(!boundary_resumed(&mut p, MONDAY + 5 * MIN));
    boundary_compacted(&mut p, None, MONDAY + 6 * MIN);
    reset(&mut p, MONDAY + 7 * MIN);
    assert!(!boundary_resumed(&mut p, MONDAY + 8 * MIN), "the operator's prompt came between");
    assert_eq!(p.relays, 0);
}

/// The status card's exit line: armed or finished, the rent paid, the
/// purchase price and the pings left.
#[test]
fn the_card_shows_the_exit_its_rent_purchase_and_pings_left() {
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let site = carrying(Some(WRAP));
    let c = awaiting(1);
    for at in [50, 100] {
        assert_eq!(s.check_at(&c, Gate::Off, &site, MONDAY + at * MIN).action, Action::Keepalive);
        s.turn(MONDAY + at * MIN);
    }
    s.check_at(&c, Gate::Off, &site, MONDAY + 102 * MIN);
    assert_eq!(
        exit::card_line(&s.state, MONDAY + 102 * MIN).unwrap(),
        format!("exit        armed · wrap {WRAP}, the judge said stop, the handoff is sufficient, own call stop, carried out stop · 2 pings rent $0.14 paid of $1.37 (a fresh start) · 17 pings left while something is pending, else it finishes at the next tick · the judge's reason: the release landed")
    );
    let lines = crate::card(&s.reading(), None, Some(&s.state.ledger(MONDAY + 102 * MIN)), MONDAY + 102 * MIN);
    assert!(lines.iter().any(|l| l.starts_with("exit        armed · ")), "{lines:?}");
    let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 150 * MIN);
    assert_eq!(d.action, Action::Finish);
    assert_eq!(
        exit::card_line(&s.state, MONDAY + 200 * MIN).unwrap(),
        format!("exit        finished 50m ago · wrap {WRAP}, the judge said stop, the handoff is sufficient, own call stop, carried out stop · 2 pings rent $0.14 paid of $1.37 (a fresh start) · your next prompt clears it · the judge's reason: the release landed")
    );
}

/// A boundary compaction reported while a relay wrap the policy sent still
/// waits for its answer is refused: the tick after it judges the wrap, and
/// does not read the compaction as a lost resume.
#[test]
fn a_boundary_compaction_during_a_pending_relay_wrap_is_not_a_lost_resume() {
    use super::relay::{filled, relay};
    let mut s = Session::new(MONDAY, 700_000);
    let d = s.check_at(&filled(relay(), 860_000), Gate::Off, &site(), MONDAY + MIN);
    assert_eq!(d.action, Action::Wrap, "{d:?}");
    let before = s.state.policy.clone();
    assert!(!boundary_compacted(&mut s.state.policy, None, MONDAY + 2 * MIN), "refused while the relay wrap waits");
    assert_eq!(s.state.policy, before, "a refusal records nothing");
    let d = s.check_at(&relay(), Gate::Off, &site(), MONDAY + 3 * MIN);
    assert_ne!(d.relay_stop.as_deref(), Some("resume lost"), "{d:?}");
    assert_eq!((d.action, d.state), (Action::None, "wrapped"), "{d:?}");
}

/// A stop exit on record keeps relay's fill path shut: pings on a session
/// stopped at a boundary grow its context, and no fill opens a wrap at the
/// hard line, or a drain past the drain point, over the judge's stop.
#[test]
fn an_armed_exit_opens_no_wrap_or_drain_on_fill() {
    use super::relay::{filled, relay};
    for tokens in [850_000, 900_000, 760_000, 849_999] {
        let mut s = judged_session(700_000, Verdict::Stop, Sufficiency::Sufficient);
        let d = s.check_at(&filled(relay(), tokens), Gate::Off, &carrying(Some(WRAP)), MONDAY + MIN);
        assert_eq!((d.action, d.state), (Action::None, "armed"), "{tokens}: {d:?}");
        assert_eq!((s.state.policy.wrapped_at, s.state.policy.trigger.as_deref()), (None, None), "{tokens}");
        // The tick still finishes by the bound.
        let d = s.check_at(&filled(relay(), tokens), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
        assert_eq!(d.action, Action::Finish, "{tokens}: {d:?}");
    }
    // With no exit the same fills drain and wrap, as before.
    let mut s = Session::on(OPUS, MONDAY, 700_000);
    assert_eq!(s.check_at(&filled(relay(), 760_000), Gate::Off, &site(), MONDAY + MIN).action, Action::Drain);
    let mut s = Session::on(OPUS, MONDAY, 700_000);
    assert_eq!(s.check_at(&filled(relay(), 860_000), Gate::Off, &site(), MONDAY + MIN).action, Action::Wrap);
}

/// With relay off and autocompact on, the default, the policy's idle path
/// does not run, and a stop exit still decides its ticks: nothing pending
/// and a sufficient handoff finish at the due point. A session with no exit
/// is off, as before. With keepwarm off the exit does nothing.
#[test]
fn a_stop_exit_runs_with_relay_off_and_autocompact_on() {
    for gate in [Gate::On, Gate::Unknown] {
        let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
        let site = carrying(Some(WRAP));
        let d = s.check_at(&cfg(), gate, &site, MONDAY + MIN);
        assert_eq!((d.action, d.state, d.next_at), (Action::None, "armed", Some(MONDAY + 50 * MIN)), "{gate:?}: {d:?}");
        let d = s.check_at(&cfg(), gate, &site, MONDAY + 50 * MIN);
        assert_eq!((d.action, d.state), (Action::Finish, "finished"), "{gate:?}: {d:?}");
        assert_eq!(s.state.pinged_at, None, "no ping went out");
        assert_eq!(d.exit.map(|x| x.state), Some("finished"));
    }
    // With keepalive false as well, the exit runs.
    let mut c = cfg();
    c.enabled = false;
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    assert_eq!(s.check_at(&c, Gate::On, &carrying(Some(WRAP)), MONDAY + 50 * MIN).action, Action::Finish);
    // No exit: the policy is off, and the check is the plain one's.
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    for at in [MIN, 50 * MIN, 51 * MIN] {
        let d = s.check_at(&cfg(), Gate::On, &carrying(Some(WRAP)), MONDAY + at);
        assert_eq!((d.action, d.state, d.policy, d.next_at), (Action::None, "off", false, Some(MONDAY + at + MIN)), "{d:?}");
        assert_eq!(d.exit, None);
    }
    // Keepwarm off: the exit does nothing.
    let mut c = cfg();
    c.keepwarm_on = false;
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&c, Gate::On, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!((d.action, d.state), (Action::None, "off"), "{d:?}");
    assert_eq!(d.exit.map(|x| x.state), Some("armed"));
}

/// With relay off and autocompact on, an exit with something pending pings
/// by the bound as the plain check's wakes do (`policy: false`), and each
/// ping's turn settles.
#[test]
fn a_stop_exit_with_relay_off_pings_while_something_is_pending() {
    let mut s = judged_session(350_000, Verdict::Stop, Sufficiency::Sufficient);
    let site = carrying(Some(WRAP));
    let c = awaiting(1);
    for (n, at) in [(1, 50), (2, 100)] {
        let d = s.check_at(&c, Gate::On, &site, MONDAY + at * MIN);
        assert_eq!((d.action, d.state, d.policy), (Action::Keepalive, "armed", false), "{d:?}");
        assert_eq!(d.exit.as_ref().map(|x| x.pings), Some(n));
        s.turn(MONDAY + at * MIN);
        let d = s.check_at(&c, Gate::On, &site, MONDAY + at * MIN + 2 * MIN);
        assert_eq!((d.action, d.next_at), (Action::None, Some(MONDAY + (at + 50) * MIN)), "the ping's turn landed: {d:?}");
    }
    assert!(!s.state.policy.pending);
}

/// With something pending, a context under the plain check's 50k floor is
/// no reason to finish: the bound decides, and a cache read of 45k is cheap.
#[test]
fn something_pending_under_fifty_k_pings_by_the_bound() {
    let mut s = judged_session(45_000, Verdict::Stop, Sufficiency::Sufficient);
    let d = s.check_at(&awaiting(1), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!((d.action, d.state), (Action::Keepalive, "armed"), "{d:?}");
    assert!(d.reason.contains("1 thread awaiting a reply"), "{}", d.reason);
    // Nothing pending and sufficient still finishes.
    let mut s = judged_session(45_000, Verdict::Stop, Sufficiency::Sufficient);
    assert_eq!(s.check_at(&cfg(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN).action, Action::Finish);
}

/// A session at 350k whose boundary the judge called `verdict` and the mod
/// carried out as `moved`.
fn moved_session(verdict: Verdict, moved: Verdict) -> Session {
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    let j = Judgement { moved, ..judgement(verdict, Sufficiency::Sufficient) };
    judged(&mut s.state.policy, j, Some(&handoff(WRAP)), MONDAY).unwrap();
    s
}

/// The move arms the exit, not the verdict: a judge's `compact` carried
/// out as `stop`, and a `doubt`, arm it and finish at the first due point;
/// a judge's `stop` carried out as `continue`, and a `compact`, arm
/// nothing and leave the tick to ping as today. The record keeps the
/// verdict beside the move.
///
/// References:
/// - ADR-418 item 12: the stop row arms the exit; compact and continue do
///   not.
#[test]
fn the_move_arms_the_exit_and_the_record_keeps_the_verdict() {
    let site = carrying(Some(WRAP));
    for (verdict, moved) in [(Verdict::Compact, Verdict::Stop), (Verdict::Doubt, Verdict::Doubt)] {
        let mut s = moved_session(verdict, moved);
        let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + MIN);
        let x = d.exit.unwrap();
        assert_eq!((x.state, x.verdict, x.moved), ("armed", verdict.as_str(), moved.as_str()), "{verdict:?} as {moved:?}");
        assert_eq!(s.check_at(&cfg(), Gate::Off, &site, MONDAY + 50 * MIN).action, Action::Finish, "{verdict:?} as {moved:?}");
    }
    for (verdict, moved) in [(Verdict::Stop, Verdict::Continue), (Verdict::Compact, Verdict::Compact)] {
        let mut s = moved_session(verdict, moved);
        assert!(!s.state.policy.exit.as_ref().unwrap().armed());
        let d = s.check_at(&cfg(), Gate::Off, &site, MONDAY + 50 * MIN);
        assert_eq!(d.action, Action::Keepalive, "{verdict:?} as {moved:?} arms nothing: {d:?}");
        let x = d.exit.unwrap();
        assert_eq!((x.state, x.verdict, x.moved), (moved.as_str(), verdict.as_str(), moved.as_str()));
    }
}

/// Recording the same wrap again replaces its record: a `compact` move,
/// then `stop` once no tasks remain, leaves one record, armed, with the
/// judge's `compact` kept.
#[test]
fn a_second_record_of_the_wrap_replaces_the_first() {
    let mut s = moved_session(Verdict::Compact, Verdict::Compact);
    let j = Judgement { moved: Verdict::Stop, reason: Some("no tasks remain".into()), ..judgement(Verdict::Compact, Sufficiency::Sufficient) };
    judged(&mut s.state.policy, j, Some(&handoff(WRAP)), MONDAY + MIN).unwrap();
    let b = exit::boundary(&s.state.policy).unwrap();
    assert_eq!(
        b,
        exit::Boundary { wrap: WRAP.into(), verdict: "compact", handoff: "sufficient", own: "stop", moved: "stop", reason: Some("no tasks remain".into()) }
    );
    assert!(s.state.policy.exit.as_ref().unwrap().armed());
}

/// A ledger from before the move was recorded reads its move as the
/// verdict, and a new record writes the move under `move`.
#[test]
fn a_ledger_without_a_move_reads_the_verdict_as_the_move() {
    let old = format!(r#"{{"wrap_id":"{WRAP}","verdict":"stop","handoff":"sufficient","own":"stop","judged_at":1,"path":"{HANDOFF}"}}"#);
    let e: exit::Exit = serde_json::from_str(&old).unwrap();
    assert_eq!((e.moved, e.carried(), e.armed()), (None, Verdict::Stop, true));
    let s = moved_session(Verdict::Compact, Verdict::Stop);
    let v = serde_json::to_value(s.state.policy.exit.as_ref().unwrap()).unwrap();
    assert_eq!((v["verdict"].as_str(), v["move"].as_str()), (Some("compact"), Some("stop")), "{v}");
}

/// A resume after a boundary compaction keeps the boundary's record, which
/// armed nothing, and an armed record does not outlive a resume.
#[test]
fn a_resume_keeps_a_record_that_armed_nothing() {
    let mut s = moved_session(Verdict::Compact, Verdict::Compact);
    assert!(boundary_compacted(&mut s.state.policy, None, MONDAY + MIN));
    assert!(boundary_resumed(&mut s.state.policy, MONDAY + 2 * MIN));
    assert_eq!(exit::boundary(&s.state.policy).map(|b| b.moved), Some("compact"));
    let mut s = moved_session(Verdict::Stop, Verdict::Stop);
    assert!(boundary_compacted(&mut s.state.policy, None, MONDAY + MIN));
    assert!(boundary_resumed(&mut s.state.policy, MONDAY + 2 * MIN));
    assert_eq!(s.state.policy.exit, None);
}

/// A boundary's `doubt` sends the handoff on the relay stop's route, with
/// a `handoff:` line that names the boundary judge and its reason. Only
/// with relay on does the line say the relay stopped, and in a turn the
/// operator's prompt started it does not say the operator was away.
#[test]
fn a_doubt_route_reads_like_the_relay_stop_s() {
    use super::relay::relay;
    let site = site();
    let r = doubt_route(&relay(), &site, Some("the plan  is unclear"), false, MONDAY);
    assert!(r.handoff.starts_with("handoff: continuation prompt from "), "{}", r.handoff);
    assert!(r.handoff.ends_with(" while its operator was away. The relay stopped: the boundary judge said doubt, the plan is unclear."), "{}", r.handoff);
    assert_eq!(r.to, site.operator, "an empty wrap_to falls back to the operator");
    let r = doubt_route(&relay(), &site, None, false, MONDAY);
    assert!(r.handoff.ends_with(" The relay stopped: the boundary judge said doubt."), "{}", r.handoff);
    let r = doubt_route(&cfg(), &site, Some("the plan is unclear"), false, MONDAY);
    assert!(r.handoff.ends_with(" while its operator was away. The boundary judge said doubt, the plan is unclear."), "{}", r.handoff);
    assert!(!r.handoff.contains("relay"), "relay off: {}", r.handoff);
    let r = doubt_route(&cfg(), &site, None, true, MONDAY);
    assert!(r.handoff.ends_with(" at 00:00. The boundary judge said doubt."), "{}", r.handoff);
    assert!(!r.handoff.contains("away"), "the operator prompted this turn: {}", r.handoff);
}

/// A ledger from before wave 4 with a `doubt` verdict and no move armed
/// nothing then, since only a stop armed, and reads as arming nothing now.
#[test]
fn an_old_doubt_record_without_a_move_arms_nothing() {
    let old = format!(r#"{{"wrap_id":"{WRAP}","verdict":"doubt","handoff":"sufficient","own":"stop","judged_at":1,"path":"{HANDOFF}"}}"#);
    let e: exit::Exit = serde_json::from_str(&old).unwrap();
    assert_eq!((e.moved, e.arms(), e.armed()), (None, false, false));
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    s.state.policy.exit = Some(e);
    let d = s.check_at(&cfg(), Gate::Off, &carrying(Some(WRAP)), MONDAY + 50 * MIN);
    assert_eq!(d.action, Action::Keepalive, "pings as today: {d:?}");
    let e: exit::Exit = serde_json::from_str(&old.replace(r#""verdict":"doubt""#, r#""verdict":"doubt","move":"doubt""#)).unwrap();
    assert!(e.armed(), "a recorded doubt move arms");
}

/// `judged` for a judge's `verdict` with the mod's `moved`, recorded
/// through [`exit::record`] under `c`.
fn record_move(p: &mut Policy, verdict: Verdict, moved: Verdict, c: &Config, operator_turn: bool) -> exit::Recorded {
    let j = Judgement { moved, ..judgement(verdict, Sufficiency::Sufficient) };
    exit::record(p, j, Some(&handoff(WRAP)), c, operator_turn, false, MONDAY).unwrap()
}

/// With room for a resume, a compact is recorded as asked, arms nothing,
/// and names no reason against its resume.
#[test]
fn a_compact_with_room_is_recorded_as_compact() {
    use super::relay::relay;
    let mut p = Policy::default();
    let r = record_move(&mut p, Verdict::Compact, Verdict::Compact, &relay(), false);
    assert_eq!(r, exit::Recorded { moved: Verdict::Compact, compact_refused: None, no_resume: None });
    assert!(!p.exit.as_ref().unwrap().armed());
    assert_eq!((p.stopped.as_deref(), p.relay_stop.as_deref()), (None, None));
}

/// A compaction runs whatever the relay setting says: relay off, the relay
/// stopped, `max_relays` reached, unread settings and the operator in the
/// turn each record the compact as asked, arm nothing, and say why no
/// resume follows it. Only the resume counts a relay, so the cap drops the
/// resume and keeps the compaction.
///
/// References:
/// - ADR-418 §10: the `max_relays` cap ends the chain.
/// - ADR-418 §13 (amended 2026-12-03): a compaction runs whatever the
///   relay setting says; a resume follows only with relay on, the operator
///   not in the turn, tasks open and room under `max_relays`.
#[test]
fn a_compact_without_a_resume_still_compacts_and_says_why() {
    use super::relay::relay;
    let compacts = |p: &mut Policy, c: &Config, operator_turn: bool| {
        let r = record_move(p, Verdict::Compact, Verdict::Compact, c, operator_turn);
        assert_eq!((r.moved, r.compact_refused.as_deref()), (Verdict::Compact, None), "{r:?}");
        assert!(!p.exit.as_ref().unwrap().armed(), "a compaction arms nothing");
        assert_eq!(exit::boundary(p).map(|b| (b.verdict, b.moved)), Some(("compact", "compact")));
        r.no_resume.unwrap()
    };
    // The relay stopped on `relay: stop decision`.
    let mut p = Policy { relays: 1, ..Policy::default() };
    assert!(stopped_by_agent(&mut p, "decision", "which database", &cfg(), MONDAY));
    assert_eq!(compacts(&mut p, &relay(), false), "the relay stopped: decision");
    // Five self-relays since the operator's prompt.
    let mut p = Policy { relays: 5, ..Policy::default() };
    assert_eq!(compacts(&mut p, &relay(), false), "max_relays reached");
    assert_eq!(p.relays, 5, "a compaction counts no relay");
    let mut p = Policy { relays: 4, ..Policy::default() };
    assert_eq!(record_move(&mut p, Verdict::Compact, Verdict::Compact, &relay(), false).no_resume, None, "4 of 5 has room");
    // The operator's prompt started this turn, relay on or off.
    assert_eq!(compacts(&mut Policy::default(), &relay(), true), "the operator is in this turn");
    assert_eq!(compacts(&mut Policy::default(), &cfg(), true), "the operator is in this turn");
    // Relay off, or its settings unread.
    assert_eq!(compacts(&mut Policy::default(), &cfg(), false), "relay is off");
    let unread = Config { settings_ok: false, ..relay() };
    assert_eq!(compacts(&mut Policy::default(), &unread, false), "the mods.attend settings could not be read");
    // Relay on with keepwarm off: no tick carries a relay out.
    let mut p = Policy::default();
    let j = Judgement { moved: Verdict::Compact, ..judgement(Verdict::Compact, Sufficiency::Sufficient) };
    let r = exit::record(&mut p, j, Some(&handoff(WRAP)), &relay(), false, true, MONDAY).unwrap();
    assert_eq!((r.moved, r.no_resume.as_deref()), (Verdict::Compact, Some("keepwarm is off, so no tick carries a relay out")));
}

/// A relay a doubt stopped refuses a compaction while the operator is
/// away, recorded as stop, which arms. In the operator's turn it refuses
/// nothing: the compaction runs, with no resume. The operator's prompt
/// clears the stop, so a later compact in the next absence runs too.
///
/// References:
/// - ADR-418 item 11: in relay mode, `doubt` becomes `relay: stop doubt`.
/// - ADR-418 §13 (amended 2026-12-03): a doubt keeps its rows.
#[test]
fn a_doubt_stopped_relay_refuses_a_compact_only_with_the_operator_away() {
    use super::relay::relay;
    let doubted = || {
        let mut p = Policy::default();
        record_move(&mut p, Verdict::Doubt, Verdict::Doubt, &relay(), false);
        assert_eq!(p.relay_stop.as_deref(), Some("doubt"));
        p
    };
    let mut away = doubted();
    let r = record_move(&mut away, Verdict::Compact, Verdict::Compact, &relay(), false);
    assert_eq!(r, exit::Recorded { moved: Verdict::Stop, compact_refused: Some("the relay stopped: doubt".into()), no_resume: None });
    assert!(away.exit.as_ref().unwrap().armed());
    let mut here = doubted();
    let r = record_move(&mut here, Verdict::Compact, Verdict::Compact, &relay(), true);
    assert_eq!(r, exit::Recorded { moved: Verdict::Compact, compact_refused: None, no_resume: Some("the operator is in this turn".into()) });
    assert!(!here.exit.as_ref().unwrap().armed());
    // The operator's prompt clears the stop.
    let mut back = doubted();
    reset(&mut back, MONDAY + MIN);
    assert_eq!(record_move(&mut back, Verdict::Compact, Verdict::Compact, &relay(), false).moved, Verdict::Compact);
}

/// A relay wrap on record owns the turn end's one compaction, so a
/// boundary compact is refused: with the operator away it is recorded as
/// stop, which arms; in the operator's turn as continue, which does not.
///
/// References:
/// - ADR-418 §13 (amended 2026-12-03): the exit is not armed in the
///   operator's turn.
#[test]
fn a_compact_while_a_relay_wrap_waits_is_refused() {
    use super::relay::{filled, relay};
    for (operator_turn, moved, arms) in [(false, Verdict::Stop, true), (true, Verdict::Continue, false)] {
        let mut s = Session::new(MONDAY, 700_000);
        assert_eq!(s.check_at(&filled(relay(), 860_000), Gate::Off, &site(), MONDAY + MIN).action, Action::Wrap);
        let r = record_move(&mut s.state.policy, Verdict::Compact, Verdict::Compact, &relay(), operator_turn);
        assert_eq!(r, exit::Recorded { moved, compact_refused: Some("a relay wrap is pending".into()), no_resume: None });
        assert_eq!(s.state.policy.exit.as_ref().unwrap().armed(), arms, "operator_turn {operator_turn}");
    }
}

/// A doubt with relay on stops the relay as `relay: stop doubt` does, so a
/// later boundary in the same absence cannot compact. The mod sends the
/// doubt's handoff itself, so the next check hands nothing over again. A
/// doubt with relay off stops nothing.
///
/// References:
/// - ADR-418 item 11: in relay mode, `doubt` becomes `relay: stop doubt`.
#[test]
fn a_doubt_with_relay_on_stops_the_relay_and_a_later_compact_is_refused() {
    use super::relay::relay;
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    let r = record_move(&mut s.state.policy, Verdict::Doubt, Verdict::Doubt, &relay(), false);
    assert_eq!(r, exit::Recorded { moved: Verdict::Doubt, compact_refused: None, no_resume: None });
    let p = &s.state.policy;
    assert_eq!(p.relay_stop.as_deref(), Some("doubt"));
    assert_eq!(p.stopped.as_deref(), Some("the boundary judge said doubt, the release landed"));
    let d = s.check_at(&relay(), Gate::Off, &carrying(Some(WRAP)), MONDAY + MIN);
    assert!(!d.send_handoff, "the mod sent the doubt's handoff already: {d:?}");
    assert_eq!(
        relay_line(&s.state.policy, &relay()),
        "relay       stopped: the boundary judge said doubt, the release landed; your next prompt starts it again"
    );
    let j = Judgement { wrap_id: "20261127T1000Z-3f9a1c2e".into(), ..judgement(Verdict::Compact, Sufficiency::Sufficient) };
    let later = Handoff { wrap_id: Some(j.wrap_id.clone()), ..handoff(WRAP) };
    let r = exit::record(&mut s.state.policy, j, Some(&later), &relay(), false, false, MONDAY + 2 * MIN).unwrap();
    assert_eq!(r, exit::Recorded { moved: Verdict::Stop, compact_refused: Some("the relay stopped: doubt".into()), no_resume: None });
    assert!(s.state.policy.exit.as_ref().unwrap().armed(), "the stop arms");
    let mut p = Policy::default();
    record_move(&mut p, Verdict::Doubt, Verdict::Doubt, &cfg(), false);
    assert_eq!((p.stopped, p.relay_stop), (None, None), "relay off stops no relay");
}

/// The relay stop a doubt records does not end its armed exit's wait: the
/// exit runs whatever relay says, so a thread awaiting a reply keeps it
/// pinging by the bound.
///
/// References:
/// - ADR-418 item 11: a question awaiting an answer keeps the session warm
///   up to the price of a fresh start.
#[test]
fn a_doubt_with_relay_on_pings_while_a_reply_is_awaited() {
    use super::relay::relay;
    let mut s = Session::on(OPUS, MONDAY, 350_000);
    record_move(&mut s.state.policy, Verdict::Doubt, Verdict::Doubt, &relay(), false);
    let c = Config { pending: Pending { awaiting: 1, ..Pending::default() }, ..relay() };
    let seen = ride(&mut s, &c, &carrying(Some(WRAP)), MONDAY);
    assert_eq!(count(&seen, Action::Keepalive), 19, "{seen:?}");
    assert_eq!(seen.last().map(|x| x.0), Some(Action::Finish), "{seen:?}");
}

/// The resume after a boundary compaction keeps the relay's escape and
/// asks for `/wrap boundary` at the next boundary.
#[test]
fn the_boundary_resume_keeps_the_relay_s_escape() {
    let r = boundary_resume_text(std::path::Path::new(HANDOFF), 2, 5);
    assert!(r.starts_with("relay: the conversation was compacted at a work boundary; this is relay 2 of 5 since the operator's last prompt. "), "{r}");
    assert!(r.contains(&format!("Read {HANDOFF}.")), "{r}");
    assert!(r.contains("then start its DO NEXT"), "{r}");
    assert!(r.contains("end your reply with one line, relay: stop decision or relay: stop doubt, followed by the reason"), "{r}");
    assert!(r.ends_with("At the next boundary, where a piece of work lands, run /wrap boundary."), "{r}");
}
