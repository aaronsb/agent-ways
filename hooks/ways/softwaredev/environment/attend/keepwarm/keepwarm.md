---
description: keeping a Claude Code session's prompt cache warm with attend keepwarm while the operator is away; arming a window, disarming, the status arithmetic of cache state and cold price, the automatic arm after a paid cold write, and when keepwarm lets the cache lapse after a stop
vocabulary: keepwarm keep-warm cache-warm warm prompt-cache cold-write cold-price window arm disarm stepping-away away lunch overnight keepalive ttl expire lapse 1h-cache
commands: ^attend keepwarm
scope: agent, subagent
refire: 0.2
---
<!-- epistemic: tool-knowledge -->
# Keepwarm

```bash
attend keepwarm on [WINDOW]  # arm a window (default 6h; also 90m, 2h30m)
attend keepwarm off  # disarm
attend keepwarm status  # cache state, context size, cold price, window remaining
```

A delivery beginning `keepwarm:` asks for one word and no tools. Do not investigate it. That turn is what keeps the prompt cache warm. Arming is the operator's call. Keepwarm arms three hours on its own after a paid cold write, and `attend keepwarm status` shows the arithmetic. `mods.attend.keepwarm: off` turns it off. After a `stop` or a `doubt` at a work boundary, keepwarm wakes the session only while something is pending or the session holds detail its handoff lacks, and while that costs less than replacing it; then the cache lapses, and attend marks the session finished until the operator's next prompt.

## See Also

- environment/attend(softwaredev) — parent: starting, the messaging tools, autonomy and silence
- environment/attend/inbound(softwaredev) — what wakes an idle session, and when nothing can
