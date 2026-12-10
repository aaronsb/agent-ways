# fleet: reference copies of a working multi-session fleet

This directory holds scrubbed copies of the scripts, instruction files, skills, agent definitions, monitors and ways of a working fleet: a set of long-running Claude Code sessions, one per role, each in its own directory and tmux window, coordinated over attend. The request for comments listed under References explains the model, and these files show what the model looks like in practice.

These are reference copies, not something to install. They were taken from the fleet's private repository on 2026-12-07. Names, organizations, project keys, addresses and paths are replaced with placeholders, and several files are renamed so that they stay inert inside this repository. Nothing here is wired into agent-ways, and nothing here runs on its own.

## Layout

The tree mirrors the fleet repository: a shared instruction file and `bin/` at the top, and one directory per role.

| Path | What it is |
|---|---|
| `CLAUDE.reference.md` | The shared instructions every role loads: roles, triage, channels, outward actions, ways over memory, office hours, coming and going. |
| `grants.md` | The standing-grants file, as a template. It grants nothing. |
| `bin/fleet` | Starts, adds, lists, attaches to and stops the roles, one tmux window each. |
| `bin/fleet-check` | Prints the facts the consistency check compares with the instructions. Read only. |
| `conductor/CLAUDE.reference.md` | The conductor's job: standing jobs, work agents, triage, cadences, the board. |
| `conductor/skills/fleet-command/SKILL.md` | How the conductor keeps the board: data model, writes, sign-off, the board check, rebuilding the page. |
| `conductor/fleet-command/` | The board page's source (`index.html`) and its data model (`README.md`). |
| `conductor/skills/end-of-week/SKILL.md` | The weekly review: parallel scouts, synthesis, tracker reconciliation, surprises, time logging on approval. The rubric sections are placeholders. |
| `conductor/agents/fleet-consistency.md` | The read-only checker the conductor runs on a schedule. |
| `conductor/agents/eow-*.md` | The five scouts the weekly review spawns, one per source. |
| `conductor/ways/` | The conductor's ways: the weekly review's source map, surprise capture, one topic per chat post, and a placeholder time rubric. |
| `engineering/` | The code-hosting role: its instructions, `fence.conf` with placeholder orgs, the GitHub notification monitor, and the fence way. |
| `comms/` | The chat role: its instructions, the script that filters chat message handles against a seen-list, and the sweep cadence way. |
| `events/` | The email and calendar role: its instructions and the calendar-limits way. |
| `groupware/` | The tracker, wiki and documents role: its instructions and the tracker-writes way. |
| `realtime/` | The planned live-call role, which is not built. |

## Renamed so they stay inert

Claude Code loads any `CLAUDE.md` it finds below the working directory, finds skills and agents under a nested `.claude/`, and agent-ways treats any `.claude/ways/` directory as a ways root. Copied under their real names, these files would steer sessions that work on agent-ways itself. So:

| In the fleet | Here |
|---|---|
| `CLAUDE.md` | `CLAUDE.reference.md` |
| `<role>/.claude/skills/` | `<role>/skills/` |
| `<role>/.claude/agents/` | `<role>/agents/` |
| `<role>/.claude/ways/` | `<role>/ways/` |

The ways corpus and the register check read only `hooks/ways` and the top-level `skills/`, so the copied ways and skills do not match prompts or fail those checks. Paths inside the files still name the fleet's real layout. Each role's ways directory in the fleet also holds the `_template.md` scaffold that `ways init` writes; it is not copied here, because `tools/ways-cli/src/cmd/init.rs` in this repository is its source.

## Placeholders

| Placeholder | Stands for |
|---|---|
| `$FLEET_ROOT` | The fleet repository's absolute path |
| `$WORKSPACE` | The directory that holds the fleet repository and the tools beside it |
| `<git-platform-tools>` | A repository of git-platform CLIs beside the fleet |
| `<board-url>`, `<board-slug>`, `<version>` | The board artifact's address, slug and published version |
| `<PROJ>`, `PROJ-123`, `proja`, `projb` | Jira project keys and an example issue key |
| `org-a`, `client-org-b`, `operator-personal`, `side-project-org`, `other-org-c` | GitHub organizations inside and outside the fence |
| `<operator's name>`, `<operator email>`, `<operator-login>`, `<operator handle>`, `<operator time zone>` | The operator's identity, wherever an instruction needs it |
| `agent/project-a` and similar | Work-agent session names on the board |
| `TZ` and `JIRA_BASE` in `index.html` | The board's time zone and Jira site, set near the top of the script |
| "Your rubric goes here" | An employer's time categories, accounts and billing rules, which are left out |

## Left out

- The fleet's handoffs, `.state/` directories, inboxes, reports and weekly-review records, which hold live work and other people's details.
- The candidate-screening skill and the hiring material behind it, which concern real people.
- The time-charting skill, which runs a separate tool and a personal configuration not included here.
- The ways for one employer's time systems and accounting rubric, and a ledger of that employer's API credentials and organizations. The placeholder `conductor/ways/time-categorization/` shows where a rubric goes.
- Every environment file and credential.

## References

- [ADR-420](../../docs/architecture/attend/ADR-420-a-fleet-of-long-running-claude-code-sessions-one-per-role-coordinated-over-attend-described-for-comment-before-its-packaging-is-chosen.md): the request for comments that describes the fleet these files come from, its rules, what worked and what was rough, and the packaging options under discussion.
