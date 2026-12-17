---
contract: adr/v1
kind: decision
verb: change
capability: [install, config]
extends: [ADR-420]
amends:
  - ADR-184#Decision
  - ADR-512#Decision
  - ADR-420#7. Activation under `ways manage`
  - ADR-420#8. Order of work
basis:
  - operator: aaronsb
    level: guided
    said: "one of the most important parts of this is the abstraction from a specific harness. All the same functions are necessary for claude code to work, and claude code can be the first target of abstraction, but a defined interface between configuration,w ays, attend, mcp, installation management etc all need this now. Otherwise the concept of agent-ways won't work because we'd have to start duplicating code for each harness system. As an example, a third harness to add would be gemini"
    via: "the operator in chat with the Claude Code session coordinating gen2, 2026-12-17, copied verbatim into the brief of the subagent that wrote this record; sets the interface, Claude Code as its first implementation and Gemini as the test of a third harness"
  - operator: aaronsb
    level: directed
    said: "I think those 7 items compose what minimum is"
    via: "the operator in chat with the coordinating session, 2026-12-17, agreeing to a list that session wrote, not the operator: the installer notices Codex, the Codex host binary is on disk, its hooks are registered, ways guidance reaches Codex, the Codex session shows in attend, it receives messages, and it can use the ways MCP lookups; item 11"
  - operator: aaronsb
    level: directed
    said: "user installs claude code and codex, logs into both then freshly installs agent-ways"
    via: "the operator in chat with the coordinating session, 2026-12-17, defining minimal viable capability; the acceptance scenario of card D"
  - evidence: "a grep of the core crates on gen2 at ab59a175 for `.claude`, `settings.json`, `CLAUDE_` and `claude` invocations, by the subagent that wrote this record: ways-cli reconcile.rs 92 hits, settings_merge.rs 90, settings/tui/flows.rs 41, attend_mod.rs 39, mcp_register.rs 20, mods.rs 13; ways-core paths.rs 22, config.rs 10, agents/claude_code.rs 6; ways-mcp session.rs reads Claude Code session records through claude-sessions. `reconcile::ClaudeCode` is the only activation plan, `config::Target` has no harness field, `tools/suite-bins` does not list agent-ways-codex, and `scripts/install.sh` sets `DEST=${HOME}/.claude`"
  - evidence: "tools/harness-api on gen2 at ab59a175: HarnessKind (claude-code, codex), MemberId and NativeId, Descriptor with DESCRIPTORS holding Codex only, Discover, Lifecycle, Usage, HookEvent and HookOutput with a byte budget, DeliveryState; tools/hook-host runs a host's operations under one budget and deadline; tools/agent-ways-codex runs the ways operation and a placeholder for attend's drain; tools/agent-ways-codex/tests/dependencies.rs forbids harness-claude and claude-sessions in the Codex host, ways-core, ways-hooks and judge-core, and harness-codex in ways and attend"
  - evidence: "a code-reading draft of Codex support for every feature in docs/reference/features.yaml at ab59a175, written for #1471, not observed behaviour: Codex offers SessionStart, UserPromptSubmit, PreToolUse that can deny, PostToolUse, Stop with decision block and last_assistant_message, and PreCompact; hooks live in `$CODEX_HOME/hooks.json`; MCP servers live in config.toml `[mcp_servers.*]`; skills are read from `~/.agents/skills`. The draft's claims about Codex's approval record and PreCompact's output are replaced by the next two entries"
  - upstream: "codex-cli 0.178.0, read from `--help` and the binary's strings with no session run: `codex mcp add <name> -- <command>`, `codex mcp remove`, `codex mcp get --json`, `codex mcp list --json`, `codex plugin add|list|remove|marketplace`; `--dangerously-bypass-hook-trust`, which runs enabled hooks without persisted trust for one invocation; the strings `hooks.state.\"` and `\".trusted_hash`; the binary names AGENTS.md as its instruction file, `.agents/skills` as user skills, and SubagentStart, PermissionRequest and PostCompact hook outputs beside the six events the adapter decodes (harness-codex `decode`: SessionStart, UserPromptSubmit, PreToolUse, PostToolUse, Stop, PreCompact)"
  - upstream: "codex-cli 0.178.0, observed in a scratch CODEX_HOME with no session and no model call, by the subagent that revised this record on 2026-12-17: `codex app-server generate-json-schema` gives each entry of `hooks/list` a `key`, a `currentHash`, a `trustStatus` of managed, untrusted, trusted or modified, a `sourcePath` and a `displayOrder`. Read in Codex's source at tag rust-v0.178.0 and not run: `hook_key` (codex-rs/hooks/src/lib.rs) builds the key as `<source path>:<event>:<group index>:<handler index>`; `hook_hash` (hooks/src/engine/discovery.rs) hashes the hook's event, matcher and handler; a hook is trusted when the `trusted_hash` stored under its key equals its current hash, modified when another hash is stored there, and untrusted when none is; the TUI's `/hooks` writes `hooks.state.<key>.trusted_hash` into the user's config.toml through the app server's config batch write while Codex runs (tui/src/hooks_rpc.rs); PreCompact's output honours `systemMessage`, and `continue: false` with `stopReason` stops (hooks/src/events/compact.rs). Codex's documentation states none of the key format"
  - upstream: "Gemini CLI documentation at geminicli.com, read 2026-12-17 (hooks, hooks reference, configuration, extensions reference, skills, custom commands, GEMINI.md, subagents, MCP servers); the findings and their URLs are under the desk check and References"
  - upstream: "Google, 'An important update: Transitioning Gemini CLI to Antigravity CLI', 2026-05-19: Gemini CLI stops serving AI Pro, AI Ultra and free Code Assist users on 2026-06-18, stays available on paid Gemini and Gemini Enterprise Agent Platform API keys and enterprise licences, and its skills, hooks, subagents and extensions carry over to Antigravity CLI, where extensions are called plugins"
  - precedent: ADR-420
  - precedent: ADR-184
  - precedent: ADR-519
  - precedent: ADR-714
  - precedent: ADR-706
  - precedent: ADR-142
  - precedent: ADR-511
observable:
  - "run: the conformance suite of item 9 passes for the Claude Code and Codex adapters in a scratch home: plan, apply, then a second plan with no step; two plans with no apply between them print the same plan; every user entry keeps its index on apply; withdrawal leaves every user entry seeded before the apply; a protected value the stub harness changes during an apply survives it; a facility a harness declares unsupported answers a typed unsupported"
  - "run: after card B, the settings-screen goldens under tools/ways-cli/tests/fixtures/settings-tui, the text plan report and the apply-side goldens recorded before the move (settings.json, the base files, the links, and the `claude mcp` and `claude plugin` calls) are byte-identical; the plan JSON differs only by the one named delta the operator approved"
  - "run: the dependency and literal tests of item 8 fail when a core crate gains a path dependency on an adapter or a harness literal outside the allowlist, and pass again when it is removed"
  - "run: `docs/scripts/features check` fails when a feature cell claims yes for a harness that declares a facility the feature relies on unsupported"
  - "see: on a clean home with Claude Code and Codex installed and logged in, a fresh install of agent-ways reaches the seven items of item 11, items 4 to 6 after the user trusts the agent-ways hooks in Codex's `/hooks`, and `ways manage target remove` of the Codex target leaves the user's own Codex hooks and MCP servers and the Claude Code target as they were"
agent:
  name: Claude
  model: claude-opus-5-5
status: proposed
date: 2026-12-17
deciders:
  - aaronsb
related:
  - ADR-142
  - ADR-144
  - ADR-184
  - ADR-415
  - ADR-420
  - ADR-501
  - ADR-511
  - ADR-512
  - ADR-519
  - ADR-706
  - ADR-714
---

# ADR-520: Every harness reaches agent-ways through one interface of detection, activation, configuration, runtime and declared capabilities, with Claude Code its first implementation

## Summary

- **Decided:** agent-ways reaches every agent harness through one interface with six parts: detection, activation, configuration, the runtime, delivery and wake, and a capability declaration. Each part has one contract in a harness-neutral crate and one implementation per harness. The core holds every mechanism that is the same for all harnesses: one plan, apply and withdraw driver, one merge-with-base engine for JSON and TOML documents, one link projector, one registrar for entries a harness's own command line manages, one configuration schema, and one table of what each harness supports. An adapter supplies only data and the code that must read its harness's formats: which files and keys it owns, which entries go there, which commands register what, what its hook payloads look like, and which facilities it has. Claude Code moves behind the interface first with no change in behaviour, and the merge then keeps each of the user's entries at its index for every harness, because Codex keys hook approvals by position. Codex then implements activation, registration and turn-end delivery, which is the minimum the operator set. A third harness adds an adapter crate, a hook host, one row in the harness registry and its capability column, and changes no core path. A dependency test and a literal test keep harness code out of the core.
- **Trades away:** a refactor of the install code that ships nothing a user sees until Codex arrives. A declared spec where code used to be direct, so a harness mechanism the spec cannot describe needs a new item kind in the core before an adapter can use it. A versioned protocol between `ways manage` and each out-of-process host, with its skew to handle. The speed of writing Codex's install as a second copy of the Claude Code path, which would reach the minimum sooner and cost a third copy for the next harness.
- **One-way?** Not yet. gen2 is unpublished, and the crates, traits and spec can change in one session. It becomes one-way at gen2's publication for the persisted parts: a target's `harness` field, the `harnesses.<kind>` configuration keys, the activation base files, and version 1 of the spec protocol.
- **Probes:**
  - *Confident (one-adapter):* adding Gemini, or any later harness, means adding its own crate, its own hook program, one line naming it, and its column in the feature table, and nothing else in agent-ways changes. Where that harness has something agent-ways has no general form for yet, such as comments inside its settings file, agent-ways learns the general form once and every harness can use it. Lean: yes.
  - *Not confident (switch-on):* on a fresh install where Claude Code and Codex are both present, agent-ways switches both on without asking, as it switches Claude Code on today. A harness installed later is reported by the next repair and switched on only when you ask. Lean: yes.
- **Inversion:** at one end, each harness gets its own installer, merge code and configuration, and agent-ways grows a copy per harness. At the other end, the core knows every harness's files, keys and commands, and every harness change edits the core. This record sits between them: the core knows the mechanisms, and each adapter states its harness's facts as data the mechanisms read.

## Context

Terms used here. A harness is an agent program such as Claude Code, Codex or Gemini CLI. An adapter is the crate that knows one harness's files, formats and hook payloads (ADR-420). A host is the program a harness runs for each hook event: `ways` and `attend` for Claude Code, `agent-ways-codex` for Codex. A target is one harness's configuration directory that agent-ways activates (ADR-184). A facility is something a harness offers that a feature relies on, such as a prompt hook or a skills folder, as `docs/reference/features.yaml` names them.

ADR-420 split the runtime into a harness-neutral core and adapters, and `harness-api`, `harness-claude`, `harness-codex`, `hook-host` and `agent-ways-codex` implement that split for identity, presence, usage and hook input and output. ADR-420 also named an Activate capability and said targets gain a harness kind, but nothing implements it. The install and configuration half is Claude Code code inside the core crates: the settings.json merge, the reconciler's only plan type `ClaudeCode`, MCP registration through `claude mcp`, mod installation through `claude plugin`, the projection root `~/.claude`, `CLAUDE_CONFIG_DIR`, and an installer that sets its destination to `~/.claude` (basis, survey). The feature catalog lists harness facilities, but nothing in code declares which harness has which.

The operator set the minimum for Codex as seven items on one machine where Claude Code and Codex are installed and logged in, and agent-ways is then installed fresh (item 11). The operator also said that a defined interface between configuration, ways, attend, MCP and installation management is needed now, because without it agent-ways would duplicate code for each harness, and named Gemini as the example of a third harness. Writing Codex's install as a copy of the Claude Code path would reach the minimum and start that duplication, so this record defines the interface first and reaches the minimum through it.

## Decision

### 1. The six parts of the interface

| Part | Contract | Owner crate | Each harness supplies |
|---|---|---|---|
| Detection | `Descriptor`: program name, home variable, default home, version arguments, session binding; `ways manage detect` | `harness-api` (data), `ways-cli` (verb) | its row in the registry |
| Activation | `ActivationSpec`: a list of items of a closed set of kinds; one driver for plan, apply and withdraw | spec types in `harness-api`; driver, codecs and base store in `activation-core`; each spec in its adapter | its spec, and readers for any native command output |
| Configuration | `targets[].harness`; `harnesses.<kind>.{judge, extensions, delivery}`; one schema for every kind | `ways-core` (config), `agent-settings` (schema) | nothing; a key specific to one harness needs a decision |
| Runtime | `Discover`, `Lifecycle`, `Usage`, `HookEvent` and `HookOutput` with a budget, the tool map (ADR-706) | `harness-api` traits; adapters implement; hosts compose | decode, render, budgets, tool map, identity evidence |
| Delivery and wake | `DeliveryState`; a turn-boundary render; an optional `Wake` | attend's core; adapters render | its turn-end output shape and any wake transport |
| Capabilities | a `Facility` by `Support` table in each descriptor; `ways harness capabilities --json` | `harness-api` | its column |

`activation-core` is a new crate. It does I/O, so it cannot live in `harness-api`, which does none. Like every core crate it depends on `harness-api` and on no adapter.

### 2. Detection

- Every harness has a descriptor in `harness-api`'s registry, Claude Code included. Today only Codex has one, for its session binding, and it already names the harness's program (`program`) and npm package. The descriptor gains the variable that names the harness's home and the default home, the subfolder a home variable points above where a harness uses one (Gemini CLI's `GEMINI_CLI_HOME` names the parent of `.gemini`), the arguments that print its version, and the host the activation driver asks for its spec (item 3).
- `ways manage detect [--json]` reports each harness in the registry: whether its program is on `PATH` and at which version, whether its home exists, and whether a target records it. It reads only what the descriptors name, so it needs no adapter linked.
- `scripts/install.sh` loses its fixed destination, `DEST="${HOME}/.claude"`. After it stages the app and builds the binaries, it runs the repair under its fixed name, today `ways reconcile --source <app> --dest "$DEST"`, and from card A2 the same command with no `--dest`, so the repair converges every target the list holds (item 4). The installer holds no harness logic. Its clobber mode is the one other use of `DEST`: it moves `~/.claude` aside before a reinstall (open question 5).
- With no `targets` key, the default list holds the default home of each harness `detect` finds whose host the suite ships, each enabled, and the next repair writes the list down. A descriptor names its host (item 3), so a harness joins the default list in the release that ships its adapter and host, and not before. Claude Code's default home stays in the list whether or not `claude` is on `PATH`, as today. This replaces ADR-184's single default directory.
- ADR-184's bootstrap, which no code implements yet, runs only while no `targets` key exists. So it runs once, in the first repair of an install, before that repair writes the default list. It adds the detected default homes without asking, as the default target is added today, and asks about the directories it can only guess, such as a second `CLAUDE_CONFIG_DIR` or a `CODEX_HOME` set in a shell rc file. Unattended, it writes the default list without the guesses and prints the command that adds each one. After the list is written the bootstrap does not run again. A later `repair` reports each detected home and each guessed directory that the list lacks, with the command that adds it, and nothing activates it unasked.

### 3. Activation

- An adapter produces an `ActivationSpec` for one target: the target's home, the app's binary directory, and a list of items. The driver in `activation-core` turns the spec and the target's base into a plan, applies the plan under `--commit` (ADR-511), and withdraws by the rule the merge bullet below states. The driver is the only code that writes a harness's files or runs a harness's registration commands.
- The item kinds are a closed set in `harness-api`, each one a mechanism that is the same for every harness:
  - `Link`: a link from a path in the harness's home to a folder in the app, such as `skills`. A link is owned per target, and a path two targets want, such as `~/.agents/skills` that Codex and Gemini CLI both read, is removed only when no enabled target wants it.
  - `HookEntries`: entries in an event-keyed table of a document, at a pointer the adapter names, each entry a template whose command names `{bin}` or `{app}`. An entry is ours when its command runs a binary under an owned root, as `command_is_ours` decides today.
  - `StringSet`: strings in a list at a pointer, such as Claude Code's `permissions.allow`.
  - `Scalar`: one key's value, with the user's earlier value kept in the base and restored on withdrawal, as the `theme` key is today.
  - `NamedEntry`: one named entry, such as an MCP server, reached either through a document at a pointer or through the harness's own command line (`add`, `remove`, and a read that returns the current value).
  - `Extension`: a plugin or extension installed through the harness's command line, with the ownership record, version floor and manual-removal rules ADR-512 set for Claude Code's mods.
  - `Protect`: a pointer that belongs to the harness and the user, which the driver never writes and never reverts. A spec whose other items would write under a protected pointer fails to plan. The driver's audit leaves protected pointers out of the view it compares, so a change the harness makes there during an apply, such as an approval the user gives in a running Codex, neither fails the audit nor is undone.
- A document is a file in one of the formats `activation-core` provides: JSON with key order kept, and TOML through `toml_edit`, which keeps the user's comments and layout. A format is harness-neutral, so a harness that needs another, such as JSON with comments, adds a codec to the core once.
- The merge is today's three-way merge, generalised from settings.json to any document and slice, and it keeps every entry the user wrote at its index. On apply, the driver removes the entries the base recorded that it no longer wants, refreshes in place an entry of ours whose command changed, leaves every other entry where it is, and appends a new entry of ours at the end of its event's list. Today's merge differs: for each event it keeps the live entries that are neither in the base nor ours, then appends all of ours (`settings_merge::merge_impl`), so a hook the user placed after ours moves above ours at the next repair. Claude Code runs a matching hook wherever it sits, so the move never mattered there. Codex keys each hook's approval, and its enabled flag, by the hook's file and its indexes in that file (the review bullet below), so a moved hook of the user's would lose its approval. Card B moves today's rule unchanged, and card B2 replaces it with this one for every harness.
- Withdrawal keeps today's rule, which becomes the contract. A hook entry is removed only when it equals one the adapter's spec ships, raw or with its command quoted as the merge writes it, rendered for each root the base records the hooks were rendered for, or one in the spec's list of earlier forms, such as Claude Code's gen1 table. The base and the ownership predicate are not consulted for hooks, because either can name a hook the user wrote (`settings_merge::withdraw`, and the reconcile test that withdrawal keeps a user hook the predicate claims and one an over-recording base lists). Strings and scalars are removed by the base, which is the only record of what agent-ways added there. Removing an entry of ours moves every entry after it up one index, and the plan lists each such user entry as awaiting review where the harness keys approvals by position (open question 2).
- Every write keeps a backup and checks that the user's view of the document is unchanged, as `settings_merge` does today. Before it writes a document, the driver reads it again and plans that target again when it changed since the plan. When the audit fails, the driver restores the backup only if the document still holds what the driver wrote; otherwise it stops and reports, so a revert never overwrites a write the harness made in between.
- An entry in a file that the harness itself writes while it runs is registered through the harness's command line and not merged into the file. Claude Code's MCP registration in `.claude.json` already works this way. Codex's MCP registration uses `codex mcp add` and `remove`, because Codex writes hook approvals into the same `config.toml` when the user reviews hooks in a running session (basis, the rust-v0.178.0 source; Codex's documentation does not say so). The Codex spec therefore writes nothing into `config.toml` itself.
- The base for a target is stored under `$XDG_STATE_HOME/agent-ways/targets/<key>/`, where `<key>` encodes the target's home directory, as every target other than the default one is stored today (`reconcile::base_path_for`). No store path names a harness (ADR-519 item 4). Two harnesses never share a home, so the key alone keeps their bases apart. The default Claude Code target keeps its base where every install before ADR-184 wrote it, `$XDG_STATE_HOME/agent-ways/settings-applied.json`, with its mod marketplace record beside it, so card B moves no base file. Each further document a spec touches gets its own base file in the target's folder.
- A spec may name where the harness reviews new hooks. When it does, every hook entry the plan adds, whose command changes, or whose index changes is listed as awaiting review there, such as Codex's `/hooks`. The driver never writes the harness's record of that review, and the Codex spec declares that record, `hooks.state` in `config.toml`, a `Protect` item. The design holds however Codex keys the record. What was observed, read and inferred about Codex 0.178.0 is in the basis: each approval is stored as `hooks.state."<key>".trusted_hash`, where the source builds `<key>` from the hook file's path, the event, the group's index and the handler's index, and the hash covers the hook's event, matcher and handler. That a hook whose indexes change then shows as untrusted, or as modified when another hook's hash is stored at its new key, is inferred from that source and was not run. If the key were a hash alone, keeping indexes would cost nothing and protect nothing; because it is positional, keeping indexes is what keeps a user's approvals.
- The plan has one shape for every harness, under ADR-511's report: a step per item with its state (add, keep, refresh, replace, remove, kept-for-user, blocked, awaiting review, or unsupported with its reason). It replaces today's Claude-shaped `Plan` and `SettingsPlan` (`reconcile.rs`), so the plan's JSON changes shape in card B; the text report does not (card B).
- `ways manage` links the Claude Code adapter, because `ways` is Claude Code's host (ADR-420 item 1), and asks it for the spec in process. For any other harness it runs the host the descriptor names as `<host> activation spec --protocol 1` and reads the spec as JSON, which is the versioned plan interface ADR-420 item 7 set, narrowed to data. A host that is missing or speaks another protocol version makes that target's plan say so and blocks its apply; the other targets proceed. `ways activation spec --harness claude-code --protocol 1` prints Claude Code's spec the same way, so one test compares both routes.
- A harness mechanism the item kinds cannot describe needs a new kind in `activation-core`, decided once for every harness, before an adapter may use it. An adapter never writes a file or runs a command itself.
- The instruction-file pointer, a line in `CLAUDE.md`, `AGENTS.md` or `GEMINI.md`, is a `NamedEntry` in a Markdown block between markers. No harness uses it today, because the core posture reaches every harness through its session-start hook. A harness without a session-start hook that can add context would use it.

### 4. Configuration

- A target gains `harness`, and a target written without it is a Claude Code target, as ADR-420 item 7 set. A target's own configuration file keeps its default for every harness, `$XDG_CONFIG_HOME/agent-ways/targets/<key>/config.yaml`, where `<key>` encodes the target's home directory, so no path names a harness.
- The user configuration gains `harnesses.<kind>`, with the same keys for every kind: `judge`, the binding ADR-714 item 3 placed there; `extensions.<name>`, the wanted state of each shipped extension; and `delivery`, attend's delivery settings. One schema in `agent-settings` covers every kind, so `ways settings` shows and edits them without code per harness. A key that only one harness needs is added by a decision, never by an adapter.
- `mods.<name>` (ADR-512) is read as `harnesses.claude-code.extensions.<name>`, and gen2 writes the new key. A value in both places takes the new key's.
- Project settings stay in `.agents/ways.yaml` (ADR-519 item 1), which no harness owns.

### 5. Runtime

- The runtime contracts are those ADR-420 decided and `harness-api` holds. This record adds no trait to them. It adds the rule that every shared binary resolves its caller through `resolve_first` over the adapters its composition root installs and the descriptors' generic resolver, and through no direct read of a harness's files. `ways-mcp` reads Claude Code session records through `claude-sessions` today and moves to that rule, so `ways_status` and the lookups bind a Codex session as well.
- A host registers its session with attend on its session-start event as a shared operation (#1474), so a session is on attend's roster from its first hook with no manual step.
- Each adapter checks in a test that every event its spec registers decodes, and that every event it decodes is in its spec or declared optional. The registration and the decoder then cannot drift apart.

### 6. Delivery and wake

- attend's core owns the drain, the queue, retries, deduplication, the re-entry guard and the delivery states (ADR-420 item 5). A host's Stop operation calls that drain, and the adapter renders the result in its harness's turn-end shape: Claude Code's Stop output, Codex's `decision: block` with the messages as the reason, and for Gemini CLI `AfterAgent` with `decision: deny`, whose reason Gemini CLI sends as the next prompt.
- `Wake` is an optional capability: start a turn in an idle session and report the submission. Claude Code has it through the attend mod, Codex will have it through `turn/start` (#1476), and a harness without it queues messages for its next turn. The minimum needs no wake.

### 7. The capability declaration

- `harness-api` gains `Facility`, one variant per facility in `features.yaml`, and `Support`: `Supported`, `Partial(reason)`, `Unsupported(reason)` or `Unknown`. Each descriptor carries a table of every facility, so a new facility forces an answer from every harness at compile time.
- A core operation that needs a facility asks the table first. When the harness lacks it, the operation returns `harness_api::Unsupported { harness, facility, reason }`, the CLI prints the reason in plain words, and the activation plan lists the item as unsupported. No operation falls back to Claude Code's behaviour.
- `ways harness capabilities --json` prints the tables. `features.yaml` becomes a checked copy: `docs/scripts/features check` reads that output and fails when the file lacks a column for a harness in the registry, when its facility list differs from `Facility`, or when a feature's cell for a harness claims `yes` or `partial` while a facility the feature relies on is unsupported there.
- An adapter's tests check its own claims: a facility declared supported has a test that exercises it, and one declared unsupported has a test that it answers unsupported.

### 8. What moves out of the core, and what keeps it out

- Into `activation-core`, generalised: the three-way merge, the base store, the self-audit and backup (`settings_merge.rs`); the plan, apply and withdraw driver and the link projector (`reconcile.rs`, `manifest.rs`); the command-line registrar (`mcp_register.rs`); the extension ownership and version rules (`attend_mod.rs`, `mods.rs`); and the hook command templates `{bin}` and `{app}` (`hook_command.rs`).
- Into `harness-claude`, as the Claude Code spec and its readers: the shipped hook templates and the gen1 hook table, `WAYS_PERMS` and `WAYS_DENY`, the `theme` key, the `claude mcp` and `claude plugin` command lines and the parsing of their output, the location of `.claude.json` under `CLAUDE_CONFIG_DIR`, the projection root `~/.claude` and `current_config_dir` (`ways-core/src/paths.rs`), the language reader (`ways-core/src/agents/claude_code.rs`), the memory seed (`ways-cli/src/cmd/memory_seed.rs`, which `init.rs` calls), and `ways-mcp`'s session-record walk.
- What stays in `ways-cli`: the `ways manage` verbs, which build targets from configuration, ask each adapter for its spec and hand it to the driver; the report rendering; and the composition roots. The settings screens render the one plan shape.
- The dependency test leaves `agent-ways-codex/tests/dependencies.rs` for a crate of its own that lists the core crates once (`harness-api`, `activation-core`, `hook-host`, `ways-core`, `ways-hooks`, `judge-core`, `agent-settings`, the attend core crates) and checks that none reaches any adapter, and that each host reaches only its own harness's adapter. Adding an adapter adds a row there.
- A literal test scans the non-test sources of the core crates and of `ways-cli` outside its composition roots for harness literals: `.claude`, `.codex`, `.gemini`, `CLAUDE_`, `CODEX_`, `GEMINI_`, `settings.json`, `config.toml`, and a program name in a `Command`. Each remaining hit sits in an allowlist with its reason and the issue that removes it. The list may only shrink, apart from a decision that adds to it.

### 9. The conformance suite

- A test crate, built and never shipped, links every adapter and runs one suite against each in a scratch home with a stub of the harness's program that records each call and answers from a fixture.
- Detection: with the stub on `PATH` and the home present, `detect` reports the harness; with neither, it does not.
- Activation: a home seeded with the user's own entries in every document the spec touches, including comments in a TOML file and a user hook before and after ours in each event; plan, apply, then a second plan with no step; two plans with no apply between them print the same plan; each user entry has the same index after the first apply, after a second apply, and after an apply that refreshes a changed command of ours; withdrawal returns each document to the user's seeded view and keeps every user entry, and its plan lists as awaiting review each user entry whose index it changes where the spec names a review place; every `Protect` value is unchanged after apply and withdrawal, and a protected value the stub harness changes between plan and apply survives the apply; a shared link stays while another enabled target wants it.
- Protocol: for each adapter, the spec printed by its host under `--protocol 1` equals the spec the adapter builds in process.
- Capabilities: for each facility declared unsupported, the operation that needs it returns `Unsupported`, and the plan lists its items as unsupported.
- Runtime: the paired fixtures of ADR-420 item 1 run against each host, and #1501's continuity trace joins this suite when that record lands.

### 10. Cards

Each card is one pull request into `gen2`. They land in the order A, A2, B, B2, C, D; A2 and B touch different code and may land in either order.

- **A. The interface.** `Facility`, `Support`, `Unsupported`, the descriptor's new fields and a descriptor for Claude Code in `harness-api`; the `ActivationSpec` types and protocol version 1; `activation-core` with the driver, the JSON and TOML codecs, the base store and the item kinds; `ways manage detect` and `ways harness capabilities`; the dependency test crate and the literal test with today's allowlist; `features check` against the declaration. Acceptance: the driver's unit tests over synthetic documents cover every item kind's plan, apply and withdraw, including a TOML file whose comments survive; `features check` passes; nothing a user runs changes.
- **A2. Targets name their harness.** `Target` in `ways-core/src/config.rs` gains `harness`, read as Claude Code when absent; the default target list of item 2, built from the descriptors that name a host the suite ships, and the bootstrap's single run; `harnesses.<kind>` in the user configuration and in `agent-settings`' schema, with `mods.<name>` read as `harnesses.claude-code.extensions.<name>` (item 4); `scripts/install.sh` runs the repair with no `--dest`, and `DEST` remains only in the clobber mode until open question 5 is answered. Acceptance: a configuration written before this card reads with every target a Claude Code target, and a repair writes it back unchanged apart from the keys this card adds; with no `targets` key and stub `claude` and `codex` programs on `PATH`, the written list holds Claude Code's home, and holds Codex's home as well only under a test descriptor that names a host; the bootstrap runs on the first repair and not on the second; `mods.<name>` and `harnesses.claude-code.extensions.<name>` read the same, and the new key wins when both are set; `ways settings` shows `harnesses.*` with no screen code per harness; `make test-hooks` passes with the installer test asserting that the installer passes no `--dest`; the settings-screen goldens are byte-identical except each frame that shows the new keys, each listed in the pull request as a named delta.
- **B. Claude Code behind the interface.** First, in a commit of its own, record goldens for fixture homes that include a user hook before and after ours, a user permission, a user `theme` and a user MCP server: the plan of `ways manage target plan` as text and as JSON; and, after apply, the written settings.json, the base files, a listing of every link in the target with what it points at, and the calls a stub `claude` program records for `claude mcp` and for `claude plugin` (from `attend_mod.rs` and `mods.rs`). Then `harness-claude` builds the Claude Code spec, `ways manage` drives it through `activation-core`, and the code item 8 names leaves `ways-cli` and `ways-core`. Acceptance, byte-identical: the 47 settings-screen goldens in `tools/ways-cli/tests/fixtures/settings-tui`, among them `install-plan-report` and `install-plan-error`, the only two that render a plan; the text plan; and every apply-side golden. Changed by design: the plan JSON, which takes the one plan shape of item 3; its new golden is re-blessed once under the operator's approval as a named intended delta, and the pull request shows the old and new documents side by side. The tests in `settings_merge.rs` and `reconcile.rs` call today's Claude-shaped functions, such as `merge(live, hooks, &Owned, deny_secrets, want_theme)`; each moves to the driver through a Claude Code spec built in the test, and keeps its fixture and its assertion. `make test-hooks` passes; the conformance suite passes for Claude Code, apart from its position checks, which card B2 turns on; the literal allowlist is smaller than after card A.
- **B2. The merge keeps positions.** `activation-core` replaces today's filter-and-append rule with item 3's rule, for every harness. Acceptance: the conformance suite's position checks pass for Claude Code; of card B's goldens, only the settings.json of the fixture with a user hook after ours changes, re-blessed under the operator's approval as a named intended delta in which that hook keeps its index; every other golden is byte-identical.
- **C. Codex to the minimum.** The Codex descriptor's home fields (`CODEX_HOME`, `~/.codex`) and its host, `agent-ways-codex`, which puts Codex's home in the default list (card A2); the Codex spec: `HookEntries` in `$CODEX_HOME/hooks.json` for SessionStart, UserPromptSubmit, PreToolUse, PostToolUse and Stop running `{bin}/agent-ways-codex`, with PreCompact, which the adapter also decodes, declared optional; a `NamedEntry` for the `agent-ways` MCP server through `codex mcp`; a `Link` for `~/.agents/skills`; a `Protect` over `hooks.state` in `config.toml`; and review in `/hooks`; `agent-ways-codex activation spec`; `agent-ways-codex` in `tools/suite-bins` with its build workflow, installed to the stable binary directory (ADR-519 item 3); the shared register operation on SessionStart and attend's drain on Stop in place of the placeholder (#1474); `ways-mcp` binding through the resolver. Acceptance: each of the seven items in item 11 has a test that runs against a stub `codex` program in a scratch home, and card D's hermetic tier runs those tests together; item 3's test seeds a user hook before and after where ours go in `hooks.json` and checks both keep their indexes; the conformance suite passes for Codex; the Claude Code goldens are unchanged.
- **D. The clean-home acceptance.** A script that, in a home it creates, installs agent-ways fresh and checks the seven items, then removes the Codex target and checks that the user's own Codex entries and the Claude Code target are as they were, then uninstalls and checks the same for both. Its hermetic tier uses stub `claude` and `codex` programs and runs in CI. Its live tier uses real, logged-in Claude Code and Codex. A host runs one agent-ways generation at a time (ADR-519 item 5), and north runs gen1, so the live tier runs in a separate home on another machine or in a container, never in north's home. The live tier has one manual step: after the install, the tester opens Codex in the test home and trusts the agent-ways hooks in `/hooks`, and the script waits for that before it checks items 4 to 6. Codex runs no untrusted hook, and agent-ways never writes the trust record. The script does not use `--dangerously-bypass-hook-trust`, which skips the trust check for one invocation, because the user's path runs through the review. Acceptance: both tiers pass, and the live tier's log, with the manual step marked, is attached to the pull request.

Later cards, outside the minimum: Claude Code's hook decoding and rendering moves from `ways-cli` into `harness-claude`, so `ways hook` becomes a composition root over `hook-host` as `agent-ways-codex` is; Codex's idle wake (#1476); skills with entries per harness (#1499); continuity through declared capabilities (#1501); the status snapshot (#1487); a Codex plugin as an alternative packaging of its spec, registered as a plugin or as direct entries and never both (ADR-420 item 7).

### 11. The minimum, item by item

| Item | Reached through | Card |
|---|---|---|
| 1. The installer notices Codex | the Codex descriptor's home fields and host, and the default target list (item 2) | A2, C |
| 2. The Codex host binary is on disk | `agent-ways-codex` in the suite, at the stable binary path | C |
| 3. Its hooks are registered | the Codex spec's `HookEntries`, applied by the driver with the user's hooks kept at their indexes, awaiting review in `/hooks` | A, B2, C |
| 4. Ways guidance reaches Codex | the Codex host's ways operation, which exists, now registered and trusted by the user | C |
| 5. The session shows in attend | the shared register operation on SessionStart | C |
| 6. It receives messages | attend's drain on Stop, rendered as `decision: block` | C |
| 7. It can use the ways MCP lookups | the `agent-ways` MCP entry through `codex mcp`, and `ways-mcp` bound through the resolver | A, C |

Items 4 to 6 run through hooks, and Codex runs a hook only after the user trusts it in `/hooks`; agent-ways never writes that record. A fresh install therefore reaches items 1, 2, 3 and 7 on its own, and items 4 to 6 after one manual step: the user opens Codex and trusts the agent-ways hooks in `/hooks`. The installer's report and the repair's plan name that step.

## Desk check: Gemini CLI as the third harness

The check reads Gemini CLI's documentation at geminicli.com on 2026-12-17. Nothing was installed or run. Google's notice of 2026-05-19 says Gemini CLI stopped serving consumer subscriptions on 2026-06-18 and stays available on paid API keys and enterprise licences, with Antigravity CLI (`agy`) as its successor. The documentation pages carry that notice. The check therefore also notes Antigravity CLI where its documentation differs.

| Part | Gemini CLI | Fits? |
|---|---|---|
| Detection | program `gemini`; home `~/.gemini`, or `$GEMINI_CLI_HOME/.gemini` | Yes, with the descriptor's subfolder field |
| Hook registration | `hooks` in `~/.gemini/settings.json`, an event-keyed table of `{matcher, sequential, hooks: [{type: "command", command, name, timeout}]}`, timeout in milliseconds | Yes: `HookEntries` in a JSON document |
| Hook review | project hooks are fingerprinted and a changed one warns before it runs; `/hooks` lists, enables and disables; `hooksConfig.disabled` holds the user's disabled hook names | Partly: `Protect` over `hooksConfig.disabled`; whether user-level hooks are fingerprinted is not documented |
| Events | SessionStart (context; source startup, resume or clear; not on compaction), BeforeAgent (prompt, context), BeforeTool (deny), AfterTool (context), AfterAgent (deny sends the reason as a new prompt; `stop_hook_active`), PreCompress (no output), SessionEnd (best effort), and model-level events agent-ways has no use for | Yes: session start, prompt, pre-tool, post-tool and stop map to the neutral events; pre-compact output is unsupported |
| Hook payload | `session_id`, `transcript_path`, `cwd`, `hook_event_name`, `timestamp`; hooks also get `GEMINI_SESSION_ID` | Yes: identity from the payload, member id derived as for Codex |
| Tool-shell binding | not documented whether a shell the model runs sees `GEMINI_SESSION_ID` | Unknown: hand-run `attend` in a Gemini shell may have to answer unbound |
| MCP | `mcpServers.<name>` in settings.json, or `gemini mcp add -s user` and `gemini mcp remove`; tools reach the model as `mcp_<server>_<tool>` | Yes: `NamedEntry` through the document or the command line |
| Skills | `~/.gemini/skills/` or `~/.agents/skills/`, `SKILL.md` per folder | Yes: the shared `~/.agents/skills` link Codex also uses |
| Subagents | `~/.gemini/agents/*.md`, YAML front matter with `name`, `description`, `tools`, `model` | No link: Claude Code's agent files name Claude Code's tools, so a renderer per harness is needed; unsupported until one exists |
| Custom commands | `~/.gemini/commands/*.toml` with `prompt` and `description` | No link: a renderer is needed; unsupported until one exists |
| Extensions | `gemini extensions install|uninstall|link|enable|disable`; `gemini-extension.json` bundles MCP servers, a context file, `hooks/hooks.json`, skills, agents, commands and themes; install and changed hooks ask for consent | Yes: `Extension`, as an alternative packaging of the spec, never both |
| Instruction file | `~/.gemini/GEMINI.md`; `context.fileName` may list `AGENTS.md` | Not needed: SessionStart adds context |
| Configuration | `harnesses.gemini.*` with the shared keys | Yes |
| Turn-end delivery | AfterAgent `decision: deny` with the messages as the reason | Yes |
| Idle wake | no documented way to start a turn from outside | Unsupported |
| Usage | `transcript_path` is given; its format is not documented | Unknown |
| Model call for a subscription engine | a non-interactive mode was not checked | Unknown |
| Statusline | no command-driven statusline; `ui.footer.items` chooses built-in items | Unsupported |
| Task list, memory folder | none documented | Unsupported |

What the check shows the core must have, and this record therefore decides now: a descriptor field for a home variable that names a parent folder; link ownership shared between targets, since `~/.agents/skills` serves Codex and Gemini CLI; and entry templates that carry extra fields such as a hook's `name`. What would change the core if confirmed: if Gemini CLI's settings.json accepts comments, `activation-core` needs a JSON-with-comments codec, a harness-neutral addition. Agent files and commands need a render step, a new item kind (`Rendered`) whose transform is adapter code, which this record leaves for when a harness needs it.

Antigravity CLI's documentation differs in ways that also fit. Its hooks live in a file of their own, `~/.gemini/config/hooks.json` or a workspace `.agents/hooks.json`, with the events SessionStart, PreToolUse, PostToolUse, PreInvocation, PostInvocation and Stop, and camelCase payloads naming the session `conversationId`. Its MCP servers live in `~/.gemini/config/mcp_config.json`, and its skills in `~/.gemini/skills/` or `.agents/skills/`. A workspace's hooks are blocked until the user trusts its folders. It has no prompt-submit event by that name, so its adapter would map the first PreInvocation of a turn to the prompt event, which is not yet confirmed.

## Consequences

### Positive

- A third harness costs an adapter crate, a host, a registry row and a column, and the conformance suite tells its author when it is done.
- One merge engine and one driver serve every harness, so a fix to the merge, such as keeping comments or a safer revert, reaches every harness at once.
- `features.yaml` can no longer claim a feature works on a harness that lacks a facility the feature needs.
- The installer stops assuming `~/.claude`, which also fixes the hook commands and memory seed that ignore a `CLAUDE_CONFIG_DIR` target (#1504's drift list).

### Negative

- Card B changes the install code of every Claude Code user with nothing to show for it. Its proof is the goldens recorded before the move, all of which stay byte-identical apart from the plan JSON, whose new shape is the one named change.
- Card B2 changes where a user's hook sits after a repair in Claude Code's settings.json. Claude Code's behaviour does not change, but a user who diffs the file sees the hook stay below ours instead of moving above them.
- Where a harness keys approvals by position, as Codex does, withdrawing one of our hooks moves each user hook after it up one index, and the user reviews those hooks again. The plan says so before `--commit`.
- The spec protocol is a second interface to version. A host and a `ways` of different releases can disagree, and the plan then blocks that target until both update.
- A closed set of item kinds means an adapter author who meets a new mechanism waits for a core change, by design.
- Every harness's facility table must be kept current as harnesses release, and an `Unknown` cell is an honest gap until someone checks it.

### Neutral

- ADR-420's runtime contracts are unchanged. This record adds the activation, detection, configuration and capability halves beside them.
- This record amends ADR-420 item 7 and step 6 of its item 8. Item 7 has the Codex host return its `CODEX_HOME` configuration merge through the versioned plan interface, and step 6 has each adapter merge its own configuration. Here an adapter returns data, its spec, and one driver in the core plans, merges, applies and withdraws for every harness, so the merge, its backup and its audit exist once (Alternatives, "Let each adapter apply its own plan"). Item 7's other rules stand: a target has a harness kind, the user reviews hooks in Codex's `/hooks` and the plan never writes that record, `ways manage` links no Codex adapter, and a capability is registered as a plugin or as direct entries, never both.
- ADR-519's Neutral section left the drop of the `~/.claude/hooks/ways` projection and the `~/.claude/bin` links to the record that changes activation. That drop already landed in gen2 with #1518, card 2 of #1515, so the Claude Code spec starts from an activation that links skills, agents and commands and merges settings.json.
- ADR-184's targets keep their verbs. Their default list grows to every detected harness (item 2).
- ADR-512's mods keep their rules as Claude Code's extensions, under a key every harness shares (item 4).

## Alternatives Considered

- **Copy the Claude Code install path for Codex.** Fastest to the minimum. Rejected by the operator's direction against code per harness: it doubles every later fix and triples with Gemini.
- **Let `ways` link every adapter's activation code.** Simpler than a protocol, with no skew between programs. Not chosen: ADR-420 keeps Codex code out of `ways`, which is Claude Code's host, and the protocol carries only data, so its cost is small. It stays the fallback if the protocol's skew proves costly.
- **Ship each harness's spec as a data file in the app, read by `ways manage`.** No host call and no protocol. Not chosen: the hook events a spec registers would live apart from the decoder that handles them, and the two could drift. The adapter-owned spec keeps them in one crate under one test.
- **Let each adapter apply its own plan.** ADR-420's rule before this record. Each harness would then carry its own merge and its own backup and audit, which is the duplication this record removes.
- **Keep today's filter-and-append merge.** It needs no card B2 and no change to Claude Code's settings.json. Not chosen: it moves a user's hook above ours at every repair, and Codex keys a hook's approval and enabled flag by its index, so the user would review the moved hook again, or find another hook's disabled flag on it.
- **Keep capabilities only in `features.yaml`.** Documentation that nothing checks drifts from the code, which is the state today.
- **An open harness kind, a string instead of an enum.** A new harness would then need no edit to `harness-api`. Not chosen: the enum makes every facility table and every match complete at compile time, and the member-id derivation already depends on the kind's stored name, so one registry line per harness is the cheaper rule.

## Open questions

1. Whether Gemini CLI or Antigravity CLI is the third harness worth building. The desk check finds both fit; Gemini CLI now serves only paid API keys and enterprise licences.
2. How to treat a user's Codex hook that sits after ours when ours are withdrawn. Codex 0.178.0's source keys each approval by the hook file's path and the hook's indexes (basis), so the key does shift, and item 3 lists each such hook as awaiting review. One alternative removes the shift: register our hooks through a hook source of their own, such as a Codex plugin, whose key prefix no user hook shares (the Codex plugin packaging under Later cards). Lean: accept the review for now, and take the plugin packaging when it lands for other reasons.
3. Whether a shell that Gemini CLI or Antigravity CLI runs for the model carries a session id, which decides whether hand-run `attend` can bind there.
4. When the `Rendered` item kind is needed, and whether agent files and commands render per harness or become skills (#1499).
5. What the installer's clobber mode does once the installer names no harness home. Today it moves `~/.claude` aside and removes the app. Lean: withdraw from every target in the list and remove the app, and move no harness home aside, because the home holds the harness's own data and the user's.

## References

- ADR-420: the harness-neutral core and adapters this record extends; item 1 for the crate kinds and hosts, item 5 for delivery states; item 7, activation and the versioned plan interface, and step 6 of item 8, each adapter merging its own configuration, both amended here.
- ADR-184: targets as the unit of activation; the default target list this record extends to every detected harness.
- ADR-142, ADR-144: the XDG application and the one reconciler that the driver generalises.
- ADR-511: every mutating `ways manage` verb reports before `--commit`.
- ADR-512: the wanted state of Claude Code's mods, read here as Claude Code's extensions.
- ADR-519: `.agents/` for project files, the stable binary path, one generation per host, and item 4's rule that no store path carries a harness name, which the base and target configuration paths follow.
- ADR-714: the judge bindings under `harnesses.<kind>.judge`.
- ADR-706: the tool catalog per harness.
- ADR-501: the agent-ways MCP server and its registration.
- ADR-415: the session event record whose field names the neutral hook event follows.
- Gemini CLI documentation, read 2026-12-17: hooks, https://geminicli.com/docs/hooks/ ; hooks reference, https://geminicli.com/docs/hooks/reference/ ; configuration, https://geminicli.com/docs/reference/configuration/ ; extensions, https://geminicli.com/docs/extensions/ and https://geminicli.com/docs/extensions/reference/ ; skills, https://geminicli.com/docs/cli/skills/ ; custom commands, https://geminicli.com/docs/cli/custom-commands/ ; GEMINI.md, https://geminicli.com/docs/cli/gemini-md/ ; subagents, https://geminicli.com/docs/core/subagents/ ; MCP servers, https://geminicli.com/docs/tools/mcp-server/ . Read through a fetch tool that summarises each page, not in full.
- Google, "An important update: Transitioning Gemini CLI to Antigravity CLI", 2026-05-19, https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/ : the dates, who keeps Gemini CLI, and what carries over.
- Antigravity documentation, read 2026-12-17: hooks, https://antigravity.google/docs/hooks.md ; migration from Gemini CLI, https://antigravity.google/docs/gcli-migration .
- OpenAI Codex source at tag rust-v0.178.0, read 2026-12-17 through the GitHub API, in full for the functions named: `hook_key` in https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/hooks/src/lib.rs ; `hook_hash` and `hook_trust_status` in https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/hooks/src/engine/discovery.rs ; `write_hook_trusts` in https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/tui/src/hooks_rpc.rs ; PreCompact output in https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/hooks/src/events/compact.rs . The record takes from them how Codex keys and checks a hook's approval and when it writes `config.toml`.
