---
description: Scope and source map for the weekly review of this workspace — what "end of week" covers here, which CLIs and MCPs to use, where artifacts persist
vocabulary: end of week eow weekly review recap friday summary in
refire: 0.2
scope: agent
---

# End-of-Week Review — Workspace Scope

The end-of-week review is invoked via the `/end-of-week` skill. This way provides the *workspace-specific* context the skill needs.

## In Scope

| Source | Access |
|--------|--------|
| GitHub (the orgs inside the fence) | `$WORKSPACE/<git-platform-tools>` and `gh` |
| Jira Cloud | `mcp__jira-cloud__*` |
| Confluence Cloud | `mcp__confluence-cloud__*` |
| Slack | `mcp__slack-mcp__*` |
| Google calendar + email | `mcp__google-workspace__*` |
| Client time system | `<your time-logging MCP>` — see your time-logging way. |

## Cadence

- Default window: trailing 7 days ending today
- `last` argument: preceding Mon–Sun
- Custom ISO range supported

## Persistence

Lives under `docs/end-of-week/`:

- `README.md` — process intent
- `reports/YYYY-MM-DD.md` — one report per run (window, brief, time logged, surprises); the newest file's header names the last covered date. One file per run keeps any single file from growing context-expensive.
- `inbox.md` — ad-hoc surprise capture between runs; drained into the next run's report
- `time-categories.md` — the evolving time-categorization rubric (living doc, loaded every run)
- `pending-time.md` — created on demand when time logging fails

## Complements User-Scope `ea` Ways

This way and the `/end-of-week` skill **do not redo** the cross-cutting EA patterns. They orchestrate this workspace's sources on top of:

- `ea > briefing` — parallel agent-team gather
- `ea > tasks > time` — confirm-before-log workflow
- `ea > intelligence` — cross-reference across email/calendar/chat/docs/tasks
- `ea > comms > recap` — Slack/email summarization

If the EA way describes *how*, this way describes *what* and *where* for this workspace.
