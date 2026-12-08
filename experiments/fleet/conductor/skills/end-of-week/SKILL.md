---
name: end-of-week
description: Weekly review across GitHub, Jira, Confluence, Slack and calendar — Jira↔GitHub reconciliation (transition/comment on evidence), time logging by the operator's rubric, and surprise capture. Use when the user says "end of week", "EOW", "weekly review", "weekly recap", "reconcile jira", or invokes /end-of-week.
allowed-tools: Bash, Read, Write, Edit, Grep, Glob, Agent, mcp__jira-cloud__*, mcp__confluence-cloud__*, mcp__slack-mcp__*, mcp__google-workspace__*, <your time-logging MCP tools>
---

# End-of-Week Review

A unified weekly review of work across this workspace, followed by time logging and surprise capture. Project-scoped because the sources, CLIs, and time categories are specific to this workspace. The cross-cutting *patterns* (parallel data gathering, time-logging confirmation, briefing structure) come from the user-scope `ea` ways — lean on them, don't redo them here.

## Arguments

- `/end-of-week` — default trailing 7 days ending today
- `/end-of-week last` — same, but explicitly the last calendar week (Mon–Sun preceding today)
- `/end-of-week <ISO date>..<ISO date>` — custom window

## Companion Ways

Project-scope (this workspace):
- `end-of-week` — source map + cadence
- `time-categorization` — the time rubric
- your time-logging way — the mechanics of the system that takes client time
- `surprises` — capture format and feedback loop

User-scope (already loaded for the operator):
- `ea > briefing` — parallel agent-team pattern
- `ea > tasks > time` — time logging workflow
- `ea > intelligence` — cross-service synthesis
- `ea > comms > recap` — comms summarization

## Flow

### 1. Frame the window

State the date range and the source list. One sentence. Don't ask for confirmation unless the user invoked with a custom range.

**Close the gap, don't just take the trailing 7.** Check the newest file in `docs/end-of-week/reports/` first (`ls docs/end-of-week/reports/ | sort | tail -1` — filenames are run dates; the header names the window). Read only that file plus `time-categories.md`, never the whole reports history. If the previous run ended more than 7 days back, propose the gap-closing window (last covered date + 1 → today) instead of the bare default — otherwise days fall between runs unreviewed. Also drain `docs/end-of-week/inbox.md` — any ad-hoc surprises captured since the last run belong in this run's report. Also check whether any days in the window were PTO or holiday and confirm with the operator; calendar events on a PTO day are frequently accepted-but-not-attended and must not be billed.

### 2. Parallel gather

Use the `ea > briefing` agent-team pattern. Spawn the five scouts in parallel via the Agent tool, using the project agent definitions — each owns one source domain and returns a structured report:

| Agent type (`subagent_type`) | Source |
|------------------------------|--------|
| **eow-code-scout** | GitHub, the orgs inside the fence |
| **eow-jira-scout** | Jira issues + worklogs + time buckets |
| **eow-confluence-scout** | Confluence pages |
| **eow-comms-scout** | Slack + email |
| **eow-calendar-scout** | Calendar |

The scope rules, identity filters, and known tool caveats live **in the agent definitions** (`.claude/agents/eow-*.md`) — do not restate them in the spawn prompt, and when a surprise invalidates one, fix the agent definition, not just the log. The spawn prompt supplies only the *variables*: the ISO window, any freshly-ruled categorization anchors from `time-categories.md` that postdate the definition, and anything specific to watch for this run. Scouts share cross-reference-worthy findings (e.g., a Jira ticket cited in a Slack thread) before final reports.

**Time-estimate rule (lead's job, not the scouts'):** commit/PR volume overstates wall-clock when swarms run — yet a hard discount *under*-counts design-dense work (ADRs, ledgers, restructures). Always hand the operator the estimate to correct; never present it as derived.

### 3. Synthesis brief

Present in this order:

1. **Shipped** — merged PRs, deployed artifacts, closed Jira tickets
2. **In flight** — open branches, in-progress tickets, drafted-but-unsent comms
3. **Meetings + decisions** — calendar events with attached decisions or actions
4. **Comms loose ends** — unanswered DMs/mentions, open email threads
5. **Surprises** (see step 5)
6. **Time-logging proposal** (see step 6)

### 4. Reconcile Jira against GitHub

The review is not only a report — propagate what GitHub proves back to the board:

- **Sweep beyond your assignments.** Work lands on `<PROJ>` issues that are unassigned or owned by others. After the assignee query, run text searches for the window's active repos/topics (`text ~ "<topic>"`, …) with `statusCategory != Done`.
- **Transition on evidence.** A past-tense "work performed" record with time logged and a matching repo → Done. A Backlog issue whose repo shows merged PRs → In Progress. Every transition comment cites the PRs/issues/commits and ends "Reconciled against GitHub <date>".
- **Etiquette.** Transition freely on the operator's own or unassigned issues. On someone else's issue, comment with the evidence and note what status it reads as — leave the transition to them. Never lift another person's On Hold.
- **Time-log gates.** An issue whose stated purpose is "log the time here" stays open until the time lands, even with acceptance met. Say so in a comment.
- **Time buckets.** Your rubric goes here: any recurring issues that hold logged time, how they are named, and who may create the next one.
- **Stakeholder pings.** When the reconciliation moves issues others own or watch, offer matter-of-fact Slack summaries (the board's keeper; assignees for their issues). Any message Claude sends must open and close with attribution: "this is Claude, on <operator's name>'s behalf."

### 5. Surprise pass

Explicitly call out:

> "What surprised us this week?"

Self-report yours (Claude's) too — tool drift, MCP schema changes, broken assumptions about this workspace. Don't gloss them.

Record every surprise (including drained `inbox.md` items) in the `## Surprises` section of this run's report file (step 7). See the `surprises` way for format.

**This skill is a target for revision.** If a surprise reveals that the source map, the parallel-gather table, the default window, or the hard rules below are wrong, propose an edit to `.claude/skills/end-of-week/SKILL.md` in the same conversation — don't just log the surprise and move on. Surprises about EOW *are* the input that re-shape EOW.

### 6. Time logging

Group the week's activity into proposed entries.

Your rubric goes here: the categories, the system each logs to, the increments, any lock schedule that limits how far back time can be logged, and any expenses logged alongside time. The `time-categorization` way holds the rubric; your time-logging way holds the mechanics.

Present the table, wait for approval, log on approval only. Logging never auto-submits; submitting a period is a separate step the operator approves.

If a categorization is unclear, append the open question to `docs/end-of-week/time-categories.md` — don't guess.

### 7. Persist + close

Write **one report file per run**: `docs/end-of-week/reports/<run-date>.md` (ISO date). Never append to a previous run's file (except to mark one of its surprises RESOLVED). Structure:

```markdown
# EOW run <run-date> — <label> (window <start>–<end>; note PTO days)

## Week in brief        — condensed shipped / in-flight / meetings / loose ends
## Reconciliation       — Jira transitions + comments made, with evidence cited
## Time logged          — the approved entry table, per system, with confirmation status
## Surprises            — dated, category-tagged bullets (incl. drained inbox.md)
```

- Empty `docs/end-of-week/inbox.md` after draining it into the report
- Open categorization questions → `docs/end-of-week/time-categories.md`
- Optional weekly recap doc → only if the user asks; render as a Confluence page or Google Doc

## Output Style

A single brief in chat. Tables for shipped work and time entries. Bullet lists for everything else. No emoji.

## Hard Rules

- Never auto-log time. Always confirm.
- Never silently drop a failed time entry — write it to `docs/end-of-week/pending-time.md` if the time system fails.
- **Verify writes per call, never from a total.** Jira's issue "Logged" figure is a *shared, all-time* aggregate — other people may log to the same issues concurrently, so it moves independently of your writes and cannot confirm them. Trust each call's own confirmation, and check a batch write's per-item success count, since a batch can partly fail without throwing.
- Surface tool drift (CLI subcommand removed, MCP returns unexpected shape) as a surprise. It's the highest-yield input for sharpening the workspace.
