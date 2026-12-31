# Long-Context Performance: Model Compatibility Reference

Empirical benchmarks for context degradation across models. These numbers inform the ways system's token-gated re-disclosure intervals.

> Dated evidence: these figures are from the Claude 4.6 model card (March 2026) and are not updated for later models. ADR-104 cites them as the evidence for token-gated re-disclosure.

## Source Data

Benchmarks from Anthropic's [Claude 4.6 model card](https://www-cdn.anthropic.com/14e4fb01875d2a69f646fa5e574dea2b1c0ff7b5.pdf) (March 2026).

- **GraphWalks BFS** — Long-context reasoning (multi-hop graph traversal)
- **MRCR v2, 8-needle** — Long-context retrieval (find 8 specific facts in a long context)

## Retrieval Degradation (MRCR v2, 8-needle)

![MRCR v2 Retrieval](mrcr-v2-retrieval.png)

| Model | 128K | 256K | 512K | 1M | Drop (256K→1M) |
|-------|------|------|------|-----|-----------------|
| **Opus 4.6** | — | 91.9% | ~85% | 78.3% | **-14.8%** |
| **Sonnet 4.6** | — | 90.6% | ~75% | 65.1% | **-28.1%** |
| Sonnet 4.5 | — | 10.8% | — | 18.5% | n/a (poor baseline) |
| GPT-5.4 | 79.3 | — | ~40% | 36.6% | — |
| Gemini 3.1 Pro | 71.9 | 59.1% | 39.4% | 25.9% | — |

**Key takeaway**: Opus retains ~78% retrieval accuracy at 1M — strong but not lossless. Sonnet degrades to 65%, making re-disclosure more critical.

## Reasoning Degradation (GraphWalks BFS)

![GraphWalks BFS Reasoning](graphwalks-bfs-reasoning.png)

| Model | 256K | 1M | Drop |
|-------|------|-----|------|
| **Opus 4.6** | 72.8% | 68.4% | **-6.0%** |
| **Sonnet 4.6** | 61.5% | 41.2% | **-33.0%** |
| Sonnet 4.5 | 44.9% | 25.6% | -43.0% |

**Key takeaway**: Opus reasoning is remarkably stable across context length. Sonnet's reasoning degrades sharply — by 1M it's lost a third of its reasoning capacity.

## Implications for Ways System

### The Problem

Ways first disclosed once per session, a marker-file rule from the days of 200K windows. For a time the engine then showed a way again after a share of the window had passed. It now shows a way once to each agent, and the agent brings back the ones it needs. What the measurements say about a 1M window has not changed:

- A way disclosed at token 50K has measurably degraded influence at token 500K
- Retrieval accuracy for that disclosure drops ~15-20% (Opus) or ~30%+ (Sonnet)
- Reasoning quality about that domain's rules degrades further
- The guidance is not *gone* — it's *faded*

### The Model

Ways system behavior should adapt to empirically measured context degradation:

```
Token position →   50K          250K          500K          750K          1M
                    │             │             │             │             │
Opus retrieval:   ~92%          ~87%          ~83%          ~80%          ~78%
Sonnet retrieval: ~91%          ~82%          ~73%          ~69%          ~65%
                    │             │             │             │             │
Way influence:    STRONG ────── WARM ────────── COOL ──────── COLD ──────── FADED
```

### What Brings a Way Back

A way is shown once to each agent thread, however many tokens pass and however often the context is compacted. The curves above say that its influence fades. They do not say that the agent needs it again, and an agent that was shown ways again in every window reported them as instructions it had already taken in.

So the agent decides. An agent that needs a way whose text is gone reads it with `ways_read`. That read also lets the way return on a match, 2 compactions later, then 4 after a second read, then 8. See [Disclosure Cadence](../../hooks-and-ways.md#disclosure-cadence).

### Token Budget Consideration

Each way injection is about 200 to 500 tokens, and an agent pays for it once. A session that triggers 5 ways spends about 1K to 2.5K tokens on them.

## How This Connects to Epochs

The epoch counter tracks **event distance** — turns / tool actions since a way fired. It is one of two counts that decide something:

| Metric | What it measures | Good for |
|--------|-----------------|----------|
| **Epoch distance** | How many tool actions since the way fired, or in a later context window since its check was last shown | Check decay (is the model still thinking about this domain?) |
| **Compactions** | How many times the session's context was compacted since the agent last read the way | The way's return after a read |

Token distance, how much context has accumulated since a way fired, is what the curves on this page are drawn over. It is logged with every fire and decides nothing.
