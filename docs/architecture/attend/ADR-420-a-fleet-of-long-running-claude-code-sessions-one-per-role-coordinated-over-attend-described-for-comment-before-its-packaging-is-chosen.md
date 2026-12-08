---
contract: adr/v1
kind: evidence
capability: attend
considered:
  - operator: aaronsb
    said: "Was I less worn out using this fleet model? I'd say yes. The cognitive switching was far less draining. Using the artifact 'fleet board' was really useful too."
    via: the agent-ways session, 2026-12-07, after a day running the fleet; lightly edited for readability at the operator's request
  - operator: aaronsb
    said: "Did I complete more work than if I didn't use the fleet? Debatable. I probably would have had to maintain significantly higher focus, though, which carries a cognitive burden and, again, feels like a drain. I feel the work completed was more coherent overall, because a number of agents were reacting to the day and routing and prioritizing for me."
    via: the agent-ways session, 2026-12-07, after a day running the fleet; lightly edited for readability at the operator's request
  - operator: aaronsb
    said: "Remember these agents did real work too, like, a lot of work. [On the cost reading.] I've been at work since about 9 am [and] finished about 6 pm."
    via: the agent-ways session, 2026-12-07, after a day running the fleet; lightly edited for readability at the operator's request
status: proposed
date: 2026-12-07
deciders:
  - aaronsb
related:
  - ADR-128
  - ADR-129
  - ADR-171
  - ADR-404
  - ADR-406
  - ADR-414
  - ADR-417
  - ADR-418
  - ADR-419
  - ADR-609
  - ADR-610
  - ADR-611
  - ADR-704
---

# ADR-420: A fleet of long-running Claude Code sessions, one per role, coordinated over attend, described for comment before its packaging is chosen

## What this record is

This record is a request for comments. It describes a working setup in which one operator runs several long-lived Claude Code sessions side by side, each watching one of the operator's work surfaces, and it asks how agent-ways should ship that setup. The setup is called the fleet in what follows. It decides nothing. The operator has not chosen how the fleet would ship: as an agent-ways module, as skills, as a Claude Code plugin, as a template repository, or as some mix of these. The operator expects the packaged form to look much like what this record describes, so comments on the model itself are as welcome as comments on the packaging.

The fleet lives in a private repository the operator keeps. This record describes its files and their behaviour, and its few excerpts replace every name, organization, address and identifier with a placeholder such as `org-a` or "a client". Scrubbed reference copies of the fleet's scripts, instruction files, skills, agents, monitors and ways sit in [`experiments/fleet/`](../../../experiments/fleet/README.md), whose README says what each part is and what was left out.

The sources are the fleet repository's instruction files, its two scripts, its skills, its agent definitions, its ways, its monitor scripts and its commit history of 75 commits, plus the structure of the handoffs its sessions wrote. Everything below is the fleet as it ran on the record's date.

## Terms

| Term | Meaning here |
|---|---|
| Operator | The one person the fleet works for. Every account the fleet uses is the operator's. |
| Surface | A place where work reaches the operator: code hosting, team chat, email and calendar, an issue tracker with a wiki and shared documents. |
| Role | One long-running Claude Code session with one job, started in its own directory. The directory's name is the role's name, such as `engineering` or `comms`. |
| Conductor | The role that runs the fleet and is the operator's single point of contact with it. |
| Advisor | A role that owns one surface: it alone watches that surface and sorts what arrives there. |
| Work agent | A Claude Code session the operator runs in another project to do project work. It is outside the fleet. |
| attend | The agent-ways module that lets sessions and people message each other, and that decides when an idle session stops, compacts or continues. |
| Monitor | A script that watches a surface and prints a line only when something new needs a look. |
| Sweep | A scheduled check of a surface that a script cannot reach, run by a subagent. |
| Handoff | The file a session writes when it wraps, so that the next session can start from it cold. |
| Way | A piece of agent-ways guidance that is shown to a session only when its kind of work comes up. |
| Standing grant | A class of outward action the operator has approved in advance, written in a grants file. |
| The board | A web page of cards that shows the operator the work in flight. |

## The problem

One operator has many surfaces, and something worth acting on can arrive on any of them at any hour: a review request, a direct message in chat, an invite, a ticket that changed under the operator's name. The operator also runs work agents in other projects, and each of those may be waiting on the operator for a decision.

A single long Claude Code session cannot watch all of this. Its context fills with the raw material of every surface, so it compacts often and loses detail each time. Its scheduled jobs exist only while that session runs. Auto-memory does not carry open work across sessions, and a fact saved there loads into every later session whether it still holds or not. A single session also mixes concerns: when one session both triages chat and reviews code, neither job keeps its own continuity.

The fleet splits the work by surface, gives each piece its own session and its own continuity, and puts one session in charge of what reaches the operator.

## The model

### Three tiers

The fleet has three tiers.

- **The conductor** runs the fleet. It starts and stops the other roles, opens topic channels, batches what the roles send into digests for the operator, keeps the board, and launches work agents when the operator asks for one. Only the conductor interrupts the operator.
- **Advisors** each own one surface. The fleet described here has four: `engineering` for code hosting, `comms` for team chat, `events` for email and calendar, and `groupware` for the issue tracker, the wiki and shared documents. A fifth, `realtime`, is planned to listen to a live call when the operator asks and to advise during it; it is not built. Each advisor is the only session that monitors and triages its surface.
- **Work agents** do project work, one per project, each in its own project directory and terminal window. The conductor launches one when the operator asks: it creates the project directory if it is new, writes a short instruction file with the agent's scope and rules, opens a window there and starts the session with a brief. From then on the operator directs the work agent in its own window.

The conductor treats every Claude Code session outside the fleet, work agents included, as an outside agent. It may read an outside agent's status and put it in a digest, ask it one neutral question about where its work stands, pass it an item that belongs to its project, and add it to a topic channel when work crosses between it and a role. It does not start, stop, wrap or redirect an outside agent, and it does not answer a decision the agent holds for the operator. When an outside agent's work conflicts with a role's, the conductor brings the conflict to the operator.

```mermaid
flowchart LR
  subgraph SURF["Surfaces"]
    S1[/"code host"/]
    S2[/"team chat"/]
    S3[/"mail and calendar"/]
    S4[/"tracker, wiki, documents"/]
  end
  subgraph FLEET["The fleet: one repository, one tmux session"]
    subgraph ADV["Advisors, one per surface"]
      E["engineering"]
      M["comms"]
      V["events"]
      G["groupware"]
    end
    C["conductor<br>runs the fleet"]
  end
  OP(["Operator"])
  B[("The board<br>cards, each with a ledger")]
  subgraph OUT["Outside the fleet: work agents, one per project"]
    W1["work agent<br>project A"]
    W2["work agent<br>project B"]
  end
  S1 -->|"monitor"| E
  S2 -->|"sweep"| M
  S3 -->|"sweep"| V
  S4 -->|"sweep"| G
  ADV <-->|"direct messages,<br>topic channels, urgent:"| C
  C <-->|"digests, drafts,<br>questions"| OP
  C -->|"cards and<br>ledger entries"| B
  OP -->|"guidance and<br>card moves"| B
  OP -->|"directs in<br>its own window"| OUT
  C -.->|"launches on the operator's ask,<br>reads status, asks one neutral question"| OUT

  classDef op fill:#475569,stroke:#94a3b8,color:#ffffff
  classDef cond fill:#7c3aed,stroke:#4a5568,color:#ffffff
  classDef role fill:#2d7d9a,stroke:#4a5568,color:#ffffff
  classDef store fill:#2d8e5e,stroke:#4a5568,color:#ffffff
  classDef ext fill:#f6821f,stroke:#4a5568,color:#1a1a1a
  classDef surf fill:#fbbf24,stroke:#4a5568,color:#1a1a1a
  class OP op
  class C cond
  class E,M,V,G role
  class B store
  class W1,W2 ext
  class S1,S2,S3,S4 surf
  style FLEET fill:#7c3aed1a,stroke:#8b5cf6
  style ADV fill:#2d7d9a1a,stroke:#94a3b8
  style SURF fill:#fbbf241a,stroke:#d97706
  style OUT fill:#f6821f1a,stroke:#d97706
```

### One role per directory

The fleet is one git repository. Each role is a directory in it holding that role's instruction file, its ways, its monitor scripts and its state. Claude Code loads instruction files from the working directory upward, so a session started in `engineering/` reads the shared instruction file at the repository root and then its own. The shared file holds what every role follows: the roles table, triage, channels, outward actions, ways over memory, office hours, and coming and going. Each role's file holds its surface, its monitor and its working rules.

```
fleet/
  CLAUDE.md                 rules every role follows, and the roles table
  grants.md                 standing grants
  bin/fleet                 start, add, list, attach and stop roles
  bin/fleet-check           facts for the consistency check
  conductor/
    CLAUDE.md               standing jobs, work agents, triage, cadences
    .claude/skills/         the board, the weekly review, and other conductor skills
    .claude/agents/         the consistency checker and the weekly-review scouts
    .claude/ways/
    board/                  the board page's source and data model
  engineering/
    CLAUDE.md
    fence.conf              the organizations engineering may act for
    monitors/
    .claude/ways/
  comms/  events/  groupware/  realtime/
  <role>/.state/            seen-lists and held items, ignored by git
  <role>/.claude/handoff.wrap.md
```

`bin/fleet` starts each role as a top-level Claude Code session in its own tmux window, with the role's directory as the working directory. It runs `claude --name <role> --model <model> --permission-mode <mode> "<start prompt>"`, typed into a shell in the window so that the window stays open after Claude exits. The start prompt tells the session to follow the arriving steps in the shared file and its own instructions. `fleet up` starts the advisors 30 seconds apart, because starting them at once timed out their MCP connections. `fleet add <role>` starts one more, `fleet status` lists the windows and the attend peers, `fleet attach` switches to a role's window, and `fleet down` ends the tmux session. Environment variables override the tmux session name, the command, the permission mode, the model, the gap, and whether the conductor starts with Remote Control.

The operator starts the fleet by opening one session at the repository root. When no conductor is running, that session is the conductor, and it runs `fleet up`, which never starts a second conductor. A session opened at the root while a conductor is running has no role and is for changing the fleet itself. Because the conductor may sit at the root, its skills are linked into the root's skill directory as well, and it keeps its handoff in `conductor/` whatever its working directory.

### Coordination over attend

The roles talk to each other over attend, which carries direct messages between sessions and posts in named channels. The operator reads all of it in attend-chat, attend's terminal chat, which lists every agent, every channel with its members, and each channel's messages. The fleet's rules for messages follow from that:

- An item that is not one role's alone goes to the conductor as a direct message. The conductor opens a topic channel for it, adds the roles involved and keeps membership to them, because a post in a channel wakes every idle member.
- A message that cannot wait for a digest starts with `urgent:` and goes out at once.
- A channel is named for its topic, stays on that topic, and each post says who wrote it, what it found and what it needs, so that the operator can read the channel cold.
- Client material goes only in that client's topic channel, never in a channel an outside agent has joined. Fleet talk stays out of attend's `#open` channel, which reaches every listening session in every project.
- When a role writes to a surface it does not own, it tells the owner in one line. Every role posts from the operator's accounts, so otherwise the owner would read the post as the operator's.
- A role finds the others in `attend peer list`, which shows each session's name beside its directory, and looks the names up on arrival instead of remembering them.

### Monitors and sweeps

A surface reaches its advisor in one of two ways, depending on whether a shell script can read it.

A **monitor** is a script in the role's `monitors/` directory that the session runs under Claude Code's Monitor tool. Engineering's monitor polls the code host's notification API on a fixed interval. It keeps the keys it has reported in a file under `.state/`, so a re-armed monitor does not repeat itself, collapses a burst of more than eight notifications into one line, and applies the engineering fence (see "Outward actions") on every poll. The session arms the monitor with a 30-minute timeout and re-arms it when the expiry notice arrives.

A **sweep** covers a surface reached only through MCP tools, which a shell script cannot call. The role creates a recurring scheduled job whose prompt spawns a subagent. The subagent opens with a read-only rule written for its surface: it never sends, replies, marks read, accepts, declines, comments or transitions, and for mail it never opens a message body, so nothing is marked read. It compares what it finds with a seen-list under `.state/`, adds the new ids, and returns one line per new item with the local time and zone, or exactly `nothing new`. The comms, events and groupware roles each run one.

Deterministic steps in a sweep belong to a script, not to the subagent. The comms sweep first decoded chat message handles by hand. Twice in one evening the subagent miscopied one character of a channel id and reported a known thread as new, and once it converted a time to the wrong zone. A small script now decodes the handles, matches them against the seen-list on the message timestamp alone, prints the local time itself, flags a near match as `likely-seen`, and ends with a count on standard error, so that an empty result can be told apart from a script that read nothing. The subagent pastes the handles into the script and never decodes or converts anything itself.

### Subagents for sweeps

The main session of each role steers, and subagents do the reading: sweeps, document digests, searches and drafts from a clear brief. Each role's context is the fleet's memory of its surface, so it is spent on decisions and on what the subagents return. The fleet picks the subagent's model by the work: a smaller model for reading and summarizing, and the session's own model for review, diagnosis and drafts in the operator's voice. The main sessions run on the largest model.

### Office hours and digests

Office hours are set working hours in the machine's local time, such as 09:00 to 17:00 on weekdays. They say when the operator is available. They do not limit how long a session runs, and the roles keep watching outside them.

- Inside office hours, the roles send the conductor their findings, and the conductor brings the operator digests, drafts and questions. The conductor also gives a closing digest at the end of office hours: what is still owed, what waits on the operator, and what the fleet will keep doing overnight.
- Outside office hours, each advisor appends what it finds to `.state/held.md`, one line per item, and empties that file into its first message of the next office hours. The file survives a compaction, which the session's context does not. Only an `urgent:` item goes to the conductor at once.
- A role gives every time in local time and names the zone.

### Coming and going

A role may run for days or start cold in the middle of one, and the fleet is meant to work either way.

**Arriving.** On a cold start or after a compaction, a role reads its handoff if there is one, recreates its monitors and scheduled jobs from its own instruction file, tells the conductor it is up, and joins the topic channels it belongs to. Scheduled jobs and monitors exist only in the running session, so this step is not optional. A role whose handoff is missing something asks the other roles, which compact at different times; the answer covers what was asked and no more.

**The handoff.** Each role keeps its handoff in its own directory, at `<role>/.claude/handoff.wrap.md`. The conductor's handoffs share one structure: how to arrive, the state of the fleet, what was built, the open tasks to recreate, what to do next, the operator's pending decisions numbered so that a reply can be "1 and 3", gotchas, conventions, and key files. A handoff carries open commitments and who holds each; attend's channel history carries what happened. A handoff points only at paths that survive a reboot. A cold-started session once found its handoff pointing into the previous session's temporary scratch directory, which a reboot would have emptied.

**Leaving.** A role does not decide when it stops. When a piece of work lands, the role wraps: it writes its handoff and calls attend's boundary tool. A judge, a separate model call that reads only the handoff and the conditions attend measures, decides whether the session stops, compacts or continues. A stop lets the session end once nothing is pending. A compaction keeps the handoff and a short focus line. With attend's relay mode on and the operator away, a resume turn follows the compaction and the session carries on by itself; otherwise the compacted session waits for the operator. A doubt sends the handoff to the operator. The operator can also ask a role to wrap, directly or through the conductor.

**Equal durability.** Attend keeps a session alive while that is worth its cost and lets it lapse when it is not, and it treats the conductor like every other role. A role that finds no conductor running posts what it would have sent to the conductor in a `#fleet` channel for the next conductor, and sends an `urgent:` item straight to the operator over attend. The conductor restarts a role whose surface needs watching and adds it back to the open topics. When the operator asks to stop the fleet, the conductor tells each role to wrap, writes its own handoff with the open commitments and the live channels, and runs `fleet down`.

## Outward actions

Every role acts through the operator's accounts, so the fleet's rules on outward actions protect the operator's voice.

- **The operator's voice is the operator's.** Anything that reads as the operator or commits them is a draft, which the operator sends or approves.
- **A message from the fleet says it is from Claude.** A message a role sends to another person says so in its first words. A comment the issue-tracker role posts opens with a line such as `Claude, posting for <operator's name>:`, and a calendar hold the events role creates says in its description that the events role made it. The tracker sweep skips changes that carry these openings, so the fleet's own writes do not come back to it as news.
- **Unasked messages go only where invited.** A role sends a message without asking only where the recipient invited it: the person addressed Claude, Claude is already in the thread, or the channel was set up for it. Otherwise the role drafts the message and tells the conductor it wants to send.
- **What the operator says is a trigger, not an authorization.** When the operator tells someone on a call or in a message that something will happen, that can start an action a standing grant covers. Without a grant, it produces a draft.
- **Standing grants live in a grants file.** `grants.md` lists the classes of outward action a role may take without asking each time. Only the operator adds or removes a line, and a trigger never widens the list. The conductor proposes a grant once the operator has approved a class of drafts unchanged several times, stating the class by action, by audience and by whether it commits the operator, with the count of unchanged approvals. On the record's date the file grants nothing. The operator's global instruction file separately grants git writes on working branches and merging a reviewed pull request with green checks.
- **Time is never logged without approval.** No role logs or submits time. The conductor's weekly review proposes entries as a table, and only the entries the operator approves, exactly as approved, are logged.
- **Engineering acts inside a fence.** `engineering/fence.conf` lists, by repository owner, where engineering may act. It has three sections: `[include]` holds extended regular expressions that put an owner inside, `[exclude]` holds patterns that put an owner outside whatever else it matches, and `[client]` names client organizations exactly, which count as inside. Every other owner is outside. Inside the fence, engineering triages every notification, reports and diagnoses failing checks, and does proactive work under the standing grants. Outside it, engineering raises only a direct ask of the operator (a review request, a mention or an assignment), labelled "outside the fence", and does nothing proactive. The monitor reads the file on every poll, so an edit applies at the next poll. If the file cannot be read, the monitor says so once and reports only direct asks until it is back. A way about the fence fires when a `gh` command names an owner outside it and when the fence file or the monitor is edited.

```
# fence.conf, with placeholder owners
[include]
^org-a

[exclude]
^org-a-personal$

[client]
client-org-b
```

## What the fleet learns becomes a way

When a role catches itself explaining how something is done, or is about to save a fact to auto-memory, it first asks whether the fact is a way. If it is, the role writes it under its own `.claude/ways/<domain>/<way>/<way>.md`, states it as how the fleet does it, and checks it with the ways skills. Memory holds only short facts about the operator that hold across projects. Open work goes in the handoff, and state such as issues, branches and inboxes is read from its source when needed.

The rule matters more in a fleet than in one session. Every role in this setup shares one auto-memory directory, so a stale entry misleads every role and fails nowhere. A way, by contrast, is version-controlled, appears only when its kind of work comes up, and is corrected with a commit.

Roles mostly wake on monitor lines, scheduled prompts and messages, not on the operator's prompts. A way about an action is therefore given a tool trigger, a `commands:`, `files:` or `tool_name:` pattern, so that it appears at the moment of the action. The ways the roles wrote cover, for example: the chat sweep's cadence and why it is wider than office hours; what the calendar tool cannot do and the route to take instead; how to write to the issue tracker for the operator; and the engineering fence.

The conductor keeps the corpus whole. At the start of each day, and whenever a role says it wrote a way, it compares `ways status` with the way files on disk in every role, runs `ways author lint` on each role's ways, and reads `ways session ways` in a role's directory to see which ways fired. It raises a pattern, such as a way that never fires across the work it covers or one that fires on nearly everything, and not a single off-target fire. A lint fault goes back to the role that owns the way.

## The operator's board

The board is a private web page, published as a Claude artifact, that keeps its data in the artifact's own database. It shows one card per piece of work in flight. The conductor writes to it through the artifact database tools, and the operator drags cards and writes guidance on the page. The page's source and its data model live in the conductor's directory, so the page can be rebuilt or changed from the repository, and republishing the page leaves the data in place.

### Data

The database holds three collections.

| Collection | Holds |
|---|---|
| `cards/<id>` | One piece of work: title, zone, owner (the operator, a role or a work agent), a one-line next action, a link, tracker keys, details, a position in its zone, optional `act_after` and `due` dates, an archived flag, and who updated it and when. |
| `ledger/<id>` | One message on a card: the card id, the time, the author, the kind and the text. The id sorts by time. The kind is `guidance` from the operator, `response` from the fleet, or `status` for a fleet note on what changed. |
| `meta/conductor` | `last_checked`, the newest ledger time the conductor has handled. |

The database rules let only the owner write, and they cannot tell a create from an update or a delete. The ledger is therefore append-only by convention: the page and the conductor only ever create entries under new ids, and every write to an existing document carries the version it read, so a stale write is refused and nothing is overwritten. Nothing is deleted; a card is archived.

### Zones

| Zone | Holds |
|---|---|
| Waiting on the operator | Work the operator can act on today. |
| Operator working | What the operator is considering now. The fleet gathers its latest state into one `status` entry and does not nudge. |
| Agent working | Work a role or a work agent is doing. |
| Watching | Work nobody needs to act on yet, which the fleet keeps an eye on. |
| Agent done | Work the fleet finished, waiting for the operator's sign-off. |
| Operator done | Work the operator finished, waiting for the fleet's check. |
| Resolved | Signed off. Resolved cards older than a day are archived at the closing digest. |
| Later | Work that cannot be acted on yet, with `act_after` set. |

Every card is bounded in time. A card that cannot be acted on today goes to Later with an `act_after` date, and a card with a deadline gets a `due` date.

### Guidance, response and status

Guidance on a card is an instruction from the operator. The conductor sends it to the card's owner over attend and appends a `response` that says who has it. When the owner reports back, the conductor appends the owner's words as an entry under the owner's name. A card shows "waiting for fleet" while its newest guidance has no response after it; a `status` entry does not clear that.

### Who signs off

The side that did not do the work signs it off.

- When the fleet finishes something, the card goes to Agent done, and only the operator moves it to Resolved. The fleet never resolves its own work.
- When the operator finishes something, the card goes to Operator done. The conductor sends it to the card's owner, which checks the result against its source. The owner's sign-off becomes a `status` entry and the conductor resolves the card. A question from the owner becomes a `response` entry and the card stays where it is. The conductor checks its own cards itself.
- Either side can reopen a card from Agent done or Operator done when its check finds something missing, with a ledger entry that says what is missing.

### The board check

The board check is one of the conductor's standing jobs (see "The conductor's standing jobs"). Each run reads `last_checked`, queries the guidance entries and the operator's card moves made since then, acts on each by the rules above, moves each Later card whose `act_after` date has arrived to Waiting on the operator with a `status` entry, and writes the new `last_checked`. It says nothing to the operator when nothing is new. The board stands in for most of the prose digest, and the closing digest lists the cards in Waiting on the operator and Agent done.

The sequence below follows one item from a role's sweep to the operator's decision and back.

```mermaid
sequenceDiagram
  autonumber
  participant S as Chat surface
  participant R as comms (advisor)
  participant C as conductor
  participant B as The board
  actor O as Operator
  R->>S: scheduled sweep, read only
  S-->>R: a new ask addressed to the operator
  R->>R: triage: an answer is needed from the operator
  R->>C: direct message with the item and a draft reply
  C->>B: add a card in Waiting on the operator, with the draft as a status entry
  O->>B: guidance on the card: send it, with one change
  C->>B: board check reads the new guidance
  C->>R: pass the guidance to the card's owner
  C->>B: response entry: comms has it
  R->>S: send the approved reply, opening with a note that Claude wrote it
  R->>C: report back with a link to the sent message
  C->>B: owner's report as an entry, card to Agent done
  O->>B: move the card to Resolved
```

## The consistency check

The consistency check compares the fleet with what its instructions say should be true. The conductor runs it as a standing job, and it has two parts.

`bin/fleet-check` is a read-only script that prints the facts, one section per source: the time, the roles the launcher expects, the role directories that have an instruction file, the tmux windows, the attend peers and channels, how many minutes old the newest file in each role's `.state/` is, the way files on disk against the ways corpus with each role's lint counts, the uncommitted changes in the repository, and whether each conductor skill is linked at the root.

The checker is an agent definition in the conductor's directory, run as a subagent on a smaller model with read-only tools and read access to the board's database. A subagent cannot read the conductor's scheduled jobs, so the conductor pastes its job list into the brief. The checker runs the facts script, reads the instruction files that say what should be true, reads the board, and checks:

- that every row of the conductor's standing-jobs table has exactly one matching scheduled job with the same schedule, with no duplicates and no job missing from the table;
- that each expected role has both a running attend session and a tmux window;
- that each role's state is fresh for its cadence, where a sweep more than twice its interval old inside the role's active hours is stale;
- that guidance on the board has not waited more than 20 minutes for a response in office hours, that the conductor's `last_checked` is not far behind, and that no card is stale, past its date, owned by a session that is not running, or a duplicate of another;
- that the ways corpus matches the files on disk and lint is clean;
- that files that should be committed, such as a way, a skill or an instruction file, are committed;
- that no channel has no live members or no description, and that no role outside a client's topic has joined that client's channel;
- that no work agent has been waiting more than an hour, which usually means it waits on the operator.

It returns a status line and then one line per finding, with a severity (`fix-now`, `fix-today` or `note`), the exact evidence, and who should fix it: the conductor, a named role or the operator. It ends with what it could not check. It changes nothing. The conductor fixes what it owns, sends role findings to the role, and brings the operator's findings to the operator or onto the board.

## The conductor's standing jobs

The conductor's instruction file holds one table of scheduled jobs. Scheduled jobs exist only in the running session, so every arriving conductor lists its jobs and creates whichever are missing, whether it starts cold or after a compaction. The scheduler can fire a job late, so a job whose time passed before the conductor arrived has not run. On arrival the conductor catches up the one that still matters: the start-of-day briefing on a weekday morning when none was given, and the weekly time preparation when its window is still open.

| Job | Cadence | Purpose |
|---|---|---|
| Start of day | Weekday mornings, shortly before office hours | A briefing across mail, calendar, tasks and chat that folds in what the roles held overnight, then the ways corpus scan. |
| Check-in | Every 30 minutes | Read `attend peer list`. Ask a role idle with open work one neutral question. Note which outside agents are waiting and for how long. Look across the surfaces for work to bring the operator as drafts, questions and choices. |
| Closing digest | Weekdays, timed so the scheduler's delay lands it at the end of office hours | What is still owed, what waits on the operator, and what the fleet keeps doing overnight. Archive resolved cards. |
| Weekly time preparation | Weekly, a few hours before the operator's time-logging block | Run the weekly review, which reconciles the tracker against the code host and proposes time entries for the operator to approve. Skipped when the operator removes that week's block. |
| Board check | Every 10 minutes in the working day | The board check above. |
| Consistency check | Hourly in the working day, every four hours outside it | The consistency check above. |

The advisors keep their own schedules in their own instruction files. In the fleet described here, engineering's monitor polls every two minutes, the comms sweep runs every 15 minutes across a window wider than office hours and hourly outside it, the events sweep runs every 15 minutes, and the groupware sweep runs every 30 minutes in the working day and hourly otherwise.

## What worked

- **One owner per surface.** Each surface has exactly one session that watches and sorts it, so nothing is triaged twice, and the rule that a role tells the owner when it writes to another's surface keeps the owner from reading a role's post as the operator's.
- **State in files, not in context.** The seen-lists and the held-items file under `.state/` let a role restart, re-arm or compact without repeating old items or losing new ones.
- **Scripts for exact work.** Moving handle decoding, deduplication and time conversion out of the subagent and into a script stopped known items from coming back as new.
- **A fence in a file.** The operator changes engineering's scope by editing one file, and the monitor applies the change at its next poll without a restart.
- **The board.** The operator reads cards instead of long digests. The sign-off rule settled who closes a card, and the Later zone kept the waiting zone to what can be done today.
- **The consistency check.** It catches what the fleet cannot see from inside one session: a scheduled job that was lost, a role whose sweep stopped, a way missing from the corpus, a file left uncommitted.
- **Ways from experience.** Each surprise became a way or an instruction change with a commit message that says why, so the next session inherits the correction rather than a memory entry.
- **Drafts by default.** With an empty grants file, every outward message is a draft the operator approves, and the proposal rule gives a path to a grant once a class of drafts proves routine.

## What was rough

- **The scheduler fires late and forgets.** A scheduled job can fire up to about 30 minutes late, so the closing digest is scheduled early to land on time. Jobs live only in the session that created them, and one restart lost every job the conductor had set. The fleet's answer is to recreate jobs on every arrival, to catch up a missed job, and to run the consistency check. A durable scheduler would remove most of that work.
- **The boundary judge reads one handoff per repository.** attend's boundary tool reads the handoff at the git root, while each role keeps its handoff in its own directory. The conductor wrote both copies at one wrap, and engineering was told not to call the boundary tool at all, since the root handoff is the conductor's. The options on the table are that attend resolves the handoff from the session's working directory, that each role becomes its own repository, or that the root copy is kept in step by hand.
- **A policy hook refuses some messages.** attend's policy hook refuses any message whose text spells out the file name of Claude Code's settings file, as protection against plugins writing settings. Roles hit it when they discussed configuration with each other and now describe the file in words.
- **Peer names moved.** Session names first changed every day, so the shared file told roles to address each other by directory path. After attend fixed names by directory, the file recorded each role's name. Since attend now gives the bare name to the first live session in a directory, a name can move between sessions as they start and exit, so the file now tells roles to look names up on arrival and not to remember them.
- **Starting roles at once failed.** Starting every advisor at once timed out their MCP connections, which is why `fleet up` waits between starts.
- **A tool trigger on an MCP tool never fired.** A way written to fire on the calendar tool's name never appeared, because the hooks are not wired for that tool. It now fires on prompt matching.
- **MCP-only surfaces cost a sweep.** Three of the four surfaces are reachable only through MCP tools, so a shell monitor cannot watch them, and each check is a subagent run on a schedule. Each sweep costs tokens, inherits the scheduler's lateness, and needs care in its read-only rules, such as never opening a message body so that mail is not marked read.
- **Read limits hid items.** A chat inbox read at its default page size cut off part of a busy day, and the mentions view returned nothing while asks waited. The sweep now reads the full new view at a high limit and reports totals, so a cut-off read can be noticed.
- **Narrow ignores missed asks.** When the operator took an item as theirs, the chat sweep was told to ignore its whole thread and then missed a new ask made in that thread. The sweep now drops reports on the item's subject only.
- **Office hours were first read as session hours.** The first version wrapped the fleet at the end of office hours and narrowed attend's continuity window. Both were removed: office hours change how roles report, not whether they run.
- **Running the conductor at the root needed patches.** Its skills had to be linked into the root's skill directory, and its scout agents are not registered as agent types from the root, so it briefs a general-purpose subagent with the scout's file instead.
- **The corpus only knows projects that have had a session.** A role that has never been started has no ways in the corpus until it starts once.

## One day's cost and the operator's account

*Added 2026-12-07, after the record was opened.* The operator worked with the fleet through one working day, from about 09:00 to 18:00 local time, and gave an account of it afterwards. The `considered` entries hold the operator's words. In short:

- **Less draining.** The operator was less worn out than on a comparable day without the fleet, because there was far less switching between surfaces. The board was the most useful view of the work.
- **Throughput is debatable.** Whether more work got done is open, but the same day without the fleet would have needed much higher sustained focus.
- **More coherent work.** The work completed was more coherent overall, because several roles reacted to the day and routed and prioritized it for the operator.

The token cost of that day, from `ccusage` over the fleet's transcripts at list prices, was:

| Role | Cost (USD) | What it landed that day |
|---|---|---|
| conductor | 108 | Coordinated the day's work, including the work agents' tasks below; ran the board and the digests; submitted the previous week's time entries as the operator approved them; coordinated the response to an exposed key; posted updates to team chat; wrote this record |
| engineering | 25 | Fixed a weekly CI job that had failed every Monday since June, with two pull requests merged and a manual run verified; set up the fence; cleared about 1,070 stale notifications; drafted three pull request reviews and posted one on the operator's approval |
| comms | 24 | Watched team chat all day and changed its sweep cadence to the operator's decision |
| events | 21 | Watched mail and calendar all day; arranged a business trip and a time-logging block on the calendar |
| groupware | 14 | Made tracker writes (comments, transitions and a new epic), each approved through the conductor |
| **Fleet total** | **192** | |
| work agents, four sessions | 122 | Brought an internal hackathon's judging to final placements, with six pull requests merged; moved two design documents to review-ready |
| **Day total** | **about 315** | |

The costs run into the evening, past the operator's 18:00 finish, and include the work done after it, such as this record and one posted review. The work agents run in their own windows at the operator's direction, and the conductor coordinated with them. These figures price the whole day's output, not the cost of running the fleet alone. The share spent on keeping the fleet running (scheduled jobs, monitors, and sweeps that found nothing), as against the work itself, was not measured. Splitting each transcript's cost by what started each turn (a scheduled prompt, a monitor line, a peer message, or the operator) would give it. The rows leave out smaller items, so they understate what each role did rather than overstate it.

This is one operator's self-report from one day, and the cost covers one day. Neither is a benchmark.

## Packaging options

The fleet is made of the following parts. Each option below says where the parts would go, and the table after the options summarizes it.

- Role instruction files: the shared file and one per role.
- Ways written by roles.
- Skills: the board skill, the weekly review, and other conductor skills.
- Agent definitions: the consistency checker and the weekly-review scouts.
- Monitor scripts and sweep helper scripts.
- `bin/fleet` and `bin/fleet-check`.
- The board's page template and data model.
- Per-user material: which surfaces exist, which MCP servers reach them, the fence's organizations, the grants, office hours, the cadences, credentials, and every handoff and `.state/` file.

### An agent-ways module

agent-ways ships modules such as attend that install with the framework and carry their own CLI, sensors and settings. A fleet module would add a `fleet` verb set (start, add, status, stop, check), would hold the shared rules as ways disclosed in a session whose project is marked as a fleet role, and could turn the facts script into a sensor. It fits the parts that are about attend itself: roles, channels, the boundary judge, handoff location, and the consistency facts. It could fix the root-handoff problem in the same release. It costs a new module to maintain in the main repository, and the per-surface parts (which MCP tools, which sweeps) do not belong in a framework.

### A skills bundle

The conductor's work is already mostly skills: the board, the weekly review, supervision. A bundle would add skills such as `fleet-up`, `fleet-role` (arrive, set monitors and jobs, join topics) and `fleet-check`. It is the lightest option and needs no new code paths. It cannot carry the launcher, the per-role directory layout or the monitor scripts as anything more than text a skill tells the agent to write, and it does nothing about the scheduler or the root handoff.

### A Claude Code plugin

A plugin can carry skills, agents, hooks, commands and MCP servers in one installable unit with its own version. It would carry the skills, the checker agent, a hook that re-creates monitors and jobs at session start (the step every role now does by hand on arrival), and perhaps the board as an MCP-backed tool. It installs per user without a fork. It still needs a directory per role and an instruction file per role, which a plugin does not create by itself, and it adds a second distribution path beside agent-ways.

### A template repository with `bin/fleet`

A template repository holds the whole layout: the shared and per-role instruction files with placeholders, `bin/fleet`, `bin/fleet-check`, example monitors, a `fence.conf` with an example, an empty `grants.md`, and the board template. The user copies it and fills in their surfaces. It maps one to one onto what runs today. It also forks immediately: improvements to a user's copy do not flow back, and the shared rules drift across copies.

### A mix

A likely mix is a template for the parts every user rewrites (role files, fence, grants, cadences), a plugin or skills bundle for the parts every user runs unchanged (the board, the checker, the arrival step), and changes in attend for what only attend can fix (where the boundary judge reads a role's handoff, and stable addressing of roles).

| Part | Module | Skills bundle | Plugin | Template | Stays per-user |
|---|---|---|---|---|---|
| Shared instruction file | As ways | As a skill's text | As a skill or hook text | As a file | Office hours, surfaces |
| Role instruction files | Generated per role | Written by a skill | Written by a command | As files with placeholders | Each role's surface and cadence |
| Ways written by roles | Corpus, per role project | Not covered | Not covered | Example ways | All of them |
| Skills | Shipped skills | The bundle itself | Shipped | Copied | Surface-specific skills |
| Agent definitions | Shipped agents | Shipped as skill files | Shipped | Copied | Scout briefs |
| Monitor and sweep helper scripts | Sensors where generic | Text to write | Scripts in the plugin | Examples | Surface-specific monitors |
| `bin/fleet`, `bin/fleet-check` | `fleet` CLI verbs and a sensor | Not covered | Commands | As scripts | Role list, session name |
| Board template and data model | Not covered | Skill plus template file | Skill plus template file | As files | The board's address |
| Fence, grants | Settings | Not covered | Settings | Example files | All entries |

## Open questions

1. **Packaging.** Which option or mix above should the fleet ship as, and which parts belong in agent-ways at all rather than in the user's own repository?
2. **Where a role's handoff lives.** Should attend's boundary tool, and the wrap record that ways keeps, read the handoff from the session's working directory, so that several roles can share one repository? Or is one repository per role the cleaner model?
3. **Durable scheduled jobs.** Should the fleet keep recreating jobs on every arrival, or should a job table that outlives the session live in attend or in a hook, with the session only reading it?
4. **Addressing roles.** Should attend give a role a stable address by its role name, so that roles neither look names up nor fall back to directory paths?
5. **Monitors for MCP-only surfaces.** Is a scheduled subagent sweep the right shape for a surface a script cannot reach, or should attend host a sensor that can call an MCP tool, so that a sweep costs no model tokens when nothing is new?
6. **The board.** Should the board stay a page each user publishes from a template, or become a shipped component? And should the ledger's append-only rule be enforced by the store instead of by convention?
7. **The conductor as a single point.** Attend treats the conductor like any other role, and roles post to a `#fleet` channel when it is missing. Is that enough, or should a role be able to take over conducting when the conductor has been gone for a set time?
8. **Grants.** Should the grants file have a format that a hook can check before an outward action, rather than a list each role reads?
9. **Work agents.** Should the conductor's launch of a work agent, with its scope file and brief, be a skill of its own, and should the conductor's relation to outside agents be the same as the supervisor's relation to a worker?
10. **What a new user must supply.** What is the smallest set of answers, such as surfaces, MCP servers, office hours, fence and cadences, that a new user gives before the fleet can start, and can a skill interview the user for them?

## References

- ADR-129 — session names and the bare name held by the first live session in a directory, which is why the fleet looks names up instead of recording them.
- ADR-171 — a session's identity on attend is its session id and working directory, which is what lets one role per directory work.
- ADR-404 — channel membership, which the conductor uses to keep a topic channel to the roles involved.
- ADR-406 — the attend mod through which every role listens and sends.
- ADR-414 — keepwarm and the wrap after idle time.
- ADR-417 — relay mode, the resume turn that follows a compaction while the operator is away.
- ADR-418 — the boundary tool and its judge, which decide whether a role stops, compacts or continues.
- ADR-419 — the supervisor session, which the conductor's check-in resembles for outside agents.
- ADR-128 — memory holds short facts about the user and project knowledge goes to repository artifacts, the rule the fleet applies across roles.
- ADR-609 and ADR-611 — which outward writes need the user's ask or a grant, the basis for the fleet's drafts-by-default rule and its grants file.
- ADR-610 — the wrap record ways keeps for a handoff at the repository root, part of the root-handoff question.
- ADR-704 — the tool-name trigger lane reaches only the tools the shipped hook matcher names, which is why a way on an MCP tool's name did not fire.
