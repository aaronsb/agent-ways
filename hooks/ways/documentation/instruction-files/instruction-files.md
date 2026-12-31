---
description: Writing, trimming or refreshing AGENTS.md or CLAUDE.md, deciding what agents need when working in a directory and what guidance to surface during a particular task, and keeping session history out of the file
vocabulary: claude.md agents.md directory guidance project instructions file nested scope root of the repo what belongs too long bloated trim prune stale agents ignore it forget how to run tests conventions commands gotchas
pattern: \b(claude|agents)\.md\b
refire: 0.15
scope: agent, subagent
---
<!-- epistemic: convention -->
# Instruction Files

An agent reads the applicable `AGENTS.md` or `CLAUDE.md` when it starts work in a directory. A repository can have several, each covering a different part of the tree. For example, `web/AGENTS.md` can give the test command for the web client.

Ways surface guidance during the conversation. A question about releasing the client, a build command or an edit to a package manifest can each trigger a way. Each agent is shown it once, when the work first comes up.

Keep existing instruction files in place without asking about migration. If the user asks to move a rule into a way, preserve its directory scope and check what will trigger it.

## What goes where

| Content | Home |
|---|---|
| How to build, test and run the project, and where outputs land | The instruction file |
| Facts that took research to find: ignored directories, IDs, external locations | The instruction file |
| A reminder tied to a particular question, command or edit | A way with a matching trigger |
| A procedure run on request | A skill |
| Open work, session state, recaps | Tasks and issues, and the wrap skill at handoff |
| History and status narrative | Version control and the issue tracker |

## Check before writing

Run each command an instruction describes and confirm it works today (delivery/groundwork). Where fixing the step is smaller than documenting a workaround, fix the step. When observed behaviour contradicts the file, say so in one line and offer to fix the file or the script.

## Keep it lean

| Do | Don't |
|----|-------|
| Keep only what an agent cannot infer from the repository | Append status, dated update logs or file counts |
| Remove narrative when trimming | Drop existing rules when trimming |
| Keep personal names and credentials out of shared files | Copy a repository fact into cross-project memory |

## Common Rationalizations

| Rationalization | Counter |
|---|---|
| "A changelog section helps the next agent" | It grows every session and goes stale. Git and the tracker hold history. |
| "I'll document the step now and test it later" | An untested step reads as fact. Test it first. |
| "More context is safer" | Every line costs context in every session. Keep only what the agent cannot infer. |
| "I'll trim the old rules while I'm here" | Trimming removes narrative. Keep the rules. |

## See Also

- delivery/groundwork(softwaredev) — instructions describe only processes that run today
- knowledge/authoring(meta) — writing a project way for a convention
- skills(meta) — choosing between a skill and a way
- readme(documentation) — the human front door, distinct from agent instructions
- writing/register(writing) — keeping a writing style across sessions
