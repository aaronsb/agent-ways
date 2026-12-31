# Hooks and Ways System

How contextual guidance gets injected into Claude Code sessions. The diagrams of the internals are in [architecture.md](architecture.md), and the fire rule with its thresholds in [engine-reference.md](hooks-and-ways/engine-reference.md).

## Hook Events

The hooks are declared in the `hooks` block of the repo's [`settings.json`](../settings.json). `ways manage repair` three-way merges that block into the `settings.json` of each target it projects to (`~/.claude` by default), so edit the repo copy, not the projected one. The commands run in the order listed.

| Event | Matcher | Commands |
|-------|---------|---------|
| **SessionStart** | `startup` | `check-setup.sh`, `ways hook session-start`, `check-config-updates.sh`, `ways hook state`, `ways init`, `ways corpus --if-stale --quiet`, `issues-pull.sh session-start` |
| **SessionStart** | `compact` | `ways hook session-start`, `ways hook state`, `issues-pull.sh session-start` |
| **SessionStart** | `resume` | `ways hook state`, `issues-pull.sh session-start` |
| **SessionStart** | `clear` | `ways hook session-start`, `ways hook state`, `ways init`, `issues-pull.sh session-start` |
| **UserPromptSubmit** | | `ways hook prompt`, `ways hook state`, `issues-pull.sh prompt` |
| **PreToolUse** | `Edit\|Write` | `ways hook file` |
| **PreToolUse** | `Bash` | `ways hook command`, `strip-session-link-pre.sh` |
| **PreToolUse** | `TaskCreate` | `ways hook tasks-active` |
| **PreToolUse** | `Task` | `ways hook task` |
| **PreToolUse** | `EnterPlanMode\|ExitPlanMode\|Workflow\|WebFetch` | `ways hook tool` |
| **SubagentStart** | | `ways hook subagent-start` |
| **PostToolUse** | `Edit\|Write\|Bash\|Task` | `ways hook post-tool`, `ways hook queued` |
| **PostToolUse** | `Bash`, if `Bash(gh issue *)` | `issues-pull.sh post-gh` |
| **PostToolUse** | `Bash`, if `Bash(gh pr merge *)` | `pr-merge-checks.sh` |
| **PostToolUse** | `EnterPlanMode\|ExitPlanMode\|Workflow\|WebFetch` | `ways hook tool` |
| **PostToolUseFailure** | `Edit\|Write\|Bash\|Task` | `ways hook post-tool` |
| **Stop** | | `ways hook stop`, `attend-drain-stop.sh` |
| **TaskCreated** | | `issues-task-created.sh` |

The repo's settings.json names each command with a placeholder, `{bin}/ways hook prompt` or `{app}/hooks/ways/check-setup.sh`, and the merge writes it with the absolute path in its place: `ways` is `$XDG_DATA_HOME/agent-ways/bin/ways`, and the scripts live in the app under `$XDG_DATA_HOME/agent-ways/hooks/`, `check-config-updates.sh` at its top and every other script in `hooks/ways/`.

## What Each Hook Does

Each hook that touches ways is one `ways hook <event>` call, which reads Claude Code's JSON payload on stdin, makes every decision, and prints what the hook returns. It exits 0 whatever fails inside it, because a guidance hook never blocks a prompt or a tool, and it runs git with optional locks off, so it never races a foreground commit. When the binary itself is missing, the shell exits 127, which Claude Code reports as a hook error and does not treat as a block. On Unix, `ways manage update --commit` and `make dev-install` replace a binary by renaming the new one over it, so the binary is never missing while they run. Windows cannot replace a running binary, so there `ways manage update --commit` renames the old binary aside before it builds or downloads the new one, and a hook that starts before the new binary is in place finds it missing, with the result above. `make dev-install` is Unix only. `ways scan` and `ways show` are internal subcommands the dispatcher uses. They are not part of the interface.

Before any injecting lane runs, `ways hook` checks the switches described in [Switching ways off](#switching-ways-off). Ways are on for subagents by default: a subagent's own tool calls run the main agent's lanes except the queued-message scan, which runs for the main agent only.

### Session lifecycle

- **`ways hook session-start`** - Clears this session's state under `{SESSIONS_ROOT}/{member_id}/`. On a compaction (`source: compact`) it adds one to the session's compaction epoch. It keeps the record of the ways each agent was shown under `$XDG_STATE_HOME/agent-ways/refire-counts/{member_id}/`, so neither a compaction nor a resume brings a way back. It prunes subagent switches untouched for 30 days, and the records of other sessions untouched for as long. A session idle for longer than that has lost its record once any other session has started, and a resume may then show its ways once more. It logs `session_start` with the payload's `source` and the compaction epoch. A resume clears the session directory the same way, keeps the record and leaves the epoch where it was. An id that is not a plain session id clears nothing. `ways session reset --session <id> --confirm`, given either id of the session, clears the same session directory and also removes the session's record and compaction epoch.
- **`check-setup.sh`** - Prints a setup notice when `$XDG_DATA_HOME/agent-ways/bin/ways` is missing. Without it every `ways hook` command exits 127, and Claude Code reports a hook error on each event.
- **`ways init`** - If the project has a `.agents/` or `.git` directory, writes `$PROJECT/.agents/ways.yaml`, `$PROJECT/.agents/.gitignore` and `$PROJECT/.agents/ways/_template.md` when they are missing, then seeds `MEMORY.md`. It sets up nothing in the home directory. A fresh repo therefore gets these files as untracked files. `.agents/.gitignore` is where developer-local files go, and it already ignores the shared handoff note `.agents/handoff.wrap.md`. `_template.md` is a starting point for writing a project way. Its empty frontmatter means it never fires. `ways init` does not overwrite any of these files.
- **`ways corpus --if-stale --quiet`** - Regenerates the embedding corpus if way files have changed since the last build.
- **`check-config-updates.sh`** - Checks the app source in `$XDG_DATA_HOME/agent-ways` against `aaronsb/agent-ways`. The `git fetch` is rate-limited to once per hour, and the notice shows every session while the install is behind. See [Updating](../README.md#updating) in the README.

### Trigger evaluation

The PreToolUse lanes run before the tool executes, so guidance arrives while Claude can still act on it. A commit format reminder after the commit is too late.

- **`ways hook prompt`** - Matches the user prompt, embedded together with Claude's previous response that the Stop hook recorded. The surviving candidates go to the [relevance gate](#relevance-gate-and-the-ways-agent) before they are shown. A prompt that is a harness envelope (a task notification, a system reminder, a skill body) bumps the epoch and is not matched.
- **`ways hook state`** - Shows `core.md` when its marker is missing, then evaluates `trigger:` fields. See [State triggers](#state-triggers).
- **`ways hook command`** - Three channels: `commands:` against each operative segment of the command (`^` anchors at a segment's start, a pattern cannot span `&&`, `;` or a pipe, and navigation and filter arguments and heredoc bodies are not matched), `pattern:` against the tool's description, and a semantic lane over the command's operative verbs (program, subcommand and flags, arguments dropped) and its description. `*.check.md` checks with a `description` and `vocabulary` are scored on the command, its description and Claude's prose since the last human turn. With the relevance gate on, the lane's candidates go to the judge in one request, and a semantic candidate the judge gives no verdict is not shown. The lane logs no near-misses.
- **`ways hook file`** - Tests `files:` patterns against the path about to be edited. Regex only.
- **`ways hook tool`** - Tests `tool_name:` patterns against the tool name, on the hook events the way's `tool_event:` lists (`[PreToolUse]` by default). Regex only. Only the tools the settings matcher names reach it.

All lanes respect the `scope:` field and the `when:` preconditions.

### Post-tool lanes

- **`ways hook post-tool`** - Runs on PostToolUse and PostToolUseFailure. Each way's `postcheck.sh` is fed the hook payload, and a way whose postcheck exits 0 is shown through the same record check and context budget as a predictive fire. A project-local postcheck runs only in a trusted project.
- **`ways hook queued`** - Messages the operator types while Claude is working are queued and never reach UserPromptSubmit. This lane gathers the queued messages newer than the session's scan mark into one surface, matches it like a prompt (relevance gate included, epoch not bumped), and advances the mark. It runs for the main agent only, since queued messages go to it.

### Subagent injection

- **`ways hook task`** - Phase 1. Matches the Task tool's `prompt` against ways with `subagent` scope (and `teammate` scope too when the Task names a team) and writes the matched ids to `{SESSIONS_ROOT}/{session_id}/subagent-stash/{ts}.json`. A Task naming an agent with its own definition (project, user or plugin `agents/*.md`) is skipped. Never blocks Task creation.
- **`ways hook subagent-start`** - Phase 2. Claims the oldest stash and emits its ways as `hookSpecificOutput.additionalContext`, whatever the parent has been shown. Each fire is recorded under the subagent's own id, so the subagent's later hooks do not show those ways again. A macro rendered here runs with `WAYS_SCOPE=subagent` (see [Macros](hooks-and-ways/macros.md)).

### State management

- **`ways hook stop`** - Records Claude's last response, raw and cut to 2,000 bytes, in `{SESSIONS_ROOT}/{session_id}/response-context.json`. The next prompt scan embeds it with the prompt and never keyword-matches it, so ways can trigger on what Claude discussed. A turn that ends without text clears the record.
- **`ways hook tasks-active`** - Writes `{SESSIONS_ROOT}/{session_id}/tasks-active`. Nothing reads the marker today. It is kept as the hook point should a way need it again.

### Other hooks in the block

- **`strip-session-link-pre.sh`** - Denies a `git commit` or `gh pr|issue` command that would publish a Claude Code session link as a trailer or footer line (ADR-167).
- **`attend-drain-stop.sh`** - Runs `attend message inbox --drain --format hook` at the end of each turn, delivering pending peer messages and sensor reports to a session the attend mod enrolled. Does nothing when `attend` is not installed.
- **`issues-pull.sh`** / **`issues-task-created.sh`** - Mirror GitHub issues into the session's task list and reject unprefixed duplicates of mirrored issues (ADR-180).
- **`pr-merge-checks.sh`** - After a `gh pr merge`, names any CI check that was not green when the PR merged or was queued for auto-merge, so the model tells the operator. It reports and never blocks (#1168).

## Session Lifecycle

```mermaid
sequenceDiagram
    participant CC as Claude Code
    participant SU as check-setup.sh
    participant CM as ways hook session-start
    participant CU as check-config-updates.sh
    participant CS as ways hook state
    participant WI as ways init / ways corpus
    participant IP as issues-pull.sh
    participant Ctx as Claude context

    rect rgba(66, 165, 245, 0.15)
        Note over CC,Ctx: SessionStart startup
        CC->>SU: notice if the ways binary is missing
        CC->>CM: ways hook session-start
        CM->>CM: clear {SESSIONS_ROOT}/{session_id}/, prune subagent switches, log session_start
        CC->>CU: compare the app source with upstream (hourly fetch)
        CC->>CS: ways hook state
        CS->>Ctx: core.md + state-triggered ways
        CC->>WI: .claude scaffold if missing, corpus if stale
        CC->>IP: mirror open issues into tasks
    end

    rect rgba(255, 152, 0, 0.15)
        Note over CC,Ctx: SessionStart compact
        CC->>CM: ways hook session-start
        CC->>CS: ways hook state
        CS->>Ctx: core.md again
        CC->>IP: mirror open issues into tasks
    end

    rect rgba(102, 187, 106, 0.15)
        Note over CC,Ctx: SessionStart resume (state is kept)
        CC->>CS: ways hook state
        CC->>IP: mirror open issues into tasks
    end

    rect rgba(171, 71, 188, 0.15)
        Note over CC,Ctx: SessionStart clear
        CC->>CM: ways hook session-start
        CC->>CS: ways hook state
        CS->>Ctx: core.md again
        CC->>WI: ways init
        CC->>IP: mirror open issues into tasks
    end
```

## Way Scope

The `scope:` frontmatter field controls where a way fires. There are three scopes, reflecting the three kinds of Claude Code agents:

| Scope | Session type | Detection |
|-------|-------------|-----------|
| `agent` | Any agent that is not a teammate: your main session, and a quick subagent's own tool lanes | No teammate marker |
| `teammate` | Named agent in a coordinated team | A `teammate` marker in the agent's state directory |
| `subagent` | Quick Task tool delegate, reached only through the SubagentStart stash | Matched on the Task prompt by `ways hook task` |

Ways declare which scopes they apply to:

```yaml
scope: agent                     # Non-teammates on their own lanes (the default if omitted)
scope: teammate                  # Team members only
scope: agent, teammate           # Every agent's own lanes, no stash at dispatch
scope: agent, subagent           # Non-teammates, plus the stash at dispatch
scope: agent, teammate, subagent # Everyone, plus the stash at dispatch
```

A way without `scope:` takes `ways.default_scope`, which is `agent` unless configured.

### Scope detection

The `ways` binary reads the scope from the teammate marker: present means `teammate`, absent means `agent` (`session::detect_scope`). A running plain subagent is therefore `agent` scope on its own PreToolUse and PostToolUse lanes, and a `scope: agent` way can fire there. `subagent` scope applies only at dispatch, when `ways hook task` matches the Task prompt and writes the stash. `ways hook subagent-start` writes the teammate marker in the teammate's own state directory during Phase 2, so the main agent's scope is untouched. The marker holds the team name for telemetry.

### What gets gated

| Way | Scope | Why |
|-----|-------|-----|
| `meta/memory` | `agent` | Prevents concurrent MEMORY.md writes from multiple teammates |
| `meta/subagents` | `agent` | Keeps delegation guidance out of teammates and out of the Task stash. A plain subagent's own tool lanes can still fire it |
| `collaboration/teams` | `teammate` | Coordination norms only make sense for team members |

Firing state is kept per agent, so a way can fire for the parent and separately for each subagent or teammate. The parent's guidance does not transfer on its own because the Task prompt is a compact delegation, and the scope system bridges that gap.

See [teams.md](hooks-and-ways/teams.md) for the full team coordination model.

## Way Matching Modes

Each way declares how it should be matched in its frontmatter. The lanes are additive-OR: a way with both a `pattern:` and a `description:` + `vocabulary:` can fire from either.

- **Keyword lane** - the regex `pattern:` against the prompt, plus the deterministic `commands:`, `files:` and `tool_name:` triggers on the tool surfaces.
- **Semantic lane** - on the prompt, queued and task surfaces, the ADR-160 late-interaction matcher: the surface is split into sentences, each way is ranked by its best chunk and must either win a share of the chunks or match one chunk strongly, and the chunk it won must be corroborated by the way's own body. When the surface is too short to chunk, or the engine is missing, the single-vector calibrated gate decides instead (ADR-156). The bash surface uses the single-vector gate only.
- **Relevance gate** - on the prompt and queued surfaces, what the two lanes fired is judged by a hosted model before it is shown (ADR-196).

The exact fire rule, thresholds and calibration are stated once in [hooks-and-ways/engine-reference.md](hooks-and-ways/engine-reference.md).

```mermaid
flowchart TD
    classDef regex fill:#2E7D32,stroke:#1B5E20,color:#fff
    classDef semantic fill:#1565C0,stroke:#0D47A1,color:#fff
    classDef decision fill:#E65100,stroke:#BF360C,color:#fff
    classDef result fill:#00695C,stroke:#004D40,color:#fff

    W["{name}.md frontmatter"]
    W -->|"pattern: / commands: / files: / tool_name:"| R
    W -->|"description: + vocabulary:"| S

    subgraph RX ["Keyword lane"]
        R[Regex match]:::regex
        R --> RP["pattern: → prompt, queued, task"]:::regex
        R --> RD["pattern: → Bash description"]:::regex
        R --> RC["commands: → Bash command"]:::regex
        R --> RF["files: → file path"]:::regex
        R --> RT["tool_name: → tool name"]:::regex
    end

    subgraph SM ["Semantic lane"]
        S[Embedding]:::semantic
        S --> LI["late-interaction<br/>≥ 2 sentence chunks"]:::semantic
        S --> SV["single vector g(s) ≥ τ_s<br/>fallback, and the Bash surface"]:::semantic
    end

    RP --> GATE{"g(s) ≥ τ_k ?<br/>floor gate<br/>(fails open / pattern_strict bypasses)"}:::decision
    GATE -->|"yes: prompt, queued"| J
    GATE -->|"yes: task"| FIRE
    LI -->|"prompt, queued"| J
    SV -->|"prompt, queued"| J
    J{"Relevance judge<br/>P(yes) ≥ 0.3"}:::decision
    J -->|pass| FIRE[Inject]:::result
    LI -->|task| FIRE
    SV -->|"task, Bash"| FIRE
    RD --> FIRE
    RC --> FIRE
    RF --> FIRE
```

A gated keyword never shadows a semantic fire: the semantic lane is checked first, and the keyword veto is reported only when nothing cleared it.

### Pattern

```yaml
pattern: commit|push          # matched against the prompt
commands: git\ commit         # matched against Bash commands
files: \.env$|config\.json    # matched against file paths
tool_name: ^ExitPlanMode$     # matched against the tool name (tool_event: [PreToolUse, PostToolUse])
```

Fast and precise. Keyword matching is case-insensitive (ADR-157): the pattern is compiled case-insensitively, so a lowercase pattern matches the acronyms users type (`\bssh\b` matches `SSH`). The prompt keeps its original case, with only code fences and URLs stripped. Write patterns in lowercase and mean the concept.

The prompt `pattern:` hit is floor-gated: it fires only when the way's calibrated probability also clears the keyword floor `τ_k`, so a lexical coincidence can't drag in an unrelated prompt. It fails open when there is no calibrated signal, and `pattern_strict: true` makes it unconditional.

### Semantic matching

```yaml
description: "API design, REST endpoints, request handling"
vocabulary: api endpoint route handler middleware
```

There is no per-way threshold field. Firing is decided by global settings (see [engine-reference.md](hooks-and-ways/engine-reference.md)).

| Model | How it works |
|-------|-------------|
| **EN** | `all-MiniLM-L6-v2` sentence embeddings via the `way-embed` binary and a GGUF model, 384-dim. Serves late-interaction and the EN single-vector lane. |
| **Multilingual** | 768-dim model, loaded in localized mode only (ADR-139). It serves only the single-vector fallback. A prompt long enough to split into sentences is matched by late-interaction against the English corpus. |

The embedding engine is a hard dependency of `ways`. `make setup` fetches the binary and the English model on four supported platforms.

#### Setup

```bash
make setup      # builds ways, downloads the model, generates the corpus
make test       # lint, smoke, unit, simulation, ADR, statusline and hook tests
ways status     # engine status
```

The model, `ways-corpus.jsonl`, `ways-corpus-en.jsonl`, `ways-corpus-multi.jsonl` and `embed-manifest.json` live in `${XDG_CACHE_HOME:-~/.cache}/agent-ways/user/`. The corpus covers all three way roots: the project's `.agents/ways/`, your own `$XDG_CONFIG_HOME/agent-ways/ways/`, and the shipped ways under `$XDG_DATA_HOME/agent-ways/hooks/ways/`. A higher root shadows the same id below it.

## Relevance Gate and the Ways Agent

Every lane that injects ways, in the main agent and in every subagent, sends the ways about to be shown to a hosted yes/no judge before their fire is recorded. That covers the prompt, queued-message, command, file, tool, state, post-tool and task lanes, and every trigger kind, `pattern_strict` ways included. The prompt lane sends the last turn. A tool lane sends the agent's last human turn, or a subagent's brief, and the call in hand. In `enforce` mode a blocked way is not shown, leaves no marker, and is not recorded as shown. In `shadow` mode every verdict is logged and nothing is blocked; on the tool lanes the ways are shown at once and a detached process judges them. A failure fails open.

The judge runs in the **ways agent**, one resident daemon per user on a Unix socket (ADR-502). Hooks start it on demand, and it exits when idle or when its binary is replaced. It holds the provider key and does judging and key custody only. Matching stays in the hook's `ways` process.

```bash
ways agent key            # add, check, rotate or remove a provider key
ways agent status         # engine, requests, fallbacks, latency
ways agent cost           # what the judge has cost, from the event log
ways settings set gate.mode shadow      # enforce | shadow | off
ways settings set gate.engine <profile> # anthropic | openrouter | your own
```

Without a key file the gate is off. What the judge sees, its threshold, cap and cost are covered in [the relevance judge](explanation/relevance-judge/relevance-judge-the-model.md).

## State Triggers

Evaluated by `ways hook state` on SessionStart and every UserPromptSubmit. They fire on session conditions rather than content.

### context-threshold

```yaml
trigger: context-threshold
threshold: 75
```

Fires when the context in use reaches `threshold` percent. The percentage is the API-reported token count from the transcript divided by the resolved model context window, the same figure `ways context` shows. A prompt that is a harness envelope does not count as a turn here. The way is shown once to each agent, like any other.

### file-exists

```yaml
trigger: file-exists
path: .agents/ways/*.md
```

Fires when the glob matches any file relative to the project directory. The way is shown once to each agent.

### session-start

```yaml
trigger: session-start
```

Fires on the first state scan of the thread. The scan after a compaction finds the way in the agent's record and holds it, with one `way_suppressed` row for the window.

## Disclosure Cadence

A way is shown once to each agent thread, main and every subagent apart, whatever triggered it. The showing is recorded in `$XDG_STATE_HOME/agent-ways/refire-counts/{member_id}/{agent_id}.json`, which a compaction and a resume leave in place, so a later match is withheld in the same context window and in every later one. No number of tokens brings a way back.

The agent brings a way back by reading it with `ways_read`. A read in a later window than the way's last showing or read counts one, and the way may fire on a match once `refire_backoff`^n compactions have passed since: 2 after the first read, then 4, then 8 at the default. A fire that ends the wait keeps the count, so the way then waits as long again. A read in the same window changes nothing. A read of a way not yet shown records it as shown. At `refire_backoff: 1` every wait is one compaction. A read counts for the agent thread that made it, in Claude Code and in Codex, and one that failed or was refused does not count.

After a compaction the core posture, which is sent again, ends in one line: the ids of the ways this thread was shown in earlier windows, latest first, and to read with `ways_read` any the work needs that is no longer in context. It names at most 20, and no more than the room the posture leaves in the hook's output, and it says how many it left out. It names only ways that a read would serve. There is no line before the first compaction, for a thread that was shown nothing, or where `ways_read` is not known to be offered: the engine looks in the harness home's own settings for the registered server and for a rule that takes the tool away. Codex runs no hook when a subagent's own context is compacted, so that thread gets no line. Each line is logged as `ways_listed`, and a read's `way_pulled` row says whether the window's line had named the way.

A withheld match is logged as `way_suppressed`, once per way, agent and context window. Its reason is `shown` for a way not read since its showing, or `waiting`, with `compactions_left`. A way that does not fit in the hook's 10,000-character budget is logged with reason `context_cap` and is not recorded as shown. Fire and suppression rows carry `reads` and `compaction_epoch`, the number of compactions the session has had.

A way that fires also stamps a marker at `{SESSIONS_ROOT}/{member_id}/ways/{way_id}/.marker.{agent_id}` holding the agent's token position. It says the way was shown in this window, and is cleared on SessionStart. A check measures its distance from it, and from the last check shown in the window where the parent way was shown in an earlier one. The marker also holds a way whose record was lost or could not be written.

State is kept per agent. What a subagent was shown does not hold a way back from the main agent, or the reverse. The state machine is drawn in [architecture.md](architecture.md#disclosure-cadence).

## Full Data Flow

```mermaid
sequenceDiagram
    participant U as User
    participant CC as Claude Code
    participant CP as ways hook prompt
    participant CS as ways hook state
    participant WA as ways agent
    participant CB as ways hook command / ways hook file
    participant CT as ways hook task
    participant IS as ways hook subagent-start
    participant PQ as ways hook post-tool / ways hook queued
    participant CR as ways hook stop / attend-drain-stop
    participant Ctx as Claude context

    rect rgba(21, 101, 192, 0.12)
        Note over U,Ctx: User sends a message
        U->>CC: prompt
        par Prompt triggers
            CC->>CP: UserPromptSubmit
            CP->>CP: match prompt + last response (scope: agent)
            CP->>WA: Judge(candidates)
            WA-->>CP: verdicts
            CP->>Ctx: ways that passed, not shown before
        and State triggers
            CC->>CS: UserPromptSubmit
            CS->>Ctx: core.md if unshown, state ways that fire
        end
    end

    rect rgba(106, 27, 154, 0.12)
        Note over U,Ctx: Claude uses tools
        alt Bash command or file edit
            CC->>CB: PreToolUse
            CB->>Ctx: matching ways and checks
        else Subagent spawn
            CC->>CT: PreToolUse:Task
            CT->>CT: skip if a defined agent or subagents are off
            CT->>CT: match the Task prompt, write a stash
        end
        CC->>PQ: PostToolUse
        PQ->>Ctx: postcheck fires
        PQ->>WA: queued operator messages, matched then judged
        PQ->>Ctx: ways that passed
    end

    rect rgba(0, 105, 92, 0.12)
        Note over U,Ctx: Subagent starts (if Task was used)
        CC->>IS: SubagentStart
        IS->>Ctx: stashed ways (the subagent's context)
    end

    rect rgba(230, 81, 0, 0.12)
        Note over U,Ctx: Claude finishes responding
        CC->>CR: Stop
        CR->>CR: write {SESSIONS_ROOT}/{session}/response-context.json
        CR->>Ctx: pending attend peer messages
    end
```

## Telemetry

Firing activity is logged to `$XDG_STATE_HOME/agent-ways/events.jsonl`, one JSON object per line. The events are:

| Event | Emitted when |
|---|---|
| `session_start` | `ways hook session-start` runs |
| `way_fired`, `way_redisclosed` | a way is shown for the first time, or again after the agent read it and its wait ended |
| `way_suppressed` | a way or check matched but was held back (`shown`, `waiting`, `context_cap` or `deadline`) |
| `way_nearmiss` | a way's single-vector probability landed within `near_miss_margin` below `τ_s` and it did not fire |
| `way_keyword_gated` | a `pattern:` hit was vetoed by the keyword floor `τ_k` |
| `way_judged`, `judge_call`, `gate_fallback` | the relevance gate's verdicts, provider calls and fallbacks, each naming its `lane` and `agent_id` |
| `injection_suppressed` | a lane was skipped because ways are switched off for subagents |
| `check_fired` | a `*.check.md` check was shown |

Every field is listed in [reference/events.md](reference/events.md). `ways session` (`ways`, `fires`, `replay`, `live`, `dump`) and `ways tune stats` read the log, and `ways agent cost` sums the judge's spend.

`fire_score` on `way_fired` is the deciding score of the semantic channel that fired: the summed softmax share for `semantic:late-interaction:en`, the calibrated probability `g(s)` for `semantic:embedding:*`. Read it by `trigger`, since the two are on different scales. It is recorded on every semantic fire, first fires and re-disclosures alike (filter on `event` to isolate first placements), and it is not the source of the `g(s)` calibration, which is fit at corpus generation from the committed probe corpus.

`near_miss_margin` (default `0.05`) only controls logging. The log is bounded: once `events.jsonl` exceeds about 32 MiB, `log_event` keeps the most recent 24 MiB, cut at a line boundary and written atomically. Readers holding the old file keep reading it intact.

### Calibrating from telemetry

```bash
ways tune precision   # flag ways landing in off-domain sessions
```

`ways tune precision` is a report-only relevance audit (ADR-134 Decision 3). For each way it estimates how often its fires landed off-class, in sessions whose activity (judged by the parent family of the ways that co-fired) never touched the way's own domain, and reports an irrelevance rate and a flag. **mis-targeted** is a narrow way repeatedly firing into the same wrong kind of session: narrow its vocabulary, tighten its `pattern:`, or change the trigger channel, then re-measure. There is no per-way threshold to move. **cross-cutting** is a way that fires broadly by design, such as `meta/todos`: scope it by trigger, and never auto-narrow its vocabulary. Flags: `--min-sessions` (default 5), `--flag-threshold` (default 0.5), `--project`, `--way`, `--json`.

How often a way returns has no tuning command: it follows from the agent's reads. A way that fires still declares `refire:`, whose value no longer decides anything. The threshold auto-tune is deferred until enough `fire_score` data accumulates (issue #123), and that data now mixes two scales.

## Macros

Ways can include a `macro.sh` alongside the way file. Frontmatter declares positioning:

```yaml
macro: prepend   # macro output before static content
macro: append    # macro output after static content
```

Macros generate dynamic content. Examples:
- `documentation/adr/macro.sh` - Tri-state detection: no tooling, tooling available, tooling installed
- `softwaredev/code/quality/macro.sh` - Scans for long files in the project, outputs a priority list
- `softwaredev/delivery/github/macro.sh` - Detects solo vs team project, adjusts PR guidance

**Security**: project-local macros and postchecks run only if the project is listed in `~/.claude/trusted-project-macros`.

## Project-Local Ways

Ways resolve through three roots, highest first: the project's `$PROJECT/.agents/ways/`, your own `$XDG_CONFIG_HOME/agent-ways/ways/`, and the shipped ways at `$XDG_DATA_HOME/agent-ways/hooks/ways/`. A way at the same id in a higher root shadows the lower ones, for matching and for rendering, and one marker per id and agent covers whichever copy fired. See the [lookup diagram](architecture.md#project-local-override). [Where ways live](hooks-and-ways/extending.md#where-ways-live) says why a project's files sit under `.agents/` and how to move them from `.claude/`.

## Switching Ways Off

Several switches turn ways off at different reaches. Each is checked by `ways hook` before a lane runs, except `ways manage target disable --commit`, which removes the hooks themselves, and the domain and per-way switches, which drop ways when the candidates are collected (so a disabled way never boosts a child or takes a judge slot) and are checked again when a way is shown.

| Switch | Reach | Where it is set |
|---|---|---|
| `ways manage target disable <dir> --commit` | Everything for that target: the hooks block and the links are withdrawn, so no ways hook runs at all | The target's `settings.json` and projection (see the [install guide](install-guide.md)) |
| `ways.enabled: false` | Every injecting hook in a project, or everywhere. Session upkeep (clearing, the response record) still runs. | `enabled:` in the project's `.agents/ways.yaml`, the user `config.yaml`, or a target's `config.yaml` |
| `ways.subagents: false` | Every lane that injects into a subagent or teammate. The main agent keeps its ways. Logged as `injection_suppressed`. | `subagents:` in the same files |
| `ways session subagents off` | The same, for one session, until switched back on | `$XDG_STATE_HOME/agent-ways/subagent-switch/<member_id>` |
| Defined agent | A Task whose `subagent_type` has its own `agents/<name>.md` (project, user or plugin) gets nothing, whatever the switches say | The agent definition itself |
| `ways.disabled_domains` | Every way under the listed domains | `disabled_domains:` in any of the config files |
| `ways.project.<id>: false` | One way, in one project, or the ways a toggle pattern matches | `ways:` map in the project's `.agents/ways.yaml` only |

Each key under `ways:` is a toggle pattern matched against way ids. A key with no wildcard names exactly one way. `*` matches exactly one id segment, and `**` one or more whole segments, so `documentation/adr/**` covers every way under `documentation/adr` and not `documentation/adr` itself. A segment that mixes text and a wildcard, such as `adr*`, is read literally: `ways settings lint` reports it as an error, and `set`, `apply` and the settings screens refuse to write it. The most specific matching pattern wins, whatever the key order: an exact id beats any wildcard pattern; among wildcard patterns, more literal segments win, then fewer `**`. A tie between `true` and `false` resolves to `false`, and `ways settings lint` warns about it. `true` turns a way back on under a broader `false`:

```yaml
ways:
  documentation/adr: false        # the adr way only
  documentation/adr/**: false     # every way under it
  documentation/adr/figures: true # back on
```

A `dir/*` key once switched off `dir` and every way under it. It now covers the ways directly under `dir` only; `ways settings lint` reports each such key. The replacement for the old meaning is `dir/**: false`, plus `dir: false` when `dir` is a way the file does not switch already. Lint names it only when following it keeps every way at or under `dir` on or off as the old rule had it, with no new tie, and the file has no `dir/**` key. Otherwise it names the keys to read together with the `/*` key, such as `dir/**` or another pattern matching a way under `dir`.

The config files layer in this order, each overriding the one before: the user `$XDG_CONFIG_HOME/agent-ways/config.yaml`, the current target's `$XDG_CONFIG_HOME/agent-ways/targets/<key>/config.yaml`, then the project's `.agents/ways.yaml`. A session switch for subagents applies even when the config says `subagents: true`.

```bash
ways settings set ways.enabled false            # --project for this project's .agents/ways.yaml
ways settings set ways.enabled false --target ~/.codex   # one agent only; the others keep theirs
ways settings set ways.subagents false
ways settings set ways.disabled_domains ea,itops
ways settings set ways.project.itops/incident false
ways session subagents off                      # this session only; `on` to undo
```

## Testing

Three test layers verify the matching and injection pipeline. See [tests/README.md](../tests/README.md) for full details.

| Layer | Command | What it tests |
|-------|---------|---------------|
| **Make** | `make test` | Lint, smoke (match, graph), Rust unit tests, simulation, ADR, statusline and hook tests |
| **Simulation** | `make test-sim` | 8 integration scenarios: matching, idempotency, commands, files, checks, disclosure, scope, epochs |
| **Activation** | `read and run the activation test at tests/way-activation-test.md` | Live hook pipeline: regex, embedding semantic match, negative control, subagent injection |

The `/ways-tests` skill provides ad-hoc scoring for vocabulary tuning:

```
/ways-tests "write some unit tests for this module"
```

## References

- ADR-172: `attend-drain-stop.sh` delivers pending peer messages at the end of a turn.
- ADR-126: the `refire:` field, a fraction of the context window, which every way that fires declares.
- ADR-196: the yes/no relevance gate on way injection, judged by a hosted model.
- ADR-134: the tuning loop, whose threshold auto-tune is deferred.
- ADR-166: one resolver for the model's context window.
- ADR-711: a record per agent thread that survives compaction, the `refire_backoff` factor, and the compaction epoch on fire rows.
- ADR-715: a way is shown once to each agent thread, and returns only after the agent reads it again, on a back-off counted in compactions.
- ADR-712: the gate's reach to every lane, agent thread and trigger kind, and what a tool lane sends.
- ADR-128: `ways init` seeds the project's `MEMORY.md` with routing guidance and keeps a dated diff when the text drifts.
- ADR-143: ways load from three roots, project, user and shipped, and a higher root shadows the same id below it.
- ADR-184: `ways.enabled: false` stops every injecting hook while session upkeep still runs.
- ADR-131: a project switches single ways off by id in its own settings file.
- ADR-519: a project's ways and settings live under `.agents/`, with no fallback to `.claude/`.
- ADR-184 (targets): the repair merges the hooks block into the `settings.json` of each target, `~/.claude` by default.
- ADR-504 §11: a hook is a transport adapter over `ways hook <event>`, which makes every decision.
- ADR-704: the tool lane reaches only the tools the settings matcher names.
- ADR-123 Decision 5: a way whose postcheck exits 0 fires through the same record check and budget as a predictive fire.
- ADR-161: operator messages queued mid-turn are matched as one surface by the queued lane.
- ADR-155 §3: the next prompt scan embeds Claude's recorded last response with the prompt.
