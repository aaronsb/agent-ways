# Harness interfaces

This review covers the interfaces used by Claude Code and Codex in Gen 2. Start with [the feature catalog](features.md) for what an operator can use. This page maps the facilities in `tools/harness-api` to their implementations and records where shared code still assumes Claude Code. A declaration tells a caller what it may use. It does not supply an implementation.

## Session identity and project scope

- `Descriptor` and `Home` describe a program and its configuration roots. A `ways_core::config::Target` selects a harness and one home. Enablement and approvals belong to that target. Detecting a binary does not enroll it.
- `Discover` returns a `Resolution`. A bound `SessionRef` carries the harness, native ID, member ID and origin. Process ancestry matters in nested shells. Keep native IDs for commands that address a thread and use the member ID for shared state.
- Project configuration lives under `.agents/`. `project_root_of` also recognizes Git repositories. The hook host still exports `CLAUDE_PROJECT_DIR` and macro compatibility variables in `ways-cli/src/cmd/hook/neutral.rs` and `show/helpers.rs`. A new adapter should supply the origin to the host. Migrating the legacy variable names also requires migrating the scripts that consume them.
- The [session screen](ways-cli.md#ways-session) indexes Gen 2 events and joins decision records by member. Its optional `Source` in `ways-cli/src/cmd/introspect/source.rs` supplies native replay detail and a file to watch. The event-only path uses the Ways epoch file. The epoch value counts scans and cannot stand in for turns. A session with no retained Ways events has no replay. A native transcript browser would need a separate history reader.
- A live marker measures recent writes. `Lifecycle` answers the separate question of whether a process is still running. Idle agents may be present without a live marker.

## Facility review

The [capability table](harness-capabilities.json) records each adapter's declaration. The `harness_capabilities` test checks that every declared facility has a row here.

| Facility | Shared contract or implementation boundary | Remaining assumptions and verification |
|---|---|---|
| `hook:session-start` | `HookEventKind::SessionStart` and `StartSource` | Test startup, resume and compact separately. The first recorded event can precede the first retained start. |
| `hook:prompt` | `PromptSubmit` and `HookOutput` | A prompt scan opens a turn only when its decision has `turn_start`. Exercise typed and peer input separately. |
| `hook:pre-tool` | `PreTool` and the tool catalog | Each adapter decodes its tool input. Codex patch paths and Claude file tools have different shapes. |
| `hook:post-tool` | `PostTool` | The shared event omits tool output. Claude-specific postchecks need a declared input before another host can use them. |
| `hook:stop` | `Stop` and `HookOutput` | Test re-entry, bounded output and queue consumption. An idle wake requires separate delivery support. |
| `hook:pre-compact` | `PreCompact` and the adapter's output budget | Claude can provide instructions. The Codex decoder recognizes the event, but the installed hooks do not supply a compaction handoff through it. |
| `hook:subagent-start` | Facility declaration and Claude subagent hook | No shared event carries a child identity and task stash yet. Gate the Claude hook until a second adapter can supply them. |
| `hook:task-created` | Facility declaration and Claude task hook | Task creation and task storage are separate capabilities. Avoid requiring a native task hook in shared guidance. |
| `hook-if` | `ActivationSpec` hook entries | A native filter expression belongs to its host. Verify unsupported filters cannot silently widen a hook. |
| `mod` | Activation extension and host-specific code in `plugins/` | Claude's mod API supplies listening, relay and boundary calls. A Codex plugin has a different runtime. |
| `plugin-install` | `ActivationSpec`, `ItemKind`, `Registration` | Test install, second plan and withdrawal in two homes. Preserve user entries and leave the other home enabled. |
| `mcp` | `ways-mcp` and `McpBinding` | Resolve the caller from connection metadata. Test that one connection serving two sessions keeps their identities separate. |
| `mcp-register` | `Registration`, `ToolPolicy`, `ToolStorage`, `HookReview` | Review belongs to the target. Claude user rules and Codex plugin fields differ. Changed hooks can require fresh trust. |
| `mcp-channel` | `DeliveryState`, `WakeRequest`, `WakeResult` describe delivery and wake | A wake signals pending work. Replies use MCP. Claude mod delivery and Codex scheduled wake need independent cold-start tests. |
| `transcript` | `Usage`, `TurnUsage` and optional replay detail | Claude supplies transcript joins. Codex currently supplies Ways events only. The engine reads a count, a window and a subagent's record through `Usage`; the prose of a turn still has a Claude reader. Verify that a sibling transcript cannot supply missing usage. |
| `session-registry` | `Discover`, `Lifecycle`, `Sighting` and the Attend registry | Native session files are optional. The fallback in `cmd/list.rs` still searches Claude transcripts for an unbound human shell. |
| `prompt-cache` | Facility declaration and Attend keepwarm policy | Cache timing is provider-specific. An available wake path alone gives no evidence of cache retention. |
| `compaction-control` | Facility declaration and Claude mod boundary execution | The judge recommends an action. No general host contract confirms completion and resumes a turn yet. Keep handoffs readable independently of automation. |
| `model-call` | Facility declaration and judge provider selection | Claude's session-model mod is specific to that host. External judge credentials are a separate path. |
| `settings-merge` | `Document`, `Format`, `Owned` and the activation driver | Verify managed keys and unrelated entries independently. A running host may rewrite its own settings. |
| `skills-dir` | Activation projection and target policy | Audit the tools and paths each projected skill requires. A readable skill can still assume Claude's task tools. |
| `agents-dir` | Facility declaration and Claude agent projection | Subagent definitions and launch semantics need a host mapping before projection elsewhere. |
| `commands-dir` | Facility declaration and Claude command projection | Keep slash-command syntax in host-specific guidance. Provide the underlying operation when possible. |
| `themes-dir` | Facility declaration and Claude theme projection | Shared terminal palettes do not establish native theme support. |
| `statusline` | `StatusLinePolicy`, `Command` and `McpResource` | Exercise both configuration formats, the provider flag and the common renderer in each selected home. |
| `task-list` | Facility declaration | Wrap and task guidance still names Claude task tools. A portable handoff needs a written list of remaining work even without those tools. |
| `memory-dir` | Facility declaration | A shared handoff uses the project and member key. Native memory paths need a separate adapter. |
| `harness-tools` | Tool catalog and facility declaration | Matching tools and teaching their use are different. Shared ways still name Claude tools and commands. Review the instruction file, tool name and availability together. |
| `compaction-signal` | `StartSource::Compact` and the thread's compaction epoch | A way that was read returns only after a reported compaction, so a harness that reports none shows it once. A subagent's own compaction reaches agent-ways from neither harness: Codex would report it to a PostCompact hook, which is not registered. |
| `token-position` | `Usage::usage` and `TurnUsage::position` | Unknown leaves the position out of a log row, and a `context-threshold` way does not fire. Verify that no adapter reports 0 for a count it cannot read. |
| `idle-wake` | `WakeRequest`, `WakeResult` and `Descriptor::wakes_through_host` | Claude Code's wake is the attend mod and Codex's is `turn/start`, on Linux. attend's host wakes a harness that offers this row and runs no module of ours. Test an idle session, a busy one, a closed one, a refused wake and one whose answer is lost. |
| `message-queue` | Facility declaration | No transport uses a queue: attend's inbox holds messages, and [delivery](../attend-and-monitor/delivery.md#why-codexs-own-queue-is-not-used) says why Codex's does not. A held message must not be delivered a second time at a turn's end. |
| `hook-background` | Facility declaration | Every hook agent-ways registers holds up its event. Text from a background hook arrives with a later request. |

## Where to continue

1. Bind every read to the caller or an explicit session. Cover the remaining project reports, state lookup and context thresholds with two harnesses and two homes. Keep usage unavailable until the host supplies its own measurement.
2. Separate the compaction decision, execution and completion signal. Test the same intent with a Claude mod, a host that only reports compaction, and a host without control. Preserve the handoff in each case.
3. Review the shipped ways and skills for assumptions about `CLAUDE.md`, `AGENTS.md`, task tools, memory, slash commands and environment variables. Keep common instructions in one place and select harness-specific steps by capability. Test both the presence and the absence of that capability.

## References

- [ADR-420](../architecture/attend/ADR-420-each-agent-harness-reaches-attend-and-the-ways-engine-through-adapter-crates-of-its-own-over-a-harness-neutral-core.md): each harness reaches attend and the ways engine through adapter crates of its own.
- [ADR-519](../architecture/platform/ADR-519-gen2-keeps-project-files-in-agents-attend-s-message-history-in-xdg-state-and-its-binaries-at-one-stable-path.md): where project files, message history and binaries are kept.
- [ADR-520](../architecture/platform/ADR-520-every-harness-reaches-agent-ways-through-one-interface-of-detection-activation-configuration-runtime-and-declared-capabilities-with-claude-code-its-first-implementation.md): the one interface every harness is reached through.
