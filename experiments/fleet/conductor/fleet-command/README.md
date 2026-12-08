# Fleet command template

`index.html` is the page source of Fleet command, the operator's board of work in flight. It matches the published artifact <board-url> (slug `<board-slug>`) at version `<version>`. The `fleet-command` skill in `conductor/.claude/skills/` says how the conductor keeps the board current and how to republish this file.

The page keeps its data in the artifact's own database. The data lives there, so republishing the page leaves the cards and the ledger in place. A new artifact starts with an empty database.

## Database rules

```json
{"db":{"rules":[{"path":"","read":"view","write":"admin"}]}}
```

Only the owner, or editors the owner adds, can write. Agents writing through the artifacts tools write as the owner. The rules can't separate create from update or delete, so the ledger is append-only by convention. The page only ever creates entries, under new ids. Any write to an existing document needs `ifVersion`, so appending with `op: "set"` at a new id can't overwrite an entry.

## cards/&lt;id&gt;

The facts of one piece of work.

| Field | Type | Notes |
|---|---|---|
| id | string | Same as the document id. Seeded cards are `c01`, `c02` and so on. Cards made on the page get `c` plus a base-36 time plus three random characters. |
| title | string | |
| zone | string | `waiting` (Waiting on the operator), `human` (Operator working), `working` (Agent working), `watching` (Watching), `agent_done` (Agent done), `human_done` (Operator done), `resolved` (Resolved) or `later` (Later). The page shows a leftover `done` as `agent_done`. |
| owner | string | `Operator`, a fleet role (`comms`, `events`, `engineering`, `groupware`, `conductor`) or a work agent such as `agent/project-a`. The colour follows: the operator, fleet role, anything else. |
| next | string | The next action, kept to a sentence. The closed card shows it in full as its main text. |
| link | string | `""` or a URL. It shows as a link only if it starts with `https://`. |
| act_after | string | `""` or a date, `YYYY-MM-DD`. The card isn't actionable before this date. The face shows it as "from Dec 21" only while the card is in Later. A missing field means none. |
| due | string | `""` or a date, `YYYY-MM-DD`: the deadline. The face shows "due Jan 3", amber within 3 days and red once it has passed, compared with today's date in `TZ`, a constant near the top of the script. In Resolved the chip stays neutral. A missing field means none. |
| jira | string | `""`, or one or more issue keys joined with ", ". Each key must match `^[A-Z][A-Z0-9]+-\d+$`. Keys link to `JIRA_BASE`, a constant near the top of the script. |
| notes | string | Labelled "Details" on the page. Background facts. |
| x, y | number or null | The card's top-left position, relative to its zone. Null means the page places it in the zone's next free slot. Set both to null when moving a card. |
| archived | boolean | Archived cards are hidden, never deleted. |
| updated_at | string | ISO 8601 UTC. The page shows times in `TZ`. |
| updated_by | string | `operator`, or the agent's name. |

## Later

A card that can't be acted on yet goes in Later, with `act_after` set. The page sorts Later by `act_after` and ignores stored x, y there. In the edit panel, setting `act_after` to a future date offers "Move to Later".

The page never moves a card out of Later by itself. The conductor's board check does it: for each card with `zone: "later"` and `act_after` on or before today's date in `TZ`, write one `db_write` with two ops:

1. `update` on `cards/<id>` with `ifVersion`: `{zone: "waiting", x: null, y: null, updated_at, updated_by}`.
2. `set` on a new `ledger/<id>`: `{card_id, at, by, kind: "status", text: "Moved out of Later: act_after <date> has arrived."}`.

Leave `act_after` in place as the record. While a card sits in Later after its date has arrived, its "from" chip turns amber.

## ledger/&lt;id&gt;

One entry per message on a card. The page loads the newest 1,000 entries.

| Field | Type | Notes |
|---|---|---|
| id | string | Sortable: `YYYYMMDDTHHMMSSmmmZ-xxxx`. |
| card_id | string | |
| at | string | ISO 8601 UTC. |
| by | string | `operator`, or the agent's name. |
| kind | string | `guidance` from the operator, `response` from the fleet, or `status` for a fleet note on what changed. |
| text | string | |

A card shows "waiting for fleet" when its newest guidance entry has no response entry after it. A status entry doesn't clear it. Moving a card into Resolved writes a `status` entry with the text "Resolved".

## meta/conductor

`{last_checked}`: the newest ledger `at` the conductor has handled. The page never reads it.

## Layout

The page has eight zones. Waiting on the operator sits on the left, with Watching below it. On the right, Operator working and Agent working sit side by side, with Agent done, Operator done and Resolved stacked below. Each of these grows with its cards and keeps one empty row free. Later goes last, under whichever column is shorter, three cards wide on the left or two on the right. It is kept compact: only as many rows as its cards need, and at least one.

Cards work like window shades. A closed card, the default, shows its title, then the next action in full as its main text, then a small strip: owner, Jira chips, the due chip (and "from" in Later), a "waiting for fleet" marker when one applies, and the time. Clicking the card body, the handle at its bottom edge, or pressing Enter on a focused card rolls it open downward in under 200 ms. The open card shows the newest ledger entry, the "Add guidance…" box, the link, an Edit button, the "Ledger (n)" toggle that opens the full history on the card, and a three-line Details excerpt. Clicking again, or Esc, rolls it up. Double-clicking a card, or its Edit button, opens the edit panel. Ending a drag never opens the shade.

An open card overlays its neighbours; it does not reflow the zone. A closed card taller than a slot pushes the cards beneath it down for display only; nothing is written. Which cards are open is kept in this browser's local storage (`fc-shade`), beside the board view (`fc-view`).
