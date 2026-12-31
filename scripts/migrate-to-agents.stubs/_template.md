---
# Template placeholder — this file's frontmatter is intentionally empty so it
# never matches at runtime. Copy this file to your new way's location and
# replace the frontmatter with the fields shown in "Canonical Frontmatter"
# below.
---
# Way Template

Starting point for authoring a new way. When the scaffolder
(`ways author template <path> --description "..." --vocabulary "..."`) doesn't fit,
copy this file to `.agents/ways/{domain}/{wayname}/{wayname}.md` and edit.

## Canonical Frontmatter

```yaml
---
description: what this way covers, in natural language users would say
vocabulary: space-separated keywords users would say when this matters
refire: 0.15
scope: agent
---
```

**Required for fire-bearing ways:** `description`, `vocabulary`, `refire`.
**Common:** `scope: agent` (default); `subagent` or `teammate` for scoped ways.

## Other Trigger Types

| Field | Matches against |
|---|---|
| `pattern:` | User prompts (regex) |
| `files:` | File paths — Edit/Write hooks (regex) |
| `commands:` | Bash commands (regex) |
| `tool_name:` | Tool names on the tools the hooks wire (regex), with `tool_event:` the hook events it fires on (default `[PreToolUse]`) |
| `trigger:` | State conditions: `session-start`, `context-threshold`, `file-exists` |

Semantic matching (`description` + `vocabulary`) is additive with regex triggers — either channel can fire the way.

## Shown Once

A way is shown once to each agent: main and every subagent apart, across compactions and resumes. It comes back only after the agent reads it again with `ways_read` in a later context window, and then waits 2 compactions, then 4, then 8 (`matching.refire_backoff`).

Every way that fires must still declare `refire:`, as a fraction of the context window (`0.15`) or a preset name (`once`, `rare`, `normal`, `frequent`). The value no longer decides when the way returns.

Write the body so that one reading is enough.

## Writing the Body

- Be directive: "Use conventional commits" not "It is recommended to use..."
- Include the *why* — an agent that understands the reason applies better judgment at the edges.
- Aim for ~40 lines; decompose into a progressive-disclosure tree if >80 lines or >2 sub-topics.
- Use tables for dense, scannable signal. Skip preambles.

## Testing

- `ways author lint <way>` — validate frontmatter against the schema
- `ways author suggest <way>` — find vocabulary gaps
