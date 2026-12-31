---
description: the refire field of a way and when a way already shown fires again — once to each agent, then only after a ways_read and a number of compactions
vocabulary: refire refire_backoff refire_presets re-disclosure redisclose re-injected ways_read compactions preset once rare normal frequent fraction frontmatter fire-bearing exempt missing refusal
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: convention -->
# The `refire:` Field

## When a way returns

A way is shown once to each agent thread: main and every subagent apart, in this context window and every later one. No amount of tokens brings it back, and a resume does not either. This holds for every trigger, `session-start` and `context-threshold` included.

It returns when the agent asks for it. An agent that needs a way whose text a compaction took reads it with `ways_read`. A read in a later window than the way's last showing or read counts one, and the way may then fire on a match once g^n compactions have passed, n being the reads so far. g is `refire_backoff` in the ways config, default 2: 2 compactions after the first read, then 4, then 8. A value of 1 keeps every wait at one compaction.

A way injected at SubagentStart is that subagent's one showing.

So write the body for a single reading, and do not count on a reminder. A lesson that must reach the agent at a second moment needs a second way with a trigger of its own.

## The field

Every way that fires declares `refire:`, as a fraction of the context window or a preset name:

```yaml
refire: 0.15
```
```yaml
refire: normal
```

The built-in presets are `once` (1.0), `rare` (0.4), `normal` (0.15) and `frequent` (0.05), and `refire_presets` in the ways config may add names. The value no longer decides when the way returns, so any valid one will do. `0.15` is what the scaffolder writes.

## Missing `refire:`

Missing `refire:` on a way that fires means the firing gate refuses it, so it never reaches the agent; only a Task dispatch to a subagent bypasses the gate. `ways author lint` reports it as an error, and rejects a preset name the config does not define. A `trigger: attend` handler needs the field as well: `ways show attend` goes through the same gate, and shows the handler once to each agent. Lint does not report a handler without it. Check files need none; they ride on their parent way.

The legacy `curve:` block is no longer part of the schema. Writing `curve:` in new ways will trigger a lint UNKNOWN/foreign-field warning.

## See Also

- knowledge/authoring(meta) — parent: way format and the other frontmatter fields
