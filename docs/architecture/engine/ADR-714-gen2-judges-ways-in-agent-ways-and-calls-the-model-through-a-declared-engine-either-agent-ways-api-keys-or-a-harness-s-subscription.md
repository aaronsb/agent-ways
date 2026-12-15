---
contract: adr/v1
kind: decision
verb: change
capability: [matching, attend]
amends:
  - ADR-708#Decision
  - ADR-418#10. The judge
basis:
  - operator: aaronsb
    level: guided
    said: "but I think a split in the ways firings and judge decisions out of claude code and into agent-ways is ideal, because it equalizes any agent harness enrolled in it"
    via: "the Claude Code session coordinating gen2, 2026-12-15, recorded on #1504 the same day; the operator named the split and its reason, and the operator's answer to this record's probes, under considered, set the two engine kinds behind one abstraction"
  - evidence: 'on gen2 at f7ac85fe: tools/ways-cli/src/cmd/scan/gate.rs:402 sends a request to the session''s judge host as a job when the provider is `claude-code`, and every other provider''s request to the ways agent; tools/ways-cli/src/session/judge_jobs.rs keeps those jobs as files (`jobs/<id>.json`, `.taken`, `.answer`) in the session''s runtime directory, with `resolution.json` and `host` under the judge state root; tools/ways-cli/src/cmd/judge_jobs.rs serves the `ways judge host|take|answer` verbs that only a Claude Code judge host runs'
  - evidence: 'on gen2 at f7ac85fe: tools/ways-agent-core/src/protocol.rs:195 and :222 define `JudgeJob` (model, system, prompt, max_tokens, timeout_ms, effort) and `JudgeAnswer` (text or reason, and usage), the request and the answer a judge job carries; the hook side builds the request and parses and validates the verdict, and the mod carries text and usage only (plugins/ways-judge/README.md, Budgets)'
  - evidence: 'on gen2 at f7ac85fe: plugins/ways-judge/hooks/register.ts:208 sends each job through `$.model.complete`, and plugins/ways-judge/README.md says the mod registers as the session''s judge host, takes jobs and answers them, and does nothing else; its `tool.call` hook covers `JUDGED_TOOLS` (plugins/ways-judge/hooks/lib.ts:44), a list kept equal to the Claude `settings.json` matchers by `make test-plugins`, and for those tools it stops Ctrl+B and a Bash timeout from moving a call to the background and hides live output, whichever engine the session judges on (README lines 35, 36 and 39)'
  - evidence: 'on gen2 at f7ac85fe: plugins/attend/hooks/register.tsx:1874 `judgeBoundary` runs `ways judge continuance --host`; on the `claude-code` engine the verb prints a job, which the attend mod sends through `$.model.complete` (line 1881) and passes back with `--parse`; a fallback becomes `doubt` (plugins/attend/hooks/boundary.ts:485)'
  - evidence: 'on gen2 at f7ac85fe: tools/ways-agent-core/src/engine.rs:76-104 `resolve_session` resolves `claude-code` to itself only when a Claude Code judge host registered for the session, else to the first key engine, else to no engine, and resolves an unset engine to the first shipped profile with a key, which the host never changes; a Codex session never registers a host, so with `gate.engine: claude-code` and no key a Claude Code session with the mod is judged and a Codex session is not'
  - evidence: 'on gen2 at f7ac85fe: tools/ways-cli/src/cmd/scan/gate.rs:384-390 returns the gate unjudged, as with `gate.mode: off`, when no engine is named and no key is configured (reason `no key`)'
  - evidence: 'on gen2 at f7ac85fe: tools/harness-api/src/hook.rs:81 gives the neutral `Stop` event only `stop_hook_active`; tools/harness-codex/src/lib.rs:112-128 reads no `last_assistant_message`, although Codex''s Stop payload carries one (tools/harness-codex/tests/fixtures/stop-initial.json); tools/ways-cli/src/cmd/hook/response.rs:32 records the last reply only from a Claude Code transcript at Claude Code''s Stop hook, and the prompt lane reads that record (tools/ways-cli/src/cmd/hook/neutral.rs:47-50), so a Codex session''s prompt is judged without the reply before it'
  - evidence: '#1504, the architecture map of gen2: its row for the relevance judge''s model had planned to turn `claude-code` into a host-completion capability any harness could offer; its comment of 2026-12-15 15:51 UTC recorded this record''s first draft, which retired the engine, and its comment of 17:21 UTC records the operator''s answer to this record, which replaces that draft'
  - evidence: '#1501, continuity through declared host capabilities: on a host with no judge, the boundary decision is deterministic and ends in "checkpoint written, manual resume"; attend owns the decision and the host reports observations'
  - precedent: ADR-196
  - precedent: ADR-502
  - precedent: ADR-420
  - precedent: ADR-519
  - precedent: ADR-708
  - precedent: ADR-418
agent:
  name: Claude
  model: claude-opus-5-5
considered:
  - operator: aaronsb
    said: "we should have a declaritve type where we take advantage of provider subsidized subscription access to models. claude code does this, as well as codex on subscription. this means that move the api only judge system into agent-ways, which offers a generalized judge that works with any harness, and we have harness specific judges that operate within the TOS limits of those account subscriptions. Both modes interact with the same abstraction layer"
    via: "the question tool in the Claude Code session that coordinates gen2, 2026-12-15; reversed the draft's retirement of the Claude Code engine: items 1, 2, 3 and 5 now state the declared engine type with an API engine and harness-specific subscription engines behind one abstraction"
    covers: [retire-engine]
  - operator: aaronsb
    said: "see my first answer [the declared engine type in the answer to retire-engine]"
    via: the question tool in the Claude Code session that coordinates gen2, 2026-12-15; item 4's gate-off rule now applies when neither an API key nor a subscription engine is available
    covers: [no-key]
observable:
  - 'run: on gen2, `ways agent status` in a Claude Code session with the ways-judge mod loaded lists the API engines with a key and the Claude Code subscription engine, and names the engine the session resolved to and why'
  - 'see: with no key configured, a Claude Code session with the ways-judge mod logs `judge_call` lines under the Claude Code subscription engine, and a Codex session in the same project logs no `judge_call` and no `gate_fallback`, and its ways fire as with `gate.mode: off`'
  - 'see: with a key configured and `gate.engine` naming that key''s engine, a Claude Code session and a Codex session in one project each log `judge_call` lines from the ways agent for the prompt lane and a tool lane, and each prompt-lane request carries the reply before the prompt as its first turn'
  - 'see: with no key and no subscription engine, a wrap at a boundary ends with the handoff written and no compaction or resume'
  - 'run: during a judged prompt in a Claude Code session on the subscription engine, the session''s job files appear under `$XDG_RUNTIME_DIR/agent-ways/sessions/<member-id>/` and nowhere under `claude-sessions`'
status: accepted
date: 2026-12-15
deciders:
  - aaronsb
related: [ADR-188, ADR-196, ADR-418, ADR-420, ADR-502, ADR-519, ADR-706, ADR-708, ADR-712, ADR-713]
---

# ADR-714: gen2 judges ways in agent-ways and calls the model through a declared engine, either agent-ways' API keys or a harness's subscription

## Summary

- **Decided:** In gen2, agent-ways makes every judge decision for every harness: it builds the judge request, parses and validates the verdict, runs the relevance gate on each lane, decides refire and disclosure, and, with #1501, makes the continuance decision. The model call goes through a judge engine, which is a declared type with two kinds behind one abstraction. The API engine is agent-ways' own: the ways agent calls a provider on a key agent-ways holds, today Anthropic or OpenRouter, and it works under any harness. A subscription engine belongs to one harness: that harness's adapter declares it where the harness lets an extension call a model on the user's subscription, and only where the subscription's terms allow that. Claude Code's subscription engine is the ways-judge mod calling `$.model.complete`; Codex's is not yet verified. Both kinds take the same request from agent-ways and return the same answer to it, through the job protocol that exists today. A session resolves one engine, by the `gate.engine` rule it has today. With no engine available, the relevance gate is off and the continuance decision is deterministic. The judge reads harness-neutral inputs: the reply before the prompt from the neutral Stop event, and the judged tool calls from the adapter's tool map. gen1 on `main` is unchanged.
- **Trades away:** agent-ways maintains two engine kinds and one adapter piece for each subscription engine. Each subscription engine depends on its harness's terms and on an extension API the harness can change, such as Claude Code's preview mod API. Judging quality and speed differ by engine and model, so two users with the same settings under different harnesses can be judged differently when one has a subscription engine and the other uses a key. In Claude Code, the ways-judge mod's hooks on tool calls still block Ctrl+B backgrounding and live output for the judged tools until open question 2 is solved. The record forecloses a judge that a harness runs on its own terms, with its own prompt or verdict.
- **One-way?** Not yet. gen2 is unpublished, so each decision here can be changed in one session. It becomes one-way at gen2's publication, when adapters, mods and users' `agent.yaml` files depend on the engine type, the engine names and the job protocol.
- **Probes:**
  - *Confident (retire-engine):* You said judging should move out of Claude Code into agent-ways so that every harness is treated the same. Should gen2 remove the Claude Code engine entirely, rather than keep it as an optional engine that only Claude Code sessions can use? For it: an engine only one harness can use is the difference between harnesses you want gone, and removing it also removes the ways-judge mod, whose hooks on tool calls stop Ctrl+B backgrounding and live output in Claude Code. Against it: a Claude Code user with no key loses judging that costs them nothing extra today, which is the reason the engine was built (ADR-708). Lean: retire it.
  - *Not confident (no-key):* With no key, should gen2 run with the relevance gate off, so ways fire on keyword patterns and embeddings alone, and decide wraps deterministically, rather than require a key at install? For it: agent-ways still installs and works for someone with no provider account, and the gate is already off without a key today. Against it: the setup step already warns that the quality of ways drops without a judge, and in gen2 every user who adds no key gets that, on Claude Code too. Lean: gate off.
  - *Answered 2026-12-15:* the operator answered retire-engine with a declared engine type of two kinds behind one abstraction: agent-ways' API engine for any harness, and harness-specific subscription engines within each subscription's terms. That reversed the draft, which retired the Claude Code engine (items 1, 2, 3 and 5). The operator answered no-key by pointing to that answer, and item 4 now applies when neither engine kind is available.
- **Inversion:** At one end, each harness judges with whatever model it offers and on its own terms, so the judge's decisions differ by harness. At the other end, agent-ways makes every judge call itself on its own keys, and no harness supplies a model. This record keeps every decision at the second end and lets the model call come from either: a harness may supply the model, and never the decision.

## Context

Terms used here. A harness is an agent program such as Claude Code or Codex, and an adapter is the crate that reads one harness's files and hook payloads for the harness-neutral core (ADR-420). gen1 is agent-ways as published from `main`, built for Claude Code; gen2 is its next generation on the `gen2` branch, over the harness-neutral core (ADR-519). A way fires when the ways engine's matcher selects it and the engine discloses its text to the session. The relevance judge, or gate, asks a model whether each way the matcher selected is relevant to the conversation, and a way judged irrelevant is not shown (ADR-196). The continuance judge decides at a wrap boundary whether a session stops, compacts or continues (ADR-418). An engine is the model source a judge runs on. The ways agent is agent-ways' resident daemon, one per user, which holds the provider keys and makes the key engines' calls (ADR-502). A job is one judge request written as a file for a model source outside the ways agent to answer.

gen1 has two kinds of engine. The key engines, `anthropic` and `openrouter`, run in the ways agent on a key agent-ways stores. The Claude Code engine, `claude-code`, runs inside a Claude Code session: the gate writes each request as a job file, the ways-judge mod claims it and sends it through Claude Code's mod call `$.model.complete` on the session's signed-in account, and the mod writes the answer back (ADR-708). The continuance judge works the same way: on `claude-code`, `ways judge continuance` prints a job, and the attend mod sends it through `$.model.complete` itself. In both cases agent-ways already builds the request and parses the verdict, and the mod carries only text and usage.

Only a Claude Code session can host that engine. A Codex session that names `claude-code` judges on a key, or not at all, so the same settings judge a Claude Code session and leave a Codex session unjudged. #1504, the architecture map of gen2, had planned to make model completion a host capability that any harness could offer. On 2026-12-15 the operator directed that the ways firings and the judge decisions move out of Claude Code into agent-ways, "because it equalizes any agent harness enrolled in it". This record's first draft read that direction as retiring the Claude Code engine and judging only on keys. The operator answered its probe the same day with the design this record now states: a declared engine type, with agent-ways' API engine for any harness and harness-specific engines that use a subscription within its terms, both behind the same abstraction.

## Decision

> Edited 2026-12-15: the operator answered the retire-engine probe with "we should have a declaritve type where we take advantage of provider subsidized subscription access to models … Both modes interact with the same abstraction layer" (full answer under considered). The draft read: agent-ways makes every judge call through the ways agent on a key agent-ways holds, for every harness, and no harness supplies a model (item 1); the Claude Code engine is retired in gen2 with the judge job files, the `ways judge host|take|answer` verbs, the ways-judge mod, the `ClaudeCode` provider and the attend mod's `$.model.complete` call, and `ways judge-setup` offers an Anthropic key, an OpenRouter key and no judge (item 2); and gen2 reads an `agent.yaml` that names `claude-code` as if no engine were named (item 2). Items 1, 2, 3 and 5 below replace that text. Item 6 is the draft's item 3, unchanged, and item 4 now applies only when no engine of either kind is available.

### 1. One judge abstraction in agent-ways

- agent-ways makes every judge decision, in the same way for every harness. It builds the judge prompt, sends the request to the session's engine, parses and validates the verdict, and applies it: the relevance gate on each lane (prompt, state, command, file, task, tool and post-tool), refire and disclosure, and, with #1501, the continuance decision at a wrap boundary.
- A harness never decides which way fires or what a verdict means. A harness supplies observations, such as the prompt, the tool call and the reply before the prompt, and at most a model call through a subscription engine (item 2).
- The engine profiles in `tools/ways-agent-core/profiles.yaml`, the user layer in `agent.yaml`, the per-session resolution of one engine (ADR-708 item 2) and the fail-open rules of each lane carry over from gen1.

### 2. Judge engines are a declared type with two kinds

| Kind | Who provides it | What makes the call | Where it works |
|---|---|---|---|
| API engine | agent-ways | the ways agent, on a provider key agent-ways holds; today `anthropic` and `openrouter` | under any harness |
| Subscription engine | the harness's adapter | a mechanism the harness gives extensions to call a model on the user's subscription | under that harness only |

- **The API engine** is agent-ways' own. The ways agent receives the request on its socket and calls the provider, as the key engines do in gen1.
- **A subscription engine** is harness-specific. For Claude Code it is the ways-judge mod, which takes a job and sends its request through `$.model.complete`, as ADR-708 describes. For Codex on a subscription, the mechanism is not verified (open question 1).
- An adapter declares a subscription engine only where the harness's subscription terms allow an extension to make such calls. Verifying those terms, and recording what was checked, is part of adding a subscription engine. Each subscription engine operates within the terms of its harness's subscription.
- Both kinds take the same request from agent-ways and return the same answer to it. The request is `JudgeJob` and the answer is `JudgeAnswer` (`tools/ways-agent-core/src/protocol.rs`). The API engine receives the request on the ways agent's socket. A subscription engine receives it as a job file (`tools/ways-cli/src/session/judge_jobs.rs`), which the harness side takes and answers. In gen2 the job files live in the session's runtime folder, `$XDG_RUNTIME_DIR/agent-ways/sessions/<member-id>/` (ADR-519 item 4).
- A subscription engine carries text and usage only. It neither builds the prompt nor reads the verdict, so a judge's behaviour changes with the engine's model and not with the harness's code.
- The author's choice, not the operator's: one subscription engine per harness serves both the relevance judge and the continuance judge, so Claude Code's continuance request reaches the same engine as its relevance requests. How the continuance request reaches it is open question 2.

### 3. Declaration and choice

- agent-ways' configuration declares the API engines: the shipped profiles and any profile the user writes on those providers. An API engine is available when its provider has a key.
- A harness adapter declares its subscription engine as a capability of the harness, the "model completion for judges" capability in #1504's host table. A declared subscription engine is available to a session when its taker registered for that session, as the ways-judge mod's `ways judge host` registration does in gen1.
- Each session resolves one engine at its first judge request and holds it for the session, by the `gate.engine` rule in `agent.yaml` (ADR-708 item 2). A named engine runs when it is available. A named subscription engine that is not available falls back to the first API engine with a key, as `claude-code` does in gen1. A named API engine without a key leaves the session with no engine, as in gen1.
- The author's choice, not the operator's: when `gate.engine` is unset, the session takes its harness's subscription engine when one is declared and available, because it costs the user nothing beyond the subscription, and otherwise the first API engine with a key, Anthropic then OpenRouter. This reverses gen1's rule for an unset engine, under which a loaded mod never changes the engine (ADR-708 item 2); open question 3 asks whether the operator wants the reversal.
- `ways judge-setup`, which the installer and `ways manage update` run, offers the subscription engine of the harness being set up when its adapter declares one, then an Anthropic key, an OpenRouter key and no judge.

### 4. With no engine, nothing is judged

- With no key and no available subscription engine, the relevance gate is off: ways fire on keyword patterns and embeddings alone, as with `gate.mode: off`, and nothing is logged as a judge failure. The gate already behaves this way when no engine is named and no key exists (`gate.rs:384-390`).
- With no engine, the continuance decision is the deterministic one #1501 describes: the handoff is written as a checkpoint, and the session waits for a manual resume, with no compaction and no relay resume. #1501 decides that rule and where it runs.
- A key that fails at call time, a provider error, a deadline or an unclaimed job keeps each lane's current fail-open rule (ADR-196 item 7, ADR-708 item 5, ADR-712).

### 5. The ways-judge mod is Claude Code's subscription engine

- In gen2 the ways-judge mod (`plugins/ways-judge/`) stays as Claude Code's subscription engine, reduced to mechanism: it registers as the session's taker, takes a job, sends the job's request through `$.model.complete`, and returns the text and usage as the answer. It decides nothing.
- The mod hooks `tool.call` for the tools in `JUDGED_TOOLS` so that a take is waiting while the tool lanes write jobs. A mod hook on a tool stops Ctrl+B and a Bash timeout from moving the call to the background and hides its live output, whenever the mod is loaded and whichever engine the session judges on (`plugins/ways-judge/README.md`, What it costs). gen2 should take jobs without a hook on every tool call where Claude Code allows it (open question 2).
- `JUDGED_TOOLS` mirrors Claude Code's `settings.json` matchers and serves only this mod's hook registration. Which tool calls reach a judged lane is still decided by the adapter's tool map (item 6).

### 6. Firing stays in the ways engine, and the judge's inputs are harness-neutral

- Matching, the gate, refire and disclosure run in the ways engine for every harness. A harness never decides which way fires.
- The reply before the prompt reaches the prompt lane on the neutral Stop event. The neutral `Stop` event gains a field for the last assistant reply. The Claude Code adapter fills it from the transcript, as `response.rs` reads it today, and the Codex adapter fills it from the `last_assistant_message` field of Codex's Stop payload. Today neither the neutral event nor the Codex adapter carries that field, so a Codex session's prompt is judged without the reply before it; this record makes carrying it part of gen2.
- The tool calls that reach a judged lane come from the adapter's tool map: Codex's table in `harness-codex/src/tools.rs` today, and the shipped per-harness catalog of ADR-706 once it is accepted. Nothing in the judging path itself keeps a list of one harness's tool names.

### 7. Out of scope

- A local-model engine, run by the ways agent, would be another engine behind the same abstraction, serving every harness and giving a user with no key and no subscription engine a judge (#666).
- The continuity policy itself, including where the boundary decision runs and the deterministic rule's details, is #1501's.
- Judge prompts, thresholds and models are tuned elsewhere (ADR-713).

## Consequences

### Positive

- Two sessions on the same engine are judged by the same prompt, the same verdict rules and the same model, whichever harness runs them.
- A new harness gets the relevance judge and the continuance judge through the API engine by sending its events through an adapter. A subscription engine for it is a later addition in its adapter, and the judging code does not change.
- A user whose harness has a subscription engine is judged with no API key and at no cost beyond the subscription.
- The subscription engines and the API engine share one request and one answer, so a fix to the judge prompt or the verdict parser applies to every engine at once.

### Negative

- agent-ways maintains two engine kinds: the ways agent's provider calls, and the job protocol with a taker for each harness that has a subscription engine.
- Each subscription engine depends on its harness's terms and its extension API. Claude Code's depends on `$.model.complete`, a preview mod API that can change between Claude Code builds.
- Judging quality and speed differ by engine and model. A Claude Code user on the subscription engine and a Codex user on a key engine can see different ways for the same conversation.
- In Claude Code, the ways-judge mod blocks Ctrl+B backgrounding and live output for the judged tools while it is loaded, until open question 2 is solved.
- Under the Claude Code subscription engine, the state lane at SessionStart shows its candidates unjudged, because no mod event wraps SessionStart (ADR-712 item 2).
- A user with no key and no subscription engine, such as a Codex user before Codex's engine exists, has no relevance gate and no continuance judge, and the quality of the ways they see drops, as the setup step's warning says.
- The neutral Stop event and both adapters change to carry the last reply, and the Codex adapter's Stop path, which hands nothing to the ways engine today, gains that work.

### Neutral

- ADR-708's Claude Code engine continues in gen2 as Claude Code's subscription engine. Its job files move to the runtime folder of ADR-519, and its engine becomes one declared by the Claude Code adapter. ADR-418 item 10's continuance request reaches the model through the session's engine, which on Claude Code may still be `$.model.complete`. When this record is accepted, each of those records gets a dated note at its end that points here.
- The ways agent's session listing and binary path still read Claude Code's directories today; ADR-420 and ADR-519 move them, and this record adds nothing to that.
- `ways agent cost` keeps the account-call clause that counts subscription-engine calls apart from billed ones (ADR-708 item 10's note).

## Alternatives Considered

- **Only the API engine, with the Claude Code engine retired.** This record's first draft. Not chosen: the operator answered that agent-ways should use subscription access where a harness offers it, within its terms, through the same abstraction as the API engine.
- **Each harness judges with its own model and its own logic.** Not chosen: the operator's direction moves the judge decisions into agent-ways so every harness is treated the same.
- **Subscription engines only, with no API engine.** Not chosen: a harness with no subscription engine, such as Codex today, would have no judge at all.
- **Require a key at install.** Every gen2 user would be judged. Not chosen: agent-ways would stop installing for someone with no provider account and no subscription engine, and the gate is already off without a key today.
- **A local-model engine now.** It would give every harness a judge with no key. Not chosen here: ADR-195 found the local reranker it measured no better than word overlap, and a local engine is a separate decision (#666).

## Open questions

1. **Codex's subscription engine.** How an extension can call a model on a Codex user's subscription, and whether Codex's terms allow it, are not verified. Candidates, none of them checked: running `codex exec` as a child process on the user's signed-in account; a model request through Codex's app server; and a sampling request from an MCP server, if Codex's MCP client supports sampling. The Codex peer verifies the mechanism and the terms before the Codex adapter declares an engine.
2. **Taking jobs without a hook on every tool call.** The ways-judge mod hooks the judged tools so that a take is waiting while their lanes write jobs, which costs Ctrl+B backgrounding and live output. gen2 should take jobs another way where Claude Code allows it, such as a take that runs for the whole session. The same answer decides how Claude Code's continuance request reaches the subscription engine: as a job the mod takes, or as gen1's printed job that the attend mod sends through `$.model.complete`.
3. **The default when `gate.engine` is unset.** The author's choice puts a declared subscription engine first. In ADR-708 the operator declined making the Claude Code engine the default when its mod is loaded, so that loading a mod never changes the engine or who pays. The other choice is gen1's rule: an unset engine takes the first API engine with a key, and a subscription engine runs only when named.
4. **Claude Code's terms for `$.model.complete`.** This record did not review Claude Code's subscription terms. The check item 2 requires of every subscription engine applies to Claude Code's engine before gen2's publication.
5. **How much of the last reply the neutral Stop event carries.** The prompt lane keeps 2,000 bytes of the reply today (`response.rs:20`). The author's default is that each adapter passes the whole reply and the core applies the cap, so both harnesses are cut the same way.

## References

- ADR-196 — the relevance gate: a yes or no judge on each candidate way, with fail-open rules per lane; its Context placed the gate in agent-ways because agent-ways serves other agent tools.
- ADR-502 — the ways agent: one daemon per user that holds the provider keys and makes the key engines' calls.
- ADR-708 — the Claude Code engine, which continues in gen2 as Claude Code's subscription engine, and the per-session engine resolution this record keeps for both engine kinds.
- ADR-418 — the continuance judge at a wrap boundary, whose request on the Claude Code engine is a `$.model.complete` call.
- ADR-420 — harness adapters over a harness-neutral core, which supply events and observations.
- ADR-519 — gen2's storage and activation, including the runtime folder that holds the job files and the user config that gen1 and gen2 share.
- ADR-706 — the per-harness tool catalog that maps native tool names to abstract tool types.
- ADR-712 — every candidate in every lane is judged, and the state lane's exception under the Claude Code engine.
- ADR-713 — the relevance judge's model and settings.
- ADR-195 — the measurement that set aside a local reranker as the judge.
