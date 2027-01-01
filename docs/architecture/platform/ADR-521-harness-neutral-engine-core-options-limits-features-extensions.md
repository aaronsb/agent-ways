---
contract: adr/v1
kind: decision
verb: change
capability: [config, disclosure, attend]
extends: [ADR-520]
amends:
  - ADR-520#4. Configuration
  - ADR-520#7. The capability declaration
basis:
  - operator: aaronsb
    level: directed
    said: "I want to be consistent with options across agents. agent-ways needs to become a fully abstracted engine."
    via: "the operator in chat with the Claude Code session that wrote this record, 2026-12-30"
  - operator: aaronsb
    level: guided
    said: "kind of like how, idunno, vulkan abstracts the gpu but still lets you at it"
    via: "the same chat, 2026-12-30; the source of the core, limits, features and extensions split"
  - operator: aaronsb
    level: directed
    said: "we have to have an abstractor for each code harness"
    via: "the same chat, 2026-12-30"
  - operator: aaronsb
    level: directed
    said: "attend works great, ways was a nightmare"
    via: "the same chat, 2026-12-30, on the two in Codex; the reason item 3 gives each its own switch"
  - evidence: "`ways settings list` at 7b3bc832: attend's listening switch is `mods.attend.listening` for Claude Code and `harnesses.codex.extensions.attend.listening` for Codex. Every other delivery setting is listed under `mods.attend` alone"
  - evidence: "tools/ways-cli/src/session.rs at 7b3bc832: the token position is the last usage figure in a Claude Code transcript, and an unreadable transcript reads as 0. Every Codex way_fired row sampled carries token_position 0"
  - evidence: "tools/agent-ways-codex/src/main.rs at 7b3bc832: one static list runs attend's operation and the ways operation, and the Codex plugin carries both, so disabling the Codex target to stop ways also stopped attend"
  - upstream: "openai/codex at tag rust-v0.180.0, read and not run: hook additionalContext becomes a message with the role `developer` (core/src/context/hook_additional_context.rs); a hook's text is cut to about 2,500 tokens by default (hooks/src/output_spill.rs); the skills list takes 2 percent of the context window (ext/skills/src/render.rs); `thread/queue/add` stores a message for a thread and starts a turn only when the thread is idle (ext/queue/src/service.rs)"
  - precedent: ADR-420
  - precedent: ADR-520
  - precedent: ADR-706
observable:
  - "run: `ways settings list` shows the same option names for every harness in the registry"
  - "run: setting an option whose feature a harness lacks reports `not available in <harness>` with the reason, and changes nothing for that harness"
  - "run: with ways off and attend on for a Codex target, a peer message arrives and no way is shown"
  - "run: a limit an adapter does not know reaches the engine as unknown, and a test fails when an adapter reports 0 in its place"
  - "run: the literal test finds no harness name or path in the engine crates, and its allowlist for them is empty"
agent:
  name: Claude
  model: claude-opus-5-6
considered:
  - operator: aaronsb
    said: "the two adrs capture what I'm thinking. it's still a bit experimental but worth while to improve from what we have now"
    via: the operator in chat with the Claude Code session that wrote this record, 2026-12-31, answering whether to accept both records so work can start
  - operator: aaronsb
    said: "3. yes"
    via: the operator in chat with the Claude Code session that wrote this record, 2026-12-31, answering whether ADR-521 may be updated to drop Codex's queue in favour of the wake attend uses now
status: accepted
date: 2026-12-30
deciders:
  - aaronsb
related:
  - ADR-401
  - ADR-420
  - ADR-512
  - ADR-520
  - ADR-706
  - ADR-714
  - ADR-715
---

# ADR-521: The engine names no harness: one set of options for every agent, limits and features it queries, and named extensions for what only one harness has

## Summary

- **Decided:** The ways and attend engines make every decision and name no harness. Three things meet them. *Core options* have one name, one meaning and one default for every agent. *Limits and features* are facts an adapter reports and the engine asks for, and a fact it does not know is reported as unknown. *Extensions* are what only one harness can do; each has a name that carries its harness, lives with that harness's adapter, and is switched on by name. An option a harness cannot honour says so and is never ignored in silence or imitated.
- **Trades away:** The freedom to tune one harness by changing its adapter's behaviour. A difference between agents has to be a reported fact, an override the user can see, or a named extension. Settings under `mods.attend` move, so existing files need a second name read for a while.
- **One-way?** Expensive. Option names are a public surface once users set them. The old names stay readable, so the move itself can be undone.
- **Probes:** *Confident:* Codex and Claude Code get the same default for everything, even where Codex handles injected text worse; a gentler Codex setting is an override you can see and change. *Not confident:* ways and attend each get their own switch per agent, and turning ways off for one agent never touches the others.
- **Inversion:** At one end the engine hides every difference and imitates what is missing. At the other each harness has its own product. Vulkan sits outside that choice: one core that behaves the same everywhere, facts the caller must ask for, and direct access to the special parts by name.

## Context

ADR-520 gave harnesses one interface for detection, activation, configuration, runtime, delivery and capabilities. Installation went through it. The decisions about guidance did not. The ways engine still reads Claude Code's transcript for its clock, assumes one command per tool call, and assumes injected text arrives as a reminder.

In Codex those assumptions failed without an error. The clock read 0. A script of many commands was matched as one. Heuristic advice arrived with a developer's authority. The option names differ too, so what a user learns about one agent does not carry to the other. And one switch covered both ways and attend, so the user lost the part that worked in order to stop the part that did not.

## Decision

### 1. Core options are the same for every agent

- Each option has one name, one meaning and one default. `attend.listening` means the same in every harness.
- A value for one agent goes in the settings file of that agent's home, which ADR-184 gave every target, under the option's own name. So any option can be set for one agent and none is special to it. `ways settings set <option> <value> --target <home>` writes it. The layers are the default, the user's file, the agent home's, then the project's.

  > Edited 2026-12-31, before this record was published: it first named a second override, `harnesses.<kind>.<option>`. The settings file of a target already did this for every option in the ways file, and lacked only a command that writes it.
- Defaults do not differ by harness. When one is wrong for a harness, the engine derives a better one from a limit that harness reports, or the default changes for all.
- `ways settings` shows, for each agent, the value in force, where it came from, and whether that harness can honour it.
- `mods.attend.*` and `harnesses.codex.extensions.attend.*` are read as their core names. New writes use the core name.

### 2. An adapter reports limits and features

- A **limit** is a number or a fact: the size of the context window, how full it is, the bytes one hook may add, the time a hook may take, and the authority injected text carries.
- A **feature** is something a harness can do, from the facility table of ADR-520 item 7. The table gains: reporting a compaction, reporting a token position, waking an idle session, holding messages for a busy or closed one, and running a hook without holding up the tool.
- **Unknown is an answer.** An adapter that cannot tell says so. It never sends 0 or a guess. The engine then takes the quieter choice: show less, wait longer, start no turn.
- An adapter turns a tool payload into the actions it contains, so a script of several commands reaches the engine as several actions, each marked as reading or changing something.
- An adapter holds no policy. Whether a way fires, how often, how much text fits in a window, whether the judge runs first, and whether a message may start a turn are decided in the engine from options and reported facts.

### 3. Ways and attend are separate products of one engine

Each has its own switch, for every agent and for one agent. Neither needs the other installed. A harness plugin may carry both, and each of its hooks checks the switch of the product it serves.

### 4. Delivery is chosen by feature

attend keeps the inbox, the sender, the frame, the reply path and the record of what was delivered. It hands a framed batch to the strongest transport a harness reports: a wake, then the end of a turn. For Claude Code the wake is the attend mod; for Codex it is `turn/start` through its app server. A message takes the same form whichever transport carries it, and one session never holds more than one waiting batch from attend.

> Edited 2026-12-31, with the operator's agreement, before a release carried this record: it first put a harness's own queue ahead of the wake, with `thread/queue/add` for Codex. Compared case by case on Codex 0.180.0, that queue came out equal or worse. An item is one turn each and cannot join messages that arrive later, it starts a turn when a closed session is resumed even if listening has been turned off since, and it is not visible in the terminal while it waits. attend's inbox already holds messages durably. The comparison, and what would change the answer, are in `docs/attend-and-monitor/delivery.md`.

### 5. Extensions give direct access

- What only one harness offers is an extension named `<harness>.<name>`: Claude Code's theme and image mods, or a Codex status line provider.
- An extension's code and options live with its adapter. It is off until switched on by name, except where an earlier record ships it on. The engine never depends on one.
- When a second harness gains the same ability, a decision moves it into the core as a feature with one set of options, and the old name is read as the new one.

### 6. What holds the line

- The dependency and literal tests of ADR-520 item 8 cover the ways and attend engine crates, and their allowlists shrink to nothing.
- The conformance suite runs one set of engine scenarios against every adapter: the same options and the same events give the same decisions, apart from differences a reported fact explains.
- A stub adapter that answers unknown to everything is part of the suite. The engine must work with it, quietly. It stands for the next harness.

### 7. Order of work

1. Separate switches for ways and attend, so attend returns to Codex with ways off.
2. The record of ADR-715 in the shared engine.
3. Limits and features in `harness-api`, with the Claude Code answers moved out of the engine and no change in its behaviour, then the Codex answers.
4. Core option names, with the old names read.
5. Delivery chosen from the facility table, with the wake and the end of a turn as the transports.

Ways stays off in Codex until a replay of the recorded sessions, and then a live trial, shows the guidance is wanted.

## Consequences

### Positive

- A user learns the options once.
- A third harness needs an adapter that answers questions, and works from the first day with most answers unknown.
- A wrong assumption shows up as an unknown or a refused option instead of a clock stuck at 0.

### Negative

- Moving the Claude Code reads out of the engine touches code that works today.
- Two names for one setting have to be read until the old ones are retired.
- Quiet on unknown means a new harness may at first show too little.

### Neutral

- What makes a way worth showing at a given moment is a matching question. This record gives the engine separate actions to match on, and leaves the test itself to a later record.

## Alternatives Considered

- **Let each adapter carry its own policy.** The first proposal in the session that led here: pointers in place of full text, a smaller limit and no judge, for Codex only. Rejected: the same option would mean different things in different agents.
- **Imitate missing features.** Rejected in ADR-420 and again here. An imitation hides the difference until it fails.
- **Offer only what every harness has.** One set of options with nothing to query. Rejected: the weakest harness would set the limit for all of them.
- **Keep `mods.*` for Claude Code and `harnesses.*` for the rest.** No migration. Rejected: it keeps the inconsistency this record removes.

## References

- ADR-520: the interface this record extends; items 4 and 7 amended.
- ADR-420: the neutral core, the adapters, and the rule against imitation.
- ADR-512: the `mods` settings whose attend keys move to core names.
- ADR-706: the tool catalog an adapter uses to name actions.
- ADR-714: the judge binding per harness.
- ADR-715: the disclosure rule that relies on a reported compaction.
- ADR-401: the envelope and sender fields a message keeps on every transport.
- Khronos, Vulkan specification, chapters on features, limits and extensions, https://registry.khronos.org/vulkan/ . Cited for the model from general knowledge, not read for this record.
- OpenAI Codex at tag rust-v0.180.0, https://github.com/openai/codex/tree/rust-v0.180.0/codex-rs , for the files named in the basis.
