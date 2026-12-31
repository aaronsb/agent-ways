# Macros

Dynamic content generation for ways.

## What Macros Do

A way's static content (`{name}.md`) is the same every time it fires. Macros add dynamic content by running a shell script at trigger time. The script's stdout is combined with the static content based on the `macro:` frontmatter field.

```yaml
macro: prepend   # macro output appears before static content
macro: append    # macro output appears after static content
```

The macro script lives alongside the way file as `macro.sh` in the same directory.

## What a Macro Receives

A macro gets no stdin and no arguments. The `ways` binary runs it with bash and exports what it may need about the session:

| Variable | Value |
|----------|-------|
| `CLAUDE_SESSION_ID` | The session the way fires for, as its agent names it: the Codex thread id in Codex. Inside a subagent this is the parent's id, since subagent hooks report it |
| `CLAUDE_PROJECT_DIR` | The resolved project directory, never empty |
| `WAYS_SESSIONS_ROOT` | The per-user root of session state (`{root}/{session}/…`) |
| `WAYS_SESSION_DIR` | This session's runtime folder under `WAYS_SESSIONS_ROOT`, named by its member id: a Claude Code session's own id, and an id derived from the native id for another harness, such as Codex. `CLAUDE_SESSION_ID` stays the native id, so a script keeps session state in `${WAYS_SESSION_DIR:-$WAYS_SESSIONS_ROOT/$CLAUDE_SESSION_ID}` rather than joining the root and the native id. Unset when the run names no session |
| `WAYS_SCOPE` | `agent`, `teammate` or `subagent`: who the way is rendered for. `subagent` means injected at SubagentStart; a way a subagent's own tool hooks fire reads `agent`, with `CLAUDE_AGENT_ID` set to the subagent's id. A macro that consumes session state skips `subagent`, or it would take the parent's |
| `WAYS_HARNESS` | The agent the way is rendered for: `claude-code` or `codex`. Unset when `ways` does not know, as in a run from a person's own shell that names no session ([below](#text-for-each-agent)) |
| `WAYS_CONTEXT_USED`, `WAYS_CONTEXT_REMAINING`, `WAYS_CONTEXT_PCT_REMAINING` | The context budget, read from the session's transcript |
| `WAYS_ENABLED_PLUGINS` | Enabled plugin ids (`name@marketplace`), one per line, from the `enabledPlugins` maps in Claude Code's settings files |
| `WAYS_ADR_TOOL`, `WAYS_DOC_TOOL` | The project-relative path of the first executable `docs/scripts/`, `scripts/` or `tools/` `adr` (`doc`), when there is one |

The last three rows cost a transcript read, a settings read or a few stats, so the binary computes each only for a macro whose source names the variable. A value is set only when the macro's own source names it: every other name in those rows is removed from the macro's environment, so a value exported by the shell that ran the hook never leaks in. A named variable with no value is unset too. A `postcheck.sh` gets `CLAUDE_SESSION_ID`, `CLAUDE_PROJECT_DIR`, `WAYS_SESSIONS_ROOT` and `WAYS_SESSION_DIR`, with the hook payload on stdin. A project-local postcheck runs under the same trust rule as a project-local macro (below).

## Text for Each Agent

One corpus serves every agent, so a macro's text has to hold for the agent that reads it. Prefer wording that suits any agent. Branch on `WAYS_HARNESS` where the text names one agent's tools, settings, files or commands, and print nothing where a check does not apply to the agent.

`WAYS_HARNESS` is the harness of the hook that fired the way, or the client's when an agent reads a way over MCP. Else it is the one a hook recorded for the session. Else it is the one the environment shows: a `CODEX_THREAD_ID` that names the session gives `codex`, and `ways lookup` with no `--session` takes the agent whose shell runs it, the nearest one where one agent started the other. When none of these names one, the variable is removed from the macro's environment, so a macro never sees a value the calling shell exported. The engine takes a session it knows nothing about to be Claude Code's, and the shipped macros do the same:

```bash
if [[ "${WAYS_HARNESS:-claude-code}" == claude-code ]]; then
  echo 'Run each task in its own worktree with `Agent(isolation: "worktree")`.'
else
  echo 'Run each task in its own worktree with `git worktree add`.'
fi
```

Test for `claude-code` rather than for `codex`, so that an agent added later gets the wording that names no agent. `WAYS_CONTEXT_*` and `WAYS_ENABLED_PLUGINS` come from Claude Code's files and are unset for any other agent.

## Why Macros Exist

Some guidance depends on project state that can't be known at authoring time:

- Does this project use ADR tooling? (adr/macro.sh checks for `docs/scripts/adr`)
- Is this a solo project or a team project? (github/macro.sh checks contributor count)
- Which files in this project are too long? (quality/macro.sh scans the codebase)

Static way content handles the universal guidance ("here's how to write good commits"). Macros handle the situational guidance ("this project has 3 files over 800 lines - here they are").

## Size

A macro's output counts toward the size of its way, and the engine shows a way whole or not at all. agent-ways gives a hook output in Codex 7,500 bytes, and 9,500 at a session start, where the core posture takes most of them, so a way that prints more never reaches a Codex session. A macro whose result grows with the project prints a short part of it and names the command that prints the rest. The macro of `meta/knowledge/optimization` prints the twelve ways that need attention most and names `macro.sh --all` for the whole table. The Makefile macro does the same with a long list of targets. `tools/ways-cli/tests/way_sizes.rs` holds every shipped way under the limit, with what its macro prints on a large project. A new macro has to print something on that test's fixture project.

## Examples

### ADR Tooling Detection (documentation/adr)

Implements tri-state detection:

1. **Declined**: `.agents/no-adr-tooling` exists at the project root, the nearest directory holding `.agents/`, else the nearest git checkout. The macro outputs a one-liner noting the project opted out, then the v0 record format, and stops suggesting installation.
2. **Installed**: `docs/scripts/adr` exists. The macro reads the vendored tool's `TOOL_VERSION` and the `contract:` in `docs/architecture/adr.yaml`, and outputs the guidance for that combination: the v0 commands and record format, the same plus a note that adopting adr/v1 is a decision, the adr/v1 commands, or a warning that the tool cannot enforce the declared contract.
3. **Available**: Neither file exists. The macro suggests installing ADR tooling, with setup instructions, and outputs the v0 record format.

The way body stays contract-neutral; everything that depends on the contract comes from the macro. The adr/v1 record format is long, so it comes from the macro of a child way, `documentation/adr/record`, and the adr/v1 commands name that way. `tests/adr-macro-test.sh` covers each state.

### Team Detection (softwaredev/github)

Queries the GitHub API for contributor count:
- Solo/pair project (1-2 contributors): relaxes PR requirements
- Team project (3+ contributors): recommends PRs, shows potential reviewers

Adapts the formality of GitHub workflow guidance to the actual collaboration context.

### File Length Scanner (softwaredev/quality)

Scans `git ls-files` for files exceeding length thresholds:
- **Priority** (>800 lines): files that likely need decomposition
- **Review** (>500 lines): files worth monitoring

Uses the `scan_exclude:` frontmatter field to skip files that are legitimately long (lock files, generated code, markdown).

## The Core Macro

`macro.sh` at the ways root (`$XDG_DATA_HOME/agent-ways/hooks/ways/macro.sh`) generates the Available Ways list shown at session start: one line per domain, naming its top-level ways with the number of ways nested under each. A directory that holds ways but is not one names its children instead. The full list of way ids is the `meta/knowledge/catalog` way, which fires when someone asks what ways exist. Both macros take way ids from `way-ids.sh` at the ways root, which applies the engine's rule: a non-check `.md` file that opens with a frontmatter fence is a way, and its directory is its id.

The state lane runs it at SessionStart through `core.md`'s `macro: prepend`. The lane gives core and the state ways one 10,000-character budget, Claude Code's cap on a hook's `additionalContext`. Core goes first and whole. A state way that does not fit is withheld and shows on the next prompt. `tests/session-start-cap-test.sh` holds the SessionStart payload of the shipped corpus under the cap.

## Security Model

### Shipped and personal macros

Macros in the shipped ways (`$XDG_DATA_HOME/agent-ways/hooks/ways/`) and in your personal root (`$XDG_CONFIG_HOME/agent-ways/ways/`) always execute. You installed the one and wrote the other, so trust is implicit.

### Project-local macros

Macros in `$PROJECT/.agents/ways/` are potentially untrusted (a cloned repo could include malicious scripts). These only execute if the project path is explicitly listed in `~/.claude/trusted-project-macros`, one path per line.

A way's `requires:` field (ADR-116) is separate: it declares the tool permissions the way's macro needs, and `ways author permissions` compares those against the grants in `settings.json`. It does not make a project's macros trusted. `ways author permissions` reports `trusted-project-macros` as deprecated in favour of `requires:`, but the runtime still reads it, and it is the only switch that lets a project's macros run.

If a project-local macro exists but the project isn't trusted, the way outputs a note:
> **Note**: Project-local macro skipped (add /path/to/project to ~/.claude/trusted-project-macros to enable)

This prevents supply-chain attacks through project-local way macros while allowing teams that trust their repos to use the full feature.
