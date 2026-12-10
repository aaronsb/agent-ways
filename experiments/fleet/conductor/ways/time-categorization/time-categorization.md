---
description: How the operator's time is categorized for logging, and which system each category logs to. When uncertain, log the question to docs/end-of-week/time-categories.md, don't guess.
vocabulary: time category categorization billable non-billable worklog log tracking timesheet client internal rubric
refire: 0.2
scope: agent
---

# Time Categorization

This reference copy leaves out the original rubric, which held one employer's accounting categories, account numbers and billing rules.

## Categories

Your rubric goes here: each category, the system it logs to, and when work belongs to it.

| Category | Where it logs | When |
|----------|---------------|------|
| `<category>` | `<system and destination>` | `<the work that belongs here>` |

## Decision Rule

Your rubric goes here: the ordered questions that place a piece of work in one category.

## Always Confirm Before Logging

Per the user-scope `ea > tasks > time` way: propose entries, wait for explicit approval, never auto-log. Present a table:

```
Date       | Hours | Category   | Ticket / Client   | Description
-----------|-------|------------|-------------------|-------------------------
YYYY-MM-DD | 1.5   | <category> | <ticket or client>| <what the work was>
```

## When Uncertain

Don't guess. Append the question to `docs/end-of-week/time-categories.md`:

```
## YYYY-MM-DD — open
- Work item: "<what was done>"
- Question: <which category, and why it is unclear>
- Default pending answer: <the category used until the operator answers>
```

Over time these resolved questions become the rubric.

## Known Anchors

Your rubric goes here: engagements, repositories and recurring meetings whose category is settled.

## Cross-Refs

- `docs/end-of-week/time-categories.md` — evolving rubric
- Your time-logging way — the mechanics of the system that takes client time
- User-scope `ea > tasks > time` — general workflow
