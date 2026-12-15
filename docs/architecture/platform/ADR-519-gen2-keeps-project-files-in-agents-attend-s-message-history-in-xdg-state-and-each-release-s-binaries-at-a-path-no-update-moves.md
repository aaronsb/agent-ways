---
contract: adr/v1
kind: decision
verb: change
capability: [install, config, attend]
basis:
  - operator: aaronsb
    level: guided
    said: it's essentially a next generation of ways and attend, which is a big deal, and we won't publish it as the cannonical agent-ways until we have it working
    via: '#codex-poc and the Claude Code session, 2026-12-15; names gen2 and its publication point, which sets when items 1 and 3 become one-way'
  - operator: aaronsb
    level: directed
    said: for the most part claude code is sufficiently competent without agent ways, because the repo itself is available to agents working on it
    via: '#codex-poc and the Claude Code session, 2026-12-15; with the next entry, the clean break from gen1'
  - operator: aaronsb
    level: directed
    said: so if we break it, that's fine. also, I'm not at all worried about loosing old data from gen1
    via: '#codex-poc and the Claude Code session, 2026-12-15; no migration of gen1 data and no reads of gen1 locations (items 1, 2 and 5)'
  - evidence: '#1504, the architecture map of agent-ways before and after harness neutrality, from four read-only surveys of main and dev/codex-parity at b8dafe96 on 2026-12-15: its storage table lists each store before and after, and it names the project root, the message move from cache to state, and versioned release paths as decisions that need a record before code'
  - evidence: 'plugins/attend/hooks/boundary.ts:45 on gen2 at b8dafe96, `HANDOFF_FILE = ''.claude/handoff.wrap.md''`: one handoff file per project, so two sessions in one project overwrite each other''s handoff (#1504, drift found)'
  - evidence: 'tools/attend-presence/src/cache.rs `dir()` on gen2 at b8dafe96: attend''s root is `$XDG_CACHE_HOME/attend`, and the message store (`signals/`) and seen-sets (`state/`) sit beneath it, although ADR-136 deletes no message by age'
  - evidence: 'on gen2 at b8dafe96: tools/ways-core/src/paths.rs:255 reads project ways from `<project>/.claude/ways`, tools/ways-core/src/config.rs reads project settings from `.claude/ways.yaml`, tools/attend-config/src/lib.rs:48 reads attend''s project overlay from `.claude/attend.yaml`, and tools/ways-cli/src/session.rs:39 keeps runtime state in `$XDG_RUNTIME_DIR/claude-sessions`'
  - evidence: '#1499, reported by the Codex session (Astra) from codex-cli 0.177.4 and its skills documentation: Codex reads project skills from `.agents/skills/<name>/SKILL.md`, scanned from the working directory up to the repository root, and user skills from `~/.agents/skills`'
  - evidence: 'observed by the Codex session on codex-cli 0.177.4 in a disposable CODEX_HOME, 2026-12-14 (#1475, ADR-420 basis): retargeting a hook''s symlink left its trust hash unchanged and changing the command path changed it; editing a script bundled in a plugin changed the hash, and the Codex session concluded that a binary outside the package is not covered by it'
  - evidence: 'measured on the operator''s host, 2026-12-15: `du -sh` of the installed release''s bin/ directory (linux-x86_64 suite) reports 49M'
  - standard: 'XDG Base Directory specification: $XDG_STATE_HOME holds data that should persist between restarts; $XDG_CACHE_HOME holds non-essential data files'
  - precedent: ADR-420
  - precedent: ADR-142
  - precedent: ADR-184
  - precedent: ADR-136
agent:
  name: Claude
  model: claude-opus-5-5
observable:
  - 'run: `ways init` in an empty directory creates `.agents/ways.yaml` and `.agents/ways/`, and creates nothing under `.claude/`'
  - 'see: in a project that holds `.claude/ways/` and no `.agents/`, a gen2 session gets no project ways, and after `git mv .claude/ways .agents/ways` it gets them'
  - 'see: two sessions in one project each run a wrap, and `.agents/handoffs/` holds two files, one per member id, each with its own wrap id; `git status` lists neither'
  - 'run: with unread messages pending, delete `$XDG_CACHE_HOME/attend`; `attend message inbox` still lists the same unread messages, no read message is delivered again, and each session reappears in `attend peer list` after its next hook'
  - 'run: two updates in a row leave exactly two directories under `$XDG_DATA_HOME/agent-ways/releases/`; `~/.local/bin/attend` resolves into the newer one, and every hook command in each enabled target names a binary inside it'
  - 'see: after an update, a Codex target''s hooks show as modified in Codex''s `/hooks`, and the update''s output told the user to review them there'
  - 'see: after a gen2 session sends and reads messages and wraps, gen1''s `$XDG_CACHE_HOME/attend/signals/`, `$XDG_RUNTIME_DIR/claude-sessions/` and `.claude/handoff.wrap.md` are unchanged'
status: proposed
date: 2026-12-15
deciders:
  - aaronsb
related: [ADR-136, ADR-142, ADR-184, ADR-418, ADR-420]
---

# ADR-519: gen2 keeps project files in .agents, attend's message history in XDG state, and each release's binaries at a path no update moves

## Summary

- **Decided:** gen2, the next generation of ways and attend, decides three locations. First, a project's agent-ways files live in one folder at the project root, `.agents/`: settings in `.agents/ways.yaml`, project ways in `.agents/ways/`, project sensor specs in `.agents/attend/sensors/`, and one handoff per session in `.agents/handoffs/<member-id>.md`, which git ignores. gen2 reads none of these from `.claude/`. Second, attend keeps the data it must not lose (messages, seen-sets and drain checkpoints) under `$XDG_STATE_HOME/attend/`, and keeps under `$XDG_CACHE_HOME/attend/` only what it rebuilds from live sessions. Third, each release's binaries install to `$XDG_DATA_HOME/agent-ways/releases/<version>/bin/`, a directory no update changes; the `~/.local/bin` links point at the current release, every harness hook command names the versioned path, and the installer keeps the current release and the one before it. With these, every store gen2 owns is keyed by attend's member id and no store path carries a harness name. gen2 migrates no gen1 data, reads no gen1 location, and deletes nothing gen1 wrote.
- **Trades away:** An existing project has no project ways, settings, sensor specs or handoff in gen2 until its owner moves the files into `.agents/`, once, by hand. A Codex user reviews the agent-ways hooks in Codex's `/hooks` after every update, because every update changes the path the hooks name. Each kept release costs disk, about 49 MB for the linux-x86_64 suite on the operator's host. gen1's messages, handoffs and session state stay on disk where gen1 left them, and gen2 never shows them. The record forecloses a `.claude/` fallback and any migration of gen1 data.
- **One-way?** Not yet. gen2 is unpublished and gen1's data is disposable, so each decision here can be reversed in one session until gen2 becomes the canonical agent-ways. Publication is the point where the `.agents/` layout (item 1) and the versioned release path (item 3) become one-way for users: projects commit the layout to their repositories, and installs in the field hold hook registrations that name versioned paths. The state location (item 2) stays reversible after publication, at the cost of a migration of live data.
- **Probes:**
  - *Confident (agents-root):* You said gen2 may break things and need not keep gen1's data. Should gen2 read a project's ways, settings, sensor specs and handoffs only from `.agents/`, with no fallback to `.claude/`? The concern is that projects commit this layout once gen2 is published, so it is hard to change later. For it: one place to read, no rule for two files that disagree, and Codex already reads skills from `.agents/skills/` (#1499). Against it: each existing project loses its project ways and settings in gen2 until its owner runs `git mv`, and #1495 and #1504 had leaned toward a fallback. Lean: yes, no fallback.
  - *Confident (state-store):* attend never deletes a message nobody has marked. Should it keep its messages, seen-sets and drain checkpoints in the state directory, which no tool treats as disposable, rather than the cache directory, which a user or a cleanup tool may empty at any time? For it: emptying the cache no longer loses unread messages or delivers read ones again. Against it: the state directory grows until a project's messages are reaped, and a user who wants the space back deletes it on purpose. Lean: yes.
  - *Not confident (versioned-releases):* Codex trusts a hook by the exact text of its command, so gen2's hooks name a path that belongs to one release. Is it fine that a Codex user reviews the hooks again after every update, and that the install keeps two releases on disk so a rollback needs no download? For it: an update can never change what a trusted hook runs without the user seeing it. Against it: a review after each update, and about 49 MB of disk for the extra release. Lean: yes, keep two.
- **Inversion:** At one end, gen2 carries gen1 forward: it reads every gen1 location, migrates gen1's data, and keeps Claude-named paths for compatibility. At the other end, gen2 shares nothing with gen1 and offers no way across. This record sits near the second end. gen2 reads and migrates nothing, and the only way across is the owner's own `git mv` of a project's files.

## Context

Terms used here. gen1 is agent-ways as published from `main`, built for Claude Code. gen2 is its next generation on the `gen2` branch: ways and attend over a harness-neutral core, with Claude Code and Codex as harnesses now and others later (#1479). A harness is an agent program such as Claude Code or Codex. An adapter is the crate that reads one harness's files and payloads for the core. A member id is attend's id for a session in any harness: a Claude Code session keeps its session id, and a session of another harness gets a UUID derived from its harness and its native id. The release suite is the set of binaries one release ships: `ways`, `attend`, `attend-chat`, `ways-agent`, `ways-mcp`, `ways-audit`, `way-embed` and, in gen2, `agent-ways-codex`.

gen1 keeps several stores where Claude Code puts things, or under Claude's name. Project ways and settings live in `.claude/ways/` and `.claude/ways.yaml`, and attend's project settings and sensor specs in `.claude/attend.yaml` and `.claude/attend/sensors/`. The wrap handoff is one file per project, `.claude/handoff.wrap.md`. The ways engine keeps per-session runtime state in `$XDG_RUNTIME_DIR/claude-sessions/<session id>/`. attend keeps every message, seen-set and drain checkpoint under `$XDG_CACHE_HOME/attend/`. Release binaries live in `$XDG_DATA_HOME/agent-ways/bin/`, and the links in `~/.local/bin` and `~/.claude/bin` point there.

The architecture map (#1504) surveys gen1 and the harness-neutral work and lists each store before and after. It names three decisions that need a record before code: the project root, the move of attend's messages from cache to state, and versioned release paths. Three of its findings drive this record. Two sessions in one project overwrite each other's handoff, because there is one handoff file per project. attend keeps messages in a cache directory although its policy keeps them forever. Codex trusts a hook by a hash of its command as written, so a link that an update retargets changes what a trusted hook runs without a review.

On 2026-12-15 the operator made `gen2` the branch for this work, unpublished until it works, and said that gen2 may break things and need not keep gen1's data. The map and #1495 had kept `.claude/` as a read fallback and treated the message move as a migration of live data. Both of those protected gen1 data, and the operator's decision removes that reason.

## Decision

### 1. The project root is `.agents/`

- A project's agent-ways files live under `.agents/` at the project root: settings in `.agents/ways.yaml`, project ways in `.agents/ways/`, and project sensor specs in `.agents/attend/sensors/`. attend's project settings, which gen1 kept in `.claude/attend.yaml`, also live under `.agents/`; whether they become a section of `.agents/ways.yaml` or a file of their own is the config decision in #1495.
- Each session writes its wrap handoff to `.agents/handoffs/<member-id>.md`, so two sessions in one project never overwrite each other. The handoff names its wrap id inside, as today. Whatever first creates `.agents/handoffs/` also writes a `.gitignore` there that ignores every file in it, so handoffs stay out of the project's history without an edit to the project's own `.gitignore`.
- gen2 reads none of `.claude/ways/`, `.claude/ways.yaml`, `.claude/attend.yaml`, `.claude/attend/` or `.claude/handoff.wrap.md`. A project whose files are only there has no project scope in gen2.
- `ways init` creates `.agents/` with an empty `ways.yaml` and `ways/`. A project moves its existing files with a one-time `git mv` that its owner runs. A helper may print the commands for a given project; gen2 never moves, copies or reads the old files at runtime.
- `.claude/` and `.codex/` hold only files their harness reads natively, such as Claude Code's settings and Codex's hook and agent files. Codex reads project skills from `.agents/skills/<name>/SKILL.md` and user skills from `~/.agents/skills/` (#1499), so one project folder serves both Codex's native skills and agent-ways' own files.

### 2. attend's durable data lives in the state directory

| Data | Directory | Why there |
|---|---|---|
| Messages, channels and tombstones (`signals/`) | `$XDG_STATE_HOME/attend/signals/` | a message nobody marked is never deleted, so it must survive an emptied cache |
| Seen-sets and drain checkpoints (`state/`) | `$XDG_STATE_HOME/attend/state/<member-id>.state` | they say which messages a session has had; losing them delivers read messages again |
| Member records | `$XDG_STATE_HOME/attend/members/` | unchanged from ADR-420's registry amendment |
| Leases, heartbeats, instance names, enrollment, keepwarm ledger | `$XDG_CACHE_HOME/attend/` | attend rebuilds them from live sessions |

- The layout inside `signals/` does not change. Only its parent directory does.
- No gen1 data moves. gen2 starts with an empty message store and leaves gen1's `$XDG_CACHE_HOME/attend/signals/` and `state/` where they are.

### 3. Release binaries live at a path no update moves

- Each release installs its suite to `$XDG_DATA_HOME/agent-ways/releases/<version>/bin/`. A build from source names its directory by the version and the commit, so two different builds never share a path. The installer builds or unpacks into a temporary directory and renames it into place, so the final path never holds a partial release, and it never writes into a release directory that exists.
- The links in `~/.local/bin` point at the current release. gen2 adds no links to `~/.claude/bin`.
- Every hook command that an adapter registers with its harness names the binary by its versioned path, never by a link. Codex trusts a hook by a hash of its command text, so a hook command that named a link would run new code under an old trust when an update moved the link.
- An update that changes the path rewrites each enabled target's hook commands and tells the user to review the harness's hooks again, naming where: `/hooks` in Codex. The installer never writes a harness's trust record.
- After a successful update the installer keeps the current release and the previous one, and removes older release directories. It keeps any older directory that an enabled target's hook configuration still names. A rollback relinks `~/.local/bin` to the previous release and rewrites the hook commands to its path, with no download.

### 4. Decided with these

Each of these is reversible.

- Every store gen2 owns is keyed by attend's member id, and no store path carries a harness name. A harness's own directories, such as `~/.claude/` and `~/.codex/`, are activation targets and not stores.
- The ways engine keeps per-session runtime state in `$XDG_RUNTIME_DIR/agent-ways/sessions/<member-id>/`. Where `XDG_RUNTIME_DIR` is unset, the fallback directory drops the harness name the same way.
- Each row of the ways event log and decision log carries `harness` and `member_id`. gen2's readers skip a row without them, so gen1 rows in a shared log are not read.
- An install target is a pair of a harness kind and a directory, and each adapter supplies the plan for its own targets (ADR-420 item 7 states the plan's rules).

### 5. gen1 is left in place

- gen2 neither reads nor deletes a gen1 location this record replaces: `.claude/ways*`, `.claude/attend*`, `.claude/handoff.wrap.md`, `$XDG_CACHE_HOME/attend/signals/` and `state/`, `$XDG_RUNTIME_DIR/claude-sessions/`, and `$XDG_DATA_HOME/agent-ways/bin/`. A host can hold the data of both generations, and neither generation's data there is changed by the other.
- Stores whose path this record keeps, such as attend's leases under the cache directory and the ways state under `$XDG_STATE_HOME/agent-ways/`, are shared by path between the generations. Open question 1 covers them.

## Consequences

### Positive

- A harness other than Claude Code finds a project's agent-ways files in a folder that carries no other harness's name, and Codex already reads that folder for skills.
- Two sessions in one project keep separate handoffs, and a wrap in one no longer erases the other's.
- Emptying the cache directory costs attend nothing it cannot rebuild: unread messages stay unread and read ones are not delivered again.
- An update cannot change what a trusted Codex hook runs without the user's review, and a rollback needs no download.
- gen2 carries no code that reads, converts or reconciles gen1 locations.

### Negative

- Every existing project loses its project ways, settings and sensor specs in gen2 until its owner moves them. A project that skips the move runs with user-scope ways only.
- A Codex user reviews the agent-ways hooks after every update. A user who skips the review runs without them, since Codex does not run an untrusted or modified hook.
- Two releases take about twice the disk of one, about 49 MB more for the linux-x86_64 suite on the operator's host.
- A session that started before the last two updates may run hooks whose release directory was removed, unless an enabled target still names it.
- The state directory grows with message history until projects are reaped, and a user who wants it gone deletes it deliberately.

### Neutral

- The handoff path changes the file that ADR-418's wrap and boundary read. When this record is accepted, ADR-418 and ADR-142 get dated notes at the passages it changes for gen2.
- The project settings schema, continuity policy, the attend MCP server and the details of skills projection are decided elsewhere: #1495, #1501, ADR-420 item 8 and #1499.

## Alternatives Considered

- **`.claude/` as a read fallback, with an explicit choice when both files exist.** The lean of #1495 and rule 5 of #1504. Not chosen: it keeps two read paths and a conflict rule to protect gen1 data that the operator called disposable, and it keeps a Claude-named folder as an input of a harness-neutral core.
- **A folder named for the product, such as `.agent-ways/`.** Weighed in #1495 before Codex's own paths were known. Not chosen: Codex already reads `.agents/skills/`, and one folder that holds both a harness's native skills and agent-ways' files is one folder fewer at the project root.
- **One handoff per project, as gen1 has.** Not chosen: two sessions in one project overwrite each other's handoff.
- **Messages in the cache directory, as gen1 has.** Not chosen: the cache directory is meant to be safe to delete, and attend's messages are kept forever by policy.
- **Everything attend writes in the state directory, leases included.** Not chosen: leases, heartbeats and instance names are rebuilt from live sessions, and a lease that survives a cleared cache only describes a session that may be gone.
- **Migrating gen1's messages and handoffs into gen2's locations.** The map's plan before the operator's decision. Not chosen: the operator said gen1 data may be lost, and a migration is code gen2 would carry for data nobody needs.
- **Hook commands that name a stable link, such as `~/.local/bin/attend`.** Not chosen: Codex's trust hash covers the command text and not the file a link reaches, so an update would change a trusted hook's code with no review.
- **Versioned paths that keep only the current release.** Not chosen: a rollback would need a download, and a session started just before an update would lose its hooks at once.
- **A Codex plugin package that carries the binaries.** Codex's trust hash covers the files a plugin bundles, so a changed binary inside a package also asks for review (#1475). It remains an activation option under ADR-420 item 7. This record decides where the binaries outside any package live.

## Open questions

1. **Running both generations on one host.** The stores whose paths this record keeps (attend's leases, heartbeats, instance names and enrollment under the cache directory, the member records, and the ways state and logs under `$XDG_STATE_HOME/agent-ways/`) are shared by path, and a Claude Code session's member id equals its session id in both generations. The `~/.local/bin` links and a harness's hook registration name one generation at a time. Whether a gen1 session and a gen2 session can run side by side without corrupting the shared stores is not known. Until it is tested, a host runs one generation's sessions at a time.
2. **The app directory.** In gen1, `$XDG_DATA_HOME/agent-ways` is a git clone of the source, and gen2 puts `releases/` beneath it. Where gen2 keeps its source relative to `releases/` is not decided here.
3. **Codex trust after a rollback.** Whether Codex treats a return to a command it trusted before as trusted, or as modified, has not been observed.

## References

- ADR-420 — item 7: targets with a harness kind, the adapter's activation plan, and hook commands that name an immutable release path because Codex trusts a hook by its command text. Item 4, as amended: the member registry and the binding of a member id to its first origin kept under attend's state directory.
- ADR-142 — the XDG layout this record extends: the application in the data directory, durable session data in the state directory, and derived files that are safe to delete in the cache directory.
- ADR-184 — installation apart from activation, and targets as the unit of activation.
- ADR-136 — no message is deleted by age.
- ADR-418 — the wrap and its handoff, which the boundary judge reads.
