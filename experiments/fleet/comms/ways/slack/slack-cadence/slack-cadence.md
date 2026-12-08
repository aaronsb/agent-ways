---
description: how often the comms role checks Slack, the cron schedule for the Slack sweep inside and outside the operator's active hours, weekends included
vocabulary: slack check cadence cron CronCreate CronList recreate missing schedule sweep interval hourly fifteen minutes evening overnight weekend frequency inbox poll
refire: 0.4
scope: agent
---
# Slack check cadence

We check Slack every 15 minutes from 08:00 to 18:00 local time, and hourly outside that window, weekends included. The operator set this on 2026-12-07: they want to hear quickly while they are working, and a sweep costs about 50–80k subagent tokens, which is not worth spending four times an hour overnight.

The window is wider than office hours (09:00–17:00) on purpose. Office hours decide how we report; this window decides how often we look.

## The two jobs

Set both with CronCreate, carrying the same sweep prompt (the sonnet subagent brief in `comms/CLAUDE.md`):

| Job | Cron | Runs |
|---|---|---|
| Active window | `7,22,37,52 8-17 * * *` | 08:07 to 17:52, every 15 minutes |
| Outside it | `7 0-7,18-23 * * *` | 18:07 to 07:07, hourly |

Cron jobs live only in the running session, so after a cold start or a compaction run CronList and recreate whichever job is missing. Leave neither out on weekends: the hourly job is the weekend cadence too.

## Open items

The sweep's known-items list lives in `comms/.state/sweep-known.md`, not in the cron prompt. A list written into the prompt goes stale within the hour. Each run pastes the file into the brief, and triage updates it when an item opens, closes or has been reported.
