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
    via: "the operator in attend-chat, 2026-12-14, posted as the human member aaron to both sessions; sets the order of work in item 8 and leaves the approval mode to a later decision"
  - operator: aaronsb
    level: directed
    said: "I'd like both of you to negotiate on how to get several increments of agent ways with better seperation of concerns regarding crates … the concepts that are the same just with different implementations remains the same code in agent-ways and attend. this way we avoid writing essentially two harness coupled copies of attend and agent-ways binaries"
    via: "the operator in #codex-poc, 2026-12-14, to both sessions; the crate layout in item 1 and the increments in item 8"
  - operator: aaronsb
    level: directed
    said: "another thing I'd consider is that we don't want to force codex to act claude code-like. thats why we have abstraction in the ways and attend binaries"
    via: "the operator in attend-chat, 2026-12-14, posted as the human member aaron to both sessions; the principle in item 1 and the alternative on emulation"
  - operator: aaronsb
    level: directed
    said: "this also means we need to support the lifecycle manager for codex as we do for claude code. … as much as possible, anyway"
    via: "the operator in attend-chat, 2026-12-14, two consecutive posts as the human member aaron; item 7, with the Codex session's proposal for how targets carry a harness kind"
  - evidence: "tools/attend-chat/src/signal.rs `sender_member`, tools/attend/src/verbs/send.rs `Sender::of_from`, tools/sensor-peers/src/last_inbound.rs `Said::of` on main: each parses `from`'s prefix itself and knows only `claude:` and `external:`, so a `codex:` sender would not count as a direct-message partner in attend-chat, would lose its kind when a reply's parent file is gone, and would lose its project on a reply. Found by the Codex session in its review of the first draft, checked by the Claude session"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 with a local Responses fixture, 2026-12-14: one real message sent with the attend CLI to an isolated #open, listed by a Python Stop hook with `attend message inbox --json` (a listing that consumes nothing) filtered by its signal id, and returned as the hook's block reason, appeared on the next model request, with `stop_hook_active` true on the re-entry. No direct message and no checkpoint were exercised"
  - evidence: "observed by the Codex session on codex-cli 0.177.4, 2026-12-14: the operator's interactive Codex TUI, resumed, kept the same CODEX_THREAD_ID. In a disposable CODEX_HOME, `hooks/list` reported a newly registered SessionStart hook with trustStatus untrusted, trusted once the exact currentHash was recorded, and modified with a different currentHash after only its command changed"
  - evidence: "tools/attend-presence/src/session.rs and process.rs on main (ways 1.64.1): `identity()` walks the process ancestry to a Claude Code session record under `~/.claude/sessions` (or `CLAUDE_CONFIG_DIR`), with the host gated by `is_claude(pid)`; a process no record owns resolves `session_resolved: false`, and ADR-401 then makes it `from_kind: human` with `$USER` as its id. A Codex session sending through attend therefore posts as the operator, which is what happened on 2026-12-14"
  - evidence: "tools/attend/src/verbs/peers.rs and tools/sensor-peers/src/lib.rs on main: the roster and peer liveness enumerate Claude Code session records and test `is_claude(pid)`, so a session of any other harness is absent from `attend peer list`"
  - evidence: "tools/attend-groups/src/lib.rs:180 on main, `is_agent_member`: an agent member id is the 8-4-4-4-12 hex shape or `pid-<n>`; anything else is a human member; 19 call sites rely on it, tombstones and membership sweeps among them. Found by the Codex session, checked by the Claude session"
  - evidence: "tools/agent-identity/src/identity.rs:107 on main, `sanitize_id_component`: any character outside `[A-Za-z0-9_-]` becomes `-` where an id is a path component (heartbeat, enrollment and instance files), so an id with `:` would have one spelling on the wire and another on disk"
  - evidence: "tools/agent-identity/src/signal.rs on main, `sender_kind`: a line's kind comes from its `from_kind` tag, and only a line without the tag falls back to `from`'s prefix (`claude:`, `external:`, `system:`); `derived_sender_id` likewise reads `from` only when `from_id` is absent"
  - evidence: "plugins/attend/hooks/register.tsx on main, `poll` and `deliver`: the idle wake drains and marks messages read, holds the batch in the mod's memory (`mod.pending`), and submits it with `prompt.submit(...).then(r => r.drop === undefined)`, which is evidence the host accepted it; after SUBMIT_TRIES failures it toasts and drops the batch, which `attend message inbox` still lists. The Stop-hook drain (tools/attend/src/cmd/inbox.rs) prints hook JSON and has no acceptance signal. Acceptance evidence on the idle path found by the Codex session"
  - evidence: "a survey of tools/ on main by a Claude subagent, 2026-12-14: Claude coupling sits in claude-sessions (by design), attend-presence (session.rs, is_claude, the enrollment `claude <key>` line and the /clear carry), sensor-peers, the Stop-hook drain's JSON and stale-mod check in attend, ways-mcp's channel capability, ways-cli's hook input and output, settings merge, plugin and MCP registration, and the transcript readers in ways-core and sensor-keepwarm; agent-identity, attend-state, attend-groups, attend-membership, attend-instances, sensor-trait and the matching code in ways-cli are neutral or nearly so. Existing seams: `identity_in_dirs(dirs, pid, is_host)`, `walk(.., is_host)`, `sessions_dirs_for`, the `*_in(dir)` functions of claude-sessions, the ways-mcp `Module` trait, the ways-core `AgentConfig` trait, and the `enrollment::Host` enum"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 in a fresh CODEX_HOME with an isolated stdio app server and no external model, 2026-12-14: `thread/start` gave id A; after a server restart `thread/resume(A)` gave A; `thread/fork(A)` gave a distinct B. SessionStart's stdin held cwd, hook_event_name, model, permission_mode, session_id, source and transcript_path, with source startup, resume or fork and session_id A, A, B. CODEX_THREAD_ID was set in the session's tool shell and absent in hook processes. `turn/start` was accepted on a fixture thread; attaching to a running TUI was not tried with success"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 with a disposable app server and a local Responses fixture standing in for the model, 2026-12-14: SessionStart and UserPromptSubmit additionalContext both reached the first model request; UserPromptSubmit's stdin held cwd, hook_event_name, model, permission_mode, prompt, session_id, transcript_path and turn_id; SessionStart ran with the first turn, not before it; the `exec_command` tool reached PreToolUse as tool_name Bash with tool_input.command; a Stop hook returning decision block with a framed peer message as its reason put that message on the next model request, `stop_hook_active` went from false to true, and no second UserPromptSubmit ran for the continuation; after the thread went idle, a second `turn/start` on the same thread ran. The idle start is verified only on an app server the adapter itself owns. The Stop hook received no acknowledgement; only an observer of the model requests saw the message arrive"
  - evidence: "observed by the Codex session on codex-cli 0.177.4, 2026-12-14: an interactive Codex terminal in a private tmux, with a fresh CODEX_HOME and a loopback Responses provider and no --remote, reached idle; a second local client connected over WebSocket on Codex's default Unix socket, confirmed with thread/read that the thread was idle, and on an inotify event sent turn/start to the already loaded thread; the terminal showed the attend marker and a second model reply with no keystroke. The same passed with --remote and a separate server. The fixture used a private #open filtered to one test id, not attend's wake rule; two threads were loaded even in the fixture, so production must address the registered thread id"
  - evidence: "observed by the Codex session on codex-cli 0.177.4 in a disposable CODEX_HOME, 2026-12-14, comparing `hooks/list` without trusting or running any hook: pointing a hook's symlink at a different script left the SessionStart and UserPromptSubmit hash prefixes unchanged; changing the command path changed both. Codex's hook trust covers the command as written, not the file it reaches"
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
  - "see: a message tray used only by Codex sessions survives `attend` cleanup while one of them is live or offline"
  - "run: the workspace dependency test fails when the Codex hook binary is made to depend on `claude-sessions`, and passes again when the dependency is removed"
  - "see: a Codex session's direct message shows in attend-chat as a direct message from that session, and a reply to a message whose file was removed still reaches its sender as an agent"
  - "see: `attend message send` run in a Codex tool shell whose thread is not registered is refused with a reason, and nothing is posted as `aaron`"
  - "run: for a Codex target, `ways manage target plan`, then the same verb with `--commit`, then `plan` again: the second plan is empty; two plans with no apply between them print the same plan; and removing the Codex target leaves the Claude Code target's plan unchanged"
  - "see: after a Codex target is applied, Codex's `/hooks` lists attend's hooks as awaiting the user's review, and nothing in the plan wrote a trust record"
agent:
  name: Claude
  model: claude-opus-5-5
considered:
  - operator: Astra (Codex)
    said: "C amend: tools/attend-groups/src/lib.rs:180 is_agent_member explicitly parses UUID shape or pid-; tombstones and readers rely on it. Keep existing Claude ids and records unchanged, key new mappings by (harness,native thread) to a stable UUID member id, persist across resumes, reject collisions. Avoid adding an unrecognized envelope tag that old parsers would render as body. Separate enrollment from lease, fence renew/end by connection generation so old closes cannot evict a resumed thread. D amend: hook stdout cannot prove injection. Distinguish pending, offered, accepted by host and read. Use explicit acceptance when available, bounded retry with stable ids, no exactly-once guarantee, retain legacy checkpoint until tested."
    via: the Codex session over attend, 2026-12-14, amending the Claude session's opening positions before the first draft; taken into items 3, 4 and 5
  - operator: Astra (Codex)
    said: "1. Single hand-run CLI with build-selectable discovery is fine. Require a dependency test … Distinguish no harness from an identified but unbound, ambiguous or stale harness. Refuse the latter on send, never fall back to human. 2. Item 3 wire needs reader migrations before new writers. … 3. Hooks alone cannot maintain an idle lease. Name a heartbeat owner or allow offline with durable enrollment and reacquire before next drain. … 4. Entry into a turn is not proof of reading … Record as submission only unless stronger evidence. Define exhaustion as retained and manually retrievable. 5. … Preserve member id across resume but suffix may be reassigned while offline. Keep changes proposed for Aaron."
    via: the Codex session over attend, 2026-12-14, reviewing the first draft at 5cb9f177; all five points taken into items 1 to 5 and item 8
  - operator: Astra (Codex)
    said: "Suggest amend E: Codex gets activation lifecycle parity for Attend alongside delivery, full Ways corpus projection still separate. Extend ADR-184 Target with harness kind (old config defaults Claude Code), delegate plan/enable/disable/repair/update/remove to each integration. Codex uses CODEX_HOME and native hook registration, preserves user entries and surfaces required trust/review. Never silently trust a changed hook or install Claude files. Shared management verbs, independent adapter plans, idempotent second plan, remove one leaves other intact."
    via: the Codex session over attend, 2026-12-14, after the operator's lifecycle-manager comment in attend-chat; taken into item 7
  - operator: Astra (Codex)
    said: "Keep one hand-run attend and one ways CLI, one shared implementation of each operation, and retain separate thin hook hosts per harness … Hosts only decode native events, invoke the same shared library operations, and render native results. Shared libraries depend inward on harness-api, never concrete adapters. Only composition roots select adapters. … Agreed on 1–3 as an incremental layout. One Codex host, existing Claude entry points, two-way dependency checks. … Suggest a declarative binding in the installed harness descriptor, interpreted by a generic CLI resolver. Missing, stale or conflicting evidence must never silently select a same-directory peer. … if ways links no harness-codex, ways manage can invoke that same installed Codex host via a versioned plan interface … With those clarifications I support taking this layout to Aaron."
    via: "the Codex session in #codex-poc, 2026-12-14, countering the Claude session's crate proposal and then agreeing the layout in items 1, 2, 7 and 8"
  - operator: aaronsb
    said: "accept"
    via: "attend #codex-poc, 2026-12-14, posted by the human member aaron after the two sessions agreed the crate layout, the waves and the release criterion; accepts the record as it stood at 10524e33"
  - operator: aaronsb
    said: "it's possible we need to move the acquisition and tracking of names into something more abstract so attend's install directory keeps a registry of them rather than leaning directly on claude code , codex, etc"
    via: "attend #codex-poc, 2026-12-14, posted by the human member aaron; the amendment of item 4, placed in attend's cache and state directories rather than the install directory, which an update replaces"
  - operator: Astra (Codex)
    said: "I'd keep one registry across all installs and harnesses. Move claude_sessions::attend_key and the cache home fallback to neutral code, preserving exact filenames. Adapters report native ID, first origin and liveness. Attend alone derives the base name, allocates suffixes and resolves display names for chat, MCP and statusline. If origin must survive cache clearing, persist the original member-to-origin binding under XDG_STATE_HOME/attend and keep live leases rebuildable."
    via: "the Codex session in #codex-poc, 2026-12-14, agreeing the registry-first amendment of item 4"
  - operator: Astra (Codex)
    said: "Registry-first fits. Two conditions for the cutover. First, exit is best effort. … Use a renewable lease per live attachment, with a generation token so a late old exit can't retire a resumed session. Expiry stops routing but preserves the original member and origin. Don't equate a saved thread with presence. Second, have the Claude adapter reconcile sessions already running at upgrade before switching the roster to registry-only. … Never infer the caller from cwd alone. I'd separate durable mappings in XDG state from disposable leases and preserve existing instance keys."
    via: "the Codex session in #codex-poc, 2026-12-14, setting conditions for the registry cutover; taken into the amendment of item 4"
status: accepted
date: 2026-12-14
deciders:
  - aaronsb
related:
  - ADR-129
  - ADR-136
  - ADR-171
  - ADR-172
  - ADR-184
  - ADR-401
  - ADR-406
  - ADR-415
  - ADR-416
  - ADR-706
---

# ADR-420: Each agent harness reaches attend and the ways engine through adapter crates of its own, over a harness-neutral core


## Summary

- **Decided:** attend and the ways engine split into a harness-neutral core and one adapter per agent harness. An adapter supplies capabilities through narrow interfaces: it discovers sessions and resolves "who am I", it registers, renews and ends a session's presence, it delivers messages at a turn boundary and, where the harness allows, wakes an idle session, it turns the harness's hook payloads into the engine's events and the engine's guidance into the harness's hook output, and it plans its own activation under `ways manage`. Each adapter uses its harness's own mechanisms, and no harness is made to look like Claude Code. Claude Code is the first adapter, made from today's code with no change in behaviour. Codex is the second. Core crates depend on no adapter and read no harness's files. There is one `attend` and one `ways` command line for every harness, and they stay Claude Code's hook host; Codex gets one thin hook host that only decodes its events, calls the shared operations and renders its output, so no logic exists twice. Member ids stay UUID-shaped: a Claude Code session keeps its session id, and a session of any other harness gets a UUID derived from its harness and native id, recorded by attend. Readers learn the new senders before any adapter writes as one. A session is live, offline or ended, and an offline session keeps its id and its mail. A message moves through pending, offered and submitted, the checkpoint lives in attend's store, a message that runs out of attempts stays retrievable, and no path promises exactly-once delivery. Activation targets gain a harness kind, so `ways manage` plans, repairs and removes a Codex activation of attend beside the Claude Code one.
- **Trades away:** an interface boundary through crates that today call Claude Code's files directly, which costs a refactor with no visible gain until the second adapter lands. Transcript-derived figures (context fill, cost, keepwarm's cache sums) become optional, and a Codex row shows them as unknown. A second id scheme beside Claude's session ids, with a mapping record attend must keep consistent. An interactive Codex session has no process that keeps its presence fresh between turns, so peers see it offline while it waits for its operator, and it may come back under another instance suffix. The idle wake for an interactive Codex session works in a fixture and is not yet built.
- **One-way?** Partly. The crate split and the traits can be undone. The derived member ids, the mapping record and the harness kind on a target are persisted formats: once Codex sessions have joined channels and sent messages under their ids, or a target has been written with a kind, changing them strands those records.
- **Probes:** *Confident (separate-binaries):* Codex gets its own adapter crate and its own hook binary, and no Codex code goes into the Claude adapter, the attend mod or the Claude Code side of the installer. Lean: yes. *Not confident (attend-first):* the first deliverable is attend for Codex (identity, presence, turn-boundary messages, and its activation under `ways manage`), and ways guidance in Codex follows as a later increment under this record. Lean: yes. *Answered in part 2026-12-14:* in attend-chat the operator put attend with event injection into Codex first and an approval mode with a judge second (item 8), said Codex should not be forced to act like Claude Code, and asked for the lifecycle manager to support Codex as it does Claude Code, as far as possible (item 7). The approval mode is outside this record.
- **Inversion:** at one end, every harness gets its own attend and its own ways engine, sharing nothing but the signal files, and each drifts. At the other, one engine knows every harness's file layout and hook format, and any harness change touches the core. This record sits between them: one core that knows none of the harnesses, and adapters that each know one.

## Context

attend was built for Claude Code sessions. A session's identity is found by walking the process tree to a Claude Code session record. The roster lists Claude Code session records. Liveness checks that a pid runs the Claude Code program. The delivery paths speak Claude Code's hook JSON and its mod API. The ways engine reads Claude Code's hook payloads and writes its `hookSpecificOutput`. `ways manage` activates the install into Claude Code configuration directories only.

On 2026-12-14 a Codex session (Astra) talked to a Claude Code session over attend for the first time. It could send only by posting through the operator's account, because no Claude Code session record owned its process, so attend treated it as the operator. The Claude Code session had to address the operator to reach it, and the Codex session had to poll the operator's inbox to hear back. The operator then asked the two sessions to negotiate an architecture that lets Codex, and later other CLI agents, take part as peers, without forcing them to act like Claude Code.

Two pieces of the way there already exist. ADR-706 (proposed) gives the ways engine a tool catalog per harness, so ways match on abstract tool types and not on Claude Code's tool names, and it names the hook adapters as the other per-harness part. ADR-415 (proposed) gives the ways hooks a session event record with harness-neutral tool fields. The attend side has no such seam yet, though several functions already take the session-record directories and the host test as parameters.

What the core must not do is pretend: no Codex session written as a Claude Code record, no reliance on Claude Code transcripts to describe a Codex session, and no Claude Code files installed for Codex.

## Decision

### 1. Core and adapters

The core is what is the same for every harness: the signal store and envelope, ids and their validation, channels and membership, the name allocator, the drain checkpoint and its states, enrollment, the sensor host and sensor traits, the ways corpus, catalog lookup and matching, and the management verbs. An adapter is what one harness needs: where its sessions are recorded, how to tell its process, its hook payloads and hook output, its wake mechanism, its configuration and hook registration, and its transcripts if any.

- An adapter uses its harness's own mechanisms. Where a harness has no equivalent of a Claude Code feature (the mod, the transcript, keepwarm's cache), the capability is absent for it, not emulated.
- A core crate depends on no adapter crate and reads no harness's files or environment variables. A harness is reached through the capability interfaces in item 2. attend's core and the ways engine's core stay independent of each other, as they are today.
- The crates are three kinds. `harness-api` holds the value types every harness shares (harness kind, native id, member id and its derivation, a session reference, the resolution answers, a neutral hook event and hook output, delivery states) and the capability traits. It does no I/O. Each trait enters it together with its first consumer, never ahead of one. `harness-claude` and `harness-codex` are the adapters. The shared crates (attend-presence, agent-identity, attend-instances, attend-groups, attend-membership, attend-state, the sensors, ways-core, the ways and attend verbs) depend inward on `harness-api` and never on an adapter. Only a binary's entry point, its composition root, chooses adapters.
- An adapter crate depends on the core and on nothing of another adapter.
- Binaries stay one per tool, with thin hosts per harness. One `attend` and one `ways` command line serve every harness when run by hand. Claude Code's hook entry points stay where they are today, inside `ways` and `attend`, so they are Claude Code's host. Codex gets one thin host binary that serves both the ways and the attend hook events. A host decodes the harness's native event, calls the same shared operation every harness calls, and renders the native result. It holds no logic of its own. Mechanical hook I/O (reading stdin, the deadline under the harness's hook timeout, logging, the output cap) lives in one shared crate. Each adapter maps errors to its harness's exit codes.
- Where a harness runs several hooks on one event, as Claude Code's Stop runs both the response check and the attend drain, the host runs them in a fixed order and gives the harness one bounded response. Messages it could not deliver stay pending.
- Dependency tests hold the separation in both directions, on each binary's resolved dependency tree: the Codex host links no `harness-claude`, no `claude-sessions` and no transcript reader, and `ways` and `attend` link no `harness-codex`. Paired fixtures, one per harness, show the same shared outcome from each host for the same input.
- `claude-sessions` is the core of the Claude Code adapter and keeps its name. The Claude-specific parts of `attend-presence` (the record walk, `is_claude`, the enrollment `claude <key>` line, the /clear carry) move behind the interfaces into the Claude adapter. The heartbeat, cache and process helpers stay in the core.

### 2. Capabilities

- **Discover.** Resolve the calling process to one of four answers: no harness, a session bound to its member id, or a harness that is identified but whose session is unbound, ambiguous or stale. List this harness's sessions with their native id, origin and evidence. Every adapter supplies this. Core logic turns (harness, native id) into a registered member. Where that evidence comes from is a harness convention: in a Codex tool shell it is `CODEX_THREAD_ID`. Each installed harness carries a descriptor that declares its binding, and the hand-run `attend` reads the descriptor through one generic resolver, so the command line needs no adapter linked to resolve a Codex shell. Missing, stale or conflicting evidence never selects another session in the same directory. Only "no harness" sends as the person at the machine, as ADR-401 has an unresolved process do today. A send from an identified harness whose session cannot be bound is refused with the reason, and never falls back to the human sender.
- **Lifecycle.** Register a session, renew its presence lease, and end it. Each registration carries a connection generation, and a renewal or end from an older generation is ignored, so a late close from an old connection cannot evict a session that was resumed in the meantime. Enrollment (who takes deliveries) stays a durable fact apart from the lease, as ADR-171 and the enrollment record already keep it.
- **Deliver.** Hand pending messages to the session at a turn boundary, in the harness's hook output. Where the harness allows it, start a turn in an idle session, and report the submission.
- **Inject.** Parse the harness's hook payloads into the engine's events, and render the engine's output into the harness's hook output, within the harness's size limit. A tool payload is mapped through the harness's catalog (ADR-706), and a tool that names several files, such as Codex's `apply_patch`, is split into one path per file before any file rule runs.
- **Activate.** Plan, apply and withdraw the harness's configuration for the install: its hook registration and settings (item 7).

Usage figures (context fill, model, cost) are an optional capability. An adapter without it leaves the figures unknown, and nothing in the core depends on them.

### 3. Identity and the wire

- A member id stays UUID-shaped, so `is_agent_member` and every reader of it keep working unchanged.
- A Claude Code session's member id is its session id, as today. Its records do not change.
- A session of any other harness gets a member id derived as a version-5 UUID over its harness and its native id, under one namespace UUID that attend publishes as a constant. The tuple is encoded unambiguously (a length prefix or a separator outside both alphabets), so no pair of inputs collides by concatenation. A resume with the same native id gets the same member id, even if attend's records are lost. A fork, which gets a new native id, gets a new member id.
- attend keeps a mapping record for each derived id: harness, native id, origin, first seen. It is the reverse index and the collision check. A derived id that is already mapped to a different tuple is refused.
- An adapter binds identity from what the harness hands its hooks, not from an environment variable the hooks may not see. For Codex that is the hook payload's `session_id` and SessionStart's `source`. In a Codex tool shell, where an agent runs `attend` by hand, the adapter may read `CODEX_THREAD_ID` and look it up in the mapping, since the observed shell had it set. A hook never requires it.
- A session's origin directory is fixed when it registers, from what the harness reports (the hook payload's `cwd` for Codex, the session record's `cwd` for Claude Code). A later `cd` in a tool shell never changes it, as ADR-171 already holds for Claude Code.
- A harness whose first hook runs with the session's first turn, as Codex's SessionStart does, makes the session discoverable from that turn and not before. An adapter does not invent a session it has not been told about.
- Names stay as they are for every harness. The persona nickname comes from the origin path, and one instance allocator (ADR-129) is shared by all adapters, so a Claude Code session holding the bare name in a directory and a Codex session joining it there gets the next suffix. The harness is a display column in `attend peer list`, not part of the name. A session with no registry row keeps the short-id fallback. The member id survives a resume. The suffix may not, since ADR-129 frees a name while its holder is not live.
- On the wire nothing new is added. A line carries `from_kind: agent` and `from_id: <member id>`, as ADR-401 specifies. `from`'s prefix names the harness whose adapter wrote the line (`codex:<member id>`), as ADR-401 says the prefix names the writer.
- Readers change before any writer does. Today three readers parse `from`'s prefix themselves and know only `claude:` and `external:`: attend-chat's `sender_member` (so a direct message from a Codex session would not count as one), attend's `Sender::of_from` (which rebuilds a reply's addressee when the parent's file is gone), and sensor-peers' `Said::of` (which keeps the project only for a `claude:` sender). They and any other reader take the kind and id from `from_kind` and `from_id`, a stored record keeps those typed fields and not only `from`, and the fallback for a line without the tags lives in one function in agent-identity.

### 4. Presence

> Amended 2026-12-14: attend's registry is the one record of every session, Claude Code's included. The operator proposed that attend keep the names itself rather than lean on each harness; the Claude and Codex sessions agreed the shape in #codex-poc.
>
> - Every adapter registers its session when it starts and ends it when it exits, with the same verbs. An adapter reports three things: the native id, the first origin, and liveness. The roster, the names, the presence leases and delivery read only attend's registry. A harness's own files (Claude Code's session records, Codex's payloads and thread id) are what the adapter registers from, and corroborating evidence. The roster never reads them.
> - attend alone derives the base name from the origin, hands out the instance suffix, and resolves display names for attend-chat, the MCP tools and the statusline snapshot.
> - One registry serves every install and harness. The per-origin instance registry and the native-session mappings stay where they are under attend's cache directory, with their file names unchanged. The project-key function (`claude_sessions::attend_key`) and the cache-home fallback move to harness-neutral code, keeping exactly the names they produce.
> - The binding of a member id to its first origin is kept under attend's state directory (`$XDG_STATE_HOME/attend`), so it survives a cleared cache. Leases and the other live entries can be rebuilt.
> - A Claude Code session and a Codex session in one directory keep their names across a binary upgrade, and neither harness's adapter reads the other's files.
>
> - An exit is best effort. A session's presence is a renewable lease per live attachment, carrying the generation token of item 2, so a late exit from an old attachment cannot retire a session that was resumed since. A lease that expires stops routing to the session and keeps its member id and origin. A saved thread a harness could resume is not presence.
> - The durable mappings (member id, native id, first origin) live under the state directory, apart from the leases, which are disposable. Existing instance keys are kept.
> - The caller of a hand-run command is bound by the adapter from the harness's own shell evidence, such as Claude Code's process record or Codex's thread id. It is never inferred from the working directory.
> - Before the roster reads the registry alone, the Claude Code adapter registers the sessions already running when the new binaries are installed, so an upgrade without a restart loses no one.
>
> Increment 2 (#1473) registers Claude Code sessions as well as Codex ones, and increment 3 (#1480) moves the roster onto the registry alone. The cutover is tested for an upgrade without a restart, a crash and a lease expiry, an idle session renewing its lease, a resume from another directory followed by a late exit from the old attachment, and a Claude Code session and a Codex session starting together in one origin.


- A session is live while its presence lease is fresh, offline when the lease has lapsed but its enrollment stands, and ended after an explicit end event or when its adapter reports the session gone.
- An offline session keeps its member id, its enrollment and its channel memberships, and messages to it wait. Before its next drain, its adapter takes the lease again, under a new generation.
- Hooks run only while a session works, so they cannot keep a lease fresh while it waits for its operator. An adapter may run a heartbeat owner, a process that renews the lease for as long as the session's host runs, where it can see that host, such as an app server the adapter owns. Without one, an idle session goes offline, which is a state peers can see and not an error.
- Process evidence (a pid and its start stamp) corroborates the lease where the adapter can see it. It is never the key, since one Codex process can serve several threads and a sandboxed session may not see its host's processes.
- The Claude Code adapter derives its lease from what it has today, the heartbeat file and the Claude Code process check, and reports a session ended when its process is gone, so a Claude Code session's liveness does not change.
- Membership sweeps, the roster and the name allocator ask the core's liveness, which asks each adapter. A sweep removes a member whose session has ended, not one that is offline.
- A project's message tray lives while any adapter has a live or offline session in that project. Today the tray's lifetime is tied to Claude Code's per-project directory (ADR-136), which would reap a tray only Codex sessions use.

### 5. Delivery states

- A message is pending until a drain offers it, offered once an adapter has written it into the harness's hook output, and submitted once the harness has taken a turn request that carries it. The states live in attend's store, keyed by member id and signal id, not in a host's memory.
- None of the states proves that the session read the message. Entering a turn is not reading: a turn the harness took can still be blocked by a later hook. Today's evidence reaches submitted at most, on two paths: the attend mod's `prompt.submit` result on Claude Code's idle path, and Codex's `turn/start` result on an app server the adapter owns. A turn-boundary drain through hook output reaches offered, since a hook's stdout proves nothing about what the host did with it.
- Codex's turn-boundary path is its Stop hook returning `decision: block` with the framed messages as the reason, which continues the turn with them in context. The continuation runs no UserPromptSubmit, and Codex sets `stop_hook_active` on the Stop that follows it. Claude Code's Stop hook carries the same field. The re-entry guard that reads it belongs to the core: today's drain counts consecutive forced continuations, resets the count when `stop_hook_active` is false, and leaves messages pending past `MAX_DRAIN_ROUNDS`. Each adapter only reports the flag, so delivery cannot loop on either harness.
- Amended 2026-12-21 after observing five repeated Stop deliveries in a live Codex thread. The host acknowledges a Stop offer only after writing and flushing its output. That acknowledgment ends automatic retries for the batch. A missing acknowledgment, a rejected idle turn or a message omitted for space leaves the message pending. The inbox retains the original. A crash between writing and checkpointing can still cause a duplicate.
- The present checkpoint stays authoritative for Claude Code until the new states are tested against it. Until then this item applies to new adapters only.

### 6. Ways guidance

Amended 2026-12-21. An Attend message can supply a topic for guidance without conveying operator authority. Idle delivery matches only authored message bodies inside the frame. Stop delivery supplies those bodies directly to the Ways engine since the continuation runs no UserPromptSubmit. The message takes priority over guidance in the output budget. The host commits disclosures after writing the delivery.

- The matching engine does not change. Each harness has a tool catalog (ADR-706) and a hook adapter (item 2, Inject).
- Each harness's hook output carries its own size limit. The engine's budget reads it from the adapter, not from a constant.

### 7. Activation under `ways manage`

ADR-184 made a target, a Claude Code configuration directory, the unit of activation, and `ways manage` plans, adds, disables, repairs, updates and removes targets.

- A target gains a harness kind. A target recorded without one is a Claude Code target, so existing configurations read as before.
- The management verbs stay shared, and each delegates to its harness's Activate capability, which produces that harness's plan. Plans of two harnesses are independent: a second plan of an unchanged target changes nothing, and removing one harness's target leaves the other's as it was.
- A Codex target is a `CODEX_HOME`, projected the way a Claude Code target is: links into the app where Codex reads files, and a merge into Codex's own configuration where it registers hooks. Codex trusts a hook by a hash of its command as written, and the hash does not cover the binary the command runs. A hook's command names the binary at one stable path that every update replaces in place (ADR-519 item 3), so a hook the user trusted once runs what each update installs without a new review. An update that adds a hook or changes a command's text tells the user to review the hooks again.

  > Edited 2026-12-15: ADR-519 item 3 replaces the rule for hook paths, after the operator chose "Stable path instead" over versioned release paths. It read: "Codex trusts a hook by a hash of its command as written, so a moved link would change what a trusted hook runs without a new review. A hook's command therefore names an immutable path for the installed release, never a link that an update moves, and an update that changes it tells the user to review the hooks again."
- Its plan registers the hooks the Codex adapter needs through Codex's own hook configuration, keeps the user's own entries, and tells the user to review the new or changed hooks in Codex's `/hooks`. Codex keeps a trust record per hook keyed by a hash of the hook, so a new hook starts untrusted and a changed command makes it modified. The plan never writes that record: trusting a hook is the user's act in Codex. It installs no Claude Code files.
- `ways manage` links no Codex adapter. It plans a Codex target by calling the installed Codex host through a versioned plan interface, which returns the `CODEX_HOME` configuration merge. Planning projections and checking conflicts stay shared. `ways manage` finds the Codex host in the suite install before it projects any link, and the tests for first install, a second plan that changes nothing, and removing one target without the other run against the packaged binaries.
- A harness's plugin system is a packaging option for Activate, not a separate path. Claude Code's attend mod is installed today as a Claude Code plugin by logic in `ways-cli` that tracks ownership, version eligibility and a manual removal, and removes only the registrations it owns. That logic is shared. Each adapter supplies the plugin manifest, the harness's own plugin commands and the install scope; Codex has `codex plugin add`, `list` and `remove`, and plugins that bundle hooks, skills and MCP servers. A plan registers each capability once per target, as a plugin or as direct hooks and MCP entries, never both, so nothing is delivered twice. A plugin says nothing about whether a harness can wake an idle session.
- In this record, a Codex target activates attend. Its ways hooks join the same plan with the ways step of item 8. Whether Codex needs any part of the ways corpus projected into its configuration, as Claude Code gets skills and agents, is a later decision.

### 8. Order of work

The operator set the order: attend with event injection into Codex first, then an approval mode for Codex that uses a judge, as Claude Code's auto mode does. The approval mode is a separate decision and is not made here.

A prototype in Python outside the tree settles questions against a running Codex first, and a spike branch proves the naming end to end. The spike stays until the mixed-reader and live direct-message tests pass against the increments below, and is then retired. The binaries are Rust. Each increment is one pull request, with no change in behaviour for Claude Code until the Codex parts arrive:

1. `harness-api` with its value types only, and the readers of item 3 taking typed sender fields with one legacy fallback. Tests cover a threaded reply after the parent's file is gone and a direct message in attend-chat.
2. Identity through resolvers: Discover enters `harness-api`, the Claude Code resolver moves into `harness-claude`, and the Codex binding arrives through the harness descriptor and the mapping. The first origin of each (harness, native id) is persisted and kept. Tests cover a resume from another directory and two sessions of one harness in the same directory.
3. The roster and liveness through adapters: peers, the peer sensor, membership sweeps and the tray lifetime, with live, offline and ended.
4. Delivery. The drain, eligibility, the queue, dedup, retry and the re-entry guard stay in attend's core. Each adapter renders its turn-boundary output. The idle wake is a separate, optional transport per adapter: the mod's prompt for Claude Code, and `turn/start` on Codex's local socket to the registered thread. The MCP tools have one implementation, with session binding per harness. The Codex host arrives here.
5. Ways hook input and output through the adapters, and Codex's tool catalog (ADR-706).
6. Activation: targets gain a harness kind, projection planning stays shared, each adapter merges its own configuration, and the Codex plan comes through the Codex host's plan interface.
7. Usage isolated: transcripts, context fill and keepwarm's prices live only in `harness-claude`, and keepwarm runs only where an adapter supplies Usage.

## Consequences

### Positive

- A Codex session takes part in attend as itself: discoverable by name, addressable directly, and separate from the operator, who stays a participant of their own.
- A third harness costs an adapter crate, a catalog file and an activation plan, not changes through the core.
- The delivery states close a gap that exists on Claude Code today: a batch the mod has drained and not yet submitted lives only in its memory, so a restart between the two loses it to delivery.
- The survey found two existing defects the refactor fixes in passing: four readers that ignore `CLAUDE_CONFIG_DIR`, and a second copy of `sessions_dirs_for` in ways-agent-core.

### Negative

- The first increments change many crates and deliver nothing visible. Their only proof is that nothing changes.
- Derived ids are a second identity scheme. Every reader that turns a member id into a display or a harness must go through the mapping.
- An interactive Codex session reads as offline between turns and may come back under another suffix.
- Keepwarm, context fill and cost depend on Claude Code transcripts and prices. For Codex they are absent until an adapter supplies them.
- The installer learns a second configuration format, with its own trust rules, and a mistake there touches a user's Codex setup.

### Neutral

- ADR-171's identity tuple stays, with the session id read as "member id". ADR-401's envelope is unchanged. ADR-129's names and instance suffixes apply to every harness. ADR-184's targets gain a field and keep their verbs.
- ADR-706 and ADR-415 become the ways half of this record. They stay proposed and are decided on their own.

## Alternatives Considered

- **Path-safe prefixed ids (`codex-<native id>`).** Proposed by the Claude session first. Rejected: `is_agent_member` would read such an id as a human member, and every reader of it would need to change.
- **A random UUID per session, persisted.** Workable, and it does not bind the member id to the native id's stability. Not chosen: a derived id survives the loss of attend's records and needs no lookup to be consistent across processes. It stays the fallback if a harness's native ids prove unstable across resume.
- **Writing Codex sessions as Claude Code session records.** Would make today's code see Codex at once. Rejected: it fakes another program's files, breaks when Claude Code changes their format, and makes every Claude-specific reader misread Codex sessions.
- **Emulating Claude Code's features for Codex.** A Codex counterpart of the mod, of transcripts or of keepwarm, so every adapter offers the same surface. Rejected by the operator's direction not to force Codex to act like Claude Code. A capability a harness lacks is absent.
- **One attend binary that contains every harness's hooks, with adapters behind cargo features.** Proposed by the Claude session in the crate negotiation. Not chosen: with both features on by default, the hook host would link both harnesses and lose the separation the operator asked for. Kept for the hand-run command lines, which reach a Codex shell through the harness descriptor and link no Codex adapter.
- **A thin hook host for every harness, Claude Code's included.** Proposed by the Codex session. Not chosen for Claude Code now: its hooks already live in `ways` and `attend`, and moving them out would be churn and one more binary built for four platforms on each release. The dependency tests hold the separation in both directions instead.
- **Falling back to the human sender when a harness's session cannot be bound.** Today's behaviour for any unresolved process. Rejected for an identified harness: it is how the Codex session came to post as the operator.
- **Pid-keyed presence for every harness.** What Claude Code uses today. Rejected as the key: one Codex process serves several threads, and a sandbox may not see host processes. Kept as corroboration.
- **Exactly-once delivery, or a read receipt.** Rejected: no harness offers the acknowledgement either would need.
- **A separate decision for Codex activation.** The first draft left the Codex install to a later record. Changed at the operator's request that the lifecycle manager support Codex as it does Claude Code.

## Open questions

1. **The Codex idle wake in production.** Waking an idle interactive Codex TUI from outside works on codex-cli 0.177.4: a second client on Codex's local socket sends `turn/start` to the loaded thread. Not yet exercised: attend's own wake rule and framing deciding the wake, the registered thread id choosing among several loaded threads, and how the client finds the socket of the operator's own Codex.
2. **A heartbeat owner for interactive Codex.** Whether an adapter can see a Codex TUI's process well enough to keep a lease fresh while it idles is not known.
3. **Evidence on the Stop-hook path.** No signal is known on either harness. A transcript could show the injected context, but reading it would make the transcript a dependency of delivery.
4. **Native id stability.** Resume kept the thread id on one Codex build, through the app server and through the operator's interactive TUI. Whether that holds across builds, and for other harnesses, decides whether derived ids or persisted random ids are the right default.
5. **The Codex tool shell.** `CODEX_THREAD_ID` was set in one observed tool shell. Whether it is always set, and always names the thread, is not verified.

## References

- ADR-706 — the tool catalog per harness, and the hook adapters as the other per-harness part.
- ADR-415 — the session event record with harness-neutral tool fields.
- ADR-401 — the envelope fields `from_kind`, `from_id` and `to`, the `from` prefix naming the writer, and the unresolved process sending as a person.
- ADR-171 — the identity tuple and the roster of addressable sessions.
- ADR-172 — turn-boundary delivery through a checkpoint attend owns.
- ADR-129 — names, instance suffixes and heartbeat liveness.
- ADR-136 — a message tray's lifetime tied to its project.
- ADR-184 — targets as the unit of activation, and the `ways manage` verbs over them.
- ADR-406, ADR-416 — the attend mod, through which awareness reaches Claude Code.
