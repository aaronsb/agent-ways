<p align="center">
  <img src="docs/images/agent-ways-logo.svg" alt="Agent Ways logo — a W made of nodes and edges with a red-to-green gradient representing attention falloff, emerging from a dim background knowledge graph" width="600" />
</p>

# Agent Ways

![GitHub stars](https://img.shields.io/github/stars/aaronsb/agent-ways?style=social)
![GitHub forks](https://img.shields.io/github/forks/aaronsb/agent-ways?style=social)
![GitHub issues](https://img.shields.io/github/issues/aaronsb/agent-ways)
![License](https://img.shields.io/github/license/aaronsb/agent-ways)
![Last commit](https://img.shields.io/github/last-commit/aaronsb/agent-ways)
[![Manual](https://img.shields.io/badge/manual-aaronsb.github.io%2Fagent--ways-10b981)](https://aaronsb.github.io/agent-ways/)

Organizational socialization for AI coding agents. Ways encode *"the way we do it around here"* — the local norms an agent cannot know because it was never told them — and deliver them the way human teams actually transmit norms: situated, at the moment of relevant action, just before tools execute.

An LLM session cannot internalize norms — no weight updates, no carried memory; every session is a new hire. So the system re-enacts socialization mechanically, on a spaced schedule that substitutes for the memory the agent does not have. In one sentence: *procedural memory for coding agents, maintained by spaced repetition.* Every project-coined term here maps to an established concept — the [vocabulary reference](docs/vocabulary.md) is the index.

> **Agent Ways 2.x** supports [Claude Code](https://code.claude.com/docs) and Codex CLI. Each harness has its own hooks and permissions. Both use Ways for guidance and Attend for messages. [Upgrading from 1.x? Start with the standalone upgrader.](docs/install-guide.md#from-1x-to-2x)

<p align="center">
  <a href="https://youtu.be/Ma4sDBPJVvU"><img src="https://img.youtube.com/vi/Ma4sDBPJVvU/maxresdefault.jpg" alt="Video: A turn with agent-ways, a two-minute animated explainer on YouTube" width="720" /></a>
  <br />
  <sub><b>A turn with agent-ways</b> (2 min): one Claude Code turn as the hooks see it, then two sessions and a person on the attend bus. <a href="https://youtu.be/Ma4sDBPJVvU">Watch on YouTube</a> or play the <a href="https://aaronsb.github.io/agent-ways/explainers/a-turn-with-ways/">interactive version</a>.</sub>
</p>

```mermaid
sequenceDiagram
    participant U as You
    participant C as Agent
    participant W as Ways
    participant J as Judge (optional)

    rect rgba(21, 101, 192, 0.2)
        U->>C: "fix the auth bug"
        W->>J: matched: Security, Debugging, Commits
        J-->>W: relevant: Security, Debugging
        W-->>C: Security · Debugging
    end
    rect rgba(106, 27, 154, 0.2)
        C->>W: about to run: git commit
        W-->>C: Commit format rules
        Note right of W: tool lanes skip the judge
    end
    rect rgba(0, 105, 92, 0.2)
        C->>W: spawning subagent
        W-->>C: Security, to the subagent
    end
    rect rgba(198, 40, 40, 0.15)
        Note over U,J: Context fills up → auto-compact → ways reset → cycle repeats
    end
```

**Ways** = policy and process encoded as contextual guidance. Triggered by keywords, commands, and file patterns — they fire before tools execute, re-disclose on a token-distance cadence as their influence fades, and carry into subagents.

**Why this works:** System prompt adherence decays as a power law over conversation turns — instructions at position zero lose influence as context grows. This is the forgetting curve (Ebbinghaus) operating over token distance instead of days, and the countermeasure is the one human learning already uses: spaced repetition. Ways inject small, relevant guidance near the attention cursor at the moment it matters and re-disclose it as its influence fades, maintaining steady-state adherence instead of a damped sawtooth. It's [progressive disclosure](docs/hooks-and-ways/context-decay.md) applied to the model itself.

### Session replay with `ways session replay`

`ways session replay` replays a session's way-firing history frame by frame, and follows a live session as it writes. Each frame shows a way firing at a specific point in the conversation — you can see how guidance clusters near the active attention cursor and packs into the context window like a compression pattern.

[<img src="docs/images/ways-introspect.gif" alt="ways session replay — each frame shows a way firing, guidance clusters near the attention cursor and packs like a compression pattern as context fills" width="800" />](docs/images/ways-introspect.mp4)

<sub>[Download the recording](docs/images/ways-introspect.mp4) (228K MP4).</sub>

Semantic matching runs on your machine through the **embedding engine** (all-MiniLM-L6-v2, a ~21MB GGUF model). It handles similarity of meaning: "pin lockfile versions" matches the supply chain way even though those exact words are absent from the way's vocabulary. `ways status` reports the matcher's current calibration.

Matching proposes; the **relevance judge** decides. On your prompts, and on messages you queue while Claude works, the ways that matched go to a small hosted model (Claude Haiku, through Anthropic or OpenRouter) that answers yes or no for each, up to eight per prompt. Only the ways it passes are injected, so a way that shares words with your prompt but not its intent stays out. The judge runs in the resident `ways-agent`, which holds the API key. Without a key, or when the judge can't answer in time, every matched way is injected as before. [The relevance judge](docs/explanation/relevance-judge/relevance-judge-the-model.md) covers the flow, what it sends, and what it costs.

---

This repo ships with software development ways, but the mechanism is general-purpose. You could have ways for:
- Excel/Office productivity
- AWS operations
- Financial analysis
- Research workflows
- Anything with patterns your agent should know about

## What's in the box

agent-ways is a suite of binaries plus the ways corpus, the hooks that deliver it, skills and subagents. `tools/suite-bins` lists the Rust binaries the installer builds and links onto your `PATH`.

```mermaid
flowchart LR
    classDef outside fill:#475569,stroke:#94a3b8,color:#ffffff
    classDef core fill:#7c3aed,stroke:#4a5568,color:#ffffff
    classDef compute fill:#2d7d9a,stroke:#4a5568,color:#ffffff
    classDef store fill:#2d8e5e,stroke:#4a5568,color:#ffffff
    classDef external fill:#f6821f,stroke:#4a5568,color:#1a1a1a

    CC["Claude Code<br>hooks · plugins · MCP"]:::outside
    CX["Codex CLI<br>agent-ways-codex · MCP"]:::outside
    W["ways CLI<br>the hook engine"]:::core
    E["way-embed<br>local embeddings"]:::compute
    R[("ways roots<br>project · user · core")]:::store
    A["ways-agent<br>judge daemon, holds the key"]:::core
    P["hosted provider<br>Anthropic or OpenRouter"]:::external
    M["ways-mcp<br>Ways and Attend tools"]:::core
    AT["attend<br>sensor host"]:::compute
    B[("message bus<br>signal files · channels")]:::store
    CH["attend-chat<br>you, on the bus"]:::outside
    AU["ways-audit<br>compliance claims"]:::compute

    CC -->|hook events| W
    W -->|guidance| CC
    W -->|match| E
    W -->|read ways| R
    W -->|prompt and queued matches| A
    A -->|yes or no per way| P
    CC -->|attend mod, Stop hook| AT
    CC -->|MCP tools| M
    CX -->|match| E
    CX -->|read ways| R
    CX <-->|scheduled events and hooks| AT
    CX -->|MCP tools| M
    AT <--> B
    CH <--> B
    AU -->|"project or core root"| R
```

The judge is the only part that sends conversation text off your machine, and only when you have stored a provider key. [docs/architecture.md](docs/architecture.md) draws the hook flow, the matching pipeline and the [per-agent disclosure state machine](docs/architecture.md#disclosure-cadence).

| Component | What it does | Docs |
|---|---|---|
| `ways` | The CLI and the hook engine. Every hook script calls it to match ways, track session state and inject guidance. It also carries install, update, settings and authoring commands. | [CLI reference](docs/reference/ways-cli.md) |
| `way-embed` | The embedding engine (C++, llama.cpp) for semantic matching. It is optional: without it, only `pattern:`, `commands:`, `files:` and `tool_name:` triggers fire. | [Matching](docs/hooks-and-ways/matching.md), [finishing an install](docs/finish-install.md) |
| `ways-agent` | A resident per-user daemon that holds your provider key and runs the relevance judge. The hook starts it on first use. | [Relevance judge](docs/explanation/relevance-judge/), [ADR-502](docs/architecture/platform/ADR-502-the-ways-agent-one-resident-daemon-per-user-for-search-judging-and-key-custody.md) |
| `ways-mcp` | The shared `agent-ways` MCP server. Agents can inspect their session, read guidance and reply to messages through tools such as `ways_status`, `ways_read` and `attend_reply`. | [Tool approvals](docs/install-guide.md#review-each-harness-home) |
| `agent-ways-codex` | The Codex adapter handles plugin hooks, Ways guidance and scheduled Attend delivery. | [Interactive Codex on Linux](docs/attend-and-monitor/delivery.md#interactive-codex-on-linux) |
| `attend` | Delivers peer messages and reports on Git state, peer sessions and process activity. Each harness handles delivery. | [Attend](docs/attend-and-monitor/README.md), [the attend mod](docs/attend-and-monitor/mod.md) |
| `attend-chat` | A terminal chat that puts you on the same signal bus the agents use. | [`attend chat`](docs/attend-and-monitor/tui.md) |
| `ways-audit` | Reports on the compliance claims ways carry: coverage, control traces, provenance lint. | [Governance](docs/governance.md) |

On Linux, [enable Codex listening for the project](docs/attend-and-monitor/delivery.md#interactive-codex-on-linux) and launch `codex` with `attend-chat` running. After the new terminal appears in the roster, a direct message or a post addressed to that member in `#open` can start the first turn. The agent can reply over MCP without running a polling loop.

Claude Code uses the attend mod. The mod wakes an idle session for a message addressed to it, and the Stop hook hands over what is pending at the end of a busy turn, sensor reports included ([delivery](docs/attend-and-monitor/delivery.md)). While keepwarm is armed, the mod also wakes an idle session before its prompt cache lapses ([keepwarm](docs/attend-and-monitor/keepwarm.md)). Its continuity policy keeps an idle session warm for a bounded stretch and then asks for a wrap, and in relay mode, which a project turns on with `mods.attend.continuity.relay: on`, the mod compacts the conversation on the wrap's handoff and starts a turn that resumes the work ([the continuity policy](docs/attend-and-monitor/keepwarm.md#the-continuity-policy)). A session without the mod, such as a `claude -p` run that loads no plugins, gets none of this. In `attend chat` you address agents by name or channel on the same bus.

<img src="docs/images/attend/attend-chat-fanout.png" alt="attend-chat in the agent-ways theme: the agents and channels in the left column, messages from three agents in the feed, and a draft addressed to two agents, @Nora @Finnian, with both recipients flagged under the input" width="800" />

## Prerequisites

Runs on **Linux** and **macOS**. The installer needs `git`, `jq` and `make`, and stops if any is missing.

| Tool | Purpose | Notes |
|------|---------|-------|
| [Claude Code](https://code.claude.com/docs/en/setup) or Codex CLI | Install either or both before setup | Close running agents while configuring their homes |
| `git` | Stages the app source, update checks | Usually pre-installed |
| `jq` | JSON in hook scripts and macros | **Must install** |
| `make` | Drives the build and the binary downloads | Usually pre-installed with a build toolchain |
| `python3` | The `adr` and `doc` tools, chart-tool, the bash-bound guard | Stdlib only, no pip packages |
| [`gh`](https://cli.github.com/), logged in | Downloads the prebuilt binaries; issue sync, repo macros | Run `gh auth login`. Without it every binary builds from source |
| `cargo` | Source build of a suite binary | When `gh` is missing or logged out, or no prebuilt fits your platform |
| `cmake`, C++ compiler | Source build of `way-embed` | Same as `cargo`; `make deps` installs them |

`make setup` acquires each suite binary in this order: keep a working one in `bin/`, download the prebuilt release through `gh`, build from source with `cargo`. Standard utilities (`bash`, `awk`, `sed`, `grep`, `find`, `timeout`, `tr`, `sort`, `wc`, `date`) are assumed present via coreutils.

`make setup` also fetches the embedding engine and its model. If that step fails, the install still completes, and [Finishing an install](docs/finish-install.md) walks through turning semantic matching on.

**Platform install guides:**
[macOS (Homebrew)](docs/prerequisites-macos.md) · [Arch Linux](docs/prerequisites-arch.md) · [Debian / Ubuntu](docs/prerequisites-debian.md) · [Fedora / RHEL](docs/prerequisites-fedora.md)

> **macOS note:** `timeout` is a GNU coreutils command not present by default. Install `coreutils` via Homebrew — see the [macOS guide](docs/prerequisites-macos.md) for PATH setup.

## Quick Start

**Upgrading from 1.x?** Preview the upgrade with either command. You can also [download and inspect the helper](scripts/upgrade.sh) before running it.

```bash
curl -fsSL https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/upgrade.sh | bash -s --
```

Or use wget.

```bash
wget -qO- https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/upgrade.sh | bash -s --
```

Review the plan, close agents and attend-chat, then append `--apply` to the same command so it ends in `bash -s -- --apply`. See the [upgrade guide](docs/install-guide.md#from-1x-to-2x) for prerequisites and backup details.

**Fresh install** — Close active sessions and run either command.

```bash
curl -fsSL https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/install.sh | bash -s -- --bootstrap
```

Or use wget.

```bash
wget -qO- https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/install.sh | bash -s -- --bootstrap
```

A fresh install takes these steps.

- Stages the app in `$XDG_DATA_HOME/agent-ways`, installs the binaries and fetches the embedding model (~21 MB).
- Links the suite binaries into `~/.local/bin`.
- Configures `~/.claude` and, when it finds the Codex CLI or `~/.codex`, installs the local plugin for `~/.codex`. An existing target list controls which homes get configured.
- Offers MCP tool choices per home and checks for a relevance-judge key.

Open `ways manage` to [discover agents, enroll homes, and review permissions](docs/install-guide.md#set-up-agents-in-ways-manage). Run `ways manage target list` to see which homes are active. For Codex, inspect the plugin commands with `ways manage approvals --harness codex --review-hooks`. Trust only the commands you approve. Restart the harness after changing approvals. See [per-home settings](docs/install-guide.md#review-each-harness-home) for additional profiles.

Your existing `~/.claude` (sessions, credentials, your own `settings.json` values, `projects/`) is preserved. If one of the projected root paths is already a real directory of yours, reconcile stops and names the directory without deleting it. The [install guide](docs/install-guide.md) covers that case, forks and previous installs. Restart Claude Code to load the hooks.

To customize, add your own ways under `$XDG_CONFIG_HOME/agent-ways/ways/` (see [Creating Ways](#creating-ways)). To replace the shipped corpus, fork the repo and install from your fork. To work on agent-ways itself, set up a [development checkout](docs/development.md).

To remove it, `ways manage uninstall` lists what it would do: withdraw from `~/.claude` and your other targets, remove the MCP registration, unlink the commands, delete the app and its caches. `ways manage uninstall --commit` does it. Your own ways, API keys and event log stay unless you add `--purge` (ADR-198). To put the same version back cleanly, `ways manage reinstall --commit` fetches it first, then uninstalls and installs, keeping what is yours.

> **Stop and read this** if you're letting an AI agent run the installer. Setup can modify your Claude Code and Codex configuration. The agent is editing its own configuration. Review the repo first. You are responsible for the result.

## How It Works

`core.md` loads at session start with behavioral guidance, operational rules, and a dynamic ways index. Then, as you work:

1. **UserPromptSubmit** matches your message against every way, by keyword and by embedding.
2. The **relevance judge** reviews those matches when you have stored a provider key. In `enforce` mode a way it judges irrelevant is held back; in `shadow` mode it only logs its verdicts; `off` skips it.
3. The ways that pass are **injected** into the conversation.
4. **PreToolUse** matches commands and file edits *before they execute* and injects the ways they trigger.
5. **SubagentStart** injects the ways matched on the Agent tool's prompt into the subagent it spawns. From then on the subagent keeps its own firing state, with its token position read from its own transcript, so a way shown to a subagent does not silence it for the main agent.
6. **PostToolUse** runs a way's postchecks after an edit or command, and matches any message you queued while Claude was working; those matches go through the judge like a prompt's. **Stop** records Claude's last reply so the next prompt is matched against it too.

A way fires when matched, then **re-discloses on its `refire:` cadence** (a fraction of the context window, ADR-126) as its salience decays. A marker file per way and agent records the fire and drives that re-disclosure state machine; it does not block the way for good.

Matching has two channels: regex patterns for known keywords/commands/files, and [sentence-embedding](docs/architecture/ways/ADR-108-embedding-based-way-matching-with-all-minilm-l6-v2.md) semantic scoring (all-MiniLM-L6-v2). See [matching.md](docs/hooks-and-ways/matching.md) for the full strategy. The judge sends text from your conversation to a hosted model; the [install guide](docs/install-guide.md#the-relevance-judge) says what and gives the commands.

`ways session` opens the session screen. Its timeline tab lists each way once per agent that fired it, with the epoch, the distance back, the trigger and the re-disclosure forecast, and marks what happened to each way: injected, re-disclosed, or kept out by the judge. `ways session ways` prints the current session's list as text.

<img src="docs/images/ways/session-timeline.png" alt="The ways session timeline in the Miami Nights theme, a violet ground with neon pink, cyan and mint text, at main's epoch 8 of a 200K-token session, matched view: an Agent column naming main, code-reviewer, a workflow member, two general-purpose subagents and one by id; ways marked as injected, re-disclosed, judge-blocked with P(yes) 0.050, held by the context cap and held in the refire window; and the context gauge at about 30% with a forecast of re-disclosures" width="800" />

<sub>Shown in Miami Nights. If you want it less neon, twelve other themes ship, from paper to nord; see [Configuration](#configuration).</sub>

The [CLI reference](docs/reference/ways-cli.md#timeline-tab) explains each column and mark. `ways session live` opens the same screen on the session you are in and follows it as ways fire. From a shell outside a session, it takes the most recently active session in the project:

<img src="docs/images/ways/session-live.png" alt="ways session live in the agent-ways theme: the timeline following the current session, its header reading LIVE, 8 seconds since the last event" width="800" />

For the complete system guide — trigger flow, state machines, the pipeline from principle to implementation — see **[docs/hooks-and-ways/README.md](docs/hooks-and-ways/README.md)**.

## Configuration

`ways settings` on a terminal opens the settings screens. Every setting sits in a tree on the left, and the right pane says what the selected one does, its default, where its value comes from and which file it writes. An edit is queued, and nothing reaches a file until you review and apply it. The tabs:

| Tab | What you do there |
|---|---|
| ways | Switch a domain or a single way off, everywhere or in this project, and read what each way is and what triggers it. |
| matching | Set how close a prompt must come before a way fires. |
| gate | Choose the relevance judge's engine, model and threshold, store a provider key, and see whether the judge is ready. |
| install | Choose which harness homes have Agent Ways enabled. |
| attend | Tune attend's rate limits, its cleanup and the chat. |
| sensors | See every awareness sensor, shipped or your own, its state and what to do when one needs attention. |
| mod | Install, check and repair the Claude Code mods agent-ways ships. |
| approvals | Review Ways and Attend MCP tool permissions for each enabled home. |
| theme | Pick a theme; the arrows preview it over the whole screen first. |

<img src="docs/images/ways/settings-ways.png" alt="The ways tab of ways settings in the Terra theme: the shipped domains in a tree, documentation open with a switch per way, and on the right the selected adr way's switch, the file it writes, and the way's description, file, vocabulary and patterns" width="800" />

On the gate tab, Enter on a profile's model opens a picker of the models the provider serves, once `ways agent models` has fetched them:

<img src="docs/images/ways/settings-model-picker.png" alt="The gate tab of ways settings in the Tokyo Night theme: the anthropic profile's keys in a tree on the left, with its model claude-haiku-5-5 and effort low, a picker over it listing claude-haiku-5-5 (current), claude-3-5-haiku-latest, claude-haiku-4-5, claude-opus-4-5 and claude-sonnet-4-5, and the detail pane on the right giving the key's value, its choices and the file it writes, agent.yaml" width="800" />

Every screen, attend-chat included, draws in the theme you pick. Thirteen ship, light and dark, and the theme tab copies one into a theme of your own. The same session timeline in paper, nord, tampa and miami-nights:

<img src="docs/images/ways/themes.png" alt="The same ways session timeline four times: paper, cream with dark text; nord, slate blue-grey; tampa, a light ground running from bay blue to sunset peach; miami-nights, violet with neon text" width="800" />

The [CLI reference](docs/reference/ways-cli.md#settings-screens) shows every tab.

The same keys work from the command line:

```bash
ways settings list                          # every key and its value
ways settings help ways.disabled_domains    # what a key does, its type and default
ways settings set ways.disabled_domains itops,ea
ways settings set gate.mode shadow
```

User settings live in `$XDG_CONFIG_HOME/agent-ways/config.yaml`, except the `gate.*` keys, which live in `agent.yaml` beside it, and the `attend.*` keys, which live in `$XDG_CONFIG_HOME/attend/config.yaml`. A project overlays its own: ways keys in `.agents/ways.yaml`, attend keys in `.agents/attend.yaml`. `ways settings help <key>` names each key's file. The file form of the `disabled_domains` example:

```yaml
disabled_domains:
  - itops
  - ea
```

A disabled domain is ignored completely: no matching, no output. The [CLI reference](docs/reference/ways-cli.md) lists the settings commands.

## Creating Ways

Ways load from three roots. When the same way id (its path under the root) exists in more than one, the higher root wins (ADR-143):

| Root | Path | Holds |
|---|---|---|
| Project | `$PROJECT/.agents/ways/{domain}/{wayname}/` | Ways for one repository, checked in with it |
| User | `$XDG_CONFIG_HOME/agent-ways/ways/{domain}/{wayname}/` | Your own ways, and overrides of shipped ways; updates never touch it |
| Core | the app's `hooks/ways/`, at `$XDG_DATA_HOME/agent-ways/hooks/ways/` | The shipped corpus; change it in a fork, since a local edit can block `ways manage update` |

A project's agent-ways files sit under `.agents/`, not `.claude/`. [Where ways live](docs/hooks-and-ways/extending.md#where-ways-live) says why, and how to move an older project's files.

Each way is a `{wayname}.md` file with YAML frontmatter:

```yaml
---
description: semantic text    # embedding semantic matching (preferred)
vocabulary: domain keywords   # space-separated terms augmenting the embedding
pattern: commit|push          # regex on user prompts (supplementary)
commands: git\ commit         # regex on bash commands
files: \.env$                 # regex on file paths
tool_name: ^ExitPlanMode$     # regex on the tool name (tool_event: [PreToolUse, PostToolUse])
macro: prepend                # dynamic context via macro.sh
scope: agent, subagent        # injection scope
---
```

Matching has two independent lanes. A way fires when the semantic probability `g(s)` clears the global threshold `τ_s`, **or** when a `pattern:`/`commands:`/`files:` regex matches *and* `g(s)` clears the lower keyword floor `τ_k`. The keyword lane is **floor-gated** — a regex hit can't drag in an unrelated prompt — except it fails open when no calibration is loaded, and `pattern_strict: true` bypasses the gate by design. See the [engine reference](docs/hooks-and-ways/engine-reference.md) for the exact fire rule.

Project macros are disabled by default. Trust a project with `echo "/path/to/project" >> ~/.claude/trusted-project-macros`.

For the full authoring guide: [extending.md](docs/hooks-and-ways/extending.md) | For matching strategy: [matching.md](docs/hooks-and-ways/matching.md) | For macros: [macros.md](docs/hooks-and-ways/macros.md)

## Testing Ways

After creating or tuning a way, verify it matches what you expect — and doesn't match what it shouldn't.

```bash
# Score a way against sample prompts (inside Claude Code)
/ways-tests score security "how do i hash passwords with bcrypt"

# Rank all ways against a prompt
/ways-tests score-all "write some unit tests for this module"

# Validate frontmatter
ways author lint --global

# Vocabulary gap analysis
ways author suggest "${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/hooks/ways/softwaredev/code/security/security.md"

# How a prompt matches under the live matcher (ADR-160)
ways author match "pin lockfile versions"

# Sibling vocabulary overlap (Jaccard)
ways author tree softwaredev/code/supplychain/depscan --jaccard

# Way-vs-way embedding similarity
ways author siblings softwaredev/code/supplychain/depscan/node

# Session simulation tests (Rust integration tests)
make test-sim

# Interactive: full hook pipeline with subagent injection
# Start a fresh session, then: read and run tests/way-activation-test.md
```

Other test tools: `scripts/doc-graph.sh --stats` checks documentation link integrity; `ways-audit lint` validates provenance metadata. Full test guide: [tests/README.md](tests/README.md).

## What's Included

The shipped ways cover commits, security, testing, debugging, dependencies, architecture, documentation and more, across eleven domains: `collaboration`, `data`, `documentation`, `ea`, `evaluative`, `itops`, `meta`, `research`, `softwaredev`, `workstation` and `writing`. `ways status` prints the current count. The live index is generated at session start. **Replace these entirely** if your domain isn't software dev.

Also included:
- **[Agent teams](docs/hooks-and-ways/teams.md)** — three-scope model (agent/teammate/subagent) with scope-gated governance and team telemetry. When one agent becomes a team, every teammate gets the same handbook.
- **7 specialized subagents** for requirements, architecture, planning, review, workflow, organization, and skeptical review of finished claims
- **[Usage stats](docs/hooks-and-ways/stats.md)** — way firing telemetry by scope, team, project, and trigger type
- **Update check** — nudges a direct install when its app source is behind `aaronsb/agent-ways`

## Why Ways? (Rules, Skills, and Ways)

Claude Code ships two official features for injecting guidance: **Rules** (`.claude/rules/*.md`) and **Skills** (`~/.claude/skills/`). Ways solve problems that neither can.

The problem has a name in principal–agent theory: **preference uncertainty**. An agent that doesn't know its principal's norms has only two safe strategies — ask constantly, or hedge exhaustively. Remove the ways system and agents of every model tier revert to exactly that. Rules and skills each supply some norms; ways supply them *situated* — at the moment of action, wherever in the file tree that action happens.

### The progressive disclosure problem

Rules and ways both inject guidance conditionally — but their disclosure models are fundamentally different:

- **Rules** disclose based on **file paths** (`paths: src/api/**`). The project's directory tree *is* the disclosure taxonomy. This works when concerns map cleanly to directories, but most concerns don't — security, testing conventions, commit standards, and performance patterns cut across every directory.

- **Ways** disclose based on **actions and intent** — what you're doing (running `git commit`), what you're talking about ("optimize this query"), or what state the session is in (context 75% full). The disclosure schedule is decoupled from the file hierarchy entirely.

This matters because of how attention works in transformers. Rules loaded at file-read time are closer to the generation cursor than startup rules, but ways inject at the **tool-call boundary** — the closest possible point to where the model is actively generating. The [context decay model](docs/hooks-and-ways/context-decay.md) formalizes why this temporal coupling outperforms spatial coupling for maintaining adherence over long sessions.

### Three features, three jobs

| | **Rules** | **Skills** | **Ways** |
|--|-----------|------------|----------|
| **What** | Static instructions | Action templates | Event-driven guidance |
| **Job** | "Always do X" | "Here's how to do Y" | "Right now, remember Z" |
| **Trigger** | File access or startup | User intent (Claude decides) | Tool use, keywords, state conditions |
| **Conditional on** | File paths (directory tree) | Semantic similarity | Multi-channel: regex, embeddings, commands, files, state |
| **Cross-cutting concerns** | Needs duplicate `paths:` entries | N/A (intent-based) | Single way fires regardless of file location |
| **Dynamic content** | No | No | Yes (shell macros) |
| **Survives refactoring** | No (`src/` → `lib/` breaks paths) | Yes | Yes |
| **Non-file triggers** | No | No | Yes (`git commit`, context threshold, subagent spawn) |
| **Compliance claims** | No | No | Yes (design claims → NIST, OWASP, ISO, SOC 2) |
| **Org-level scope** | Yes (`/etc/claude-code/`) | No | No |
| **Zero-config simplicity** | Yes (drop a `.md` file) | Yes | No (requires hook infrastructure) |

**Rules** are best for static, always-on preferences ("use TypeScript strict mode", "tabs not spaces"). **Skills** are best for specific capabilities invoked by intent ("ship this PR", "rotate AWS keys"). **Ways** are best for context-sensitive guidance that fires on events, cuts across the file tree, and needs to stay fresh in long sessions.

They compose well: rules set baseline preferences, ways inject guidance at tool boundaries, skills provide specific workflows. The [full comparison](docs/hooks-and-ways/README.md#ways-rules-and-skills) covers the architectural details.

> **Is this just RAG?** Ways and RAG solve the same fundamental problem — getting the right context into the window at the right time — but through different architectures. RAG retrieves by semantic similarity; Ways retrieve by event. RAG is stateless; Ways track session state. The [full comparison](docs/hooks-and-ways/ways-vs-rag.md) explores what's shared, what's different, and when each approach wins.

## Governance

A way can carry a compliance **claim**: a `provenance.yaml` sidecar linking it to policy documents and the regulatory controls its guidance is *designed* to address. The runtime never reads it (zero tokens), but the [governance operator](governance/README.md) walks the chain:

```
Control Framework → Policy Document → Way + claim → Agent Context
```

The [`governance/`](governance/) directory contains reporting tools and [policy source documents](governance/policies/) — claim-coverage queries, control traces, matrices. Designed to be separable. The built-in ways carry justification *claims* across controls from NIST, OWASP, ISO, SOC 2, CIS, and IEEE — assertions about how the guidance is *designed*, not evidence that any control operates.

Most users don't need it. It's an additive layer that helps work take a control-aligned shape at the point of work: a first-line aid, not an assessment or attestation. Read any coverage number as *claims made*, not *conformance achieved*. See [docs/governance.md](docs/governance.md) for the full reference.

For adding a claim: [provenance.md](docs/hooks-and-ways/provenance.md) | Design rationale: [ADR-200](docs/architecture/governance/ADR-200-compliance-claims-and-session-derived-findings.md)

## Philosophy

Policy-as-code for AI agents: plain files, local matching, one optional network service.

| Feature | Why It Matters |
|---------|----------------|
| **Local matching** | Regex and embedding matching run on your machine with a local model |
| **Optional relevance judge** | With a provider key, `ways-agent` asks a hosted model (Anthropic or OpenRouter) which matched ways fit the prompt. With no key the gate is off and every matched way is injected |
| **Shell macros** | Dynamic context from any source (APIs, files, system state) |
| **Small runtime** | The `ways` binary, bash and jq in the hooks; the hook starts `ways-agent` only when the judge has a key |
| **Domain-agnostic** | Swap software dev ways for finance, ops, research, anything |
| **Fully hackable** | Plain text files; add your own ways without forking |

For the attention mechanics: [context-decay.md](docs/hooks-and-ways/context-decay.md) | For the cognitive science rationale: [rationale.md](docs/hooks-and-ways/rationale.md)

## Updating

**Coming from Ways 1.x?** Use the [standalone 1.x to 2.x upgrader](docs/install-guide.md#scenario-a-previous-agent-ways-install) before running a normal update. The old updater can leave a mix of old and new components if a download fails. Project guidance, settings and sensors need a separate move from `.claude/` to `.agents/`.

Once on 2.x, update the app at `$XDG_DATA_HOME/agent-ways` with

```bash
ways manage update                       # what would change; nothing is changed
ways manage update --commit              # pull, refresh binaries, regenerate the corpus, repair enabled homes
ways manage update --ref REF --commit    # pin to a branch, tag or commit and build from source
ways manage update --ref main --commit   # return to the release channel
```

Without `--commit`, `ways manage update` fetches and reports the proposed changes. The preview lists each component's version, the release notes in between, the commits grouped by area, local changes in the app dir, the actions it would take, and any binary links a `make dev-install` left. With `--commit` it pulls the app source, prefers prebuilt binaries over a source build, regenerates the corpus, relinks, repairs enabled homes, and ends with the judge key check. `ways settings set install.manage_mode commit` makes it apply without the flag. Re-running the installer one-liner also updates and is idempotent. The [install guide](docs/install-guide.md#scenario-a-previous-agent-ways-install) covers the flags and older installs.

A fork fetches and merges upstream in the app dir (`git fetch upstream && git merge upstream/main`), then runs `make update-binaries && ways manage repair --commit`. The corpus rebuilds itself at the next session start.

At session start, `check-config-updates.sh` flags when the app source is behind upstream (`aaronsb/agent-ways`), fetching at most once per hour. A fork or a non-GitHub origin gets no nudge. There is no off switch yet that survives the next `ways manage repair`: deleting the script or its `settings.json` entry is undone by reconcile ([#816](https://github.com/aaronsb/agent-ways/issues/816)).

## Documentation

The **[agent-ways manual](https://aaronsb.github.io/agent-ways/)** publishes these docs as a site, organized by system: Ways, Attend, the corpus, and the project. The paths below are their sources in the repository.

| Path | What's there |
|------|-------------|
| [docs/vocabulary.md](docs/vocabulary.md) | **The framing** — terminology anchors, why "ways", the canonical description |
| [docs/cognitive-loop.md](docs/cognitive-loop.md) | **Start here for the whole system** — ways, attend and the loop between them |
| [docs/hooks-and-ways/README.md](docs/hooks-and-ways/README.md) | **Start here for ways** — the pipeline, creating ways, reading order |
| [docs/hooks-and-ways/](docs/hooks-and-ways/) | Matching, macros, provenance, teams, stats |
| [docs/hooks-and-ways.md](docs/hooks-and-ways.md) | Reference: hook lifecycle, state management, data flow |
| [docs/attend-and-monitor/](docs/attend-and-monitor/README.md) | The awareness layer: sensors, delivery, keepwarm, `attend chat` |
| [docs/reference/ways-cli.md](docs/reference/ways-cli.md) | The `ways` command, its subcommands and screens |
| [docs/explanation/relevance-judge/](docs/explanation/relevance-judge/relevance-judge-the-model.md) | The relevance judge: what it sees, its modes, what it sends and costs |
| [docs/reference/events.md](docs/reference/events.md) | Every event in `events.jsonl` and its fields |
| [docs/install-guide.md](docs/install-guide.md) | Installing over an existing `~/.claude`, forks, previous installs, the relevance judge |
| [docs/governance.md](docs/governance.md) | Reference: compilation chain, provenance mechanics |
| [docs/architecture.md](docs/architecture.md) | Architecture diagrams: runtime roots, hook flow, disclosure cadence, matching |
| [docs/architecture/](docs/architecture/) | Agent Decision Records |
| [governance/](governance/) | Governance traceability and reporting |
| [docs/README.md](docs/README.md) | Full documentation map |

## License

Copyright (C) 2025-2026 Aaron Bockelie and the agent-ways contributors.

agent-ways is free software: you can redistribute it and/or modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. See [LICENSE](LICENSE). Offering a modified agent-ways to others over a network obliges you to offer them its source. Everything released before 2026-10-01 was published under the MIT License and remains available under it. The ADR and doc tooling that other repositories copy in (`adr-tool`, `doc-tool` and `doclint.py`, with the ADR template) is licensed under the MIT License, so a project of any license, commercial ones included, can use it as long as each copy keeps its header. Third-party components keep their own licenses. These are MIT: the fonts in `tools/agent-fmt/fonts/` and `docs/assets/fonts/`, the `llama.cpp` submodule, the Cypress bound-hook that `hooks/ways/check-bash-bound.py` adapts, the skins renderer ported from [claude-skins](https://github.com/hellosverre/claude-skins), and the bundled beautiful-mermaid. The extract of [tldr-pages](https://github.com/tldr-pages/tldr) in `catalog/commands/tldr/` is licensed under CC BY 4.0, with the attribution in its `NOTICE`. Two charts in `docs/reference/model-context-decay/` are quoted with attribution from Anthropic's Claude 4.6 model card. Each file's license is stated in its SPDX header or in [`REUSE.toml`](REUSE.toml), and [`LICENSES/`](LICENSES) holds the texts.
