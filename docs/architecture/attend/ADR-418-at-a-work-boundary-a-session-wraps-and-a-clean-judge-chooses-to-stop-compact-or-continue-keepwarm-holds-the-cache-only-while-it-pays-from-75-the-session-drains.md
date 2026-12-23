---
contract: adr/v1
kind: decision
verb: change
capability: attend
basis:
  - upstream: "Claude API pricing page (platform.claude.com/docs/en/about-claude/pricing), read 2026-11-27: Claude Opus 5.5 is $4 per million input tokens, $8 for a one-hour cache write (2x input), $0.20 for a cache hit or refresh (0.05x input) and $20 for output; Claude Haiku 5.5 is $0.10 input and $0.50 output per million tokens for prompts up to 100,000 tokens, and five times that above"
  - upstream: "Claude Code 2.1.304's bundled mod types, as read for the relevance judge's Claude Code engine: `$.model.complete` runs one text completion through the session's own API client and credentials, with no tools, no history and no system prompt beyond the CLI's identity block and `request.system`; it takes `model` as an alias such as `haiku`; `$.model.fork` instead runs over the session's own transcript"
  - evidence: "tools/sensor-keepwarm/src/lib.rs: the keepwarm wake fires at a fixed 50 idle minutes (PING_AFTER_SECS); its price table matches a model id by the first family name it contains, so `claude-opus-5-5` matches the `opus-5` row and is priced at a $0.50 cache read and a $10 one-hour write, the Opus 5 prices, a write-to-read ratio of 20 where Opus 5.5's list prices give 40"
  - evidence: "plugins/attend/types/index.d.ts: the attend mod sees `session.end` as an event with a reason; the design discussion of 2026-11-27 found no mod action that ends a session or marks it finished for peers"
  - evidence: "The operator's session on the morning of 2026-11-27: an idle session at a clean stopping point after the ways 1.57.1 release showed one keepwarm wake after another, each a cache read of the whole context, with no one using the session"
  - evidence: "The relay of 2026-11-27: a code reviewer and a CI watcher, dispatched as subagents before the wrap, delivered their reports after the compaction, and the resumed session went on from them"
  - evidence: "The design page this record was drawn from (claude.ai artifact 6gjJNpvV8EF2XWXKuRR5ge, 2026-11-27): its script holds the price model behind the performance curves; this record's figures are recomputed from that model by a throwaway generator with the same constants"
  - precedent: ADR-417
  - precedent: ADR-414
  - precedent: ADR-182
  - precedent: ADR-708
  - evidence: 'Probe of 2026-11-27 on ending a session: Claude Code 2.1.332 bundled mod types (plugin-authoring/types/claude-code.d.ts) have no call that ends, exits or detaches a session; attend treats a session as alive while its Claude Code process runs and records no finished state (attend-presence alive, sensor-peers discover_peers, send.rs SenderExited)'
  - evidence: 'Probe of 2026-11-27 on the size of a fresh start: 330 main-session transcripts across 73 projects, deduplicated by message id, excluding claude -p runs, teammate sessions and scratch projects; in the 75 sessions that started from a handoff the context at the first edit had a median of 171k tokens'
agent:
  name: Claude
  model: claude-opus-5-5
amends:
  - ADR-417#Decision
considered:
  - operator: aaronsb
    said: "allowing an agent a tool use to orchestrate their own wrap-compact-handoff if they're at a boundry of work, (like this one, where we've finished with a release)"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "the goal is to minimize the state of cache miss, while staying intentional in the handoff."
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "in the 'exit scenario' where the agent elects to stop, they always need to write a handoff, since that's the way to pick up later in a new session"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "what about a clean agent, given the wrap output? I'm trying to get a low biased determination for the call"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "the judgement agent needs to know not to pick up the work though"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "I'll be honest the bands for me are a guess. they're a hedge against increasingly expensive context length vs the cost of 'starting clean'. I am trying to avoid placing my bias of day/night routine into it too. it should run on it's own. but the judge needs to consider open questions for the operator, but not just throw hands up at the first 'the operator isn't around to answer a question' either."
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "to me, I get the maximal amount of agent capability all the way up to about the 80 percent mark in most cases"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "so a relay at 80 percent would be ideal, and setting it at 75 percent gives us that 5 percent 'late handoff'"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "maybe the actual metric is keepalive vs current context. it's less expensive to keepalive at 50 percent several times than to keepalive at 70 percent the same count of times."
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "I nearly never reload a cold session with a lot of context like 500k. this is why I'm trying to 'trap' all the exit conditions with a wrap, so it's just a matter of re-reading wrap which is usually sufficient"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "a cold reload is used if there was a failure, or I couldn't return, or it was really that important to get all the details back"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "we need to be able to have wiggle room the other way, favoring the completion of work or task. if we begin thinking about it at 75 percent, but we have to continue things along until we are at 85 percent, an 85 percent wrap and compact with completion of work is better than 75 percent wrap and compact when the work is dangling."
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "this favors the pattern of mostly delgating work to subagents and allowing them to work, and the main agent's wrap-compact-relay flow favors getting context back from the agents and acting as the supervisory role. in certain conditions, we can also favor two claudes that work together through attend, but I am not sure if we want to add that to this consideration right now"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "I'd like these graphics to make their way into an adr … as well as the narrative like you wrote too"
    via: operator in session, 2026-11-27, design discussion after the ways 1.57.1 release
  - operator: aaronsb
    said: "I accept this - we can use the same judge interface we use for disclosing a way too"
    via: operator in session, 2026-11-27, after reviewing ADR-418 and its four figures
    covers: [settings, judge-model, first]
  - operator: aaronsb
    said: "perhaps the judge interface gets different judgement profiles - a ways disclosure and continuance profile. we can specify the models just the same, but they're not tied to each other"
    via: operator in session, 2026-11-27, refining the earlier answer on the judge's profile
    covers: [judge-model]
  - operator: aaronsb
    said: "keep the key"
    via: "operator in the coordinating session's chat, 2026-11-27, answering decision 1 of issue #1400, whether the continuance model stays at gate.profiles.<engine>.judgements.continuance.model"
    covers: [judge-model]
  - operator: aaronsb
    said: "yes, everywhere"
    via: "operator in the coordinating session's chat, 2026-11-27, answering decision 5 of issue #1400, whether the boundary tool registers in every session, offering stop and continue only with relay off"
  - operator: aaronsb
    said: "1. Yes [the boundary tool registers in interactive sessions only, and not in a claude -p run or an SDK session]"
    via: the operator in chat with the coordinating session, 2026-11-28, after asking what non-interactive means; relayed verbatim by the coordinator
  - operator: aaronsb
    said: "2. Yes [a doubt that comes from no verdict, because the brief failed, the judge fell back or its reply did not parse, arms the exit and sends the handoff but never compacts]"
    via: the operator in chat with the coordinating session, 2026-11-28, after asking what non-interactive means; relayed verbatim by the coordinator
status: accepted
date: 2026-11-27
deciders:
  - aaronsb
related:
  - ADR-165
  - ADR-196
  - ADR-610
---

# ADR-418: At a work boundary a session wraps and a clean judge chooses to stop, compact or continue; keepwarm holds the cache only while it pays; from 75% the session drains

## Summary

- **Decided:** When a piece of work lands, the working agent calls a tool that the attend mod registers. The call runs the wrap, which writes the handoff, and the mod then sends the handoff and the conditions it measures to the judge: a clean model call through the same judge interface that decides which ways are disclosed, under its own judgement profile, `continuance`, beside the `disclosure` profile. Each profile names its own model, and neither follows the other. The judge returns `stop`, `compact`, `continue` or `doubt`, and says whether the handoff is enough to start fresh from. A stop arms an exit: keepwarm pings only while something is pending or the session holds detail the handoff lacks, and only while the pings cost less than whatever would replace the session. Otherwise the first keepwarm tick lets the cache lapse, and attend marks the session finished for its peers; the Claude Code process keeps running, because no mod call can end it. From 75% of the window the session drains: it starts nothing new, finishes the work in flight, and wraps at the next boundary. Only at a hard line, proposed at 85%, does the mod wrap mid-work. This amends the relay mode: `relay_at_pct` becomes the drain point, a new `hard_at_pct` marks the mid-work wrap, the judge is the independent check the relay mode deferred, and the idle path gains the armed exit.
- **Trades away:** a model call at every boundary, which costs little but can be wrong, and a wrap at every boundary even when the session carries on. The drain spends context between 80% and 85%, past where the operator sees the agent's capability hold, to finish work instead of leaving it dangling. A session that stops lets its cache lapse, so an operator who returns after the exit starts fresh from the handoff or pays a cold reload. The bands are the operator's observation, not a measurement. The price of a fresh start (171k tokens) is a median over past sessions, and one successor can read far more before its first edit. The design rests on early-access mod calls (`$.model.complete`, tool registration) and on a finished mark in attend that is not built yet.
- **One-way?** No. Reversible: the bands are settings, the tool, the judge and the armed exit are mod code, and relay mode stays off by default. A stop deletes nothing: the transcript stays on disk, and `claude --resume` brings the session back.
- **Probes:** *Confident (settings):* `relay_at_pct` keeps its 75 but now means "start draining", and a new setting, `hard_at_pct`, proposed at 85, is where the session wraps mid-work. Lean: yes. *Not confident (judge-model):* the judge runs on Claude Haiku 5.5: a different model from the working agent, about a tenth of a cent for a brief of ten thousand tokens, and answering from a closed set of verdicts. Lean: Haiku 5.5; the alternative is the working agent's own model in a clean call, which reads more carefully but shares more of the working agent's habits. *Not confident (first):* what ships first is two probes: whether the mod can mark a session finished for its peers, and the measured size of a fresh start. Lean: yes; the alternative is to build the tool and the judge first on the 100k estimate. *Answered 2026-11-27:* the operator accepted the record and the leans on settings and first, and settled judge-model differently: the judge uses the same interface as way disclosure, under a `continuance` judgement profile of its own beside the `disclosure` profile, each naming its model independently.
- **Open:** where the hard line can sit under Claude Code's own compaction point, whether the price ratio holds under a subscription, and two Claudes working together through attend, which stays deferred (Open questions).
- **Inversion:** at one end, every session stays warm until the operator returns and pays a cache read of its whole context every 50 minutes. At the other end, every session ends at its first boundary and the next one always starts fresh from the handoff. This record sits between them: what is pending, and the price of the pings against the price of a replacement, decide how long a stopped session stays warm, and a clean judge, not the working agent, makes the call. A third answer outside that framing, two sessions handing work to each other through attend, is deferred.

> Edited 2026-11-27: the two probes this record left open ran on 2026-11-27 (Probe findings). Decided read: "Otherwise the first keepwarm tick lets the cache lapse and marks the session finished." Trades away read: "and the price of a fresh start (100k tokens) is an estimate. The design rests on early-access mod calls (`$.model.complete`, tool registration) and on a way to mark a session finished that does not exist yet."

> Settled 2026-11-27 in the build: Trades away calls the finished mark in attend not built yet, and the build has it (Open questions, item 1).

## Context

A wrap closes a stretch of work: it squares the task list and writes a handoff, `.claude/handoff.wrap.md`, that a later session can pick the work up from. The relay mode follows a wrap with a compaction on that handoff and a turn that resumes the work. It wraps at a fixed context fill, 75% by default, whatever the work is doing at that moment. The keepalive path keeps an idle session's prompt cache warm with a one-word turn every 50 idle minutes, up to a count, and then asks for a wrap.

> Note 2026-12-15: in gen2 each session writes its own handoff to `$XDG_STATE_HOME/agent-ways/handoffs/<project-key>/<member-id>.md`, so two sessions in one project keep separate handoffs and a session of any harness finds them (ADR-519 item 1). The handoff path `.claude/handoff.wrap.md` in this record is gen1's. Edited the same day: the note first named `.agents/handoffs/<member-id>.md`, which ADR-519 item 1 gave up for the state folder.

On the morning of 2026-11-27 an idle session showed keepwarm wake after keepwarm wake. Each wake is a cache read of the whole context, paid to keep warm a session that nobody was using. The work had reached a clean stopping point after a release, so a wrap and an exit would have been enough to pick up and keep going.

The operator rarely reloads a cold session that carries a lot of context. A new session that re-reads the wrap is usually enough. A cold reload is the insurance, used when something failed, when the operator could not get back in time, or when getting every detail back really matters. The aim is therefore to trap every way a session can end with a wrap, so that the next session starts by reading it, and to pay for as few cache misses as possible while every pickup starts from a handoff written on purpose.

A first draft of this design used fixed fill bands. Those bands were a guess at the trade between a growing context and a clean start. This record works the trade out from list prices and from what is pending, with no daily routine built in, and keeps fill bands only where the operator's observation of capability sets them.

## Decision

### 1. The rule

- **Wrap at every boundary.** A boundary is the moment a piece of work lands: a merge, a release, a closed task with nothing in flight behind it. The session wraps there even when it carries on. The cache stays warm while something is pending, or while the session holds detail the handoff lacks. Otherwise the session exits. The handoff always says how to reload the session cold.
- **From 75%, drain.** The session starts nothing new, finishes the work in flight, and wraps at the next boundary. It wraps mid-work only at 85%.

### 2. What the context fill decides

The figure below shows the bands across the window: the agent's capability holds to about 80%, the drain runs from 75% to 85%, and the hard line at 85% is the only place the session wraps mid-work.

![Strip graph of context fill from 0 to 100 percent in three rows. Agent capability: full capability up to about 80 percent, the operator's observation; workable from 80 to 85; past 85 Claude Code compacts on its own. At a work boundary: below 75 percent the session wraps, then a clean judge chooses stop, compact or continue, and what is pending and the prices decide how long to stay warm; from 75 to 85 percent the session drains and wraps at the boundary. Mid-work: below 75 percent the session keeps working, with agents carrying the focal work and the main session supervising; from 75 to 85 it drains, finishing work and collecting reports; at the 85 percent hard line it wraps mid-work.](figures/ADR-418-fill-bands.svg)

- **75% is where the session starts thinking about the wrap, not where the wrap must happen.** During the drain the session starts nothing new, lets the work in flight finish, collects its agents' reports, and wraps at the next boundary. A wrap at 85% with the work complete is better than a wrap at 75% with the work dangling.
- **The hard line.** At 85% the mod wraps mid-work, as the relay mode wraps at its threshold today. The hard line has to sit below the point where Claude Code compacts on its own. The mod reads that point from the session's settings and does not assume it.
- **The settings.** The relay mode's settings change as follows:

  | Key | Today | Proposed |
  |---|---|---|
  | `relay_at_pct` | 50 to 95, default 75: the mod submits the relay's wrap at this fill | same range and default: the drain starts here |
  | `hard_at_pct` | none | new, proposed default 85: the mod wraps mid-work here; it sits above `relay_at_pct` and below Claude Code's own compaction threshold, with room for the wrap |
  | `max_relays` | 0 to 50, default 5 | unchanged; a compaction the agent starts through the tool counts toward it |

### 3. Every exit finds a wrap

Some exits can run a wrap when they happen. Others cannot, because nothing runs a model at that moment. Those rely on the last boundary wrap, which is why a session wraps at every boundary even when it carries on.

| Exit | Can a wrap run there? | Covered by |
|---|---|---|
| idle, at a keepwarm tick | yes | the armed exit; the wrap already ran at the boundary |
| the drain, 75% to 85% | yes | the wrap at the next boundary, or mid-work at 85% |
| Claude Code's own compaction past the hard line | barely | the PreCompact hook, which checks for a fresh handoff |
| terminal closed, `/exit`, `/clear`, a crash | no | the last boundary wrap only |

### 4. What carries the work through a compaction

The handoff on disk is the backstop: it survives a compaction, a restart and a crash, and reading it costs no cold reload of the old context. It is not the only carrier. A compaction keeps the Claude Code process, so whatever lives in the process comes through as well.

| Carrier | Through a compaction | Through a restart |
|---|---|---|
| the handoff on disk | yes | yes |
| the task list | yes | carried forward to a resumed session |
| subagents in flight | yes, and they report back after it | no, they end with the process |
| the transcript | on disk | only as a cold reload |

The relay of 2026-11-27 showed this working: a code reviewer and a CI watcher, dispatched before the wrap, delivered their reports after the compaction, and the work went on from them. The design therefore favors delegation. Subagents hold the focal work in their own contexts. The main session supervises: it briefs, collects reports and merges, and it holds reports, not diffs. Its context grows slowly, its compaction loses little, and the work it handed out comes through the compaction in the agents doing it.

Agents in flight therefore block a stop, because exiting ends them. They do not block a compaction, which they come through.

### 5. The numbers

Claude API list prices for Claude Opus 5.5 are $4 per million input tokens, $0.20 for a cache read (0.05 times input), and $8 for a cache write with the one-hour lifetime (2 times input). Keepwarm's 50-minute tick keeps a one-hour cache alive, so a ping costs one cache read of the whole context plus a few output tokens, and a cold start pays the write price on whatever it writes.

| Context | Per ping | Cold reload of this context | Pings before a fresh start is cheaper |
|---|---|---|---|
| 200k (20%) | $0.04 | $1.60 | 34 (about 28 h) |
| 350k (35%) | $0.07 | $2.80 | 20 (about 16 h) |
| 500k (50%) | $0.10 | $4.00 | 14 (about 11 h) |
| 700k (70%) | $0.14 | $5.60 | 10 (about 8 h) |

The last column takes a fresh start to be 171k tokens: the median context of a session started from a handoff when it made its first edit, holding the system prompt, the tools and ways, the handoff, and what the successor read before that edit. Written at the one-hour price, 171k tokens cost about $1.37. A write costs 40 times a read, so the rule fits on one line:

```
pings worth paying = 40 × (the price of whatever replaces this session ÷ current context)
```

This is the ski-rental rule, named for the choice between renting skis each day and buying a pair: keep paying rent while the rent paid stays under the purchase price, then buy. Here the rent is a ping and the purchase is whatever replaces the session. The rule needs no forecast of when the operator returns, and it never costs more than twice the best choice made with hindsight. What replaces the session sets the purchase price, and the judge's answer on the handoff chooses it (item 10).

> Edited 2026-11-27: the size of a fresh start was measured on 2026-11-27 from 330 main-session transcripts (Probe findings). The paragraph read: "The last column assumes that a fresh start writes about 100k tokens: the system prompt, the tools and ways, the handoff, and what the successor re-reads before its first edit, about $0.80. That figure is an estimate to measure." The last column read 20 (about 17 h), 11 (about 9 h), 8 (about 6.7 h) and 6 (about 4.8 h).

> Settled 2026-11-28 in the build (issue #1415): waiting on the operator is pending, and the bound decides once whether to hold for it. A relay stop on a decision or on doubt, from its wrap marker or a resumed turn's stop line, a boundary `doubt`, and a boundary `stop` whose handoff lists a decision with `reversible: no` wait on the operator. When attend records the stop, keepwarm works out when the operator is likely back: the stop plus `mods.attend.continuity.operator_horizon`, 10 hours by default. Where the zone is known, the local night, from midnight to `mods.attend.continuity.morning` (09:00 by default), moves that time: a stop in the night waits until that morning, and a horizon that would end in the night runs on to the morning. A stop at 01:15 waits about 7.75 hours, to 09:00; one at 21:00 waits 12 hours, to 09:00; one at 13:00 waits the 10 hours. The cache stays warm for the hour after the stop, so the wait needs `ceil((wait − 1 h) ÷ tick)` pings at about 50 minutes a tick. The first tick holds when that count fits within the bound `floor(40 × F ÷ C)` at the context that tick reads and each of those ticks falls inside the keepalive windows, and otherwise lets the cache lapse at once, with no partial pinging: the operator's windows win over the hold. At 490k a stop at 01:15 holds (9 pings within 13); at 650k a stop at 13:00 lapses (11 pings against 10).

### 6. How long to stay warm

The figure below draws, in keepwarm ticks, how long an armed exit stays warm in each of three cases, for a session at 35% of the window with a 171k fresh start.

![Three lanes of idle time in keepwarm ticks, drawn for a session at 35 percent of a 1M window with a measured fresh start of 171k tokens; each tick is about 50 idle minutes, and the first hour is free for all three. When the handoff is enough and nothing is pending, the session exits at the first tick. When something is pending, such as a reply, a peer or a CI run, it stays warm until that arrives, at most about 20 ticks, about 16 hours. When the session holds detail the handoff lacks, it stays warm until the operator returns, up to 40 ticks, about 33 hours.](figures/ADR-418-stay-warm.svg)

> Edited 2026-11-27: the figure was redrawn for the fresh start measured on 2026-11-27 (Probe findings). It was drawn for a 100k fresh start, and its pending lane ended at 11 ticks, about 9 hours.

- **The handoff is enough and nothing is pending.** The operator will start fresh from the handoff anyway, so pings buy nothing, and the session leaves at the first tick.
- **Something is pending.** A reply, a peer's message or a CI run makes it worth staying, up to the price of a fresh start.
- **The session holds detail the handoff lacks.** Getting it back would cost a full cold reload, so the session stays warm for up to 40 pings' worth of rent.

> Settled 2026-11-28 in the build (issue #1415): the armed exit has a fourth case. When the session waits on the operator (item 5's note), it stays warm until the operator is likely back or lets the cache lapse at the first tick, and the operator's prompt ends the hold with the rest of the exit. Something else pending keeps the rule above. The night is read in `mods.attend.continuity.timezone`, an IANA name that overrides the host's zone, through the same resolution the keepalive windows use. Without it keepwarm uses the host's zone, and a host that reports UTC or no zone leaves the zone unknown, so the plain horizon applies and nothing asks the operator. A relay stop on a decision or on doubt, which ran no keepalive before, holds the same way once its compaction has run, priced at the smaller of the reading and a fresh start, since the compaction writes no request the reading could show; the end of that hold lets the cache lapse and sets no finished mark. `attend keepwarm status --json --full` shows the hold, ended when it ended before the expected return, and the zone, `attend peer list --json` carries each session's zone, and the continuance brief names what waits on the operator. The issue named the settings `mods.attend.keepwarm.*`, and they sit under `mods.attend.continuity` because `mods.attend.keepwarm` is itself an on-or-off value.

### 7. Performance curves

The figure above reads one fill. The figure below reads every fill. It is laid out like an engine's dyno sheet, where fuel flow, torque and power share the rpm axis: four panels share the context fill axis, so a reader picks a fill and reads down. Each panel holds one quantity on its own scale, and the drain band, the 80% capability line and the 85% hard line run through all four.

![Four panels over context fill from 0 to 100 percent of a 1M window, with the drain band from 75 to 85 percent, a dashed line at 80 percent and the hard line at 85 percent through all four. Price of one turn or one ping: a straight line rising to 20 cents at a full window. Input cost of working up to the fill: a curve rising to about 20 dollars at a full window. How long staying warm pays: about 33 hours at every fill when the session holds detail the handoff lacks; when something is pending, 33 hours up to about 17 percent, then falling to about 16 hours at 35 percent and under 7 hours at 85. Turns for a compaction to pay back: from 62 at 10 percent down to about 5 at 85; the curve starts at 10 percent because below it a compaction barely shrinks the context.](figures/ADR-418-performance-curves.svg)

The curves assume Claude Opus 5.5 list prices, one ping every 50 idle minutes, a fresh start of 171k tokens, 5k tokens added per working turn from a 50k start, and a compaction that writes a 10k summary into a 50k context. With nothing pending and a sufficient handoff, staying warm pays nothing past the free first hour, so that case has no curve. The same model gives these values:

| Fill | Per turn or ping | Working up to here | Warm, something pending | Warm, holds detail | Compaction payback |
|---|---|---|---|---|---|
| 10% | $0.020 | $0.15 | 33.3 h | 33.3 h | 62 turns |
| 20% | $0.040 | $0.75 | 28.5 h | 33.3 h | 21 turns |
| 35% | $0.070 | $2.40 | 16.3 h | 33.3 h | 11 turns |
| 50% | $0.100 | $4.95 | 11.4 h | 33.3 h | 8 turns |
| 70% | $0.140 | $9.75 | 8.1 h | 33.3 h | 6 turns |
| 75% | $0.150 | $11.20 | 7.6 h | 33.3 h | 5 turns |
| 85% | $0.170 | $14.40 | 6.7 h | 33.3 h | 5 turns |
| 100% | $0.200 | $19.95 | 5.7 h | 33.3 h | 4 turns |

> Edited 2026-11-27: the figure, its alt text, the assumptions above and the "Warm, something pending" column were recomputed for the fresh start measured on 2026-11-27 (Probe findings). They assumed a 100k fresh start, and the column read 33.3, 16.7, 9.5, 6.7, 4.8, 4.4, 3.9 and 3.3 h; the alt text read "33 hours up to 10 percent, then falling to about 9.5 hours at 35 percent and under 4 hours at 85".

### 8. Compact or continue

While the agent works, every turn reads the whole context. A stretch of work that grows the context from C₀ to C₁ by g tokens a turn costs about

```
0.05 × input price × (C₁² − C₀²) ÷ 2g
```

so the cost grows with the square of the context, and the last stretch before 80% is the most expensive part of a session. Compacting resets the context to a summary S, and pays back after about `compaction cost ÷ (0.05 × input price × (C − S))` turns. At 60% with a 50k summary, the call, the summary's output and its cold write come to about $0.72 against $0.11 saved each turn: about 7 turns. At 30%, about 13 turns.

On price alone, then, compacting at a boundary pays whenever real work remains. The counterweight is fidelity, which the arithmetic cannot count: a compaction summarizes, and a chain of relays summarizes summaries. That is the judge's call, informed by the relay count.

### 9. The states a session moves through

The figure below shows the states and the moves between them, with the moves this record adds drawn apart from the ones the relay mode has today.

![State diagram, drawn with relay on as built. Working moves to Draining when the fill reaches relay_at_pct, 75 percent; a draining session starts nothing new and wraps at the next boundary. When a piece of work lands, the agent runs /wrap boundary, which ends with a call to attend_boundary, and from Draining the next boundary goes the same way. The mod refuses first: a stop with work in flight, and a continue during the drain; a refused call returns to Working with nothing judged or armed. Otherwise the judge, a clean model call, decides, and the ledger keeps its verdict and the move the mod carries out. Continue returns to Working, and so does a stop or a doubt that work in flight holds back; the wrap stands as a checkpoint. A compact in any turn, a continue verdict during the drain, and a doubt with the operator away go to Compacting, which runs with the focus and the handoff once the turn ends; another turn defers it, and an operator prompt cancels it. From Compacting a resume returns to Working when the operator is away, work remains and max_relays has room, and it counts one relay. In the operator's turn no resume follows, nothing is armed, and the session returns to Working. With the operator away, after a boundary with no tasks left, at max_relays, after a failed compaction or resume, or after a doubt, no resume follows and the session goes to Armed exit. At hard_at_pct, 85 percent, a draining session wraps mid-work with the relay marker, is not judged, and goes to Compacting. A stop, a doubt in an operator turn, and, with the operator away, a compact that a relay a doubt stopped or a pending relay wrap refuses go to Armed exit. There each tick pings while something is pending or the handoff holds detail, up to the rent-or-buy bound. A tick with no reason to stay, or past the bound, sends no ping, and the session is Finished: the cache lapses, attend marks a listening session finished, the process runs on and the transcript stays. An operator prompt runs attend keepwarm reset and returns the session to Working: from Armed exit it disarms the exit with the cache still warm, and from Finished it clears the finished mark with the cache cold. From Finished a new session can read the handoff, or claude --resume reloads this one cold. Whether or not it compacts, a doubt arms the exit and sends the handoff over attend. An inset gives relay off: a compact still compacts and no resume follows, a doubt stops and sends the handoff without compacting, there is no drain and no mid-work wrap, and only the resume needs relay. Draining, attend_boundary, Judge, Armed exit and Finished are new states, and Working and Compacting exist today. The mid-work wrap at the hard line and the resume exist in the relay mode today, with amended thresholds; every other edge is new.](figures/ADR-418-states.svg)

> Edited 2026-11-28: the figure and its alt text were redrawn to the build, as the notes at items 10, 12 and 13 record it. The figure had the states Working, Boundary, Wrap then judge, Compacting, Armed exit and Finished, and it differed from the build in these places. It sent the mid-work wrap at 85% through the judge, where the build runs it as a relay wrap that ends with the relay marker and is not judged. It drew no drain from `relay_at_pct`, none of the mod's refusals, and no `doubt`. It sent every `compact` verdict to Compacting, where the build carries one out as `stop` at `max_relays`, with the relay count unknown, or with relay off. It left out that a waiting compaction is deferred by another turn and cancelled by an operator prompt, and that a failed compaction or resume arms the exit. It showed no way back from Finished but a new session or `claude --resume`, where the process runs on and an operator prompt runs the reset that clears the finished mark. It did not say that the drain, the mid-work wrap and every compaction the mod starts need relay on.

> Edited 2026-12-03 (issue #1433): the figure and its alt text were redrawn for the self-compaction amendment under item 13. The figure listed a `compact` in a turn the operator's prompt started among the mod's refusals, where the mod refuses only a stop with work in flight and a continue during the drain. It sent a `compact` at `max_relays` or with the relay count unknown to Armed exit, where the compaction runs and attend drops only the resume; the mod no longer reads the relay count to decide. It drew no return to Working after a compaction in the operator's turn, where no resume follows and nothing is armed. It did not send to Armed exit a `compact` that a relay a doubt stopped, or a pending relay wrap, refuses with the operator away. Its relay-off inset said that a `compact` verdict is carried out as `stop` and that the mod compacts nothing, where a compaction runs whatever the relay setting says and only the resume needs relay on.

Every move at a boundary passes through the wrap, so a session never stops or compacts without a handoff on disk. During the drain the next boundary goes the same way, except that `continue` is off the table. Each keepwarm tick checks that the recorded wrap id still matches the handoff. A stale handoff means the tick pings as it does today.

### 10. The judge

The working agent wrote the handoff, but it does not make the call. A clean model call does, through the same judge interface that decides which ways are disclosed. The interface keeps a judgement profile per purpose: `disclosure` for ways and `continuance` for this call. Each profile names its model the same way, and the two are set independently; the shipped `continuance` profile names a different, smaller model from the working agent. It starts with nothing but its brief, so the working agent's momentum and its sunk cost in a warm thread do not reach it. The judge also acts as the stranger the wrap skill writes the handoff for: if it cannot name the next step from the handoff, the handoff is too thin to stop on.

| The brief | Who supplies it | What it holds |
|---|---|---|
| handoff | the working agent, in the wrap | `.claude/handoff.wrap.md`: tasks, state, DO NEXT, DECISIONS with what each one blocks, and the resume line |
| conditions | the mod, measured | Fill in percent and tokens, and the price per ping. Background agents, shells and CI watchers still running. Questions posted to the operator and peer threads awaiting a reply. Open and in-progress tasks. `git status`. Open PRs and their checks. Minutes since the operator's last prompt. The relay count, n of `max_relays`. Commits, merges and closed tasks since the last wrap's `head`. |
| verdicts | fixed | `stop`, `compact`, `continue` or `doubt`; and `sufficient` or `holds detail`, saying whether the handoff carries what matters. Each comes with one line of reason, the turns of work the judge thinks are left, and the next step it would take from the handoff. |

> Settled 2026-11-27 in the build, by the operator's decisions recorded on issue #1400. The `continuance` profile is a judgement nested in each engine profile, `gate.profiles.<engine>.judgements.continuance.model`, because a model id is written in each provider's own form; the engine profile's own `model` stays the disclosure model (decision 1, to which the operator said "keep the key"). Every shipped engine names Claude Haiku 5.5 for it, as `claude-haiku-5-5` or `anthropic/claude-haiku-5.5` (decision 2). `gate.mode` governs disclosure only, so the judge runs wherever an engine resolves (decision 11). `ways judge continuance` makes the request: on a key engine the ways agent sends it, and on the Claude Code engine the verb prints the job for the caller to send through `$.model.complete` and pass back with `--parse` (decision 3). `attend keepwarm brief` gathers the conditions. It reads the agents, shells and watchers in flight from the `background_tasks` that attend's classic Stop hook passes to attend at every Stop, since `$.agent.list()` shows subagents alone (decision 4). The shells and watchers the mod passes win over the Stop's, and the agents it passes are listed with the Stop's.

> Amended 2026-12-02 (issue #1421): the agent calls the boundary tool inside a turn, before that turn's Stop, so the Stop's record is one turn behind. A task, whether a shell, a watcher or an agent, whose task notification arrived after that Stop may no longer be running. The mod passes the id of each task whose notification reported an end status (completed, failed, killed or stopped), with the time it heard it in milliseconds, and the brief drops a task from the record only when that time is later than the Stop's. The record holds the Stop's time in milliseconds; a record an older attend wrote holds whole seconds only, and the brief then measures from the start of that second. An earlier end belongs to an earlier run, because Claude Code keeps a task's id when it resumes an agent. Of the three lists, only the agents come from the mod: no mod API lists shells or watchers, so the brief's `shells_in_flight` and `watchers_in_flight` inputs go unused.

> Amended 2026-12-10 (issue #1453): a fleet ran one repository with a session in each role directory and one at the root, and each role wrote its handoff in its own directory. Three conditions were read for the repository rather than for the session. First, every reader of the handoff took it from the repository root, so each role's boundary call found the root session's handoff and was refused; the handoff now lives in the session's project directory, the directory Claude Code started it in, and the mod passes that file to `judged`, `check` and the brief (ADR-417 item 3, amended). Second, the brief counted another role's commit as one since the wrap; the brief now measures git in the directory that holds the passed handoff's `.claude/`, and in a session started below the repository root, `git status` and the commits and merges since the wrap's `head` are limited to that directory, reading at most 2,000 commits; a merge counts when it changes the directory against its first parent. Third, the brief listed sixteen idle teammates as agents in flight: the mod's agents come from `$.agent.list()`, which covers subagents and teammates and tells a teammate waiting for a message from one at work, and the brief added the Stop record's agents to that list. Where the mod gives the list, the brief now adds only the Stop record's workflows and cloud sessions, which `$.agent.list()` leaves out; with no list from the mod the record stands whole. The Stop record also leaves out a task whose status is `idle`, as a defence only: Claude Code is not known to write that word there, and the live list is what keeps idle teammates out. A session started at the repository root reads and counts as before.

- **The judge decides and never works.** The handoff is written to be acted on: it opens with "Continue work on" and ends with DO NEXT. So the judge is no agent at all. The mod sends the brief as one judge request through the relevance judge's interface, under the `continuance` profile, with no tools and no session, so the call cannot pick up the work. On the Claude Code engine that request is a `$.model.complete` call; on a key engine the ways agent makes it. The handoff sits in the brief as quoted data, under a line that says the judge is deciding whether this session stops, compacts or continues, not resuming the work. The mod keeps only the verdict line and discards anything else.
- **Sufficiency sets the purchase price.** `sufficient` means a fresh start replaces the session, at the price of the fresh start. `holds detail` means getting the session back takes a cold reload, at the price of the whole context.
- **The working agent's preference stays out of the brief.** The working agent records its own call separately. The two calls are compared afterwards, and both go into the handoff's DECISIONS.

  > Settled 2026-11-27 in the build (issue #1400, decision 9): the handoff is written before the verdict arrives, so attend's ledger holds both calls, not the handoff. `attend keepwarm judged` records the judge's verdict, its answer on the handoff and its reason beside the working agent's own call (`--own`) and the move the mod carries out (`--move`), for the last boundary wrap. `attend keepwarm status --json` shows them as its `boundary` object.
- **The relay count is evidence.** Each continuance compacts an earlier summary, and the operator has been away longer, so a high count leans toward stop. A relay that closed nothing since the last wrap leans toward `doubt`.
- **When the two calls disagree, the more reversible move wins.** An armed stop beats a compaction, because the stop waits for the keepwarm tick and the operator can undo it while the cache is warm. When the working agent says continue and the judge says stop, the handoff is missing what the working agent sees: the working agent fixes the handoff and continues.
- **The mod's refusals come first.** Agents, shells or CI watchers in flight refuse a stop, since exiting would end them; they do not refuse a compaction. During the drain the mod refuses `continue`. The `max_relays` cap ends the chain. None of these reach the judge.

  > Settled 2026-11-27 in the build (issue #1400, decisions 6 and 7). Before any judge call, the mod checks the working agent's own call: `stop` is refused while agents, shells or watchers are in flight, `continue` is refused while the session drains, and `compact` is refused in a turn that an operator's prompt started. A refused call is not judged and records nothing, and the tool's result says what to do instead. The tool also refuses in the turn of a `/wrap` the operator typed, unless it asked for `/wrap boundary`, and when `.claude/handoff.wrap.md` is missing or its first line does not carry the wrap id. When the brief cannot be gathered, the judge prints a fallback, or its reply does not parse, the verdict is `doubt` with a handoff that holds detail (decision 6). The judge's verdict and the agent's call then settle the move: the agent's `continue` against the judge's `stop` or `compact` continues, arms nothing, and asks the agent to add what the handoff is missing; the agent's `stop` against the judge's `compact` stops; during the drain a `continue` verdict goes on as a compaction. A `compact` is carried out as `stop` once `max_relays` resumes have run since the operator's last prompt, or when the brief could not read the count. The same refusals then hold for the move, so a `stop` or a `doubt` with work in flight arms nothing and the agent collects the reports.

### 11. Questions for the operator

An open question is not by itself a reason to stop. Each line under DECISIONS in the handoff says which tasks it blocks, the lean, and whether acting on the lean can be undone. The judge reads those three things.

- **The question blocks some tasks, not all.** Work continues on the rest, and the question goes to the operator over attend.
- **Its lean is reversible.** Work goes ahead on the lean, and the call is logged for the operator to overrule.
- **Its lean is a one-way step.** That task waits for the operator. A question posted and awaiting an answer counts as pending, so the session stays warm for the answer up to the price of a fresh start.
- **Everything left waits on a one-way call.** Only then is the verdict `stop decision`. The questions stay in the handoff, so an answer that arrives after the session has finished lands in the next one. In relay mode, `doubt` becomes `relay: stop doubt`, and the handoff goes to the operator over attend.

### 12. The tool the agent calls

| Verdict | When | What happens |
|---|---|---|
| `stop` | at a boundary, with no agents in flight | The mod records the wrap id and arms the exit. Keepwarm goes on while something is pending or the session holds detail, up to the purchase price. Otherwise the first tick lets the cache lapse, and attend's check marks a listening session finished. Peers see the mark, and attend refuses new messages to the session. The Claude Code process keeps running, because no mod call can end it. When the operator returns, the mod runs `attend keepwarm reset`, which disarms the exit and clears the mark. |
| `compact` | at a boundary, when the payback and fidelity favor it; agents in flight come through | The mod compacts with the handoff, then resumes when tasks remain or stops when none do. |
| `continue` | at a boundary below 75%, when work remains and compacting does not pay | The agent goes back to work. The wrap stands as the checkpoint for exits that cannot wrap. |
| drain | from 75% to 85%; the mod sets it, and it is not a verdict | Nothing new starts. The next boundary wraps and then compacts or stops. At 85% the mod wraps mid-work, as the relay mode does at its threshold today. |

> Edited 2026-11-27: the probe of 2026-11-27 found no mod call that ends a session, and settled what "finished" means (Probe findings). The `stop` row ended: "Otherwise the first tick lets the cache lapse and marks the session finished."

> Edited 2026-11-28: the `stop` row was corrected to the build, where attend's check sets the mark in the same check that finishes the exit, only on a session that listens, and the reset the operator's prompt runs clears it. A separate `attend listen on` would enroll a session the operator had opted out of. It read: "Otherwise the first tick lets the cache lapse, and the mod runs `attend listen finish`, which marks the session finished in attend. [...] When the operator returns, the mod runs `attend listen on`, which clears the mark."

> Decided 2026-11-27 by the operator (issue #1400, decision 5, to which the operator said "yes, everywhere"): the boundary tool registers in every session, whatever the relay setting. With relay on it offers all four verdicts: `stop`, `compact`, `continue` and `doubt`. With relay off it offers `stop` and `continue` only, and compaction stays with the operator. The reason recorded with it on issue #1397: the morning that prompted this record, where keepwarm pinged an idle session, had nothing to do with relay, and the armed exit after a `stop` already runs with relay off. The lean on the parent issue was to register the tool only with relay on.

> Settled 2026-11-27 in the build: how the mod carries out each move. The mod registers `attend_boundary` in every interactive session, and not in a `claude -p` run or an SDK session, which run no policy check to carry out an exit. It records each boundary with `attend keepwarm judged --verdict <verdict> --move <move>`, and a move of `stop` or `doubt` arms the exit; recording the same wrap again replaces its record. `stop` arms the exit as the table says. `continue` arms nothing. `compact` waits for the tool's turn to end, then compacts with the handoff as the relay's compaction does, and attend counts it with `--trigger boundary`. When open or in-progress tasks remain, the mod then submits a resume turn that ends by asking for `/wrap boundary` at the next boundary, and that resume counts one relay; with none left, or when the compaction or the resume fails, it records the same wrap with `--move stop`, which arms the exit. An operator prompt cancels a compaction that is still waiting, and any other turn defers it to that turn's end. `doubt` arms the exit and sends the handoff over attend on the route attend gives (`wrap_to`, else the operator), with a `handoff:` line that names the judge's doubt and its reason; a refused send is written to the wrap file. With relay on and the operator away, the mod then compacts with the handoff after the turn and submits no resume. With relay off, or in a turn the operator's prompt started, a doubt does not compact. With relay off a `compact` is carried out as `stop`. attend decides whether a compaction may run: `judged` records a `compact` as `stop`, and says why, when relay is off, the relay has stopped, a relay wrap is pending, `max_relays` is reached, or the operator is in the turn; it returns the compaction instructions and the resume text, built as the relay builds them, and the mod carries out the move attend recorded. A doubt with relay on also stops the relay, so a later boundary in the same absence cannot compact. A doubt that came from no verdict at all, because the brief failed, the judge fell back or its reply did not parse, arms the exit and sends the handoff but never compacts, since a judge outage should not take the least reversible move. With relay on and `mods.attend.keepwarm` off, the boundary runs as relay off. An operator prompt that cancels a waiting compaction records the wrap again as `continue`. The drain turn asks for the wrap skill's boundary mode and says that the tool refuses `continue` while the session drains.

### 13. Rules

- **Every stop writes a handoff.** The handoff is how a later session picks the work up, so a stop runs the full wrap, and the mod refuses to arm the exit until the file exists.
- **The handoff names its session.** It carries the line that reloads this session cold, `claude --resume <session id>`, and says what only the transcript holds, so the operator can tell whether a reload is worth paying for.
- **The handoff is the exit flag.** Its first line carries the wrap id, and attend records the same id. No separate token exists.
- **An operator prompt disarms the exit.** The handoff stays on disk, and the next wrap overwrites it.

  > Amended 2026-12-23 (issue #1576): a prompt disarms the exit that stood when it was typed. The mod may send a prompt's reset late, when autocompact held it, a check was running, or attend did not know the session yet. By then the prompt's own turn may have recorded a new boundary. So `attend keepwarm reset --at <time>` clears what was recorded up to that time and keeps a boundary judged later, with its wait on the operator and its doubt's relay stop, and a `/wrap` whose turn ended later: the mod passes that time with the marker (`attend keepwarm wrapped --at`). Every other relay stop is cleared, with its wait, because the ledger does not record when it stopped. That includes an `empty`, `decision` or `doubt` stop from a relay that ran after the prompt: the operator then gets no handoff for it over attend, and the keepalives go on. A wrap that a check sent later goes too: the check was running when the operator prompted, and the mod never submitted that wrap. The counts start again either way. Times are whole seconds, and a record from the prompt's own second is cleared: a boundary needs a turn and a judge call, so it is the older, and a stop kept in error would finish a session its operator is using. A record dated in the future, as after the clock is set back, is cleared too.

- **Self-compaction is judged, in any turn.** The agent may compact its own session through the tool. This includes a turn the operator started and the turn of a `/wrap` the operator typed. A compact call carries a `focus`, which is the compact message from the wrap's closing `/compact` line, and the judge decides whether the compaction pays. The judge reads the context fill, the turns and minutes since the last compaction, and whether the operator is in the turn. The compaction runs after the turn ends, and an operator prompt that comes first cancels it.
- **Self-relays count.** A compaction the agent starts through the tool counts toward `max_relays` (default 5) when a resume follows it.

> Settled 2026-11-27 in the build (issue #1400, decision 7): in a turn that an operator's prompt started, the mod refuses a `compact` call or move, and a `doubt` stops without compacting. An operator prompt also cancels a boundary compaction that is still waiting for its turn to end. A boundary compaction counts toward `max_relays` through `attend keepwarm compacted --trigger boundary` and `attend keepwarm resumed --trigger boundary`.

> Amended 2026-12-02 (issue #1421): the rule stands, and the agent still does not compact itself in a turn the operator's prompt started. The refusal of a `compact` there now hands the agent a directed `/compact` line to give the operator, in the form the wrap skill's handoff mode uses, keeping the continuation prompt in `.claude/handoff.wrap.md`, because the operator is present and only the operator can run `/compact`. When the session is at its drain point, the refusal says that compacting now is the expected move. It says that the work has landed only when nothing is in flight; otherwise it names what is still running, which a compaction leaves running. Before, the refusal said only to answer the operator and go on.

> Amended 2026-12-03 (issue #1433), by the operator's decision: the rule against self-compaction while the operator is talking is reversed. It read: "No self-compaction while the operator is talking to the agent. A reply to an operator who is present ends a step of the agent's work, but the operator's conversation goes on, so the agent does not treat it as a boundary to compact on." The operator asked that compaction stay in the one tool, called with different parameters, and that the judge allow a compaction whose focus makes sense, given the context length, the turn count and the time. The notes of 2026-11-27 (decision 7) and 2026-12-02 above no longer hold where they refuse a `compact` in the operator's turn or hand the agent a `/compact` line for the operator. The build changes as follows:
>
> 1. `attend_boundary` takes `focus`, the compact message. It is required when `own_call` is `compact`. A compact call without it is refused before the judge and records nothing. That refusal, like the refusal for a missing handoff or a handoff whose first line lacks the wrap id, asks whether the session was wrapped first.
> 2. The mod no longer refuses a `compact` call or move in a turn an operator's prompt started, and no longer refuses the tool in the turn of a `/wrap` the operator typed. Item 14(b)'s "a `/wrap` the operator types is not judged" no longer holds: the wrap skill's handoff mode calls the tool with `own_call` `compact` and the focus of the `/compact` line it would otherwise print. One turn still refuses a `compact`, before the judge: the turn of a wrap the mod submitted itself, such as keepwarm's idle wrap. That wrap's own route (ADR-414's `after_wrap`, or the relay) decides what follows it, so a boundary compaction neither doubles it nor overrides it.
> 3. The judge's conditions gain `focus` (quoted as data, like the handoff), `operator_in_turn`, `turns_since_compaction`, and `minutes_since_compaction`, which counts from the session's start when it has not compacted. A fifth condition, `compacted_this_session`, says whether the counts run from a compaction or from the session's start, because a judge that saw only the counts read a session-start count as a recent compaction. The mod keeps both counts. After a resume, `claude --resume` or `/resume`, it did not see the session start, so both read `unknown` until it sees a compaction. With the operator in the turn, the judge compacts only when the fill, the turns and the time show that compacting pays, and only when the focus keeps what the handoff's DO NEXT needs. A focus that drops the handoff or work in flight leans toward `continue`.
> 4. Relay off no longer turns a `compact` into a `stop`. A compaction runs whatever the relay setting says. A resume follows it only when attend can read the settings, relay is on, the relay has not stopped, the operator is not in the turn, `max_relays` leaves room, and work remains: open or in-progress tasks, or agents, shells or watchers still in flight. Otherwise no resume follows: in the operator's turn nothing is armed and the operator carries on, and with the operator away the mod records the wrap as `stop`, which arms the exit. Only a compaction followed by a resume counts as a relay, so reaching `max_relays` leaves the compaction in place and drops the resume. A `doubt` keeps its rows: with relay off or with the operator in the turn, it stops without compacting, and a relay that a doubt stopped refuses a compaction at a later boundary in the same absence, which attend records as `stop`. A relay wrap that is still pending also refuses it, so one turn's end never compacts twice; attend records that refusal as `stop` with the operator away and as `continue` in the operator's turn.
> 5. The compaction's instructions are the focus, followed by the instructions attend builds from the handoff.
>
> Statements elsewhere in this record that the amendment changes: the 2026-11-27 note at item 10, where it refuses a `compact` in the operator's turn and refuses the tool in a typed `/wrap`; the 2026-11-27 notes at item 12, where relay off turns a `compact` into `stop` and attend records a `compact` as `stop` when relay is off or the operator is in the turn; and the decision note at item 12 that with relay off compaction stays with the operator. ADR-417's 2026-11-27 amendment at its item 2(b) carries a pointer note.

### 14. What changes in the relay mode

The relay-mode record is not edited by this one. When this record is accepted, it gains dated amendment notes at the items below.

- **Item 1, the settings table.** `relay_at_pct` keeps its range and default and changes meaning, from "submit the wrap" to "start the drain". `hard_at_pct` joins the table (item 2 above).
- **Item 2(a), the fill trigger.** At `relay_at_pct` the mod no longer submits a wrap. It tells the agent that the drain has started, refuses `continue` from then on, and lets the next boundary wrap. The mod submits the mid-work wrap at `hard_at_pct`. The rule that lowers the trigger under Claude Code's own `autoCompactThreshold` moves from the drain point to the hard line.
- **Item 2(b), the agent's own wrap.** Besides `/wrap`, the agent calls the boundary tool, which wraps and asks the judge. A `/wrap` the operator types stays the operator's own and is not judged. (Amended 2026-12-03, issue #1433: a typed `/wrap` in handoff mode calls the tool to compact, and is judged; see the amendment under item 13.)
- **Item 2(c) and the idle path.** After a `stop` verdict the idle path runs the armed exit: the keepalive count no longer decides alone how long the session stays warm. The tick pings while something is pending or the session holds detail, up to the ski-rental bound, and otherwise lets the cache lapse and marks the session finished. Without a fresh handoff whose wrap id matches, the tick pings as today.
- **Item 4, the state machine.** The policy gains the states `armed` and `finished`, and the ledger records the judge's verdict, its sufficiency answer and the working agent's own call for each boundary wrap.
- **Item 5, the bounds.** The stop conditions gain the judge's `stop` and `doubt`. `max_relays` counts self-relays.
- **The deferred independent check.** The relay mode left an independent reader of the handoff before each resume as the first addition to consider. The judge is that reader. It uses `$.model.complete` with a brief, not `$.model.fork`, because a fork runs over the session's own transcript and would carry the working agent's context into the call.

## Consequences

### Positive

- An idle session at a clean stopping point stops paying keepwarm pings that buy nothing, and the pickup starts from a handoff written on purpose.
- Every exit that can run a model finds a fresh wrap, and the exits that cannot find the last boundary wrap.
- A session with work in flight at 75% finishes it before wrapping, so the handoff describes landed work instead of dangling work.
- The stop, compact or continue call is made by a reader with no stake in the warm thread, and the judge's inability to name a next step exposes a thin handoff before the session stops on it.
- How long a stopped session stays warm follows from prices and from what is pending, with no assumption about the operator's daily routine.

### Negative

- Every boundary costs a wrap and a judge call, even when the session carries on.
- A wrong `stop` lets the cache lapse; the operator then starts fresh from the handoff or pays a cold reload. A wrong `continue` spends context the judge thought was worth spending.
- The drain runs the session between 80% and 85%, where the operator sees capability begin to fall.
- The purchase price rests on the median fresh start of 171k tokens, so it prices low a session whose successor reads more before its first edit; a quarter of the measured successors passed 280k. It also rests on API list prices, whose weight under a subscription is unverified.
- Keepwarm's price table matches `claude-opus-5-5` to its Opus 5 row today, a write-to-read ratio of 20 where Opus 5.5's list prices give 40, so the bound it computes is half the one this record derives until the table gains the Opus 5.5 row.
- A finished session's Claude Code process runs until the operator closes it. The mod's ticker and the sensor host keep running locally with it, but they call no model, so they cost no tokens. Until attend gains the finished mark, peers can still send to a stopped session, and the message waits cold for a session that will not wake.

> Edited 2026-11-27: two consequences were rewritten for the probes of 2026-11-27 (Probe findings). They read: "The purchase price rests on an estimated 100k fresh start until it is measured, and on API list prices, whose weight under a subscription is unverified." and ""Finished" cannot yet be marked for peers: without a mod action for it, peers may send messages that wait for a session that will not wake."

> Settled 2026-11-27 in the build: two of the negative consequences no longer hold. Keepwarm's price table gained the Claude Opus 5.5 row in attend 0.38.2: a $0.20 cache read and an $8 one-hour write, a ratio of 40, so the bound it computes is the one this record derives. attend has the finished mark (Open questions, item 1), so peers see a stopped session as finished and their new messages to it are refused.

### Neutral

- Implementation adds the boundary tool and its verdict handling to the mod, the brief and its request through the relevance judge's interface, a `continuance` judgement profile beside `disclosure` in the judge settings, the `armed` and `finished` states and the judge's fields to attend's ledger, `hard_at_pct` to the settings registry, the resume line and the DECISIONS columns (blocks, lean, reversible) to the wrap skill's handoff, and the Opus 5.5 row to keepwarm's price table.
- The finished mark is a small change to attend. The enrollment record in attend-presence (`enrollment.rs`) gains a `finished <secs>` line, with `finish()` to set it and `is_finished()` to read it, and `enroll(Listen)` clears it. A new verb, `attend listen finish`, sets the mark, and `attend listen on` clears it. `attend listen beat` keeps the mark, because the mod beats on a timer whether or not anyone uses the session. The peer list shows a finished session as `finished`. `send`, `resolve_recipient`, `resolve_project`, `check_channel` and `sender_dest` refuse a finished session with a new `RecipientFinished` error. Item 12 says when the mark is set and cleared.

> Edited 2026-11-27: the finished mark's change set was added from the probe of 2026-11-27 (Probe findings).

> Edited 2026-11-27: the finished mark's change set was corrected to the code, where a beat keeps the mark. The sentence read: "A new verb, `attend listen finish`, sets the mark, and `attend listen on` and `attend listen beat` clear it."
- The PreCompact hook stays as the relay mode defines it, and covers the compaction past the hard line.
- The design favors the main session as a supervisor of subagents, which keeps its context small and makes its compactions cheap to lose.

## Alternatives Considered

- **Fixed fill bands for stop, compact and continue.** The first draft of this design used them. Rejected: the bands were a guess, and they built a daily routine into the call. Prices and what is pending decide instead, and fill bands remain only where the operator's observation of capability sets them (the drain and the hard line).
- **The working agent judges its own stop, as the relay mode's marker does today.** Rejected: the working agent carries momentum and a sunk cost in the warm thread, and it is the one reader for whom any handoff looks sufficient.
- **The judge as `$.model.fork` over the session's transcript.** Rejected: a fork carries the working agent's whole context into the call, which is the bias the judge exists to remove, and it bills the whole prefix again once the cache lapses.
- **The judge as a subagent.** Rejected: a subagent has tools and would act on a handoff written to be acted on. A plain completion with no tools cannot pick up the work.
- **Keep the wrap at 75% wherever the work is.** Rejected: a wrap at 75% with the work dangling hands the next session half-done work, where a wrap at 85% with the work complete hands it a clean boundary.
- **Keep keepalives up to a count whatever the session holds.** Rejected: a session whose handoff is enough and that waits on nothing pays for pings that buy nothing, as the morning of 2026-11-27 showed.
- **A cold reload as the normal pickup.** Rejected: the operator rarely does it, and it costs the write price on the whole context. It stays the insurance, named in every handoff.
- **Two Claudes working together through attend, handing work across with `handoff:` messages.** Deferred: it is another way to carry work past a compaction, and it stays out of this design for now.

## Open questions

1. **Can the mod mark a session finished for peers?** Answered 2026-11-27: the mod cannot end the session, so "finished" is a mark in attend plus the end of keepwarm pings, and the Claude Code process stays (item 12 and Probe findings; the change set is under Neutral consequences).
2. **The size of a fresh start.** Answered 2026-11-27: a session started from a handoff held a median of 171k tokens at its first edit, which replaces the 100k estimate throughout this record (Probe findings).
3. **Prices under a subscription.** The figures here are API list prices. Under a subscription the cost lands on the usage budget instead. The read-to-write ratio probably weighs the same there, but that is unverified.
4. **Where the hard line can sit.** 85% works only below the point where Claude Code compacts on its own. The mod reads that point from the session's settings and sets the hard line under it with room for the wrap; how much room the wrap needs is not yet measured.
5. **Deferred: two Claudes through attend.** Two sessions working together, handing work across with attend's `handoff:` messages, stays out of this design for now.

> Edited 2026-11-27: items 1 and 2 were answered by the probes of 2026-11-27 (Probe findings). Item 1 read: "The mod API exposes `$.session.end` only as an event the mod receives. Without an action for it, "finished" means no more pings plus a mark in attend, so peers see the session as gone instead of sending it messages that wait cold. This needs a probe." Item 2 read: "The 100k figure is an estimate. Measure it after each real stop: the system prompt and the handoff, plus what the successor reads before its first edit."

> Settled 2026-11-27 in the build, for item 1 (issue #1400, decision 8). The enrollment record gains a `finished <secs>` line. attend's check sets it in the same check that returns `finish` for an armed exit, and only on a session that listens, so a session the operator left unenrolled is not enrolled by the exit. `attend keepwarm reset`, which the mod runs at the operator's next prompt, clears it by listening again, and only where the mark is set. `attend listen finish` stays as the verb that sets it by hand, `attend listen on` clears it, and a beat keeps it. The peer list shows the session as `finished`. A direct message or a reply to a finished session is refused, and nothing is sent. A send to a project skips the finished sessions there and is refused only when every session there has finished, and a channel post goes through while one member has not finished. `attend message awaiting` leaves out a message sent to a finished session, since no answer will come.

> Settled 2026-11-27 in the build, for item 2 (issue #1400, decision 10): the fresh start is a constant of 171k tokens in keepwarm, not a setting. Written at the one-hour rate on Claude Opus 5.5, it prices a sufficient handoff's purchase at about $1.37, and the status card's exit line names it.

## Probe findings (2026-11-27)

The two probes this record left open ran on 2026-11-27. The passages they changed carry dated notes.

### Ending a session

- The mod API in Claude Code 2.1.332's bundled types (`plugin-authoring/types/claude-code.d.ts`) had no call that ends, exits or detaches a session. `$.session` exposed `compact` and `send`, among others. `session.end` was an event the mod hears, not a call it makes, and `turn.abort` cancelled only the running turn. Two workarounds existed and were not tested: `$.command.run({command: "exit"})`, and killing the process that `CLAUDE_PID` names. The design does not rest on either.
- attend treated a session as alive while its Claude Code process ran: the peers sensor's `discover_peers` read `~/.claude/sessions/*.json`, and `attend_presence::alive` checked the process. Nothing recorded a session as finished. Sends went to `live_sessions()`, and a new send to a stopped session was accepted and waited cold. The only refusal covered a reply whose sender's process had exited (`SenderExited` in `send.rs`).
- Once the cache lapsed, nothing else called the model. The mod's ticker and the sensor host kept running locally, and only keepwarm's `prompt.submit` cost money.

So a stopped session needs no exit to stop costing money: ending the pings is enough, and attend's mark tells peers not to wait on it.

### The size of a fresh start

- The probe read 330 main-session transcripts from 73 projects, 83 of them in agent-ways. It left out `claude -p` runs, teammate sessions and scratch projects, and it counted each API message once by its id.
- At the first API call, the context held a median of 51k tokens (p25–p75 46k–54k). The cold write at the start had a median of 26k tokens, all with the one-hour lifetime, and about 25k more was usually read from a cache that another session had written.
- In the 75 sessions that started from a handoff, the context at the first edit had a median of 171k tokens (p25–p75 124k–280k, p90 435k), after 36 API calls at the median. Those sessions wrote a median of 151k tokens to the cache between the start and the first edit. At Claude Opus 5.5 list prices, the stretch from the start to the first edit cost a median of $2.03 (p25–p75 $1.26–$6.38).
- The probe counted an edit only in the main thread, so a session that left its edits to subagents reached its first counted edit late. The median is less affected by those sessions than the upper percentiles are.

This record takes the median context at the first edit, 171k tokens, as the size of a fresh start, and item 5 prices it.

## References

- ADR-417 — the relay mode this record amends: its settings table (item 1), its fill trigger (item 2a), the agent's wrap (item 2b), the idle path (item 2c), its state machine (item 4), its bounds (item 5), and the independent check it deferred among its alternatives.
- ADR-414 — the idle keepalive path and its count, which the armed exit replaces after a `stop` verdict.
- ADR-182 — keepwarm: the 50-minute wake that keeps the one-hour cache warm, and the price table the ski-rental bound reads.
- ADR-708 — the Claude Code engine of the relevance judge, which owns the `$.model.complete` path the judge uses.
- ADR-196 — the relevance gate, the first judge in this project that decides by a closed verdict from a model with no tools.
- ADR-165 — the wrap skill and its handoff, which this record asks to carry the resume line and the DECISIONS columns.
- ADR-610 — the record of every wrap and the session-start way that steers the next session to the handoff.

> Note 2026-12-15: in gen2 the continuance request that item 10 sends through `$.model.complete` goes to the session's judge engine, either the API engine on agent-ways' keys or the harness's subscription engine, and with no engine the decision is the deterministic one of #1501. A subscription engine runs only when a judge binding elects it, a binding lists its fallbacks explicitly, and a binding may name a `continuance_model` apart from its disclosure model, each defaulting to the engine profile's (ADR-714).
