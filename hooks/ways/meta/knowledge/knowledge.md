---
description: Overview of the ways system — how ways, skills, and hooks relate, domain organization, matching modes
vocabulary: ways way knowledge guidance context inject hook trigger matching semantic vocabulary domain userpromptsubmit pretooluse re-injection project-local epoch
pattern: \bways\ (manage|author|tune|introspect)\b|context.?inject
scope: agent, subagent
refire: 0.15
---
<!-- epistemic: convention -->
# Knowledge Way

## Directory instructions and Ways

An agent gets the instructions for its working directory from files such as `AGENTS.md`. Ways add guidance when the conversation or an action calls for it. A directory can tell you how to run its tests, and a way can remind you to run them when you edit a particular file. See instruction-files(documentation).

## Ways vs Skills

**Skills** = semantically-discovered (Claude decides based on intent)
**Ways** = triggered (patterns, commands, file edits, or state conditions)

| Use Skills for | Use Ways for |
|---------------|--------------|
| Semantic discovery ("explain code") | Tool-triggered (`git commit` → format reminder) |
| Tool restrictions (`allowed-tools`) | File-triggered (edit `.env` → config guidance) |
| Multi-file reference docs | Shown once to each agent |
| | Dynamic context (macro queries API) |

The two complement each other: a skill cannot detect that a tool ran, and a way can. Ways match by regex and by meaning.

## How Ways Work

Ways are contextual guidance that discloses when triggered by:
- **Keywords** in user prompts (UserPromptSubmit)
- **Tool use** - commands, file paths (PreToolUse)
- **State conditions** - context threshold, file existence (UserPromptSubmit)

## State Machine

```
(not_shown)-[:TRIGGER {keyword|command|file|state|embed}]->(shown)  // output + stamp epoch
(shown)-[:TRIGGER, suppressed]->(shown)                             // hold — in this context window and later ones
(shown)-[:READ, in a later window]->(waiting)                       // the agent lost the text and needs it
(waiting)-[:TRIGGER, compactions passed]->(shown)                   // show it again
```

A way is shown once to each agent. Main and each subagent keep separate records, which a compaction and a resume leave in place. After a compaction, read a way you still need and no longer see with `ways_read`. That read also lets the way return on a match, 2 compactions later, then 4, then 8. Several ways can fire on one prompt. A project way overrides a global way with the same name.

## Locations

Ways live in three roots (ADR-143). You can read ways in all three, and you write durable ways only in the last two:

- **Framework ways (read-only):** `$XDG_DATA_HOME/agent-ways/hooks/ways/{domain}/{wayname}/{wayname}.md`, in the app source. Readable here, but **don't author durably in it**: `ways manage update --commit` pulls the app dir with an autostash, so edits there conflict with upstream. Change these in a dev checkout (see `docs/development.md`).
- **Your own ways (user scope, survives updates):** `$XDG_CONFIG_HOME/agent-ways/ways/{domain}/{wayname}/{wayname}.md`
- **Project ways:** `$PROJECT/.agents/ways/{domain}/{wayname}/{wayname}.md` — override global ways at the same path
- Disable domains: `$XDG_CONFIG_HOME/agent-ways/config.yaml` → `disabled_domains: [domain]`
- Ways can nest: `{domain}/{parent}/{child}/{child}.md` for progressive disclosure
- When a parent way fires, its in-domain children become eligible on weaker signal: the child's semantic bar drops from `τ_s` to `(τ_s × parent_threshold_multiplier).max(parent_boost_floor)` = `max(0.5×0.8, 0.30) = 0.40` by default. The multiplier lowers the bar, and the floor stops it from dropping below 0.30.
- Tree disclosure metrics are tracked per agent (parent, depth, epoch distance, sibling coverage)
- Think strategies are ways that guide reasoning over several turns. The matcher detects them on its own, and the user can opt out.

## See Also

- knowledge/authoring(meta) — how to write and tune ways
- knowledge/optimization(meta) — vocabulary health and scoring calibration
- skills(meta) — skills complement ways with tool-specific bindings
