---
id: 01.019.E
domain: ways
mode: explanation
related:
  - "[[ADR-123]]"
  - "[[ADR-134]]"
  - "[[01.017.E]]"
  - "[[01.018.E]]"
aliases: []
---

# Reading the session data yourself

[[01.017.E]] explains *what* the event record captures; [[01.018.E]] walks one
session through it. This page is about getting the record into your own hands —
which command answers which question, and what the data means once you have it.

Everything here reads the same append-only log the matcher writes to,
`$XDG_STATE/agent-ways/events.jsonl`, plus each session's transcript for token
positions. Nothing here changes state; these are all observation commands. (For
the full command reference, see [the ways CLI reference](../../reference/ways-cli.md).)

## Three lenses, three questions

```mermaid
flowchart TB
    Log[("$XDG_STATE/agent-ways/events.jsonl<br/>append-only firing record")]

    List["<b>ways session ways</b><br/>this session, now"]
    Stats["<b>ways tune stats</b><br/>across all sessions"]
    Json["<b>ways session replay --json</b><br/>one whole session, in full"]

    Log --> List
    Log --> Stats
    Log --> Json

    Q1["What just fired,<br/>and in what order?"]
    Q2["Which ways earn their<br/>keep — and which never fire?"]
    Q3["How did this one<br/>session actually unfold?"]

    List --> Q1
    Stats --> Q2
    Json --> Q3

    classDef durable fill:#2d8e5e,color:#ffffff,stroke:#4a5568
    classDef tool fill:#2d7d9a,color:#ffffff,stroke:#4a5568
    classDef q fill:#fbbf24,color:#1a1a1a,stroke:#4a5568
    class Log durable
    class List,Stats,Json tool
    class Q1,Q2,Q3 q
```

**`ways session ways` — what fired this session, right now.** Run after a turn to see the
table of ways that have fired so far: epoch, match distance, trigger type,
what brings each back (a read, or the compactions left), and which agent received
each, then the ways shown in earlier context windows. This is the live view —
the immediate "did the way I expected actually fire?" check. Add `--json` for the
machine-readable form.

**`ways tune stats` — which ways earn their keep.** Aggregates fires across sessions
into a ranked frequency chart with a trigger-type breakdown. This is the lens for
*the corpus*, not a session: it surfaces the ways that fire constantly (candidates
for tuning down) and the dead vocabulary that never fires at all (candidates for
re-authoring or removal). Scope it with `--days N`, `--global`, or run it inside a
project to scope to that project.

**`ways session replay --json` — one whole session, in full.** This is the deep
lens, and the one built for programmatic reading. Where `ways session replay`
plays a session's timeline frame by frame on screen, `--json` dumps the entire
reconstructed timeline as a single document — no terminal required, so it runs in
scripts and headless contexts where the screen can't. It is also the **only** view
that surfaces near-misses; the screen omits them.

## What the dump contains

```
ways session replay --json                   # most recent session in scope
ways session replay --session <id> --json    # a specific session
ways session replay --json --matched         # also the ways the judge kept out
```

The output is one JSON object with four parts:

| Field | Contents |
|-------|----------|
| top-level | `session`, `project`, `context_window_k` |
| `summary` | epoch count, duration, distinct ways, total fires, re-disclosures, checks, near-misses, the trigger breakdown, the top ways by fire count, `gate` (the relevance gate's work: judged, passed, blocked, would-block, unjudged, fallbacks by reason, gate latency, and the blocked ways) and `suppressed` (ways withheld from subagents, by switch) |
| `frames` | the turn-by-turn timeline — each frame has main's epoch and token position, its timestamp, the cumulative set of active ways (with per-way trigger, fire epoch, `distance`, check count, `compactions_left` when the agent has read the way since, and new / re-disclosed flags), and a `new_events` list of what changed that turn. Each agent counts its own epochs and tokens: a subagent row's fire epoch and `distance` are in its agent's count, and the frame's `clocks` give each subagent's epoch and token position by agent id. With `--matched`, the ways the judge blocked appear here too. |
| `near_misses` | every way that scored close but didn't fire — with its English and multilingual relevance probabilities (`prob_en` / `prob_multi`), the semantic threshold `τ_s` it fell short of, the margin, and the epoch it occurred in, in its agent's count (`agent_id` names a subagent) |

The `summary` is the at-a-glance shape of the session — the five numbers that open
[[01.018.E]] come straight from it. The `frames` are the replay. The `near_misses`
are the part you can't see any other way.

## Reading it with jq

The dump is built to be sliced. A few recipes, each framed by the question it
answers:

```bash
# The shape of the session at a glance
ways session replay --session <id> --json | jq '.summary'

# How was this session steered? (trigger mix)
ways session replay --session <id> --json | jq '.summary.trigger_breakdown'

# What fired turn by turn — just the changes, not the running totals
ways session replay --session <id> --json \
  | jq '.frames[] | select(.new_events|length>0) | {epoch, token_position_k, new_events}'

# What did the relevance judge keep out?
ways session replay --session <id> --json | jq '.summary.gate | {judged, blocked, blocked_ways}'

# Which ways almost fired most often? (tuning candidates)
ways session replay --session <id> --json \
  | jq '.near_misses | group_by(.way)
        | map({way: .[0].way, near_misses: length})
        | sort_by(-.near_misses)'

# The closest misses — smallest margin first (threshold-too-high candidates)
ways session replay --session <id> --json \
  | jq '[.near_misses[]] | sort_by(.margin) | .[:10]'
```

## What the numbers mean

A few readings that turn raw fields into judgement:

- **Re-disclosures** are ways that came back because the agent read them again,
  so many of them on one way mean the work keeps losing it to
  compaction and needing it. In a session recorded before a way was shown once,
  re-disclosures far above first-fires only mean the session was long.
- **A trigger mix dominated by `semantic`** means the session was steered by
  *meaning* — Claude's intent matched ways without anyone having anticipated the
  keyword. A mix dominated by `bash`/`file` means it was steered by what Claude
  physically did. Neither is wrong; they're different shapes of work.
- **A way with many near-misses and few fires** is brushing the work without
  matching it — a vocabulary-tuning opportunity. **A near-miss with a tiny margin
  right before a mistake** is that signal sharpened: a way that would have steered
  the turn landed just short of the global semantic bar `τ_s`. There is no per-way
  threshold to lower — firing is global `τ_s` / `τ_k` on the calibrated `g(s)`
  ([the engine reference](../../hooks-and-ways/engine-reference.md)) — so the remedy
  is to strengthen the way's vocabulary or pattern and re-measure. `ways tune precision`
  (a precision flag, [[ADR-134]]) reads the event log to audit *where* a way
  fires, not relevance thresholds.
- **`context_window_k`** anchors every token figure: a position of 150K is most of
  a 200K window and little of a 1M one.
- **A null token figure is unknown, not zero.** Codex reports no token count to its
  hooks, so `context_window_k`, `token_position_k` and `token_pos_k` are null in its
  sessions. In a Claude Code session a position of 0 means no turn was on record yet.
  `ways session dump` says the same in `window_k` and `token_position`.

## Where this fits

The event log is the *telemetry* layer — fine-grained, per-fire, recent (it
is size-capped, so it forgets its oldest events; see [the event log](../../reference/events.md)). It records *what fired*,
not *what was understood*. What was understood is kept in the repository's own
artifacts — ADRs, ways, issues, commit messages — and `ways init` seeds Claude
Code's auto-memory to route project knowledge there ([[ADR-128]]). `ways session`
joins the event log to the session transcripts to show which ways fired on which
turn ([[ADR-153]], [[ADR-154]]). This cluster is about the event log — for the
repo artifacts and the rest of the architecture, read
[the cognitive loop](../../cognitive-loop.md).

## References

- ADR-715: a way is shown once to each agent thread, and returns only after the agent reads it again, on a back-off counted in compactions.
