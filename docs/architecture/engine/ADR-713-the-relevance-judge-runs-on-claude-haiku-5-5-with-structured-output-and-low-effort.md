---
contract: adr/v1
kind: decision
verb: change
capability: matching
amends:
  - ADR-708#Decision
  - ADR-196#Decision
basis:
  - operator: aaronsb
    level: directed
    said: "my concerns in order are latency, correctness, quality, cost"
    via: "the operator in the head session's chat, 2026-11-30, on what the judge's model and request should optimize"
  - operator: aaronsb
    level: directed
    said: "we should move onto newer haiku"
    via: "the operator in the head session's chat, 2026-11-30"
  - operator: aaronsb
    level: directed
    said: "I think we don't give sonnet a lane yet. too expensive."
    via: "the operator in the head session's chat, 2026-11-30, after the latency table showed Sonnet 5.5 at about 20 times Haiku 5.5's cost"
  - operator: aaronsb
    level: directed
    said: "it's better to have more sparse guidance … at the risk of missing adding guidance in that turn (because if the work in successive turns is relatively similar, we get another chance at injecting guidance …) compared to incorrect guidance, which … [costs] context and attention."
    via: "the operator in the head session's chat, 2026-12-01, setting precision over recall for the judge"
  - operator: aaronsb
    level: directed
    said: "let's ship the boring wins. :)"
    via: "the operator in the head session's chat, 2026-12-02, after the labelled results"
  - evidence: "issue #1420, latency phase: 120 recorded judge requests rebuilt exactly (each one's input tokens equal its live call's), replayed per arm. Haiku 5.5 over the key with output_config.format and effort low: p50 997 ms, p95 1390 ms, max 2391 ms, none past the deadline, 0 of 120 replies with thinking, $0.13 per 1000 calls. The same model and effort with JSON asked for in the prompt: 30 of 120 replies thought, p95 2703 ms, max 6007 ms, 2.5% past the deadline"
  - evidence: "issue #1420: the shipped key engine's forced tool with strict: true costs about 700 ms at p50 on Haiku 4.5 against the same request with strict: false (20 requests, identical tokens)"
  - evidence: "issue #1420, correctness phase: 160 operator-labelled candidate pairs (63 y, 78 n, 19 ?), each arm scored on the majority of three trials, weighted by stratum. Over all 141 y/n items: the shipped Haiku 4.5 judge has precision 60.4%, 11.9 misfires per 100 candidates, recall 52.7%; Haiku 5.5 with structured output and today's input has precision 68.4%, 8.2 misfires per 100, recall 51.3%. Better on both the dev and the test half"
  - evidence: "issue #1420: five input variants (request and action blocks, an effect line, wider context, way summaries, post-tool content, a trigger reason) did not beat today's input by more than run-to-run noise on the labels; the variant chosen on the dev half (way summaries, 80.7% precision) scored 57.3% on the test half"
  - evidence: "issue #1420: the judge's verdict at 0.3 differs between three trials of the same request on 4–10% of candidates, depending on the input; Haiku 5.5 rejects a non-default temperature, so the variation cannot be removed"
  - upstream: "claude-api reference (Claude Code 2.1.332): Claude Haiku 5.5 runs adaptive thinking by default at effort medium; output_config.effort takes low through max; thinking counts toward max_tokens; non-default temperature, top_p and top_k return 400; a new structured-output schema pays a one-time grammar compile, cached about 24 hours after its last use; Haiku 4.5 takes no effort parameter"
  - upstream: "Claude Code 2.1.332's bundled mod types (claude-code.d.ts, ModelCompleteRequest): $.model.complete takes model, prompt, system, maxTokens, effort and timeoutMs, and has no output-format field"
agent:
  name: Claude
  model: claude-opus-5-5
considered:
  - operator: aaronsb
    said: "probably option 1. [accept Haiku 5.5 at low effort on the claude-code engine, with its occasional unjudged pass, until Claude Code adds an output format]"
    via: the operator in the head session's chat, 2026-12-02, answering the keyless probe
    covers: [keyless]
status: accepted
date: 2026-12-02
deciders:
  - aaronsb
related:
  - ADR-195
  - ADR-196
  - ADR-708
  - ADR-712
---

# ADR-713: The relevance judge runs on Claude Haiku 5.5 with structured output and low effort

## Summary

- **Decided:** The relevance judge moves from Claude Haiku 4.5 to Claude Haiku 5.5 on the `anthropic` and `claude-code` engine profiles. The key engine asks for the verdicts through structured output (`output_config.format`) with one fixed schema and effort `low`, in place of a strict forced tool call whose schema changed with the number of candidates. A profile gains an `effort` setting, sent only to models that take it. The `claude-code` engine sends the effort through `$.model.complete`, which has no output format. The judge's input, its threshold and its question stay as they are.
- **Trades away:** On the `claude-code` engine, Haiku 5.5 still thinks on some calls without structured output, so that engine keeps a slow tail until Claude Code offers an output format. The way summaries and the other input changes measured beside this are not adopted. The OpenRouter profile keeps Haiku 4.5 until its model id and structured-output support are checked.
- **One-way?** No. The model, the effort and the request shape are profile values and one request builder. Reverting is a profile edit and a code revert.
- **Probes:** *Confident (precision):* you wanted fewer wrong injections more than you wanted every right one; a third fewer misfires with recall about where it was is the change you asked for. *Not confident (keyless):* sessions on the `claude-code` engine get Haiku 5.5 at low effort without structured output, where about 2% of calls ran past the deadline in the bench and pass the candidate unjudged (the judge fails open); is that acceptable until Claude Code adds an output format, over keeping those sessions on Haiku 4.5?
- **Inversion:** At one end the judge stays on the model and request it shipped with. At the other it moves to the strongest model with the richest input. This sits near the first end: the newer small model and the API's own controls, with the input unchanged, because the richer inputs did not hold up on the labels.

## Context

The relevance gate judges each injection candidate (ADR-196, ADR-712). ADR-708 pinned every engine to `claude-haiku-4-5` and recorded that choice as provisional, to be re-evaluated once the gate worked end to end. That work shipped in ways v1.59.0. Haiku 4.5 is the previous Haiku generation.

The judge used none of the API's controls. The key engine forced a `record_judgements` tool call with `strict: true` and a schema whose id enum changed with the candidate count, so the API compiled up to sixteen grammars. No effort was sent. The output cap, `96 + 64n` tokens, leaves no room for thinking, which Haiku 5.5 does by default.

Issue #1420 measured the change before deciding it. A bench (`tools/judge-bench`) rebuilt 120 recorded judge requests exactly, replayed them through each candidate setup, and scored the verdicts against 160 operator-labelled candidate pairs. The operator ranked latency first, then correctness, quality and cost, and set precision over recall: a missed injection comes back on a later similar turn, while a wrong one costs context and attention.

The measurements:

- Structured output is what makes Haiku 5.5 fast. With it, none of 120 replies thought; without it, at the same effort, a quarter did, and the tail reached 6 seconds.
- The strict forced tool cost about 700 ms per call on Haiku 4.5.
- On the labels, Haiku 5.5 with structured output and today's input cut misfires from 11.9 to 8.2 per 100 candidates and raised precision from 60% to 68%, with recall near unchanged, on both halves of the labels.
- No input variant beat it by more than the run-to-run noise. The judge's verdict on an identical request flips on 4–10% of candidates between trials, so single-run comparisons do not hold.
- Sonnet 5.5 fits the deadlines with the same setup at about 20 times the cost and was not better on the labels.

## Decision

1. **Model.** The `anthropic` and `claude-code` profiles use `claude-haiku-5-5`. `Provider::recommended_model` returns it for both. The OpenRouter profile is unchanged by this record.
2. **Effort.** A profile has an optional `effort`, one of `low`, `medium`, `high`, `xhigh`, `max`. The shipped `anthropic` and `claude-code` profiles set `low`. On the key engine the request sends it only to a model that takes the parameter (`model_caps::accepts_effort`, a check on the model id built like `accepts_sampling`); Haiku 4.5 does not. The check covers the model, not the level: a level the model lacks, such as `xhigh` on Opus 4.5, gets an HTTP 400 from the provider, and the gate fails open. The OpenRouter engine is sent no effort.
3. **Key engine request.** The `anthropic` engine sends the judge's question with `output_config.format` set to one fixed JSON schema: a `judgements` array of `{id, relevant, confidence}` with `id` a plain string. It sends no tools and no `tool_choice`. The system text asks for one judgement per piece of guidance under its id, with no mention of a tool. The reply's text blocks, read past any thinking block, are parsed by the existing JSON parser, which already checks the ids against the candidates. Which models take `output_config.format` is decided from the model id (`model_caps::accepts_output_format`, following the API's documented list), not by retrying after a 400, because a retry would spend a second call inside the deadline. A model outside that list, and every OpenRouter request, keeps the forced tool call, without `strict`, under the judge's original system text.
4. **Output cap.** `judge::max_tokens` leaves room for a reply that thinks: at least 1024 tokens, or `96 + 64n` where that is larger. Every engine uses it. Output tokens are billed as generated, so the higher cap costs nothing on a reply that does not think.
5. **`claude-code` engine.** The judge job carries the profile's effort, and the ways-judge mod passes it to `$.model.complete` whatever the model, because Claude Code resolves the model and drops an effort the model does not take. The JSON-in-prompt text stays, since that path has no output format. The continuance judge's jobs send no effort.

*Note (2026-12-02):* Items 2–5 were made precise during implementation. The live check found that Haiku 4.5 also takes `output_config.format`, so neither shipped `anthropic` nor `claude-code` profile uses the forced-tool fallback: the `anthropic` profile gets structured output on Haiku 4.5 and 5.5 alike, and the `claude-code` engine sends no tools. The `openrouter` profile always uses the forced tool call. Unit tests cover the fallback.
6. **Unchanged.** The judge's input (the turns, the call, the way's path and description), its question, the threshold of 0.3 and the one request per scan stay as ADR-196 and ADR-712 set them.

## Consequences

### Positive

- Misfires fall by about a third at the same recall, measured on operator labels.
- The judge costs about a tenth as much per call, and moves off a model generation that will be retired.
- On the key engine the judge stays inside its deadline: no thinking tail, every reply parses, and one schema compiles once.
- The bench stays in the tree, so the next change to the judge's model, request or input can be measured against the same rebuilt requests and labels.

### Negative

- On the `claude-code` engine, Haiku 5.5 thinks on some calls. In the bench at effort low, p95 was 2.5 s with 1.7% of calls past the deadline; those candidates pass unjudged.
- The judge's verdicts vary between identical calls on a few percent of candidates. That was true of Haiku 4.5 too; it is now measured.
- The labels are one operator's, over 160 pairs from three days of sessions. Differences smaller than the measured noise were not resolvable with them.

### Neutral

- The way-summary idea is neither adopted nor refuted. It steadied the judge's verdicts between trials but did not raise precision on these labels; a larger, fresh label set could test it again.
- The labels marked every candidate from a context-threshold or session-start trigger as noise (12 of 12 labelled). That concerns the ways those triggers propose, not the judge, and is left to its own issue.
- An upstream request for an output format on `$.model.complete` would let the `claude-code` engine match the key engine.

## Alternatives Considered

- **Keep Haiku 4.5.** Rejected: more misfires on the labels, ten times the cost, and a model on its way out.
- **Haiku 5.5 with effort alone, no structured output.** Rejected on latency: a quarter of replies thought, and the tail reached 6 s.
- **Sonnet 5.5, on all lanes or the tool lanes.** Rejected by the operator on cost, and it was not more precise on the labels.
- **Richer judge input (request and action blocks, an effect line, wider context, way summaries, post-tool content, a trigger reason).** Not adopted: none beat today's input beyond the noise on the labels, and the variant chosen on the dev half fell below it on the test half.
- **Exempt deterministic triggers from the judge.** Rejected: the labels marked every state-trigger candidate as noise, so the judge is doing useful work there.

## References

- ADR-195: the relevance judge's first measurement, and the path-plus-description input kept here.
- ADR-196: the yes/no relevance gate and its request, which this record amends.
- ADR-708: the `claude-code` engine and the Haiku 4.5 pin this record replaces.
- ADR-712: every candidate in every lane is judged.
