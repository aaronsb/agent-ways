---
contract: adr/v1
kind: decision
verb: change
capability: [install, config, attend]
amends:
  - ADR-420#7. Activation under `ways manage`
basis:
  - operator: aaronsb
    level: guided
    said: it's essentially a next generation of ways and attend, which is a big deal, and we won't publish it as the cannonical agent-ways until we have it working
    via: '#codex-poc and the Claude Code session, 2026-12-15; names gen2 and its publication point, which sets when item 1 becomes one-way'
  - operator: aaronsb
    level: directed
    said: for the most part claude code is sufficiently competent without agent ways, because the repo itself is available to agents working on it
    via: '#codex-poc and the Claude Code session, 2026-12-15; with the next entry, the clean break from gen1'
  - operator: aaronsb
    level: directed
    said: so if we break it, that's fine. also, I'm not at all worried about loosing old data from gen1
    via: '#codex-poc and the Claude Code session, 2026-12-15; no migration of gen1''s runtime data and no runtime reads of gen1 locations (items 1, 2 and 5)'
  - evidence: '#1504, the architecture map of agent-ways before and after harness neutrality, from four read-only surveys of main and dev/codex-parity at b8dafe96 on 2026-12-15: its storage table lists each store before and after, and it names the project root, the message move from cache to state, and versioned release paths as decisions that need a record before code'
  - evidence: 'plugins/attend/hooks/boundary.ts:45 on gen2 at b8dafe96, `HANDOFF_FILE = ''.claude/handoff.wrap.md''`: one handoff file per project, so two sessions in one project overwrite each other''s handoff (#1504, drift found)'
  - evidence: 'tools/attend-presence/src/cache.rs `dir()` on gen2 at b8dafe96: attend''s root is `$XDG_CACHE_HOME/attend`, and the message store (`signals/`) and seen-sets (`state/`) sit beneath it, although ADR-136 deletes no message by age'
  - evidence: 'on gen2 at b8dafe96: tools/ways-core/src/paths.rs:255 reads project ways from `<project>/.claude/ways`, tools/ways-core/src/config.rs reads project settings from `.claude/ways.yaml`, tools/attend-config/src/lib.rs:48 reads attend''s project overlay from `.claude/attend.yaml`, and tools/ways-cli/src/session.rs:39 keeps runtime state in `$XDG_RUNTIME_DIR/claude-sessions`'
  - evidence: '#1499, reported by the Codex session (Astra) from codex-cli 0.177.4 and its skills documentation: Codex reads project skills from `.agents/skills/<name>/SKILL.md`, scanned from the working directory up to the repository root, and user skills from `~/.agents/skills`'
  - evidence: 'observed by the Codex session on codex-cli 0.177.4 in a disposable CODEX_HOME, 2026-12-14 (#1475, ADR-420 basis): retargeting a hook''s symlink left its trust hash unchanged and changing the command path changed it; editing a script bundled in a plugin changed the hash, and the Codex session concluded that a binary outside the package is not covered by it'
  - standard: 'XDG Base Directory specification: $XDG_STATE_HOME holds data that should persist between restarts; $XDG_CACHE_HOME holds non-essential data files'
  - precedent: ADR-420
  - precedent: ADR-142
  - precedent: ADR-184
  - precedent: ADR-136
agent:
  name: Claude
  model: claude-opus-5-5
considered:
  - operator: aaronsb
    said: "yes, no fallback, and we include a migration tool for ways (an independent script) that can move the content of ways items in .claude into .agents. for an amount of iterations in releases, we'll include instructions in core.md to disclose that fix"
    via: "the question tool in the Claude Code session that coordinates gen2, 2026-12-15; taken into item 1: the migration script and the notice in core.md"
    covers: [agents-root]
  - operator: aaronsb
    said: "Yes, state directory (Recommended) [keep attend's messages, seen-sets and drain checkpoints under $XDG_STATE_HOME/attend/]"
    via: the question tool in the Claude Code session that coordinates gen2, 2026-12-15; the operator chose this option; item 2 stands as drafted
    covers: [state-store]
  - operator: aaronsb
    said: "Stable path instead [One path updated in place; Codex hooks would then run new code without a re-review.]"
    via: the question tool in the Claude Code session that coordinates gen2, 2026-12-15; the operator chose this option over the lean; item 3 reversed to one stable path
    covers: [versioned-releases]
  - operator: aaronsb
    said: "One gen per host; lift hold [Switch north to gen2 when ready; gen1 sessions here would need to restart on gen2.]"
    via: the question tool in the Claude Code session that coordinates gen2, 2026-12-15; asked with the probes about the record's open question 1, running gen1 and gen2 on one host; the operator chose this option, now item 5
  - operator: aaronsb
    said: "for an init, if theres anything that already exists, a byte identical guard is probably best, but we should still allow an override - scenarios like a clean slate start etc"
    via: "the question tool in the Claude Code session that coordinates gen2, 2026-12-15; asked whether the migration script should replace a destination byte-identical to the stub ways init writes; taken into item 1: the stub is replaced, anything else skipped, and --force replaces any destination"
  - operator: aaronsb
    said: "Move all to .agents/ (Recommended) [agent-ways' three opt-out markers in .claude/: no-agents-migration, no-doc-tooling and no-adr-tooling]"
    via: the question tool in the Claude Code session that coordinates gen2, 2026-12-15; the operator chose this option; taken into item 1 as the markers rule
  - operator: aaronsb
    said: "Per-user state folder (Recommended) [asked where a loose session's handoff goes]; then: I think keeping handoffs in xdg path lets any agent framework pick up where it left off. claude code could run one session then codex could pick it up"
    via: "the question tool and the chat in the Claude Code session coordinating gen2, 2026-12-15; taken into item 1 for every session: the handoff lives in the state folder, keyed by attend's project key and the member id"
  - operator: aaronsb
    said: "essentially, we retire .claude to whatever claude code wants to manage."
    via: the Claude Code session coordinating gen2, 2026-12-15
  - operator: aaronsb
    said: "we probably should use .agents/handoff.wrap.md - whoever picks it up first gets to continue (not just astra)."
    via: "the Codex session in this project, 2026-12-22, thread 01a29e0a-f9ea-7f52-87a8-57dd40cf3353; taken into item 1: the shared note beside each session's own file"
  - operator: aaronsb
    said: "the startup macro should help agents locate a handoff.wrap.md as well … not print it out fully but offer the path"
    via: "the Codex session in this project, 2026-12-22, thread 01a29e0a-f9ea-7f52-87a8-57dd40cf3353; taken into item 1: the startup macro prints the note's path and none of its text"
  - operator: aaronsb
    said: "why not make the startup macro (not the static text) offer to locate a handoff.wrap.md that is relevant for the local invocation path of the agent"
    via: "the Codex session in this project, 2026-12-22, thread 01a29e0a-f9ea-7f52-87a8-57dd40cf3353; taken into item 1: the lookup starts at the directory the session started in"
  - operator: aaronsb
    said: "it's ok to have AGENTD.md … there's no reason to migrate them to ways … well, to forcibly migrate them to ways"
    via: the Codex session in this project, 2026-12-22, thread 01a29e0a-f9ea-7f52-87a8-57dd40cf3353; nothing asks to migrate a project's AGENTS.md, so nothing reads the no-agents-migration marker (item 1)
  - operator: aaronsb
    said: "if the agent has read the handoff and acted on it, it's not really valid any more [asked whether the agent that takes a shared handoff may move the note out of the project into its own handoff file, so nobody else is offered it]"
    via: "the Claude Code session that prepared the release, 2026-12-22; taken into item 1: taking the work claims the note"
observable:
  - 'run: `ways init` in an empty directory creates `.agents/ways.yaml` and `.agents/ways/`, and creates nothing under `.claude/`'
  - 'see: in a project that still holds a way under `.claude/ways/`, a gen2 session gets no project ways and its agent tells the user to run the migration script, although the session start has already created `.agents/`; after the script runs, the next session gets them and no notice'
  - 'see: two sessions in one project each run a wrap, and `$XDG_STATE_HOME/agent-ways/handoffs/<project-key>/` holds two files, one per member id, each with its own wrap id; `ways handoff list` in that project lists both, and the project tree gains no file'
  - 'run: with unread messages pending, delete `$XDG_CACHE_HOME/attend`; `attend message inbox` still lists the same unread messages, no read message is delivered again, and each session reappears in `attend peer list` after its next hook'
  - 'run: after an update, `~/.local/bin/attend` resolves to `$XDG_DATA_HOME/agent-ways/bin/attend`, every hook command in each enabled target reads as it did before the update, and `attend --version` reports the new release'
  - 'see: after an update that adds no hook, a Codex target''s hooks show as trusted in Codex''s `/hooks`, with none marked modified'
  - 'see: after a gen2 session sends and reads messages and wraps, gen1''s `$XDG_CACHE_HOME/attend/signals/`, `$XDG_RUNTIME_DIR/claude-sessions/` and `.claude/handoff.wrap.md` are unchanged'
status: accepted
date: 2026-12-15
deciders:
  - aaronsb
related: [ADR-136, ADR-142, ADR-184, ADR-418, ADR-420]
---

# ADR-519: gen2 keeps project files in .agents, attend's message history in XDG state, and its binaries at one stable path

## Summary

- **Decided:** gen2, the next generation of ways and attend, decides three locations. First, a project's agent-ways files live in one folder at the project root, `.agents/`: settings in `.agents/ways.yaml`, project ways in `.agents/ways/`, and project sensor specs in `.agents/attend/sensors/`. gen2 reads none of these from `.claude/`. Each session's wrap handoff lives outside the project tree, in the ways state folder at `$XDG_STATE_HOME/agent-ways/handoffs/<project-key>/<member-id>.md`, where a session of any harness finds every handoff of its project. A project can also hold one shared note for the next agent, `.agents/handoff.wrap.md` (item 1). A standalone migration script moves a project's files from `.claude/` into `.agents/` when the project's owner runs it, and for a number of releases the base guidance tells the agent in an unmigrated project to say so. Second, attend keeps the data it must not lose (messages, seen-sets and drain checkpoints) under `$XDG_STATE_HOME/attend/`, and keeps under `$XDG_CACHE_HOME/attend/` only what it rebuilds from live sessions. Third, the release binaries install to one stable directory, which every update replaces in place, and every harness hook command names that path; the author chose gen1's directory, `$XDG_DATA_HOME/agent-ways/bin/`, as that path (item 3). With these, every store gen2 owns is keyed by attend's member id and no store path carries a harness name. gen2 migrates no gen1 data, deletes no gen1 data, and reads no gen1 location at runtime. Switching a host to gen2 replaces gen1's binaries and hook registrations, and gen2 then writes the stores the two generations share, so a host runs one generation at a time (item 5).
- **Trades away:** An existing project has no project ways, settings or sensor specs in gen2 until its owner runs the migration script once. A Codex hook that the user trusted once keeps running whatever an update installs, with no new review in Codex's `/hooks`; Claude Code hooks already behave this way. A rollback means reinstalling the previous version. gen1's messages, handoffs and session state stay on disk where gen1 left them, and gen2 never shows them. A host's gen1 sessions restart on gen2 when the host switches. The record forecloses a `.claude/` fallback, any migration of gen1's runtime data, and running both generations on one host.
- **One-way?** Not yet. gen2 is unpublished and gen1's data is disposable, so each decision here can be reversed in one session until gen2 becomes the canonical agent-ways. Publication is the point where the `.agents/` layout (item 1) becomes one-way for users, because projects commit it to their repositories. The stable binary path (item 3) stays reversible after publication: a later move to versioned paths is an update that rewrites the hook commands and asks each Codex user for one review. The state location (item 2) stays reversible after publication, at the cost of a migration of live data.
- **Probes:**
  - *Confident (agents-root):* You said gen2 may break things and need not keep gen1's data. Should gen2 read a project's ways, settings, sensor specs and handoffs only from `.agents/`, with no fallback to `.claude/`? The concern is that projects commit this layout once gen2 is published, so it is hard to change later. For it: one place to read, no rule for two files that disagree, and Codex already reads skills from `.agents/skills/` (#1499). Against it: each existing project loses its project ways and settings in gen2 until its owner runs `git mv`, and #1495 and #1504 had leaned toward a fallback. Lean: yes, no fallback.
  - *Confident (state-store):* attend deletes no message by age, so its message history outlives any session (item 2). Should it keep its messages, seen-sets and drain checkpoints in the state directory, which no tool treats as disposable, rather than the cache directory, which a user or a cleanup tool may empty at any time? For it: emptying the cache no longer loses unread messages or delivers read ones again. Against it: the state directory grows until a project's messages are reaped, and a user who wants the space back deletes it on purpose. Lean: yes.
  - *Not confident (versioned-releases):* Codex trusts a hook by the exact text of its command, so gen2's hooks name a path that belongs to one release. Is it fine that a Codex user reviews the hooks again after every update, and that the install keeps two releases on disk so a rollback needs no download? For it: an update can never change what a trusted hook runs without the user seeing it. Against it: a review after each update, and about 49 MB of disk for the extra release. Lean: yes, keep two.
  - *Answered 2026-12-15:* the operator confirmed agents-root and added the migration script and the notice in the base guidance (item 1), confirmed state-store (item 2), and chose one stable path over versioned-releases, which reversed item 3. Asked alongside, the operator chose one generation per host (item 5).
- **Inversion:** At one end, gen2 carries gen1 forward: it reads every gen1 location, migrates gen1's data, and keeps Claude-named paths for compatibility. At the other end, gen2 shares nothing with gen1 and offers no way across. This record sits near the second end. gen2 reads and migrates nothing at runtime, and the only way across is the migration script that a project's owner runs once.

> Edited 2026-12-15: the handoff moved to the state folder (item 1), so the Summary and the observable on two sessions' handoffs follow it. Decided read: "project sensor specs in `.agents/attend/sensors/`, and one handoff per session in `.agents/handoffs/<member-id>.md`, which git ignores. gen2 reads none of these from `.claude/`." The observable read: "two sessions in one project each run a wrap, and `.agents/handoffs/` holds two files, one per member id, each with its own wrap id; `git status` lists neither".

> Edited 2026-12-22: the Summary names the shared note that the operator asked for. Item 1 holds the decision, the operator's words and the text it replaces.

## Context

Terms used here. gen1 is agent-ways as published from `main`, built for Claude Code. gen2 is its next generation on the `gen2` branch: ways and attend over a harness-neutral core, with Claude Code and Codex as harnesses now and others later (#1479). A harness is an agent program such as Claude Code or Codex. An adapter is the crate that reads one harness's files and payloads for the core. A member id is attend's id for a session in any harness: a Claude Code session keeps its session id, and a session of another harness gets a UUID derived from its harness and its native id. The release suite is the set of binaries one release ships: `ways`, `attend`, `attend-chat`, `ways-agent`, `ways-mcp`, `ways-audit`, `way-embed` and, in gen2, `agent-ways-codex`. The base guidance is `hooks/ways/core.md`, which the ways engine prepends to every session.

gen1 keeps several stores where Claude Code puts things, or under Claude's name. Project ways and settings live in `.claude/ways/` and `.claude/ways.yaml`, and attend's project settings and sensor specs in `.claude/attend.yaml` and `.claude/attend/sensors/`. The wrap handoff is one file per project, `.claude/handoff.wrap.md`. The ways engine keeps per-session runtime state in `$XDG_RUNTIME_DIR/claude-sessions/<session id>/`. attend keeps every message, seen-set and drain checkpoint under `$XDG_CACHE_HOME/attend/`. Release binaries live in `$XDG_DATA_HOME/agent-ways/bin/`, and the links in `~/.local/bin` and `~/.claude/bin` point there.

The architecture map (#1504) surveys gen1 and the harness-neutral work and lists each store before and after. It names three decisions that need a record before code: the project root, the move of attend's messages from cache to state, and versioned release paths. Three of its findings drive this record. Two sessions in one project overwrite each other's handoff, because there is one handoff file per project. attend keeps messages in a cache directory although it deletes no message by age (item 2). Codex trusts a hook by a hash of its command as written, and the hash covers neither the file a link reaches nor a binary outside a plugin package.

On 2026-12-15 the operator made `gen2` the branch for this work, unpublished until it works, and said that gen2 may break things and need not keep gen1's data. The map and #1495 had kept `.claude/` as a read fallback and treated the message move as a migration of live data. Both of those protected gen1 data, and the operator's decision removes that reason. The same day the operator answered this record's probes: no fallback, with a standalone migration script and a notice in the base guidance; the state directory for attend's messages; one stable binary path in place of versioned paths; and one generation per host, with the hold lifted on moving the operator's host, north, to gen2 once gen2 is ready.

## Decision

### 1. The project root is `.agents/`

The rule behind this item: `.claude/` in a project and `~/.claude` for the user hold only what Claude Code itself reads and manages, and agent-ways keeps nothing of its own in either. The moves below apply the rule to a project's files, and the handoff leaves the project tree as well.

> Edited 2026-12-15: the operator said "essentially, we retire .claude to whatever claude code wants to manage." The item's moves already followed it; the record now states it as the rule behind them.

- A project's agent-ways files live under `.agents/` at the project root: settings in `.agents/ways.yaml`, project ways in `.agents/ways/`, and project sensor specs in `.agents/attend/sensors/`. attend's project settings, which gen1 kept in `.claude/attend.yaml`, also live under `.agents/`; whether they become a section of `.agents/ways.yaml` or a file of their own is the config decision in #1495.
- Each session writes its wrap handoff to the ways state folder, `$XDG_STATE_HOME/agent-ways/handoffs/<project-key>/<member-id>.md` (`~/.local/state/agent-ways/handoffs/...` where the variable is unset), in folders readable by the user alone. The project key is attend's key of the project the session works in: the root of the directory the session started in, with a managed worktree counted as its main checkout, as attend counts it; outside any project, the start directory itself. Two sessions in one project never overwrite each other, and a session of any harness finds every handoff of its project in one folder (`ways handoff list`), so a Codex session can pick up where a Claude Code session left off. The handoff names its wrap id inside, as today. This file is never written into the project's tree.

  > Edited 2026-12-15: the operator chose "Per-user state folder (Recommended)" and said "I think keeping handoffs in xdg path lets any agent framework pick up where it left off. claude code could run one session then codex could pick it up". The state folder holds every session's handoff, so any harness can pick up another's, and nothing is planted in the project tree; a `.agents/handoffs/` written into a folder also made that folder a gen2 project root. It read: "Each session writes its wrap handoff to `.agents/handoffs/<member-id>.md`, so two sessions in one project never overwrite each other. The handoff names its wrap id inside, as today. Whatever first creates `.agents/handoffs/` also writes a `.gitignore` there that ignores every file in it, so handoffs stay out of the project's history without an edit to the project's own `.gitignore`."
- A project can also hold one shared note, `.agents/handoff.wrap.md`, for whichever agent takes up the work next. A session writes it only when the user asks for a handoff to the next available agent or the project already uses one, and it still writes its own file in the state folder. At session start the core macro looks from the directory the session started in up to the project root, prints the path of the nearest note, and prints none of the note's text.
- The operator said that once an agent has read the note and acted on it, the note is no longer valid, so taking the work claims the note. The author derives how a claim is made, and the other rules below, from those words and from "whoever picks it up first gets to continue".
  - Taking the work claims the note. The agent that continues moves it with `mv -n` to its own handoff path in the state folder, or, when it already has a file there, to a name beside that file that adds the note's wrap id. The claim holds when `mv` succeeds, the note is gone from the project, and the target opens with the note's first line. The first agent to move the note has the work, its text is kept, and later sessions are not offered it. Reading the note claims nothing.
  - When the project already holds a note for different work, the writer leaves it in place, keeps its handoff in its own state file, and tells the user both paths.
  - Each checkout has its own note, and a worktree is a checkout. The lookup at session start stops at the checkout.
  - A session can be offered a note it wrote before a compaction, a clear or a resume. The startup line says that this or another session left the note, and the start skill compares the session part of the note's wrap id with the session's own id.
  - The note stays out of commits. The `.agents/.gitignore` that `ways init` writes ignores it.

  > Edited 2026-12-22: the operator said "we probably should use .agents/handoff.wrap.md - whoever picks it up first gets to continue (not just astra)." and, of the startup macro, that it "should help agents locate a handoff.wrap.md as well" and "not print it out fully but offer the path". The two bullets above are new. The bullet before them ended: "Nothing is written into the project's tree: no `.agents/handoffs/` and no `.gitignore`."
- gen2's binaries read none of `.claude/ways/`, `.claude/ways.yaml`, `.claude/attend.yaml`, `.claude/attend/` or `.claude/handoff.wrap.md`. A project whose files are only there has no project scope in gen2.
- `ways init` creates `.agents/` with an empty `ways.yaml` and `ways/`.
- gen2 ships a migration script, independent of the `ways` binary, that moves a project's agent-ways files from `.claude/` into `.agents/`: `.claude/ways/`, `.claude/ways.yaml`, `.claude/attend/sensors/`, `.claude/attend.yaml` to wherever #1495 puts attend's project settings, and the opt-out markers below. The project's owner runs it once. It leaves gen1's handoff, which is session data, where it is. Because the move lives in a separate script, no gen2 binary carries code that reads `.claude/`. The script's name and where a release puts it are open question 1; this record calls it `<migration script>`.
- The operator asked for a script that moves "ways items". The author widens that to every project file this item moves out of `.claude/`, because gen2 reads none of them from there, and a project whose script moved only its ways would lose its settings and sensor specs in gen2 without a notice.
- Where a destination already exists under `.agents/`, the script replaces it only when the file is byte-identical to the stub `ways init` writes there (`.agents/ways.yaml` and `.agents/ways/_template.md`). A session start runs `ways init`, so those stubs are usually in place before the owner migrates. The script skips any other destination: it reports the source and leaves it in `.claude/`, for the owner to merge by hand. An override flag replaces any destination, for cases such as a clean-slate start, and keeps the file it replaces beside it as `<name>.replaced-<timestamp>`, so the override loses nothing. Keeping that copy is the author's choice.

  > Edited 2026-12-15: the operator said "for an init, if theres anything that already exists, a byte identical guard is probably best, but we should still allow an override - scenarios like a clean slate start etc". It read: "The script never overwrites a file that already exists under `.agents/`. This is the author's default; the operator did not decide what the script does with a file already in place."
- All of agent-ways' own markers in a project live in `.agents/` at the project root: `no-doc-tooling` and `no-adr-tooling`, which gen1 kept in `.claude/`. A hook reads a marker, and names the one to create, at the project root (the nearest directory holding `.agents/`, else the nearest git checkout), so a session started in a subdirectory neither misses the marker nor creates a `.agents/` there, which would make that subdirectory a project root of its own.

  > Edited 2026-12-15: the operator chose "Move all to .agents/ (Recommended)" for the three markers. The item did not name them before.

  > Edited 2026-12-22: nothing reads `no-agents-migration` any more, because the core macro no longer asks to migrate a project away from `AGENTS.md`. The migration script still moves the file where a project has one. It read: "All of agent-ways' own markers in a project live in `.agents/` at the project root: `no-agents-migration`, `no-doc-tooling` and `no-adr-tooling`, which gen1 kept in `.claude/`."
- For a number of gen2 releases, the base guidance carries an instruction for the agent: in a project whose root still holds agent-ways files under `.claude/` that gen2 ignores, the agent tells the user that gen2 reads project files only from `.agents/` and names `<migration script>`. A session start runs `ways init`, which creates `.agents/` before the agent acts, so the test is what remains in `.claude/`, not whether `.agents/` is missing. The core macro makes the test. Checking whether a path exists is not reading it as configuration, so no gen2 binary reads `.claude/`. The release that removes the instruction is open question 2.

  > Edited 2026-12-15: review of #1510 found that the condition never held, because `ways init` at session start creates `.agents/` first. It read: "in a project that holds agent-ways files under `.claude/` and no `.agents/`". The observable for this item changed with it.
- `.claude/` and `.codex/` hold only files their harness reads natively, such as Claude Code's settings and Codex's hook and agent files. Codex reads project skills from `.agents/skills/<name>/SKILL.md` and user skills from `~/.agents/skills/` (#1499), so one project folder serves both Codex's native skills and agent-ways' own files.

### 2. attend's durable data lives in the state directory

attend deletes no message by age: a project's tray lives as long as its project, and only event-lane signals expire (ADR-136). Message history therefore outlives any session, and it must survive a user or a cleanup tool emptying the cache directory.

| Data | Directory | Why there |
|---|---|---|
| Messages, channels and tombstones (`signals/`) | `$XDG_STATE_HOME/attend/signals/` | message history outlives any session, so it must survive an emptied cache |
| Seen-sets and drain checkpoints (`state/`) | `$XDG_STATE_HOME/attend/state/<member-id>.state` | they say which messages a session has had; losing them delivers read messages again |
| Member records | `$XDG_STATE_HOME/attend/members/` | unchanged from ADR-420's registry amendment |
| Leases, heartbeats, instance names, enrollment, keepwarm ledger | `$XDG_CACHE_HOME/attend/` | attend rebuilds them from live sessions |

- The layout inside `signals/` does not change. Only its parent directory does.
- No gen1 data moves. gen2 starts with an empty message store and leaves gen1's `$XDG_CACHE_HOME/attend/signals/` and `state/` where they are.

### 3. Release binaries live at one stable path

> Edited 2026-12-15: the operator chose "Stable path instead" over the drafted versioned paths. It read: each release installed its suite to `$XDG_DATA_HOME/agent-ways/releases/<version>/bin/`, a directory no update changed; hook commands named that versioned path; an update rewrote the hook commands and told the user to review them in Codex's `/hooks`; and the installer kept the current release and the one before it, so a rollback needed no download.

- The release suite installs to one directory, and every update replaces the binaries there in place. There is no directory per release, and the installer keeps no earlier release.
- The operator chose one stable path and named none. The author's lean, which this record takes, is the directory gen1 uses, `$XDG_DATA_HOME/agent-ways/bin/`, inside the application directory that ADR-142 places under `$XDG_DATA_HOME/agent-ways/`. Because gen2 reuses gen1's binary directory, a host cannot hold both generations' binaries, which is one reason a host runs one generation at a time (item 5).
- The links in `~/.local/bin` point into that directory.
- gen2 adds no links to `~/.claude/bin`. This is the author's choice; the operator did not decide it. Code that gen2 inherits from gen1 names those links in two places. `way_embed_in` in `ways-core` looks for `way-embed` in the engine directory and then falls back to `~/.claude/bin/way-embed`. gen1's hook commands and scripts name `${HOME}/.claude/bin/ways`: the hooks in the projected `settings.json`, `hooks/ways/require-ways.sh` and `hooks/ways/check-setup.sh`. gen2 therefore relies on neither path: its code looks for its binaries in the stable directory, and its hook commands name that directory.
- Every hook command that an adapter registers with its harness names the binary by its path in that directory. An update therefore leaves the text of every hook command as it was.
- Codex trusts a hook by a hash of its command text, and the hash does not cover a binary outside a plugin package. A Codex hook that the user trusted once therefore runs whatever an update installs, with no new review in Codex's `/hooks`. Claude Code hooks already behave this way: a changed binary under an unchanged command runs without a review. An update that adds a hook or changes a command's text still produces a new or modified hook, and the adapter's plan tells the user to review it in `/hooks`. Amended 2026-12-17 by ADR-520: Codex 0.178.0 keys each approval by the hook's source, event, group index and handler index, and stores as the trusted value a hash over the event, the matcher and the group holding that handler; for a plugin hook it also hashes every file in the installed plugin.
- A rollback reinstalls the previous version over the current one.

### 4. Decided with these

Each of these is reversible.

- Every store gen2 owns is keyed by attend's member id, and no store path carries a harness name. A harness's own directories, such as `~/.claude/` and `~/.codex/`, are activation targets and not stores. Amended 2026-12-17 by ADR-520: no path segment is chosen by harness kind; an activation base lives under `targets/<key>/`, where the key encodes the target's home path, so a Codex target's key contains `.codex`.
- The ways engine keeps per-session runtime state in `$XDG_RUNTIME_DIR/agent-ways/sessions/<member-id>/`. Where `XDG_RUNTIME_DIR` is unset, the fallback directory drops the harness name the same way.
- Each row of the ways event log and decision log carries `harness` and `member_id`. gen2's readers skip a row without them, so gen1 rows in a shared log are not read.
- An install target is a pair of a harness kind and a directory, and each adapter supplies the plan for its own targets (ADR-420 item 7 states the plan's rules). Amended 2026-12-17 by ADR-520: each adapter supplies a declared activation spec, and one driver in the core plans, applies and withdraws it for every harness.

### 5. gen1 is left in place, and a host runs one generation at a time

- gen2's binaries neither read nor delete a gen1 location this record replaces: `.claude/ways*`, `.claude/attend*`, `.claude/handoff.wrap.md`, `$XDG_CACHE_HOME/attend/signals/` and `state/`, and `$XDG_RUNTIME_DIR/claude-sessions/`. Only the migration script in item 1 moves a project's files, and only when the project's owner runs it.
- Some stores keep their path across the generations, so gen1 and gen2 write the same files: attend's heartbeats, instance names, enrollment and keepwarm ledger under `$XDG_CACHE_HOME/attend/`; attend's build-status marker, `$XDG_STATE_HOME/attend/last-build-status`, which sits inside the directory item 2 makes attend's durable root; attend-chat's state under `$XDG_STATE_HOME/attend-chat/`; the ways engine's state and logs, and attend's sensor state, under `$XDG_STATE_HOME/agent-ways/`; and the user's ways and attend's user config under `$XDG_CONFIG_HOME`. attend's leases and member records exist only in gen2. A Claude Code session's member id equals its session id in both generations, and the binary directory (item 3), the `~/.local/bin` links and a harness's hook registration name one generation at a time. Because gen1 and gen2 would write these shared stores with no agreement between them, a host runs one generation at a time.
- A host switches to gen2 as a whole. The switch replaces gen1's binaries in `$XDG_DATA_HOME/agent-ways/bin/` and the hook registrations, and each gen1 session running on the host restarts on gen2.

## Consequences

### Positive

- A harness other than Claude Code finds a project's agent-ways files in a folder that carries no other harness's name, and Codex already reads that folder for skills.
- An owner moves an existing project with one command, and an agent in an unmigrated project names that command to its user.
- Two sessions in one project keep separate handoffs, and a wrap in one no longer erases the other's.
- Emptying the cache directory costs attend nothing it cannot rebuild: unread messages stay unread and read ones are not delivered again.
- An update asks a Codex user for no review unless it adds or changes a hook, and it takes the disk of one release.
- gen2's binaries carry no code that reads, converts or reconciles gen1 locations.

### Negative

- Every existing project loses its project ways, settings and sensor specs in gen2 until its owner runs the migration script. A project that skips it runs with user-scope ways only.
- A Codex user's trust in a hook covers every later release, so an update changes what a trusted Codex hook runs without the user seeing it.
- A rollback needs the previous version's download or a build from source.
- A session that runs while an update replaces the binaries runs the new binaries at its next hook.
- The state directory grows with message history until projects are reaped, and a user who wants it gone deletes it deliberately.
- A host cannot run gen1 and gen2 sessions side by side, so switching a host restarts the gen1 sessions on it.
- The base guidance carries a migration notice for some releases, which every session pays for in context.

### Neutral

- ADR-420 item 7 named an immutable release path in hook commands; this record replaces that rule, and ADR-420 carries a dated note at the passage. ADR-418's wrap and boundary read the handoff at the path item 1 changes for gen2, and ADR-142's layout gains attend's state directory; each carries a dated note at the passage.
- Following from the rule in item 1, and not decided here: gen2's activation drops the `~/.claude/hooks/ways` projection and the `~/.claude/bin` links (item 3 already adds none of the latter), while what Claude Code consumes stays: the `settings.json` merge of hooks and permissions, skills, agents, commands and the mod plugins. The record that changes activation decides how.
- The project settings schema, continuity policy, the attend MCP server and the details of skills projection are decided elsewhere: #1495, #1501, ADR-420 item 8 and #1499.

## Alternatives Considered

- **`.claude/` as a read fallback, with an explicit choice when both files exist.** The lean of #1495 and rule 5 of #1504. Not chosen: it keeps two read paths and a conflict rule to protect gen1 data that the operator called disposable, and it keeps a Claude-named folder as an input of a harness-neutral core.
- **The owner moves the files by hand with `git mv`, and a helper prints the commands.** The draft's plan. Not chosen: the operator asked for a standalone migration script and a notice in the base guidance, so an unmigrated project is found and fixed without the owner reading release notes.
- **A folder named for the product, such as `.agent-ways/`.** Weighed in #1495 before Codex's own paths were known. Not chosen: Codex already reads `.agents/skills/`, and one folder that holds both a harness's native skills and agent-ways' files is one folder fewer at the project root.
- **One handoff per project, as gen1 has.** Not chosen: two sessions in one project overwrite each other's handoff.
- **One handoff per session in `.agents/handoffs/`, ignored by git.** The record's first text for item 1. Not chosen: the operator chose the per-user state folder, where a session of any harness picks up another's handoff, and a `.agents/handoffs/` written into a folder made that folder a gen2 project root.
- **Messages in the cache directory, as gen1 has.** Not chosen: the cache directory is meant to be safe to delete, and attend's message history outlives any session (item 2).
- **Everything attend writes in the state directory, leases included.** Not chosen: leases, heartbeats and instance names are rebuilt from live sessions, and a lease that survives a cleared cache only describes a session that may be gone.
- **Migrating gen1's messages and handoffs into gen2's locations.** The map's plan before the operator's decision. Not chosen: the operator said gen1 data may be lost, and a migration is code gen2 would carry for data nobody needs.
- **Versioned release paths that hook commands name, with the previous release kept for rollback.** The draft's lean, and ADR-420 item 7's rule. Not chosen: the operator chose one stable path. Versioned paths would have asked every Codex user for a review after every update and kept a second copy of the suite on disk.
- **A Codex plugin package that carries the binaries.** Codex's trust hash covers the files a plugin bundles, so a changed binary inside a package also asks for review (#1475). It remains an activation option under ADR-420 item 7. This record decides where the binaries outside any package live.
- **gen1 and gen2 sessions side by side on one host.** Not chosen: the stores in item 5 are shared by path, and nobody has tested whether two generations writing them corrupt each other. The operator chose one generation per host.

## Open questions

1. **The migration script's name and place.** What `<migration script>` is called, and where a release puts it so that a user runs it without gen2's binaries on `PATH`, is decided with the script.
2. **How long the base guidance carries the notice.** The number of gen2 releases that carry the migration notice is decided at release time.

## References

- ADR-420 — item 7: targets with a harness kind and the adapter's activation plan; this record replaces its rule that a hook command names an immutable release path. Item 4, as amended: the member registry and the binding of a member id to its first origin kept under attend's state directory.
- ADR-142 — the XDG layout this record extends: the application in the data directory, durable session data in the state directory, and derived files that are safe to delete in the cache directory.
- ADR-184 — installation apart from activation, and targets as the unit of activation.
- ADR-136 — no message is deleted by age; a project's tray is reaped when its project is gone, and, as amended, an event-lane signal is dropped unread once it expires.
- ADR-418 — the wrap and its handoff, which the boundary judge reads.
- ADR-520 — amends this record's statements on Codex hook trust, on store paths that encode a harness home, and on who supplies a target's activation plan.
