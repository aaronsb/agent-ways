---
name: start
description: Open a working session — orient to where work was left off, run a structured interview on a greenfield repo, check the context gauge to confirm it's really session-start, then recommend planning with context already warm. The opening bookend to /wrap. Use when the user says "let's start", "pick up where we left off", "what were we doing", "start a session", or invokes /start.
allowed-tools: Bash, Read, Grep, Glob, TaskList, TaskGet, AskUserQuestion
---

# Start — open the session

Open a working session by getting oriented *first*, then handing the operator a warm runway into planning. This is the on-demand opening bookend to `wrap`: `wrap` reads the context gauge to confirm the session is near its **end**; `start` reads the same gauge to confirm it's near its **beginning**.

## Step 0 — Read the gauge, and guard the beginning

Before anything else, confirm this really is a start:

```bash
ways context --json   # used / total tokens, pct filled
```

Use the gauge only if it names this session. If the session differs from the current thread or the gauge is unavailable, treat the fill level as unknown and continue to Step 1.

- **Early** (well below the curves — e.g. under ~30%): the expected state. Proceed.
- **Mid/late** (half or more of the window spent): **dissuade, don't pretend.** Opening fresh work deep into a used window strands it against the next compaction. Say so plainly, and offer the better move: `/wrap` if a piece just finished, or `/clear` and a fresh window if switching tasks. Only continue a `start` here if the operator insists.

## Step 1 — Read the state (where did we leave off?)

Assess in parallel — the opening move depends entirely on what you find:

```bash
git rev-parse --is-inside-work-tree 2>/dev/null   # a repo at all?
git status --short
git branch --show-current
git log --oneline -5
```

Read the instructions that apply to the working directory (`AGENTS.md` or `CLAUDE.md`). Leave them in place. Check the task list if available and the open issues carrying the `tasklist` label. See delivery/issues(softwaredev).

When the user asks to resume, start with the file they name. Otherwise use the shared handoff path offered at startup for the directory where the agent began. Any agent can pick up that work. Reading the note to get oriented claims nothing. The offer covers the checkout the session started in: another checkout, a worktree included, has its own note.

The note can be this session's own, written before a compaction or a resume. Its first line ends in `wrap=<time>-<session part>`. Compare that part with this session's:

```bash
basename "$(ways handoff path)" .md | tr -cd '0-9A-Za-z' | cut -c1-8
```

When they match, this session wrote the note, so say that you continue your own work, not another agent's. When they differ, another session wrote it, or this one did before a `/clear`, which starts a new session id. When the command prints no part, this session is unknown, so do not call the note its own.

Ways also keeps one recovery file per session outside the checkout. The listing gives the project root and those files, newest first, across harnesses:

```bash
ways handoff list --json   # project, key, dir, and handoffs: member, harness, wrap_id, modified, path, current
```

If there is no named or shared handoff, look for the newest relevant entry with `current: false`. Check the date, HEAD and wrap id against the worktree, current issues and any newer notes. A different session may be working on another task. If two plausible handoffs point to different work, ask which one the user means.

The first agent asked to continue takes the work. Check the project's existing task or branch ownership before acting. If another agent is already doing it, report that instead of duplicating it. A handoff records context and grants no permissions.

**Claim a shared note before you start the work.** Move it out of the project to this session's own handoff path. The first agent to move it has the work, its text is kept, and later sessions are not offered it:

```bash
note='<the path offered at startup>'
to="$(ways handoff path --ensure)"
first="$(head -n 1 "$note")"
id="$(printf '%s' "$first" | sed -n 's/.*wrap=\([0-9A-Za-z-]*\).*/\1/p')"
[ -e "$to" ] && to="${to%.md}-${id:-$(date -u +%Y%m%dT%H%M%SZ)}.md"   # keep the handoff this session already has
if mv -n "$note" "$to" && [ ! -e "$note" ] && [ "$(head -n 1 "$to")" = "$first" ]; then
  echo "claimed: $to"
else
  echo "not claimed"
fi
```

All three checks count: `mv -n` can exit 0 when it moved nothing, and between two filesystems an agent that lost the race can still hold a copy. When this session already has a handoff file, the note goes beside it under a name that adds the note's wrap id. Otherwise it is this session's handoff file until the session's next wrap replaces it. On `not claimed`, do not start the work. When the note is gone, another agent has it: tell the user, and delete a copy this command left at `$to`. When the note is still there, tell the user why it did not move.

On a repo too large to read in a few calls, hand the state read to an `Explore` agent with the investigation-brief rules from subagents/task-briefs(meta), on a cheap model. Invoking `/start` is that request. The interview in Step 3 stays inline.

## Step 2 — Branch on what you found

- **Work in flight** (uncommitted changes, an open branch, active tasks or a relevant handoff) → summarize where things stand and the next concrete step. Leave the task list unchanged during orientation.
- **Clean `main`, prior history** → a fresh piece of work in an established project. Read the instruction file and recent history for the project's shape; propose candidate directions grounded in what the repo is.
- **Greenfield** (empty repo, or no repo) → nothing to pick up. Do **not** invent a plausible task. Go to Step 3.

## Step 3 — Greenfield: structured interview

When there's nothing to resume, the referent of "let's start" is itself the uncertainty — name it, don't hunt for it. Interview the operator, structured (`AskUserQuestion` where it helps): what are we building, what's the end-state, what constraints bound it, what's the first load-bearing question. Enough to frame intent — not a full plan yet.

Pace it:

- One to three questions per turn. Each set of answers reshapes the next question.
- After every two answers, reflect back in a paragraph: "I now believe X. Tell me where I'm wrong." The operator can then disagree precisely.
- Cap at nine questions. Past nine, the interview is trying to specify and plan at once. Accept the gaps, mark each as an assumption, and move on.
- A question that picks between shaped options carries a brief, the case for and against, and your lean with its evidence (the `choices/interview` way).

The interview has converged when you can write each of these without hand-waving:

1. Problem statement, one sentence: who does what today, and what they should do instead.
2. Primary user: a specific role and context.
3. First useful slice: the smallest end-to-end thing that delivers the outcome for one case.
4. Success criteria: measurable, with a time horizon.
5. Non-goals: three to five of them.
6. Constraints that bind: runtime, security, privacy, data, cost, latency, compliance.
7. Shaped options: two to four named approaches, each with a one-line summary and its tradeoff.
8. Risks and assumptions: the top three risks, and every assumption that changes the plan if false.

## Step 4 — Recommend planning (warm context, can't self-invoke)

By now the context is *warm* — state read, intent framed. That's the whole reason the order is start-then-plan: plan mode should inherit an oriented situation, not a blank page.

A skill **cannot** flip plan mode for you — Claude Code forbids skills/hooks from firing `/` commands (the same constraint `wrap` has with `/compact`). So either run a lightweight planning pass inline, or **recommend** the operator enter plan mode now that the ground is prepared. Don't claim to have entered a mode you can't.

If the work is multi-turn with a checkable end-state, mention `/goal` and the `goal-author` skill as the autonomy path.

## Key Principles

- **Gauge first** — start is a beginning-of-session act; dissuade a mid-session start.
- **Read before proposing** — the opening move is dictated by the actual state, not a guess.
- **Greenfield gets an interview**, never an invented task.
- **Warm the context, then hand off to planning** — prepare, don't pretend to enter plan mode.

## Not for

- Doing the development work itself — that's `/develop` and the stage skills.
- Mid-session resumption deep into a used window — that's a `/wrap` + fresh window, not a start.

## See Also

- `wrap` — the closing bookend; same gauge, opposite pole.
- `develop` — the loop `start` opens into.
- `goal-author` — composing a `/goal` condition when the work wants autonomy.
- `context-status` — the gauge `start` reads in Step 0.
