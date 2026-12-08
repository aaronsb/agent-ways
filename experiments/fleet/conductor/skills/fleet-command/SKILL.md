---
name: fleet-command
description: Keep the Fleet command board current. It is the operator's whiteboard of work in flight, one card per item, each with its own ledger. Use when adding, moving, resolving or archiving a card, answering the operator's guidance on a card, running the board check, or rebuilding the board from its template. Triggers on "fleet command", "the board", "add a card", "put it on the board", "board check". Not for the end-of-week time review (end-of-week) or for messaging roles (attend).
allowed-tools: mcp__claude-artifacts__db_get, mcp__claude-artifacts__db_query, mcp__claude-artifacts__db_list, mcp__claude-artifacts__db_write, mcp__claude-artifacts__get_artifact, mcp__claude-artifacts__read_artifact, mcp__claude-artifacts__publish_files, mcp__attend__attend_send, Read
---

# Fleet command

Fleet command is a private Claude artifact owned by the operator: <board-url>, slug `<board-slug>`. Each card is one piece of work in flight. Each card carries a ledger, the running record of guidance from the operator and responses from the fleet. The conductor keeps the board current through the artifact's database. The operator drags cards and writes guidance on the page.

The page's source is in `conductor/fleet-command/index.html`, and the data model is in `conductor/fleet-command/README.md`. Change the page by editing that file and republishing it (see "Rebuilding the board").

## The data

Three collections. The full field list is in `conductor/fleet-command/README.md`.

- `cards/<id>`: the facts of one piece of work. These are title, zone, owner, next (a one-line next action), link, jira (issue keys, comma-separated, or ""), notes (shown as "Details"), x and y (relative to the zone, or null), archived, updated_at (ISO UTC) and updated_by.
- `ledger/<id>`: one entry per message. The id is sortable, `YYYYMMDDTHHMMSSmmmZ-xxxx`. The fields are card_id, at, by, kind and text. kind is "guidance" from the operator, "response" from the fleet, or "status" for a fleet note on what changed. Entries are append-only by convention. The database rules can't enforce that, so never update or delete one.
- `meta/conductor`: `{last_checked}`, the newest ledger `at` the conductor has handled.

Zones, in order:
- waiting: Waiting on the operator
- human: Operator working
- working: Agent working
- watching: Watching
- agent_done: Agent done
- human_done: Operator done
- resolved: Resolved
- later: Later, for cards that can't be acted on yet. Optional `act_after` and `due` dates (YYYY-MM-DD) bound every card.

## Writing to the board

- **Read before every update.** `db_get` the document for its version, then `db_write` with `ifVersion`. A stale or missing version is refused and nothing is written. Read again and resend.
- **Bound every card in time.** A card that can't be acted on today goes to `later` with `act_after` set. A card with a deadline gets `due`. Waiting on the operator holds only what can be acted on today.
- **Add a card** with `op: "set"`, no ifVersion, a new id, and x and y set to null so the page places it. Give it a Jira key when one exists. The operator encourages it.
- **Move a card** by updating `zone`, with x and y set to null, plus updated_at and updated_by.
- **Append a ledger entry** with `op: "set"` at a new id, without ifVersion. A new id can never overwrite an entry.
- **Resolve a card** in one write with two ops: the card update (`zone: "resolved"`) and a ledger `status` entry with text "Resolved".
- **Archive** by updating `archived: true`. Nothing is ever deleted.
- **Timestamps:** use the real time, never a rounded or future one. Set `last_checked` to the newest `at` you handled, never to the clock time.

## Who signs off

The side that didn't do the work signs it off.
- **The fleet finishes something:** the card goes to `agent_done`. Only the operator moves it to Resolved. The fleet never resolves its own work.
- **The operator finishes something:** the card goes to `human_done`. The conductor sends it to the card's owner (a role or work agent) over attend, to check the result against its source. The owner's sign-off becomes a `status` entry, and the conductor resolves the card. A question becomes a `response` entry, and the card stays where it is. A card the conductor owns, the conductor checks itself.
- **Reopening:** either side can move a card from Agent done or Operator done back to a working zone when the check finds something missing. The fleet moves it to `waiting` (Waiting on the operator) when the operator owes something, or to `working` when an agent does. The operator moves it wherever they like. Every reopen gets a ledger entry saying what's missing: a `response` from the fleet, or the operator's guidance. A card the operator reopens counts as guidance to its owner.
- **Guidance on a card** is an operator instruction. Send it to the card's owner, and append a `response` saying who has it. When the owner reports back, append its words as an entry under the owner's name.
- **A card in `human`** is what the operator is considering now. Don't nudge. Gather its latest state, open questions and links into one `status` entry.

## The board check

The standing job in `conductor/CLAUDE.md` runs every 10 minutes, 08:00–18:00 on weekdays. Each run:
1. Reads `meta/conductor.last_checked`.
2. Queries `ledger` for kind `guidance` with `at` after it, ordered by `at`.
3. Queries `cards` for `updated_by == "operator"`, keeping those updated after it.
4. Acts on each change by the rules above.
5. Moves each card in `later` whose `act_after` is on or before today (in the board's time zone) to `waiting`, with x and y null, plus a ledger `status` entry "Moved out of Later: act_after <date> has arrived." Both go in one write, and `act_after` stays on the card.
6. Writes `last_checked`.
It says nothing to the operator when nothing is new.

## Keeping it current through the day

- When a role, a work agent or the operator raises new work, add a card for it. When work finishes or changes hands, move its card. The board stands in for most of the prose digest.
- At the 17:00 closing digest, list the cards in Waiting on the operator and Agent done, which are the ones that need the operator, and archive Resolved cards older than a day.

## Rebuilding the board

If the artifact is lost, or the page needs changing:
1. Read the guide's "pages" topic and `describe_capabilities`.
2. Edit `conductor/fleet-command/index.html`.
3. Publish it with `publish_files`. To change the existing page, pass the existing slug and base_version from `get_artifact`. To start over, create a new artifact.
4. Check the database rules: `{"db":{"rules":[{"path":"","read":"view","write":"admin"}]}}`.
5. A new artifact starts with an empty database. Seed it from the cards in flight, then update the slug in this skill and in `conductor/CLAUDE.md`.
6. Commit both files.
