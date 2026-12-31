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
  - evidence: "a Codex session's own report to the operator, 2026-12-27, read from Codex's local history: ways is \"useful, but currently too intrusive\"; among what gets in the way it lists \"Repeated instructions I've already internalized\""
  - evidence: "way_fired rows in the events log from 2026-12-21 to 2026-12-30, grouped by session, agent and way. Codex main threads: 175 first fires, 605 repeats that follow a compaction, 0 counted repeats inside one window. Claude Code main threads: 345, 567 and 13. Claude Code subagent threads: 1,607, 1,671 and 3"
  - evidence: "one way in the longest Codex session of that period fired in each of its 18 context windows. By its 14th fire the back-off of ADR-711 had reached 245,760,001 tokens, and the clock it is measured from had been cleared 13 times"
  - evidence: "a replay of the same rows that carry a compaction epoch, one possible fire per way, thread and window. Today's rule: 780 fires in Codex main threads, 848 in Claude Code main threads. Every way on the compaction back-off of item 3: 350 and 462. Every way once per thread: 175 and 281"
  - evidence: "tools/ways-cli/src/cmd/hook/neutral.rs, reset, clears the session's runtime folder at a compaction and at a Claude Code resume; tools/ways-cli/src/session/refire_count.rs keeps the fire counts and the compaction epoch outside that folder. The epoch is written to log rows and no firing decision reads it"
  - precedent: ADR-711
  - precedent: ADR-126
observable:
  - "run: a way with no `returns:` field that matches in every window of a thread fires once, and logs way_suppressed with the reason `shown` in each later window"
  - "run: a way with `returns: true` that matches in every window fires in windows 0, 2, 6 and 14 at the default back-off factor of 2"
  - "run: two subagents of one session each get their own first fire of the same way"
  - "run: resuming a session fires no way its thread was already shown"
  - "run: the replay of the recorded Codex rows gives 175 fires with no way marked as returning"
agent:
  name: Claude
  model: claude-opus-5-6
status: proposed
date: 2026-12-30
deciders:
  - aaronsb
related:
  - ADR-126
  - ADR-420
  - ADR-521
  - ADR-711
---

# ADR-715: A way is shown once to each agent thread, and one marked as returning comes back on a back-off counted in compactions

## Summary

- **Decided:** A way is shown once to each agent thread. The engine keeps a record, per thread and way, of the number of times it was shown and the compaction epoch of the last time, in the store that survives compaction. A way that has been shown stays quiet for the rest of the thread. A way whose frontmatter says `returns: true` may come back: after n showings it waits g^n compactions, with g the existing back-off factor, default 2. The core posture is not a way and still returns at every compaction. The text of any way stays available through `ways_read`.
- **Trades away:** After a compaction a thread no longer sees the text of most ways it was shown, so a lesson the compaction summary lost stays lost unless the agent looks it up. Repetition as a correction for drift becomes something a way's author asks for.
- **One-way?** No. The record is session-scoped state, and marking every way as returning with a factor of 1 gives back one showing per window.
- **Probes:** *Confident:* a way shown early in a long session, then compacted away, stays silent when the agent does that same kind of work ten windows later. *Not confident:* a returning way waits 2 compactions, then 4, then 8. In a session that compacts twice a day that is a day of silence; is that right for the few ways that matter most?
- **Inversion:** At one end a way returns whenever its text has left the context, which is today's rule. At the other nothing ever returns. This record takes the second as the default and lets a way opt out of it.

## Context

ADR-711 made each refire wait twice as long as the last, counted in tokens, and granted one fire after each compaction because the compaction removed the text. The operator agreed at the time that a new window means the text is lost.

The grant cancels the back-off in a session that compacts often. A compaction clears the clock the wait is measured from, so the wait never applies, and a way that keeps matching returns in every window. Nearly every repeat in the log follows a compaction. The session ADR-711 modelled as its compaction-heavy example had compacted 7 times. A Codex session since then compacted 17 times in about a day.

Two assumptions failed. Losing the text is not the same as losing the lesson: an agent reported instructions it had already taken in as noise. And tokens are not a clock every harness has: Codex gives its hooks no token position, so a wait counted in tokens cannot elapse there. Every harness that compacts can report that it did.

## Decision

### 1. What is recorded

For each agent thread and way: n, the number of times the way was shown, and the compaction epoch of the last showing. Both live in the store that holds n today, outside the runtime folder, so neither a compaction nor a resume clears them. Main and each subagent keep separate records, as ADR-711 item 1 decided. The epoch belongs to the session and grows by one at each compaction.

### 2. A way that has been shown stays quiet

A way with n of 1 or more does not fire again in that thread, in the same window or a later one. A new thread, such as a subagent or the session a `/clear` starts, has no record and gets its own first showing.

### 3. A way may be marked as returning

- `returns: true` in a way's frontmatter allows it back. After n showings it may fire once the epoch has moved by g^n since the last one: 2 compactions, then 4, then 8 at the default.
- Within one window a returning way also keeps the token wait of ADR-711 item 2, where the harness reports a position. Where it reports none, the way does not return within the window.
- The default is absent, meaning the way does not return. A way is marked only with evidence that threads drift without it. The review of the corpus starts from none marked.

### 4. What stays as it was

- The core posture returns after every compaction. It is small, and it tells the agent that ways exist and how to look them up.
- A `ways_read` pull sets the record, so injection does not repeat what the agent just read, and does not count toward n.
- A way counts as shown only once the host has written it.

### 5. What the log says

`way_suppressed` gains a reason: `shown`, `waiting` with the compactions left, or the token wait. A replay of the recorded rows is a regression test, so a later change to the rule shows its effect before it ships.

## Consequences

### Positive

- On the recorded rows, 78% fewer fires in Codex main threads and 67% fewer in Claude Code main threads, if no way is marked.
- The rule needs one signal, a compaction, that every supported harness reports.
- A resume no longer brings every way back.

### Negative

- A thread can lose guidance it still needed, and nothing in the log shows that directly.
- Authors have one more field, and marking a way is a judgement.

### Neutral

- `refire:` keeps its meaning for returning ways only. On other ways it has no effect, and the linter says so.
- First showings are not reduced. A way that matches the wrong action is still shown once. That is a matching problem, for a later record.

## Alternatives Considered

- **Keep ADR-711's grant.** Rejected by the operator and by the log: it returns every way in every window.
- **Put every way on the compaction back-off.** Saves 55% and 46% on the same rows. Not chosen as the default, because most repeats were of ways the agent had taken in, but it is what `returns: true` does for one way.
- **Keep the token clock across compaction.** ADR-711 considered it. It cannot work where the harness reports no position, and where a position drops after a compaction the engine discards the stored clock as stale.
- **Once per session with no exception.** Simpler, and the same as this record with no way marked. Not chosen because it leaves no remedy for a way whose absence does harm.

## References

- ADR-711: the per-thread count and the geometric back-off this record keeps; the compaction grant and the meaning of `once` it changes.
- ADR-126: the `refire:` field.
- ADR-521: a compaction and a token position as things the engine asks a harness for.
