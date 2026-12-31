---
id: 01.020.E
domain: ways
mode: explanation
related:
  - "[[ADR-196]]"
  - "[[ADR-195]]"
  - "[[ADR-197]]"
  - "[[ADR-502]]"
  - "[[ADR-712]]"
  - "[[ADR-713]]"
  - "[[01.021.E]]"
  - "[[01.022.E]]"
aliases: []
---

# The relevance judge — the model

The matcher picks ways by their words and embeddings. It can tell that a prompt touches a way's vocabulary. It cannot tell whether the conversation is doing that way's work. Measured on live sessions, about one injected way in ten was relevant, and the matcher's own score separated the relevant fires from the rest no better than chance. A hosted model asked "is this guidance relevant to the most recent turns, yes or no" separated them well. The evidence is [ADR-195](../../architecture/ways/ADR-195-evidence-a-yes-no-relevance-judge-over-live-way-fires.md) and the probe behind it, [the yes/no relevance gate probe](../../research/yesno-relevance-gate/README.md). The decision to build the gate is [ADR-196](../../architecture/ways/ADR-196-a-yes-no-relevance-gate-on-way-injection-judged-by-a-hosted-model.md).

So a second stage sits between matching and injection. The matcher proposes candidates and the judge can veto them. The judge never adds a way the matcher did not pick, and when it cannot answer, the matcher's decision stands.

This set has three pages:

- this one, on where the judge sits, what it judges, and how it fails;
- [what the judge sends and what it costs](what-the-judge-sends-and-costs.md): the text that leaves the machine, key custody, the agent process, and spend;
- [watching and tuning the judge](watching-and-tuning-the-judge.md): whether it is on, the events, the session screen, and the settings worth tuning.

## The flow

```mermaid
sequenceDiagram
    actor U as User
    participant CC as Claude Code
    participant H as ways hook prompt
    participant M as Matcher
    participant G as Gate in ways
    participant A as ways-agent
    participant P as Provider
    participant L as events.jsonl

    U->>CC: prompt
    CC->>H: UserPromptSubmit via ways hook prompt
    H->>M: prompt, plus Claude's last reply for the embed lane
    M-->>H: hits in matcher order
    H->>G: hits this agent was not already shown
    Note over G: read agent.yaml; one request per scan, of up to tool_candidates or max_candidates
    alt agent.yaml fails to load, or the agent cannot be started or trusted
        G->>L: gate_fallback with a reason
        G-->>H: nothing blocked
    else the agent answers
        G->>A: one judge request over the Unix socket
        Note over G,A: the hook starts the agent if none is listening
        A->>A: settings, verified key, free slot, render prompt
        opt the agent calls the provider
            A->>P: one call that asks for the verdicts as JSON in a fixed shape
            P-->>A: relevant and confidence per candidate, usage
        end
        alt verdicts came back
            A-->>G: P(yes) per candidate, priced call
            G->>L: judge_call, then way_judged per candidate
            alt enforce and P(yes) below threshold
                G-->>H: blocked, no fire recorded
            else passed, or shadow mode
                G-->>H: not blocked
            end
        else the agent declined, or the call failed
            A-->>G: fallback with a reason
            G->>L: judge_call if the provider was reached, then gate_fallback
            G-->>H: nothing blocked
        end
    end
    H->>L: way_fired for each way shown
    H-->>CC: additionalContext with the ways not blocked
```

Step by step:

1. On each prompt, Claude Code runs `ways hook prompt`. The hook reads the reply that the Stop hook recorded for the previous turn and passes it to the matcher with the prompt.
2. The matcher's keyword and embedding lanes produce hits, and they are ordered: explicit triggers first, parents before children, siblings by score.
3. Hits that the agent was already shown are set aside before the gate, because they would not be shown either way. A share of them, `gate.held_sample` (0.1 by default), goes to a detached judge for the record. That judge runs in a process of its own that nothing waits on, and it logs each sampled way as `held_refire` with its verdict. Nothing from the sample is shown. The sample needs a key engine: under the Claude Code internal engine no detached judge starts, since its host claims jobs only while a hook runs, and the session logs `judge_detach_skipped` once.
4. The gate reads `agent.yaml`. With no engine named and no key file for any provider, or with `gate.mode: off`, it stops here and logs nothing.
5. Every candidate is judged, whatever trigger fired it, `pattern_strict` ways included. They are taken in matcher order. A tool lane sends one request of up to the profile's `tool_candidates` (16 shipped) within `tool_timeout_ms` (3,000 ms). The prompt and state lanes send one request of up to `max_candidates` (14) within `timeout_ms` (2,800 ms).
6. The hook sends the request to the ways agent over a Unix socket, starting the agent if none is listening. A request carries the conversation turns and, for each candidate, the way's path and description.
7. The agent re-reads its settings, confirms the key passed its last check, waits for a free provider slot, and renders the prompt.
8. The agent makes one call to the provider, Anthropic or OpenRouter. On Anthropic it asks for the answer through structured output: the API holds the reply to one fixed JSON schema, a `judgements` list of `{id, relevant, confidence}`, and the agent reads the reply's text and checks each id against the candidates. The shipped profile sends effort `low`, which keeps Claude Haiku 5.5's thinking short but does not switch it off. Measured on recorded judge requests at effort `low`, none of 120 replies thought when the request used structured output, and about a quarter did when the JSON was asked for in the prompt instead, as the Claude Code internal engine still asks. The output cap leaves room for a reply that thinks. A model that does not take an effort, such as Haiku 4.5, is sent none. A model the API does not document structured output for is asked for a `record_judgements` tool call instead. OpenRouter is always asked for that tool call. Models that accept sampling run at temperature 0; Haiku 5.5 rejects sampling parameters, so it runs at its default. Each candidate gets `relevant` and `confidence`, which become P(yes): the confidence of a yes, or one minus the confidence of a no.
9. The hook logs the call as `judge_call` and each verdict as `way_judged`. In enforce mode, a way with P(yes) below the threshold is blocked.
10. Blocked ways are skipped before their fire is recorded, so no `way_fired` line is written and the way is not recorded as shown. The rest are injected as `additionalContext`.

## What it judges

The judge covers every lane that injects ways, in the main agent and in every subagent:

- the prompt lane (`UserPromptSubmit`);
- the queued-message lane: messages typed while Claude is working, which never reach `UserPromptSubmit` and are scanned at the next `PostToolUse`. This lane has no assistant reply to send;
- the command (Bash), file and tool lanes, which run before a tool call, and the post-tool lane, which runs after one;
- the state lane, whose ways fire on session conditions such as the context filling up;
- the task lane, which matches a subagent's brief when the subagent is dispatched. The ways that pass are stashed for the subagent to receive when it starts.

Every trigger kind goes to the judge: semantic hits, `pattern:` keywords, `pattern_strict` ways, `commands:`, `files:` and `tool_name:` regexes, state triggers, postchecks and checks. A declared trigger proposes a way, and the judge can keep it out.

On a tool lane the judge reads the agent's last human turn, or a subagent's brief, followed by the call in hand. A Bash call reads as `About to run: <description>`, then one line per unit of the call with each segment's program, subcommand and tldr summary, then the command, cut to 400 characters, and a file edit reads as `About to edit: <path>`. The agent's own narration between those turns is not sent. Where the harness has no transcript agent-ways can read, as in Codex, the request is the text of the agent's last prompt event. A Codex subagent started through `multi_agent_v2`, which is off by default in 0.180.0, raises no prompt event, so its calls are judged on the call alone. The task lane judges against the subagent's brief alone, and the state lane against the prompt in hand, else the last human turn. A state lane call with no context at all, such as a session start before any turn, has nothing to judge against and passes as if the gate were off.

When the judge blocks every way a dispatch matched, the task lane still leaves the dispatch an empty stash. A starting subagent takes the oldest stash, so a dispatch that left none would hand its subagent the next dispatch's ways.

The judge does not cover the session-start core or a `ways_read` lookup, which the agent asks for itself. A Monitor notification that arrives as a prompt is skipped before matching, so it is never judged.

On the tool lanes, shadow mode shows every candidate at once and hands them to the detached judge, so no tool call waits on a verdict that cannot change what is shown. Those verdicts need a key engine too: under the Claude Code internal engine the tool lanes in shadow mode show every candidate and record no verdict. The prompt lane judges shadow mode inside its own hook, on either engine.

`ways scan prompt` runs the same path as the hook. With a key configured, each run calls the judge, may be billed, and logs its events under the session it names.

## Modes

`gate.mode` decides what a verdict does:

| Mode | Judges | Blocks | Logs |
|---|---|---|---|
| `enforce` | yes | P(yes) below threshold | `way_judged` with `verdict: block` |
| `shadow` | yes | nothing | `way_judged` with `verdict: would_block` |
| `off` | no | nothing | nothing |

`enforce` is the default. Adding a provider key turns the gate on: once the key has passed a check, the next judged prompt enforces. ADR-196 §6 treats a working key as the operator's approval to gate. Shadow mode makes the same provider calls as enforce; [what leaves the machine](what-the-judge-sends-and-costs.md#what-leaves-the-machine) says how to stop them.

## Threshold and cap

Each engine profile carries its own threshold, because each model's confidence sits on its own scale. The anthropic and Claude Code internal profiles judge on Claude Haiku 5.5 at effort `low`, and the OpenRouter profile on Claude Haiku 4.5. All three use 0.3, the operating point measured on Haiku 4.5 when the gate was built. On 160 candidates the operator labelled, Haiku 5.5 with structured output at 0.3 let through about a third fewer irrelevant ways than Haiku 4.5, and caught about as many relevant ones. A verdict with P(yes) at or above the threshold passes.

A judge call takes about 0.5 s plus 0.1 s per candidate. A tool lane sends one request per call, so a command's candidates are judged together. The shipped 16 take about 2.3 s, which leaves about 0.7 s of the 3,000 ms deadline for a slow call; 22 would take the whole deadline on average. A candidate past `tool_candidates`, or in a request that failed, gets no verdict. In enforce mode one that only the embedding matcher picked is not shown, one a `commands:`, `files:`, `tool_name:` or `pattern:` regex, a state trigger or a check picked is shown as the matcher decided, and each is logged as `way_unjudged` with why. The prompt and state lanes also send one request per scan, of at most `max_candidates` ways (14), in matcher order. 14 take about 2.1 s, which leaves about 0.7 s of the 2,800 ms deadline for a slow call, and about 97% of prompt scans have no more than 14 candidates. A candidate past `max_candidates`, or in a request that failed, gets no verdict and is shown as the matcher decided; a `gate_fallback` line counts the overflow with reason `overflow`.

On the prompt lane a way that fired only on its parent's boost is withheld when the parent is not shown. When the judge blocked that parent, the block is logged for the child as `way_judged` with `reason: ancestor` and the parent's id.

The request's deadline is what is left of the lane's budget when it is sent: `timeout_ms` (2,800 ms shipped) on the prompt and state lanes, `tool_timeout_ms` (3,000 ms) on a tool lane. The hook tells the agent or the Claude Code host that figure, and the agent's wait for a provider slot counts against it. The hook reads the reply for that deadline plus 1.5 s, so the agent's own fallback arrives first. Starting an agent comes before that read and can take up to 1.5 s more, so a prompt that has to start the agent can wait about `timeout_ms` plus 3 s. The prompt-lane hooks (`ways hook prompt`, `ways hook queued`) run under a 30 s bound, so a profile's `timeout_ms` is capped at 25,000 ms: past the bound Claude Code kills the hook and drops its output, the fail-open record included. A tool lane runs under a 10 s bound and gives the judge at most 6 s, the agent's start included, so a profile's `tool_timeout_ms` is cut to 3,000 ms there.

## How it fails

Every failure leaves the matcher's decision standing: the candidates are shown as if there were no judge. The failures differ in where they happen, whether anything reaches a provider, and what gets logged. The tables list every reason the hook can log in a `gate_fallback` event. `ways agent status` counts the agent's reasons by the part before the colon.

Before any request, two cases log nothing:

- no engine is named and no provider has a key file, which `ways --help` and `ways status` report (see [is it on?](watching-and-tuning-the-judge.md#is-it-on));
- `gate.mode` is `off`.

Before the agent, in the hook:

| Reason | Meaning | What happens |
|---|---|---|
| `config: …` | `agent.yaml` does not parse, `gate.mode` is invalid, or the engine is a profile of your own that does not build | Gate off, nothing sent until the file is fixed. The hook prints the error on stderr. Any other change that does not build is dropped with a stderr line, and the gate runs: a shipped profile as shipped, a profile of your own left out. |
| `agent_missing` | The `ways-agent` binary was not found beside `ways`, in the app's `$XDG_DATA_HOME/agent-ways/bin`, or on `PATH` | Counts as a failed start. |
| `agent_start: …` | The agent was started but did not listen within 1.5 s | Starts are not retried for 5 minutes. |
| `agent_start_backoff` | A start failed in the last 5 minutes | `ways agent load` clears the back-off. |
| `connect: …` | The socket exists but refused the hook for another reason, such as permissions | A new agent would not fix it, so none is started. |
| `agent_untrusted: …` | The socket or its directory is not the user's alone | The hook refuses to use it. |
| `encode: …` | The request could not be serialized | |
| `unsupported_platform` | Not a Unix system | The judge needs a Unix socket. |

From the agent, before any provider call:

| Reason | Meaning | What happens |
|---|---|---|
| `config: …`, `off` | The agent read a broken `agent.yaml` or mode `off`, changed after the hook read it | |
| `no_key` | The engine's provider has no key | |
| `key: …` | The key file is empty or unreadable | |
| `key_unverified: checking` | The key was never checked against the profile's model, or the key or model changed since | The agent starts a free key check in the background. Prompts fall back until it records `valid`. |
| `key_unverified: last check <result>` | The last check did not pass | `unreachable`, `rate_limited` and `failed` are rechecked after 5 minutes, `no_credit` after an hour. `invalid` and `model_unavailable` stand until the key or the model changes. |
| `busy` | Every provider slot stayed taken until the deadline | |
| `deadline: before call` | A slot came free with no time left | No call, no `judge_call`. |
| `agent_stopping` | The agent is shutting down | The next prompt starts a new one. |
| `agent_error: …` | The agent could not read the request, or speaks another protocol version | |

At or after the provider call:

| Reason | Meaning | What happens |
|---|---|---|
| `deadline` | The provider did not answer within the deadline, or the hook stopped reading | Logged as a `judge_call` of unknown cost. |
| `provider_<status>: …` | The provider answered with an error | A refusal with a 4xx other than 408 costs nothing. A 408 or 5xx has unknown cost. |
| `transport: …` | The network failed | |
| `answer: …` | The provider's answer held no text, or not the expected tool call | Logged with the usage that came back. |
| `invalid_reply: …` | The answer's text was not one judgement per candidate in the schema's shape, or named an id no candidate has | Logged with the usage that came back. |
| `io: …`, `agent_closed` | The agent died or closed the connection mid-request | No `judge_call` is logged; whether the provider was called is not known. |
| `decode: …`, `unexpected_reply: …` | The agent's reply could not be read, or was not a verdict | |

The `config` reason is the one case where a broken setting turns the gate off rather than falling back to a default: a bad mode must never send prompts to a provider the operator switched off (ADR-503 addendum).

## Where it lives in the code

| Step | Code |
|---|---|
| Hook entry, recorded reply | `tools/ways-cli/src/cmd/hook/mod.rs`, `hook/response.rs` |
| Lanes, refire filter, skipping blocked ways | `tools/ways-cli/src/cmd/scan/mod.rs` (`scan_prompt_surface`) |
| Gate settings, cap, verdicts, events | `tools/ways-cli/src/cmd/scan/gate.rs` |
| Socket client, agent start, back-off | `tools/ways-agent-core/src/client.rs` |
| Profiles and mode | `tools/ways-agent-core/profiles.yaml`, `src/profile.rs` |
| Prompt text, P(yes) | `tools/judge-core/src/judge.rs` |
| Agent: key check, slots, deadline | `tools/ways-agent/src/server.rs` |
| Provider calls | `tools/ways-agent/src/net.rs` |

## References

- [ADR-713](../../architecture/engine/ADR-713-the-relevance-judge-runs-on-claude-haiku-5-5-with-structured-output-and-low-effort.md): the judge on Claude Haiku 5.5, structured output on the Anthropic API, and the profile's effort.
- [ADR-712](../../architecture/engine/ADR-712-every-injection-candidate-in-every-lane-and-agent-thread-is-judged-after-the-refire-check-and-before-the-fire.md): every candidate in every lane and agent thread is judged, after the refire check and before the fire; what a tool lane sends; shadow mode and the held sample off the hot path; the hook's one deadline.
- [ADR-161](../../architecture/ways/ADR-161-queued-mid-turn-operator-messages-as-an-aggregated-scan-surface.md): the queued-message lane.
- [ADR-197](../../architecture/ways/ADR-197-cap-the-candidates-the-relevance-gate-judges-per-request.md): the cap on candidates per request.
