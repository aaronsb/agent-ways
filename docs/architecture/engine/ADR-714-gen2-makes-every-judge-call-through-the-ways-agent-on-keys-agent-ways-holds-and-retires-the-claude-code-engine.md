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
    via: "the Claude Code session coordinating gen2, 2026-12-15, recorded on #1504 the same day; the operator named the split and its reason, and the four items of this record, the no-key rule in item 4 among them, are the author's within that direction"
  - evidence: 'on gen2 at f7ac85fe: tools/ways-cli/src/cmd/scan/gate.rs:402 sends a request to the session''s judge host as a job when the provider is `claude-code`, and every other provider''s request to the ways agent; tools/ways-cli/src/session/judge_jobs.rs keeps those jobs as files (`jobs/<id>.json`, `.taken`, `.answer`) in the session''s runtime directory, with `resolution.json` and `host` under the judge state root; tools/ways-cli/src/cmd/judge_jobs.rs serves the `ways judge host|take|answer` verbs that only a Claude Code judge host runs'
  - evidence: 'on gen2 at f7ac85fe: plugins/ways-judge/hooks/register.ts:208 sends each job through `$.model.complete`, and plugins/ways-judge/README.md says the mod registers as the session''s judge host, takes jobs and answers them, and does nothing else; its `tool.call` hook covers `JUDGED_TOOLS` (plugins/ways-judge/hooks/lib.ts:44), a list kept equal to the Claude `settings.json` matchers by `make test-plugins`, and for those tools it stops Ctrl+B and a Bash timeout from moving a call to the background and hides live output, whichever engine the session judges on (README lines 35 and 36)'
  - evidence: 'on gen2 at f7ac85fe: plugins/attend/hooks/register.tsx:1874 `judgeBoundary` runs `ways judge continuance --host`; on the `claude-code` engine the verb prints a job, which the attend mod sends through `$.model.complete` (line 1881) and passes back with `--parse`; a fallback becomes `doubt` (plugins/attend/hooks/boundary.ts:485)'
  - evidence: 'on gen2 at f7ac85fe: tools/ways-agent-core/src/engine.rs:94-97 resolves `claude-code` to itself only when a Claude Code judge host registered for the session, else to the first key engine, else to no engine; a Codex session never registers a host, so with `gate.engine: claude-code` and no key a Claude Code session with the mod is judged and a Codex session is not'
  - evidence: 'on gen2 at f7ac85fe: tools/ways-cli/src/cmd/scan/gate.rs:384-390 returns the gate unjudged, as with `gate.mode: off`, when no engine is named and no key is configured (reason `no key`)'
  - evidence: 'on gen2 at f7ac85fe: tools/harness-api/src/hook.rs:81 gives the neutral `Stop` event only `stop_hook_active`; tools/harness-codex/src/lib.rs:112-128 reads no `last_assistant_message`, although Codex''s Stop payload carries one (tools/harness-codex/tests/fixtures/stop-initial.json); tools/ways-cli/src/cmd/hook/response.rs:32 records the last reply only from a Claude Code transcript at Claude Code''s Stop hook, and the prompt lane reads that record (tools/ways-cli/src/cmd/hook/neutral.rs:47-50), so a Codex session''s prompt is judged without the reply before it'
  - evidence: '#1504, the architecture map of gen2: its row for the relevance judge''s model had planned to turn `claude-code` into a host-completion capability any harness could offer; its comment of 2026-12-15 records the operator''s direction instead, which retires the engine and drops the "model completion for judges" row from the host capabilities'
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
observable:
  - 'run: on gen2, `rg -n "model\.complete" plugins/` finds nothing, `plugins/ways-judge/` does not exist, and `rg -n "ClaudeCode|claude-code" tools/ways-agent-core tools/ways-agent tools/ways-cli/src` finds no engine code'
  - 'see: `ways judge-setup` offers an Anthropic key, an OpenRouter key and no judge, in that order, under Claude Code and under Codex alike'
  - 'see: with a key configured, a Claude Code session and a Codex session in one project each log `judge_call` lines from the ways agent for the prompt lane and a tool lane, and each prompt-lane request carries the reply before the prompt as its first turn'
  - 'see: with no key configured, neither session logs a `judge_call` or a `gate_fallback`, ways fire as with `gate.mode: off`, and a wrap at a boundary ends with the handoff written and no compaction or resume'
  - 'see: in a Claude Code session on gen2, Ctrl+B moves a running Bash command to the background, and a Bash call shows its output while it runs'
status: proposed
date: 2026-12-15
deciders:
  - aaronsb
related: [ADR-188, ADR-196, ADR-418, ADR-420, ADR-502, ADR-519, ADR-706, ADR-708, ADR-712, ADR-713]
---

# ADR-714: gen2 makes every judge call through the ways agent on keys agent-ways holds, and retires the Claude Code engine

## Summary

- **Decided:** In gen2, agent-ways makes every judge call itself, through its own ways agent on a provider key agent-ways holds, in the same way for every harness. This covers the relevance judge on every lane and the continuance judge at a wrap boundary. No harness supplies a model. The Claude Code engine (`claude-code`, shown as "Claude Code internal") is retired in gen2 with everything that serves only it: the judge job files, the `ways judge host|take|answer` verbs, the ways-judge mod, the `ClaudeCode` provider, and the attend mod's `$.model.complete` call for the continuance judge. Firing stays in the ways engine for every harness. The judge reads its inputs from harness-neutral sources: the reply before the prompt from the neutral Stop event, and the judged tool calls from the adapter's tool map. With no key, the relevance gate is off and the continuance decision is deterministic. gen1 on `main` is unchanged.
- **Trades away:** A Claude Code user with no API key, who today can judge on their signed-in account through the Claude Code engine, gets no judging in gen2 until they add an Anthropic or OpenRouter key. Every judge call is then billed to that key rather than drawn from the account's plan. The record forecloses the host-completion capability that #1504 had planned, where any harness that offers a model call judges through it.
- **One-way?** No. gen2 is unpublished, and the retired code stays in gen1 and in git. Bringing the engine back after publication would be a new decision that restores the difference between harnesses this record removes, and it would cost a rebuild of the job handoff on gen2's paths, not a migration of data.
- **Probes:**
  - *Confident (retire-engine):* You said judging should move out of Claude Code into agent-ways so that every harness is treated the same. Should gen2 remove the Claude Code engine entirely, rather than keep it as an optional engine that only Claude Code sessions can use? For it: an engine only one harness can use is the difference between harnesses you want gone, and removing it also removes the ways-judge mod, whose hooks on tool calls stop Ctrl+B backgrounding and live output in Claude Code. Against it: a Claude Code user with no key loses judging that costs them nothing extra today, which is the reason the engine was built (ADR-708). Lean: retire it.
  - *Not confident (no-key):* With no key, should gen2 run with the relevance gate off, so ways fire on keyword patterns and embeddings alone, and decide wraps deterministically, rather than require a key at install? For it: agent-ways still installs and works for someone with no provider account, and the gate is already off without a key today. Against it: the setup step already warns that the quality of ways drops without a judge, and in gen2 every user who adds no key gets that, on Claude Code too. Lean: gate off.
- **Inversion:** At one end, each harness judges with whatever model it offers, so judging quality, speed and cost differ by harness. At the other end, agent-ways makes every judge call itself and no harness supplies a model. This record sits at the second end. What still differs between two users is whether they configured a key, never which harness they run.

## Context

Terms used here. A harness is an agent program such as Claude Code or Codex, and an adapter is the crate that reads one harness's files and hook payloads for the harness-neutral core (ADR-420). gen1 is agent-ways as published from `main`, built for Claude Code; gen2 is its next generation on the `gen2` branch, over the harness-neutral core (ADR-519). A way fires when the ways engine's matcher selects it and the engine discloses its text to the session. The relevance judge, or gate, asks a model whether each way the matcher selected is relevant to the conversation, and a way judged irrelevant is not shown (ADR-196). The continuance judge decides at a wrap boundary whether a session stops, compacts or continues (ADR-418). An engine is the model source a judge runs on. The ways agent is agent-ways' resident daemon, one per user, which holds the provider keys and makes the key engines' calls (ADR-502).

The judge has two kinds of engine today. The key engines, `anthropic` and `openrouter`, run in the ways agent on a key agent-ways stores. The Claude Code engine, `claude-code`, runs inside a Claude Code session: the gate writes each request as a job file, the ways-judge mod claims it and sends it through Claude Code's mod call `$.model.complete` on the session's signed-in account, and the mod writes the answer back (ADR-708). The continuance judge works the same way: on `claude-code`, `ways judge continuance` prints a job, and the attend mod sends it through `$.model.complete` itself.

Only a Claude Code session can host that engine. A Codex session that names `claude-code` judges on a key, or not at all, so the same settings judge a Claude Code session and leave a Codex session unjudged. #1504, the architecture map of gen2, had planned to make this a host capability that any harness could offer. On 2026-12-15 the operator chose instead to move the judge decisions out of Claude Code into agent-ways, "because it equalizes any agent harness enrolled in it".

## Decision

### 1. agent-ways makes every judge call

- The relevance judge on every lane (prompt, state, command, file, task, tool and post-tool) and the continuance judge both send their requests to the ways agent, which calls the provider on a key agent-ways holds. This holds for every harness.
- A harness supplies observations, such as the prompt, the tool call and the reply before the prompt, and never a model. The core asks no harness for a model call, and the host capabilities in #1504 lose their "model completion for judges" row.
- The key engines, their profiles in `tools/ways-agent-core/profiles.yaml`, the user layer in `agent.yaml`, the per-session resolution of one engine (ADR-708 item 2, for the key engines that remain), and the fail-open rules of each lane do not change.

### 2. The Claude Code engine is retired in gen2

| Retired in gen2 | What takes its place |
|---|---|
| The `claude-code` profile in `profiles.yaml` and the `ClaudeCode` provider in `ways-agent-core` | The key engines, `anthropic` and `openrouter`, and any profile a user writes on those providers |
| The judge job files (`jobs/<id>.json`, `.taken`, `.answer`), the `host` registration and the session-start exception for an unhosted session (`judge_jobs.rs`, `gate.rs`) | The gate's request to the ways agent, which every lane already sends on a key engine |
| The `ways judge host`, `take` and `answer` verbs | None; nothing outside the ways agent answers a judge request |
| The ways-judge mod (`plugins/ways-judge/`), its install, repair and removal under `ways manage mod`, and its choice in `ways judge-setup` | None. The mod only registers as judge host and answers jobs, so nothing of it remains, and it is retired in gen2 |
| The attend mod's `$.model.complete` call in `judgeBoundary`, and `ways judge continuance`'s `--host` flag, its printed job and `--parse` | `ways judge continuance` on a key engine, where the ways agent makes the call and the verb prints the verdict |
| The `claude-code` branches of `keys::judge_ready`, the settings gate screen, `ways agent status` and the ways agent's refusal of `claude-code` requests | The same surfaces reading keys only |

- `ways judge-setup`, which the installer and `ways manage update` run, offers an Anthropic key, an OpenRouter key and no judge, in that order, for every harness.
- `agent.yaml` lives under `$XDG_CONFIG_HOME`, which gen1 and gen2 share (ADR-519 item 5). The author's choice, not the operator's: gen2 reads a user layer whose `engine` names `claude-code` as if no engine were named, so the session resolves to the first key engine with a key, and `ways agent status` and the settings gate screen say once that the Claude Code engine is retired in gen2.

### 3. Firing stays in the ways engine, and the judge's inputs are harness-neutral

- Matching, the gate, refire and disclosure run in the ways engine for every harness. A harness never decides which way fires.
- The reply before the prompt reaches the prompt lane on the neutral Stop event. The neutral `Stop` event gains a field for the last assistant reply. The Claude Code adapter fills it from the transcript, as `response.rs` reads it today, and the Codex adapter fills it from the `last_assistant_message` field of Codex's Stop payload. Today neither the neutral event nor the Codex adapter carries that field, so a Codex session's prompt is judged without the reply before it; this record makes carrying it part of gen2.
- The tool calls that reach a judged lane come from the adapter's tool map: Codex's table in `harness-codex/src/tools.rs` today, and the shipped per-harness catalog of ADR-706 once it is accepted. The only list of judged tools that mirrors Claude Code's `settings.json` matchers, `JUDGED_TOOLS`, belongs to the ways-judge mod and is retired with it. Nothing in the judging path keeps a list of one harness's tool names.

### 4. With no key, nothing is judged

- With no key configured, the relevance gate is off: ways fire on keyword patterns and embeddings alone, as with `gate.mode: off`, and nothing is logged as a judge failure. The gate already behaves this way when no engine is named and no key exists (`gate.rs:384-390`); gen2 makes it the only no-key path.
- With no key, the continuance decision is the deterministic one #1501 describes: the handoff is written as a checkpoint, and the session waits for a manual resume, with no compaction and no relay resume. #1501 decides that rule and where it runs. Today the same case reaches the attend mod as a fallback `doubt`, which arms the exit and sends the handoff without compacting.
- A key that fails at call time, a provider error or a deadline keeps each lane's current fail-open rule (ADR-196 item 7, ADR-712).

### 5. Out of scope

- A local-model engine, run by the ways agent, is a later option that would serve every harness equally and would give a user with no key a judge (#666).
- The continuity policy itself, including where the boundary decision runs and the deterministic rule's details, is #1501's.
- Judge prompts, thresholds and models are tuned elsewhere (ADR-713).

## Consequences

### Positive

- Two sessions with the same settings and the same key are judged the same way and by the same model, whichever harness runs them.
- A new harness gets the relevance judge and the continuance judge by sending its events through an adapter, with no model call of its own to wire.
- One transport remains for judge requests, the ways agent's socket. The job files, the host registration, the claim window and the `deadline: unclaimed` fallback go.
- In Claude Code, the Bash and Agent tools regain Ctrl+B backgrounding and live output, which the ways-judge mod's tool hook took away whenever the mod was loaded.
- The state lane at SessionStart is judged on every engine, where under `claude-code` it showed its candidates unjudged because no mod event wraps SessionStart (ADR-712 item 2).
- gen2 drops its dependence on `$.model.complete`, a preview mod API that can change between Claude Code builds.

### Negative

- A Claude Code user with no key, who judged on their account in gen1, has no relevance gate and no continuance judge in gen2 until they add a key. The quality of the ways they see drops, as the setup step's warning says.
- Every judge call is billed to an API key. On a Claude Code subscription the engine drew on the plan's usage; in gen2 the same calls cost money at the provider.
- Conversation text goes to a provider under a separate key, as it already does on the key engines.
- The neutral Stop event and both adapters change to carry the last reply, and the Codex adapter's Stop path, which hands nothing to the ways engine today, gains that work.

### Neutral

- ADR-708 item 2's rule of one engine per session stays for the key engines. Its items 3 to 6 and 9, which describe the Claude Code engine's host, transport, setup choice and lanes, no longer apply in gen2. ADR-418 item 10's request through `$.model.complete` on the Claude Code engine no longer applies in gen2. When this record is accepted, each of those records gets a dated note at its end that points here.
- The ways agent's session listing and binary path still read Claude Code's directories today; ADR-420 and ADR-519 move them, and this record adds nothing to that.
- `ways agent cost` loses the account-call clause that counted `claude-code` calls apart from billed ones (ADR-708 item 10's note).

## Alternatives Considered

- **Keep `claude-code` as an optional engine for Claude Code sessions only.** It keeps keyless judging for Claude Code users. Not chosen: it is an engine one harness can use and another cannot, which is the difference the operator asked to remove, and it keeps the job files, the mod and its tool hooks in gen2.
- **Host completion as a declared harness capability.** #1504's plan before the operator's direction: any harness that offers a model call judges through it, and a harness without one falls back to a key. Not chosen: judging quality, speed and cost would then depend on the harness, Codex's support for such a call is unknown, and the job handoff would remain as a second transport.
- **Require a key at install.** Every gen2 user would be judged. Not chosen as the author's lean, and put to the operator as the no-key probe: agent-ways would stop installing for someone with no provider account, and the gate is already off without a key today.
- **A local-model engine now.** It would give every harness a judge with no key. Not chosen here: ADR-195 found the local reranker it measured no better than word overlap, and a local engine is a separate decision (#666).

## Open questions

1. **An `agent.yaml` that names `claude-code`.** Item 2 reads it as unset, with a notice, so a user with a key stays judged. The other choice is to report a configuration error and judge nothing until the user names a key engine.
2. **How much of the last reply the neutral Stop event carries.** The prompt lane keeps 2,000 bytes of the reply today (`response.rs:20`). The author's default is that each adapter passes the whole reply and the core applies the cap, so both harnesses are cut the same way.

## References

- ADR-196 — the relevance gate: a yes or no judge on each candidate way, with fail-open rules per lane; its Context placed the gate in agent-ways because agent-ways serves other agent tools.
- ADR-502 — the ways agent: one daemon per user that holds the provider keys and makes the key engines' calls.
- ADR-708 — the Claude Code engine this record retires in gen2, and the per-session engine resolution it keeps for the key engines.
- ADR-418 — the continuance judge at a wrap boundary, whose request on the Claude Code engine was a `$.model.complete` call.
- ADR-420 — harness adapters over a harness-neutral core, which supply events and observations.
- ADR-519 — gen2's storage and activation, including the user config that gen1 and gen2 share.
- ADR-706 — the per-harness tool catalog that maps native tool names to abstract tool types.
- ADR-712 — every candidate in every lane is judged, and the state lane's exception under the Claude Code engine.
- ADR-713 — the relevance judge's model and settings.
- ADR-195 — the measurement that set aside a local reranker as the judge.
