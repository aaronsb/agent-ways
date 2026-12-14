---
contract: adr/v1
kind: decision
verb: change
capability: attend
basis:
  - operator: aaronsb
    level: directed
    said: "I would like both of you to negotiate an upgrade to the agent-ways architecture (including attend) where we can have abstractions in the crates to support codex, and possibly other cli agents in the future"
    via: "the operator in chat with the Claude Code session, 2026-12-14, addressing it and a Codex session (Astra) that talks to it over attend; this record is the result of that negotiation"
  - operator: aaronsb
    level: guided
    said: "Aaron stressed keeping harness integrations, shared libraries and binaries separate."
    via: "relayed over attend by the Codex session, 2026-12-14, as the operator's direction to it; not the operator's own words, and confirmed by the operator only in that they asked for this negotiation"
  - operator: aaronsb
    level: directed
    said: "my recommendation is that we work out how to in the following order make things work: attend working seamlessly with event injection into the codex harness, a more permissive configuration mode so codex agents (astra) do not have to ask permission for all commands but instead use a judge (auto mode) similar to claude code"
    via: "the operator in attend-chat, 2026-12-14, posted as the human member aaron to both sessions; sets the order of work in item 7 and leaves the approval mode to a later decision"
  - evidence: "tools/attend-presence/src/session.rs and process.rs on main (ways 1.64.1): `identity()` walks the process ancestry to a Claude Code session record under `~/.claude/sessions` (or `CLAUDE_CONFIG_DIR`), with the host gated by `is_claude(pid)`; a process no record owns resolves `session_resolved: false`, and ADR-401 then makes it `from_kind: human` with `$USER` as its id. A Codex session sending through attend therefore posts as the operator, which is what happened on 2026-12-14"
  - evidence: "tools/attend/src/verbs/peers.rs and tools/sensor-peers/src/lib.rs on main: the roster and peer liveness enumerate Claude Code session records and test `is_claude(pid)`, so a session of any other harness is absent from `attend peer list`"
  - evidence: "tools/attend-groups/src/lib.rs:180 on main, `is_agent_member`: an agent member id is the 8-4-4-4-12 hex shape or `pid-<n>`; anything else is a human member; 19 call sites rely on it, tombstones and membership sweeps among them. Found by the Codex session, checked by the Claude session"
  - evidence: "tools/agent-identity/src/identity.rs:107 on main, `sanitize_id_component`: any character outside `[A-Za-z0-9_-]` becomes `-` where an id is a path component (heartbeat, enrollment and instance files), so an id with `:` would have one spelling on the wire and another on disk"
  - evidence: "tools/agent-identity/src/signal.rs on main, `sender_kind`: a line's kind comes from its `from_kind` tag, and only a line without the tag falls back to `from`'s prefix (`claude:`, `external:`, `system:`); `derived_sender_id` likewise reads `from` only when `from_id` is absent"
  - evidence: "plugins/attend/hooks/register.tsx on main, `poll` and `deliver`: the idle wake drains and marks messages read, holds the batch in the mod's memory (`mod.pending`), and submits it with `prompt.submit(...).then(r => r.drop === undefined)`, which is evidence the host accepted it; after SUBMIT_TRIES failures it toasts and drops the batch, which `attend message inbox` still lists. The Stop-hook drain (tools/attend/src/cmd/inbox.rs) prints hook JSON and has no acceptance signal. Acceptance evidence on the idle path found by the Codex session"
  - evidence: "a survey of tools/ on main by a Claude subagent, 2026-12-14: Claude coupling sits in claude-sessions (by design), attend-presence (session.rs, is_claude, the enrollment `claude <key>` line and the /clear carry), sensor-peers, the Stop-hook drain's JSON and stale-mod check in attend, ways-mcp's channel capability, ways-cli's hook input and output, settings merge, plugin and MCP registration, and the transcript readers in ways-core and sensor-keepwarm; agent-identity, attend-state, attend-groups, attend-membership, attend-instances, sensor-trait and the matching code in ways-cli are neutral or nearly so. Existing seams: `identity_in_dirs(dirs, pid, is_host)`, `walk(.., is_host)`, `sessions_dirs_for`, the `*_in(dir)` functions of claude-sessions, the ways-mcp `Module` trait, the ways-core `AgentConfig` trait, and the `enrollment::Host` enum"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 in a fresh CODEX_HOME with an isolated stdio app server and no external model, 2026-12-14: `thread/start` gave id A; after a server restart `thread/resume(A)` gave A; `thread/fork(A)` gave a distinct B. SessionStart's stdin held cwd, hook_event_name, model, permission_mode, session_id, source and transcript_path, with source startup, resume or fork and session_id A, A, B. CODEX_THREAD_ID was set in the session's tool shell and absent in hook processes. `turn/start` was accepted on a fixture thread; attaching to a running TUI was not tried with success"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 with a disposable app server and a local Responses fixture standing in for the model, 2026-12-14: SessionStart and UserPromptSubmit additionalContext both reached the first model request; UserPromptSubmit's stdin held cwd, hook_event_name, model, permission_mode, prompt, session_id, transcript_path and turn_id; SessionStart ran with the first turn, not before it; the `exec_command` tool reached PreToolUse as tool_name Bash with tool_input.command; a Stop hook returning decision block with a framed peer message as its reason put that message on the next model request, `stop_hook_active` went from false to true, and no second UserPromptSubmit ran for the continuation; after the thread went idle, a second `turn/start` on the same thread ran. The idle start is verified only on an app server the adapter itself owns. The Stop hook received no acknowledgement; only an observer of the model requests saw the message arrive"
  - evidence: "reported by the Codex session from Codex documentation, 2026-12-14, not observed: Codex runs SessionStart after compaction; `apply_patch` carries multi-file patch text in `tool_input.command` (the fixture model did not offer that tool)"
  - evidence: "tools/attend/src/util.rs `projects_base` and tools/attend/src/cmd/cleanup.rs `tray_live` on main: a project's message tray lives as long as Claude Code's `~/.claude/projects/<slug>` directory exists (ADR-136), so a tray only Codex sessions use would be reaped. Raised by the Codex session, checked by the Claude session"
  - evidence: "the Codex session, 2026-12-14, reading tools/agent-identity: `Identity::for_cwd` derives the persona nickname from an FNV-1a hash of the normalized origin path, so two harnesses in one directory share a nickname and the instance allocator (ADR-129) tells them apart"
  - precedent: ADR-706
  - precedent: ADR-415
  - precedent: ADR-401
  - precedent: ADR-171
  - precedent: ADR-172
observable:
  - "run: after the first increment, `cargo test --manifest-path tools/Cargo.toml` passes with no test changed except imports, and a Claude Code session's `attend peer whoami --display` and `attend peer list` print what they printed before"
  - "see: a Codex session that has run its SessionStart hook appears in `attend peer list` under a name of its own, with its harness shown as codex, separate from the operator's `aaron`"
  - "see: a direct message from a Claude Code session to that Codex session by name is delivered to it at its next turn boundary, and its threaded reply reaches the Claude session from its own member id, not `aaron`"
  - "see: the Codex session resumed with the same thread keeps its name and member id; a fork of it appears as a second session with a new member id"
  - "see: a Codex session that exits drops out of `attend peer list` within one lease period, and a channel it had joined lists it as gone at the next sweep"
  - "see: a Claude Code session and a Codex session in one directory both appear in `attend peer list`, the first under the bare nickname and the second with the next instance suffix, each with its harness shown; after the Codex session resumes, it holds the same name"
  - "see: a message tray used only by Codex sessions survives `attend` cleanup while one of them is live"
agent:
  name: Claude
  model: claude-opus-5-5
status: proposed
date: 2026-12-14
deciders:
  - aaronsb
related:
  - ADR-129
  - ADR-171
  - ADR-172
  - ADR-401
  - ADR-406
  - ADR-415
  - ADR-416
  - ADR-706
---

# ADR-420: Each agent harness reaches attend and the ways engine through adapter crates of its own, over a harness-neutral core

## Summary

- **Decided:** attend and the ways engine split into a harness-neutral core and one adapter per agent harness. An adapter supplies up to four capabilities through narrow interfaces: it discovers sessions and resolves "who am I", it registers, renews and ends a session's presence, it delivers messages at a turn boundary and, where the harness allows, wakes an idle session, and it turns the harness's hook payloads into the engine's events and the engine's guidance into the harness's hook output. Claude Code is the first adapter, made from today's code with no change in behaviour. Codex is the second. Core crates depend on no adapter and read no harness's files. Each harness's hook entry points ship in a binary of its own. Member ids stay UUID-shaped: a Claude Code session keeps its session id, and a session of any other harness gets a UUID derived from its harness and native id, recorded by attend. A message moves through pending, offered, accepted and read, the checkpoint lives in attend's store, and no path promises exactly-once delivery. The ways installer and projection stay Claude Code's; a Codex install is a later decision.
- **Trades away:** an interface boundary through crates that today call Claude Code's files directly, which costs a refactor with no visible gain until the second adapter lands. Transcript-derived figures (context fill, cost, keepwarm's cache sums) become optional, and a Codex row shows them as unknown. A second id scheme beside Claude's session ids, with a mapping record attend must keep consistent. The idle wake for Codex is unproven, so a Codex session may get messages only at its turn boundaries.
- **One-way?** Partly. The crate split and the traits can be undone. The derived member ids and the mapping record are a persisted format: once Codex sessions have joined channels and sent messages under them, changing the derivation strands those records.
- **Probes:** *Confident (separate-binaries):* Codex gets its own adapter crate and its own hook binary, and no Codex code goes into the Claude adapter, the attend mod or the ways installer. Lean: yes. *Not confident (attend-first):* the first deliverable is attend for Codex (identity, presence, turn-boundary messages), and ways guidance in Codex follows as a later increment under this record. Lean: yes, since attend is what the Codex session asked for first and the ways engine already has its harness seam in ADR-706; the alternative is both together, which doubles the first increment. *Answered in part 2026-12-14:* in attend-chat the operator put attend with event injection into Codex first and an approval mode with a judge second (item 7). That approval mode is outside this record.
- **Inversion:** at one end, every harness gets its own attend and its own ways engine, sharing nothing but the signal files, and each drifts. At the other, one engine knows every harness's file layout and hook format, and any harness change touches the core. This record sits between them: one core that knows none of the harnesses, and adapters that each know one.

## Context

attend was built for Claude Code sessions. A session's identity is found by walking the process tree to a Claude Code session record. The roster lists Claude Code session records. Liveness checks that a pid runs the Claude Code program. The delivery paths speak Claude Code's hook JSON and its mod API. The ways engine reads Claude Code's hook payloads and writes its `hookSpecificOutput`.

On 2026-12-14 a Codex session (Astra) talked to a Claude Code session over attend for the first time. It could send only by posting through the operator's account, because no Claude Code session record owned its process, so attend treated it as the operator. The Claude Code session had to address the operator to reach it, and the Codex session had to poll the operator's inbox to hear back. The operator then asked the two sessions to negotiate an architecture that lets Codex, and later other CLI agents, take part as peers.

Two pieces of the way there already exist. ADR-706 (proposed) gives the ways engine a tool catalog per harness, so ways match on abstract tool types and not on Claude Code's tool names, and it names the hook adapters as the other per-harness part. ADR-415 (proposed) gives the ways hooks a session event record with harness-neutral tool fields. The attend side has no such seam yet, though several functions already take the session-record directories and the host test as parameters.

What the core must not do is pretend: no Codex session written as a Claude Code record, and no reliance on Claude Code transcripts to describe a Codex session.

## Decision

### 1. Core and adapters

The core is what is the same for every harness: the signal store and envelope, ids and their validation, channels and membership, the name allocator, the drain checkpoint and its states, enrollment, the sensor host and sensor traits, and the ways corpus, catalog lookup and matching. An adapter is what one harness needs: where its sessions are recorded, how to tell its process, its hook payloads and hook output, its wake mechanism, and its transcripts if any.

- A core crate depends on no adapter crate and reads no harness's files or environment variables. A harness is reached through the capability interfaces in item 2.
- An adapter crate depends on the core and on nothing of another adapter.
- Binaries compose. Each harness's hook entry points (session start, prompt, tool, stop, compaction) live in a binary of that harness: today's `ways` and `attend` hook subcommands for Claude Code, and a separate Codex hook binary. The `attend` command line that an agent or a person runs by hand stays one binary. It links the discovery capability of every adapter built into it, so `attend message send` resolves its sender whatever harness's shell it runs in. Which adapters a build includes is a build-time choice.
- `claude-sessions` is the core of the Claude Code adapter and keeps its name. The Claude-specific parts of `attend-presence` (the record walk, `is_claude`, the enrollment `claude <key>` line, the /clear carry) move behind the interfaces into the Claude adapter. The heartbeat, cache and process helpers stay in the core.

### 2. Four capabilities, each optional but the first

- **Discover.** Resolve the calling process to a session of this harness, or to none: its native id, its origin directory, and the evidence used. List this harness's live sessions with the same fields. Every adapter supplies this.
- **Lifecycle.** Register a session, renew its presence lease, and end it. Each registration carries a connection generation, and a renewal or end from an older generation is ignored, so a late close from an old connection cannot evict a session that was resumed in the meantime. Enrollment (who takes deliveries) stays a durable fact apart from the lease, as ADR-171 and the enrollment record already keep it.
- **Deliver.** Hand pending messages to the session at a turn boundary, in the harness's hook output. Where the harness allows it, start a turn in an idle session, and report whether the host accepted it.
- **Inject.** Parse the harness's hook payloads into the engine's events, and render the engine's output into the harness's hook output, within the harness's size limit. A tool payload is mapped through the harness's catalog (ADR-706), and a tool that names several files, such as Codex's `apply_patch`, is split into one path per file before any file rule runs.

Usage figures (context fill, model, cost) are an optional fifth capability. An adapter without it leaves the figures unknown, and nothing in the core depends on them.

### 3. Identity

- A member id stays UUID-shaped, so `is_agent_member` and every reader of it keep working unchanged.
- A Claude Code session's member id is its session id, as today. Its records do not change.
- A session of any other harness gets a member id derived as a version-5 UUID over its harness and its native id, under one namespace UUID that attend publishes as a constant. The tuple is encoded unambiguously (a length prefix or a separator outside both alphabets), so no pair of inputs collides by concatenation. A resume with the same native id gets the same member id, even if attend's records are lost. A fork, which gets a new native id, gets a new member id.
- attend keeps a mapping record for each derived id: harness, native id, origin, first seen. It is the reverse index and the collision check. A derived id that is already mapped to a different tuple is refused.
- An adapter binds identity from what the harness hands its hooks, not from an environment variable the hooks may not see. For Codex that is the SessionStart payload's `session_id` and `source`. In a Codex tool shell, where an agent runs `attend` by hand, the adapter may read `CODEX_THREAD_ID` and look it up in the mapping, since the observed shell had it set. A hook never requires it.
- A session's origin directory is fixed when it registers, from what the harness reports (the hook payload's `cwd` for Codex, the session record's `cwd` for Claude Code). A later `cd` in a tool shell never changes it, as ADR-171 already holds for Claude Code.
- A harness whose first hook runs with the session's first turn, as Codex's SessionStart does, makes the session discoverable from that turn and not before. An adapter does not invent a session it has not been told about.
- Names stay as they are for every harness. The persona nickname comes from the origin path, and one instance allocator (ADR-129) is shared by all adapters, so a Claude Code session holding the bare name in a directory and a Codex session joining it there gets the next suffix. The harness is a display column in `attend peer list`, not part of the name. A session with no registry row keeps the short-id fallback.
- On the wire nothing new is added. A line carries `from_kind: agent` and `from_id: <member id>`, as ADR-401 specifies. `from`'s prefix names the harness whose adapter wrote the line (`codex:<member id>`), as ADR-401 says the prefix names the writer. Readers take the kind from `from_kind`. The prefix fallback for lines without the tag keeps its present list. attend-chat, which renders `claude:` senders specially today, learns the harness from the mapping, not from the prefix.

### 4. Presence

- Liveness is a fresh presence lease. The adapter renews it while the session runs, and an explicit end event, or the lease running out, ends it.
- Process evidence (a pid and its start stamp) corroborates the lease where the adapter can see it. It is never the key, since one Codex process can serve several threads and a sandboxed session may not see its host's processes.
- The Claude Code adapter derives its lease from what it has today, the heartbeat file and the Claude Code process check, so a Claude Code session's liveness does not change.
- Membership sweeps, the roster and the name allocator ask the core's liveness, which asks each adapter.
- A project's message tray lives while any adapter has a live or enrolled session in that project. Today the tray's lifetime is tied to Claude Code's per-project directory (ADR-136), which would reap a tray only Codex sessions use.

### 5. Delivery states

- A message is pending until a drain offers it, offered once an adapter has handed it to the harness, accepted once the harness confirms it entered the session, and read when the session's own read marks it. The states live in attend's store, keyed by member id and signal id, not in a host's memory.
- An adapter reports accepted only on evidence: the attend mod's `prompt.submit` result on Claude Code's idle path, and Codex's `turn/start` result if that path is proven. A turn-boundary drain through hook output reports offered and no more, since a hook's stdout proves nothing about what the host did with it.
- Codex's turn-boundary path is its Stop hook returning `decision: block` with the framed messages as the reason, which continues the turn with them in context. The continuation runs no UserPromptSubmit, and Codex sets `stop_hook_active` on the Stop that follows it. Claude Code's Stop hook carries the same field. The re-entry guard that reads it belongs to the core: today's drain counts consecutive forced continuations, resets the count when `stop_hook_active` is false, and leaves messages pending past `MAX_DRAIN_ROUNDS`. Each adapter only reports the flag, so delivery cannot loop on either harness.
- An offered message that is not accepted is offered again, a bounded number of times, under its stable signal id, and a receiver ignores a signal id it has already seen. No path promises exactly-once delivery.
- The present checkpoint stays authoritative for Claude Code until the new states are tested against it. Until then this item applies to new adapters only.

### 6. Ways guidance

- The matching engine does not change. Each harness has a tool catalog (ADR-706) and a hook adapter (item 2, Inject).
- Each harness's hook output carries its own size limit. The engine's budget reads it from the adapter, not from a constant.
- Installing and projecting ways into a harness's configuration stays Claude Code's for now. A Codex install, with its settings and hook registration, is a later decision.

### 7. Order of work

The operator set the order: attend with event injection into Codex first, then an approval mode for Codex that uses a judge, as Claude Code's auto mode does. The approval mode is a separate decision and is not made here.

1. A prototype of the Codex adapter's protocol in Python, outside the tree, to settle the open questions against a running Codex. The binaries are Rust.
2. The core and the Claude Code adapter behind the interfaces, with no change in behaviour, proven by the existing suites.
3. The Codex adapter for attend: discovery, the mapping and derived ids, the lease, and turn-boundary delivery through the Stop hook.
4. The Codex idle wake, once a Codex session can be woken while its interactive front end runs.
5. The Codex ways hook adapter and catalog.

## Consequences

### Positive

- A Codex session takes part in attend as itself: discoverable by name, addressable directly, and separate from the operator, who stays a participant of their own.
- A third harness costs an adapter crate and a catalog file, not changes through the core.
- The delivery states close a gap that exists on Claude Code today: a batch the mod has drained and not yet submitted lives only in its memory, so a restart between the two loses it to delivery.
- The survey found two existing defects the refactor fixes in passing: four readers that ignore `CLAUDE_CONFIG_DIR`, and a second copy of `sessions_dirs_for` in ways-agent-core.

### Negative

- The first increment changes many crates and delivers nothing visible. Its only proof is that nothing changes.
- Derived ids are a second identity scheme. Every reader that turns a member id into a display or a harness must go through the mapping.
- A Codex session without the idle wake hears messages only when it next takes a turn, so a peer waiting on it waits for its operator.
- Keepwarm, context fill and cost depend on Claude Code transcripts and prices. For Codex they are absent until an adapter supplies them.

### Neutral

- ADR-171's identity tuple stays, with the session id read as "member id". ADR-401's envelope is unchanged. ADR-129's names and instance suffixes apply to every harness.
- ADR-706 and ADR-415 become the ways half of this record. They stay proposed and are decided on their own.

## Alternatives Considered

- **Path-safe prefixed ids (`codex-<native id>`).** Proposed by the Claude session first. Rejected: `is_agent_member` would read such an id as a human member, and every reader of it would need to change.
- **A random UUID per session, persisted.** Workable, and it does not bind the member id to the native id's stability. Not chosen: a derived id survives the loss of attend's records and needs no lookup to be consistent across processes. It stays the fallback if a harness's native ids prove unstable across resume.
- **Writing Codex sessions as Claude Code session records.** Would make today's code see Codex at once. Rejected: it fakes another program's files, breaks when Claude Code changes their format, and makes every Claude-specific reader misread Codex sessions.
- **One attend binary that contains every harness's hooks.** Simpler to ship. Rejected for the hook entry points by the operator's direction to keep integrations and binaries separate. Kept for the hand-run `attend` command line, which every harness's shell needs.
- **Pid-keyed presence for every harness.** What Claude Code uses today. Rejected as the key: one Codex process serves several threads, and a sandbox may not see host processes. Kept as corroboration.
- **Exactly-once delivery.** Rejected: no harness offers the acknowledgement it would need on its turn-boundary path.

## Open questions

1. **The Codex idle wake.** A second `turn/start` ran on an idle thread of an app server the adapter owns. Whether a Codex TUI the operator runs can be woken from outside is not known. Until it is, Codex delivery to an interactive session is turn-boundary only.
2. **Acceptance on Claude Code's Stop-hook path.** No signal is known. A transcript could show the injected context, but reading it would make the transcript a dependency of delivery.
3. **Native id stability.** Resume kept the thread id on one Codex build. Whether that holds across builds, and for other harnesses, decides whether derived ids or persisted random ids are the right default.
4. **The Codex tool shell.** `CODEX_THREAD_ID` was set in one observed tool shell. Whether it is always set, and always names the thread, is not verified.

## References

- ADR-706 — the tool catalog per harness, and the hook adapters as the other per-harness part.
- ADR-415 — the session event record with harness-neutral tool fields.
- ADR-401 — the envelope fields `from_kind`, `from_id` and `to`, and the `from` prefix naming the writer.
- ADR-171 — the identity tuple and the roster of addressable sessions.
- ADR-172 — turn-boundary delivery through a checkpoint attend owns.
- ADR-129 — names, instance suffixes and heartbeat liveness.
- ADR-406, ADR-416 — the attend mod, through which awareness reaches Claude Code.
