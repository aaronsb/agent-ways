---
contract: adr/v1
kind: decision
verb: change
capability: disclosure
amends:
  - ADR-711#3. One fire granted after compaction
  - ADR-711#7. `once` means once per context window
basis:
  - operator: aaronsb
    level: directed
    said: "so why isn't ways supressing like it's supposed to do? that's the whole point, once it's been injected in a session it basically shouldn't show up again"
    via: "the operator in chat with the Claude Code session that wrote this record, 2026-12-30"
  - operator: aaronsb
    level: guided
    said: "maybe we need to track the compaction epochs instead"
    via: "the same chat, 2026-12-30, corrected in the next message to: \"er -in addition to I mean\""
  - operator: aaronsb
    level: directed
    said: "the goal of ways is to add just in time guidance. the feedback from codex was that it got a lot of noisy unwanted guidance"
    via: "the same chat, 2026-12-30"
  - operator: aaronsb
    level: guided
    said: "there might be an opportunity for an mcp server (since it is an integral part of ways) to sample/interview the agent, like an interview. \"did you get guidance about x\" and if the answer is no, then we don't send the guidance again (because it's not relevant) but we do use that as a signal to reset the returns"
    via: "the same chat, 2026-12-31; the source of item 3"
  - operator: aaronsb
    level: directed
    said: "copies of conversation can get expensive though"
    via: "the same chat, 2026-12-31, on asking a fork of the conversation; the reason item 3 asks inside the session"
  - evidence: "the same Codex session, over 19 compactions: the first request after a compaction had a median input of 49,508 tokens, 9,856 of them cached. One question to a copy of the conversation after each would send about 940,000 input tokens; the ways text injected in the session was about 512,000, estimated as characters / 4"
  - evidence: "a Codex session's own report to the operator, 2026-12-27, read from Codex's local history: ways is \"useful, but currently too intrusive\"; among what gets in the way it lists \"Repeated instructions I've already internalized\""
  - evidence: "way_fired and way_redisclosed rows that carry a compaction epoch, in the events log and its rotated files from 2026-12-21 to 2026-12-30, grouped by session, agent and way. Codex main threads, 11 sessions: 480 first fires, 1,084 repeats that follow a compaction, 101 repeats inside one window. Claude Code main threads, 30 sessions: 906, 2,639 and 569. Claude Code subagent threads, 10 sessions: 3,944, 5,837 and 903"
  - evidence: "one way in the longest Codex session of that period fired in each of its 18 context windows. By its 14th fire the back-off of ADR-711 had reached 245,760,001 tokens, and the clock it is measured from had been cleared 13 times"
  - evidence: "a replay of the same rows, one possible fire per way, thread and window. Today's rule: 1,564 fires in Codex main threads, 3,545 in Claude Code main threads, 9,781 in Claude Code subagent threads. Every way on the compaction back-off of item 3: 813, 1,496 and 6,070. Every way once per thread: 480, 906 and 3,944"
  - evidence: "tools/ways-cli/src/cmd/hook/neutral.rs, reset, clears the session's runtime folder at a compaction and at a Claude Code resume; tools/ways-cli/src/session/refire_count.rs keeps the fire counts and the compaction epoch outside that folder. The epoch is written to log rows and no firing decision reads it"
  - precedent: ADR-711
  - precedent: ADR-126
observable:
  - "run: a way that matches in every window of a thread, and that the agent never reads again, fires once, and logs way_suppressed with the reason `shown` in each later window"
  - "run: after a compaction the core posture carries one line naming the ways this thread was shown; before the first compaction it carries none"
  - "run: a way the agent reads through `ways_read` after a compaction may fire on a match in a later window, 2 compactions after that read at the default back-off factor, then 4, then 8"
  - "run: two subagents of one session each get their own first fire of the same way"
  - "run: resuming a session fires no way its thread was already shown"
  - "run: the replay of the recorded main-thread rows gives 480 fires for Codex and 906 for Claude Code with no reads"
agent:
  name: Claude
  model: claude-opus-5-6
considered:
  - operator: aaronsb
    said: "the two adrs capture what I'm thinking. it's still a bit experimental but worth while to improve from what we have now"
    via: the operator in chat with the Claude Code session that wrote this record, 2026-12-31, answering whether to accept both records so work can start
status: accepted
date: 2026-12-30
deciders:
  - aaronsb
related:
  - ADR-126
  - ADR-420
  - ADR-521
  - ADR-711
---

# ADR-715: A way is shown once to each agent thread, and comes back only after the agent reads it again

## Summary

- **Decided:** A way is shown once to each agent thread, and a compaction does not bring it back. After a compaction the core posture, which is sent again anyway, carries one line naming the ways this thread was shown, and says to read any that are needed and gone. The agent answers by acting: a `ways_read` says the way was lost and is needed, and silence says it was not. A read delivers the text at that moment and lets the way return by itself later, on a back-off counted in compactions. The engine keeps this record per thread and way in the store that survives compaction.
- **Trades away:** After a compaction, guidance depends on the agent noticing that it needs it. An agent that forgot a lesson and does not notice gets no correction.
- **One-way?** No. The record is session-scoped state, and the line is part of the core posture.
- **Probes:** *Confident:* a way shown early and compacted away stays silent, even when the agent does that same kind of work ten windows later, unless the agent looks it up. *Not confident:* agents will use the line. They may ignore it, and the trial in item 6 decides whether this stands.
- **Inversion:** At one end a way returns whenever its text has left the context, which is today's rule. At the other nothing ever returns. Both have the engine guess what the agent has lost. This record has the agent say.

## Context

ADR-711 made each refire wait twice as long as the last, counted in tokens, and granted one fire after each compaction because the compaction removed the text. The operator agreed at the time that a new window means the text is lost.

The grant cancels the back-off in a session that compacts often. A compaction clears the clock the wait is measured from, so the wait never applies, and a way that keeps matching returns in every window. Most repeats in the log follow a compaction: 91% in Codex main threads, 82% in Claude Code main threads and 87% in Claude Code subagents. The session ADR-711 modelled as its compaction-heavy example had compacted 7 times. A Codex session since then compacted 17 times in about a day.

Two assumptions failed. Losing the text is not the same as losing the lesson: an agent reported instructions it had already taken in as noise. And tokens are not a clock every harness has: Codex gives its hooks no token position, so a wait counted in tokens cannot elapse there. Every harness that compacts can report that it did.

> Edited 2026-12-31, before this record was published: the counts of fires first came from the current events log alone and missed the files it had rotated out, so every total was too low, and repeats inside one window looked almost absent. The figures in the evidence, the observables, this section, the consequences and the alternatives are corrected. The decision is the same.

## Decision

### 1. What is recorded

For each agent thread and way: whether it was shown, how many times the agent read it after that, and the compaction epoch of the last showing or read. The record lives in the store that holds the fire count today, outside the runtime folder, so neither a compaction nor a resume clears it. Main and each subagent keep separate records, as ADR-711 item 1 decided. The epoch belongs to the session and grows by one at each compaction.

### 2. A way that has been shown stays quiet

A way that was shown does not fire again in that thread, in the same window or a later one, until the agent opens it as item 3 says. A new thread, such as a subagent or the session a `/clear` starts, has no record and gets its own first showing.

### 3. The agent says what it lost

- After a compaction the core posture gains one line: the ids of the ways this thread was shown, and the instruction to read any that the work at hand needs and that are no longer in context. The line is capped, most recent first. It asks for no reply.
- A `ways_read` of a listed way is the answer that it was lost and is needed. It delivers the text then, and it opens the way to return.
- No read is an answer too. Nothing is sent and nothing changes.
- A way opened to return may fire on a match once the epoch has moved by g^n since it was last shown or read, where n counts the reads: 2 compactions after the first read, then 4, then 8 at the default. A way that is lost at every compaction therefore still backs off.
- The line works in any harness that reports a compaction and has the ways tools. Where the tools are absent, it is left out and ways stay quiet.

### 4. What stays as it was

- The core posture returns after every compaction. It is small, and it tells the agent that ways exist and how to look them up. Its present sentence that there is no need to request guidance changes, since it argues against item 3.
- A `ways_read` of a way not yet shown sets the record, so injection does not repeat what the agent just read.
- A way counts as shown only once the host has written it.

### 5. What the log says

`way_suppressed` gains a reason: `shown`, or `waiting` with the compactions left. The log records each line sent and each read that follows it, so the share of listed ways that agents read again can be measured. A way that is read again often is worth keeping. A way that is shown often and never read again is a candidate for better matching.

### 6. The trial

Before the default changes, disposable sessions of each harness are shown a set of ways, compacted, and given work that needs some of them. The line stands if agents read the ones they need and leave the others. If they ignore it, ways still show once, and what brings one back is decided again. The replay of the recorded rows is a regression test beside it.

## Consequences

### Positive

- On the recorded rows, 69% fewer fires in Codex main threads, 74% fewer in Claude Code main threads and 60% fewer in Claude Code subagents, counting one fire per window as today's rule and before any reads.
- The question costs one line in text that is sent anyway, and no model call.
- A read is evidence of need, taken from what the agent did and not from what it claims.
- A resume no longer brings every way back.

### Negative

- An agent that does not know what it forgot does not ask.
- A thread that was shown many ways gets a longer line after each compaction, up to the cap.

### Neutral

- `refire:` no longer decides when a way returns. What becomes of the field is left to the change that removes its last reader.
- First showings are not reduced. A way that matches the wrong action is still shown once. That is a matching problem, for a later record.

## Alternatives Considered

- **Keep ADR-711's grant.** Rejected by the operator and by the log: it returns every way in every window.
- **Ask a copy of the conversation.** Claude Code's mod API and Codex's app server can each put a question to a fork, and the agent's own context stays clean. Rejected on cost: the questions would send more tokens than the guidance they save. A self-report is also weaker evidence than a read, since agents tend to say yes.
- **Ask through MCP sampling.** Not relied on. Secondary sources report it deprecated in the 2026-07-28 specification, and it does not promise that the model sees the agent's conversation.
- **Compare the compaction summary with the ways shown.** A small model or an embedding could find what was lost. Claude Code gives its PostCompact hook the summary. In the Codex rollouts examined the summary text is empty and the compacted item is opaque, so this cannot be the shared rule.
- **Let a way's author mark it as returning.** The first draft of this record. Set aside: it guesses before the session what the agent can show during it.
- **Put every way on the compaction back-off.** Saves 48% in Codex main threads, 58% in Claude Code main threads and 38% in Claude Code subagents on the same rows. Not chosen, because most repeats were of ways the agent had taken in.
- **Once per session with no exception.** Simpler, and what remains if the trial fails.

## References

- ADR-711: the per-thread count and the geometric back-off this record keeps; the compaction grant and the meaning of `once` it changes.
- ADR-126: the `refire:` field.
- ADR-521: a compaction and a token position as things the engine asks a harness for.
