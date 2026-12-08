---
description: Surprise capture protocol — what didn't either of us see coming. Surprises are signal that a way, ADR, or CLAUDE.md needs to change. Self-report Claude's surprises too.
vocabulary: surprise surprised unexpected didn't expect see coming broke my assumption schema changed deprecated new approval escalation weird behavior drift
refire: 0.2
scope: agent
---

# Surprise Capture

A surprise is a gap between expectation and reality. They are the highest-yield input for sharpening this workspace — every well-shaped way, ADR, or CLAUDE.md edit usually traces back to a surprise.

## Two Subjects

Both matter.

- **The operator's surprises** — process changes, people changes, scope creep, time-budget misses
- **Claude's surprises** — tool drift, MCP schema shifts, deprecated commands, workspace structure that doesn't match what a way claimed

Self-report your own surprises explicitly in the EOW review — *"I expected X, got Y"* — don't smooth them over. The user can't act on patterns they don't see.

## Categories

| Category | Example |
|----------|---------|
| **Process** | A new approval gate on prod deploys |
| **Tool** | An MCP renamed a parameter; a CLI subcommand was removed |
| **People** | An unexpected handoff or departure |
| **Scope** | A client request landed outside SOW |
| **Time** | An activity that took 4× what was budgeted |
| **Assumption** | A way / CLAUDE.md / ADR no longer matches reality |

## Capture Format

- **During an EOW run:** write to the `## Surprises` section of that run's report, `docs/end-of-week/reports/<run-date>.md`.
- **Between runs (ad-hoc):** append to `docs/end-of-week/inbox.md`; the next run drains it into its report.

```markdown
- **[tool]** `mcp__slack-mcp__catch-up` returned 0 channels on Friday — token may have expired
- **[process]** The change-request ticket now requires a security review checkbox we hadn't seen before
- **[assumption]** A time-logging way described a `log` subcommand; the actual CLI uses `entry add`
- **[time]** A Confluence page for a statement-of-work restructure took far longer than budgeted
```

Keep entries short. One line each. Tag with category. In `inbox.md`, date-stamp each bullet.

## Feedback Loop

Every few weeks, scan the recent `docs/end-of-week/reports/` files for patterns:

| Pattern | Where it should go |
|---------|--------------------|
| Repeated tool drift | Update the relevant way |
| A skill's flow no longer matches reality (new source, retired source, default window, hard rules) | Edit the **skill** itself (`.claude/skills/<name>/SKILL.md`) |
| Architectural decision needs revisiting | New ADR (`docs/architecture/`) |
| Workspace-wide convention change | Edit a `CLAUDE.md` |
| Cross-project user fact | Memory entry (only if truly cross-project) |

Skills are first-class targets for revision, not just ways. The `/end-of-week` skill in particular is expected to evolve — when a surprise reveals that the skill's source list, flow, or hard rules are wrong, edit `SKILL.md` directly. The skill describes the *current* shape of EOW; surprises are the input that re-shape it.

If a surprise repeats, that's an artifact debt, not a memory entry. Memory short-circuits the discipline.

## When to Capture

- During `/end-of-week` — explicit prompt
- Ad-hoc — any time during normal work, if a surprise is sharp enough to remember, write it in
- After any "huh, that's not what I expected" moment
