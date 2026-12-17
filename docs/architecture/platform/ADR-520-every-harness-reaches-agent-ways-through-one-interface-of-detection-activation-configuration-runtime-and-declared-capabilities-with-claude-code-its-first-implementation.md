---
contract: adr/v1
kind: decision
verb: change
capability: [install, config]
extends: [ADR-420]
amends:
  - ADR-184#Decision
  - ADR-512#Decision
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
  - evidence: "a code-reading draft of Codex support for every feature in docs/reference/features.yaml at ab59a175, written for #1471, not observed behaviour: Codex offers SessionStart, UserPromptSubmit, PreToolUse that can deny, PostToolUse, Stop with decision block and last_assistant_message, and PreCompact with no output; hooks live in `$CODEX_HOME/hooks.json`; Codex records the user's approval of each hook in config.toml under `[hooks.state.\"<path>:<event>:<i>:<j>\"]`; MCP servers live in config.toml `[mcp_servers.*]`; skills are read from `~/.agents/skills`"
  - upstream: "codex-cli 0.178.0, read from `--help` and the binary's strings with no session run: `codex mcp add <name> -- <command>`, `codex mcp remove`, `codex mcp get --json`, `codex mcp list --json`, `codex plugin add|list|remove|marketplace`; the binary names AGENTS.md as its instruction file, `.agents/skills` as user skills, and SubagentStart, PermissionRequest and PostCompact hook outputs beside the five events the adapter decodes"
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
  - "run: the conformance suite of item 9 passes for the Claude Code and Codex adapters in a scratch home: plan, apply, then a second plan with no step; two plans with no apply between them print the same plan; withdrawal leaves every user entry seeded before the apply; a facility a harness declares unsupported answers a typed unsupported"
  - "run: after card B, the settings-screen goldens under tools/ways-cli/tests/fixtures/settings-tui are byte-identical, the plan JSON of the recorded fixture home is byte-identical, and the settings_merge and reconcile tests pass with only their imports changed"
  - "run: the dependency and literal tests of item 8 fail when a core crate gains a path dependency on an adapter or a harness literal outside the allowlist, and pass again when it is removed"
  - "run: `docs/scripts/features check` fails when a feature cell claims yes for a harness that declares a facility the feature relies on unsupported"
  - "see: on a clean home with Claude Code and Codex installed and logged in, a fresh install of agent-ways reaches the seven items of item 11, and `ways manage target remove` of the Codex target leaves the user's own Codex hooks and MCP servers and the Claude Code target as they were"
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

- **Decided:** agent-ways reaches every agent harness through one interface with six parts: detection, activation, configuration, the runtime, delivery and wake, and a capability declaration. Each part has one contract in a harness-neutral crate and one implementation per harness. The core holds every mechanism that is the same for all harnesses: one plan, apply and withdraw driver, one merge-with-base engine for JSON and TOML documents, one link projector, one registrar for entries a harness's own command line manages, one configuration schema, and one table of what each harness supports. An adapter supplies only data and the code that must read its harness's formats: which files and keys it owns, which entries go there, which commands register what, what its hook payloads look like, and which facilities it has. Claude Code moves behind the interface first with no change in behaviour. Codex then implements activation, registration and turn-end delivery, which is the minimum the operator set. A third harness adds an adapter crate, a hook host, one row in the harness registry and its capability column, and changes no core path. A dependency test and a literal test keep harness code out of the core.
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

- Every harness has a descriptor in `harness-api`'s registry, Claude Code included. Today only Codex has one, for its session binding. The descriptor gains the harness's program name, the variable that names its home and the default home, the subfolder a home variable points above where a harness uses one (Gemini CLI's `GEMINI_CLI_HOME` names the parent of `.gemini`), the arguments that print its version, and the host the activation driver asks for its spec (item 3).
- `ways manage detect [--json]` reports each harness in the registry: whether its program is on `PATH` and at which version, whether its home exists, and whether a target records it. It reads only what the descriptors name, so it needs no adapter linked.
- `scripts/install.sh` loses its fixed destination. After it stages the app and builds the binaries, it runs `ways manage repair` as today, and the repair activates the targets item 4 lists. The installer holds no harness logic.
- With no `targets` key, the default list holds the default home of each harness `detect` finds, each enabled, and the next repair writes the list down. Claude Code's default home stays in the list whether or not `claude` is on `PATH`, as today. This replaces ADR-184's single default directory. ADR-184's bootstrap still asks about guessed directories, such as a second `CLAUDE_CONFIG_DIR` from a shell rc file. A harness found after the list is written is reported by `repair` with the command that adds it, and nothing activates it unasked.

### 3. Activation

- An adapter produces an `ActivationSpec` for one target: the target's home, the app's binary directory, and a list of items. The driver in `activation-core` turns the spec and the target's base into a plan, applies the plan under `--commit` (ADR-511), and withdraws what the base records. The driver is the only code that writes a harness's files or runs a harness's registration commands.
- The item kinds are a closed set in `harness-api`, each one a mechanism that is the same for every harness:
  - `Link`: a link from a path in the harness's home to a folder in the app, such as `skills`. A link is owned per target, and a path two targets want, such as `~/.agents/skills` that Codex and Gemini CLI both read, is removed only when no enabled target wants it.
  - `HookEntries`: entries in an event-keyed table of a document, at a pointer the adapter names, each entry a template whose command names `{bin}` or `{app}`. An entry is ours when its command runs a binary under an owned root, as `command_is_ours` decides today.
  - `StringSet`: strings in a list at a pointer, such as Claude Code's `permissions.allow`.
  - `Scalar`: one key's value, with the user's earlier value kept in the base and restored on withdrawal, as the `theme` key is today.
  - `NamedEntry`: one named entry, such as an MCP server, reached either through a document at a pointer or through the harness's own command line (`add`, `remove`, and a read that returns the current value).
  - `Extension`: a plugin or extension installed through the harness's command line, with the ownership record, version floor and manual-removal rules ADR-512 set for Claude Code's mods.
  - `Protect`: a pointer the driver must never write. After every apply the driver checks that each protected value is unchanged and reverts the apply when one moved.
- A document is a file in one of the formats `activation-core` provides: JSON with key order kept, and TOML through `toml_edit`, which keeps the user's comments and layout. A format is harness-neutral, so a harness that needs another, such as JSON with comments, adds a codec to the core once.
- The merge is today's three-way merge, generalised from settings.json to any document and slice: the result for each slice is the live value minus what the base recorded minus what we want, then what we want appended. The driver never reorders an existing entry and appends ours after the user's, which keeps Codex's per-position hook approvals of the user's own hooks where they were. Every write keeps a backup, checks that the user's view of the document is unchanged, and reverts when it is not, as `settings_merge` does today.
- An entry whose file the harness rewrites while it runs is registered through the harness's command line and not merged into the file. Claude Code's MCP registration in `.claude.json` already works this way, and Codex's MCP registration uses `codex mcp add` and `remove`, because Codex writes hook approvals into the same `config.toml`.
- The base for a target is stored under `$XDG_STATE_HOME/agent-ways/targets/<harness>/<key>/`. Claude Code's base keeps its present file names, so no Claude Code install migrates.
- A spec may name where the harness reviews new hooks. When it does, every hook entry the plan adds or whose command changes is listed as awaiting review there, such as Codex's `/hooks`. The driver never writes the harness's record of that review, and the Codex spec declares that record a `Protect` item.
- The plan has one shape for every harness, under ADR-511's report: a step per item with its state (add, keep, refresh, replace, remove, kept-for-user, blocked, awaiting review, or unsupported with its reason).
- `ways manage` links the Claude Code adapter, because `ways` is Claude Code's host (ADR-420 item 1), and asks it for the spec in process. For any other harness it runs the host the descriptor names as `<host> activation spec --protocol 1` and reads the spec as JSON, which is the versioned plan interface ADR-420 item 7 set, narrowed to data. A host that is missing or speaks another protocol version makes that target's plan say so and blocks its apply; the other targets proceed. `ways activation spec --harness claude-code --protocol 1` prints Claude Code's spec the same way, so one test compares both routes.
- A harness mechanism the item kinds cannot describe needs a new kind in `activation-core`, decided once for every harness, before an adapter may use it. An adapter never writes a file or runs a command itself.
- The instruction-file pointer, a line in `CLAUDE.md`, `AGENTS.md` or `GEMINI.md`, is a `NamedEntry` in a Markdown block between markers. No harness uses it today, because the core posture reaches every harness through its session-start hook. A harness without a session-start hook that can add context would use it.

### 4. Configuration

- A target gains `harness`, and a target written without it is a Claude Code target, as ADR-420 item 7 set. A target's own configuration file defaults to `targets/<harness>/<key>/config.yaml`, and a Claude Code target keeps `targets/<key>/config.yaml`.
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
- Into `harness-claude`, as the Claude Code spec and its readers: the shipped hook templates and the gen1 hook table, `WAYS_PERMS` and `WAYS_DENY`, the `theme` key, the `claude mcp` and `claude plugin` command lines and the parsing of their output, the location of `.claude.json` under `CLAUDE_CONFIG_DIR`, the projection root `~/.claude` and `claude_config_dir` (`ways-core/src/paths.rs`), the language reader (`ways-core/src/agents/claude_code.rs`), the memory seed (`init.rs`), and `ways-mcp`'s session-record walk.
- What stays in `ways-cli`: the `ways manage` verbs, which build targets from configuration, ask each adapter for its spec and hand it to the driver; the report rendering; and the composition roots. The settings screens render the one plan shape.
- The dependency test leaves `agent-ways-codex/tests/dependencies.rs` for a crate of its own that lists the core crates once (`harness-api`, `activation-core`, `hook-host`, `ways-core`, `ways-hooks`, `judge-core`, `agent-settings`, the attend core crates) and checks that none reaches any adapter, and that each host reaches only its own harness's adapter. Adding an adapter adds a row there.
- A literal test scans the non-test sources of the core crates and of `ways-cli` outside its composition roots for harness literals: `.claude`, `.codex`, `.gemini`, `CLAUDE_`, `CODEX_`, `GEMINI_`, `settings.json`, `config.toml`, and a program name in a `Command`. Each remaining hit sits in an allowlist with its reason and the issue that removes it. The list may only shrink, apart from a decision that adds to it.

### 9. The conformance suite

- A test crate, built and never shipped, links every adapter and runs one suite against each in a scratch home with a stub of the harness's program that records each call and answers from a fixture.
- Detection: with the stub on `PATH` and the home present, `detect` reports the harness; with neither, it does not.
- Activation: a home seeded with the user's own entries in every document the spec touches, including comments in a TOML file and a user hook before and after ours; plan, apply, then a second plan with no step; two plans with no apply between them print the same plan; withdrawal returns each document to the user's seeded view and keeps every user entry; every `Protect` value is unchanged after apply and withdrawal; a shared link stays while another enabled target wants it.
- Protocol: for each adapter, the spec printed by its host under `--protocol 1` equals the spec the adapter builds in process.
- Capabilities: for each facility declared unsupported, the operation that needs it returns `Unsupported`, and the plan lists its items as unsupported.
- Runtime: the paired fixtures of ADR-420 item 1 run against each host, and #1501's continuity trace joins this suite when that record lands.

### 10. Cards

Each card is one pull request into `gen2`.

- **A. The interface.** `Facility`, `Support`, `Unsupported`, the descriptor's new fields and a descriptor for Claude Code in `harness-api`; the `ActivationSpec` types and protocol version 1; `activation-core` with the driver, the JSON and TOML codecs, the base store and the item kinds; `ways manage detect` and `ways harness capabilities`; the dependency test crate and the literal test with today's allowlist; `features check` against the declaration. Acceptance: the driver's unit tests over synthetic documents cover every item kind's plan, apply and withdraw, including a TOML file whose comments survive; `features check` passes; nothing a user runs changes.
- **B. Claude Code behind the interface.** First, in a commit of its own, record the plan JSON and the settings.json, `.claude.json` calls and links that apply produces for a fixture home, as goldens. Then `harness-claude` builds the Claude Code spec, `ways manage` drives it through `activation-core`, and the code item 8 names leaves `ways-cli` and `ways-core`. Acceptance: the settings-screen goldens in `tools/ways-cli/tests/fixtures/settings-tui` and the new plan goldens are byte-identical; the settings_merge and reconcile tests pass with only their imports changed; `make test-hooks` passes; the conformance suite passes for Claude Code; the literal allowlist is smaller than after card A.
- **C. Codex to the minimum.** The Codex descriptor's detection fields (`codex`, `CODEX_HOME`, `~/.codex`); the Codex spec: `HookEntries` in `$CODEX_HOME/hooks.json` for SessionStart, UserPromptSubmit, PreToolUse, PostToolUse and Stop running `{bin}/agent-ways-codex`, a `NamedEntry` for the `agent-ways` MCP server through `codex mcp`, a `Link` for `~/.agents/skills`, a `Protect` over `hooks.state` in `config.toml`, and review in `/hooks`; `agent-ways-codex activation spec`; `agent-ways-codex` in `tools/suite-bins` with its build workflow, installed to the stable binary directory (ADR-519 item 3); the shared register operation on SessionStart and attend's drain on Stop in place of the placeholder (#1474); `ways-mcp` binding through the resolver. Acceptance: each of the seven items in item 11 has a test that runs against a stub `codex` program in a scratch home, and card D's hermetic tier runs those tests together; the conformance suite passes for Codex; the Claude Code goldens are unchanged.
- **D. The clean-home acceptance.** A script that, in a home it creates, installs agent-ways fresh and checks the seven items, then removes the Codex target and checks that the user's own Codex entries and the Claude Code target are as they were, then uninstalls and checks the same for both. Its hermetic tier uses stub `claude` and `codex` programs and runs in CI. Its live tier uses real, logged-in Claude Code and Codex. A host runs one agent-ways generation at a time (ADR-519 item 5), and north runs gen1, so the live tier runs in a separate home on another machine or in a container, never in north's home. Acceptance: both tiers pass, and the live tier's log is attached to the pull request.

Later cards, outside the minimum: Claude Code's hook decoding and rendering moves from `ways-cli` into `harness-claude`, so `ways hook` becomes a composition root over `hook-host` as `agent-ways-codex` is; Codex's idle wake (#1476); skills with entries per harness (#1499); continuity through declared capabilities (#1501); the status snapshot (#1487); a Codex plugin as an alternative packaging of its spec, registered as a plugin or as direct entries and never both (ADR-420 item 7).

### 11. The minimum, item by item

| Item | Reached through | Card |
|---|---|---|
| 1. The installer notices Codex | the Codex descriptor's detection fields and the default target list (item 2) | C |
| 2. The Codex host binary is on disk | `agent-ways-codex` in the suite, at the stable binary path | C |
| 3. Its hooks are registered | the Codex spec's `HookEntries`, applied by the driver, awaiting review in `/hooks` | A, C |
| 4. Ways guidance reaches Codex | the Codex host's ways operation, which exists, now registered | C |
| 5. The session shows in attend | the shared register operation on SessionStart | C |
| 6. It receives messages | attend's drain on Stop, rendered as `decision: block` | C |
| 7. It can use the ways MCP lookups | the `agent-ways` MCP entry through `codex mcp`, and `ways-mcp` bound through the resolver | A, C |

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

- Card B changes the install code of every Claude Code user with nothing to show for it, and its only proof is that the goldens do not move.
- The spec protocol is a second interface to version. A host and a `ways` of different releases can disagree, and the plan then blocks that target until both update.
- A closed set of item kinds means an adapter author who meets a new mechanism waits for a core change, by design.
- Every harness's facility table must be kept current as harnesses release, and an `Unknown` cell is an honest gap until someone checks it.

### Neutral

- ADR-420's runtime contracts are unchanged. This record adds the activation, detection, configuration and capability halves beside them, and narrows ADR-420 item 7's plan interface to data.
- ADR-184's targets keep their verbs. Their default list grows to every detected harness (item 2).
- ADR-512's mods keep their rules as Claude Code's extensions, under a key every harness shares (item 4).

## Alternatives Considered

- **Copy the Claude Code install path for Codex.** Fastest to the minimum. Rejected by the operator's direction against code per harness: it doubles every later fix and triples with Gemini.
- **Let `ways` link every adapter's activation code.** Simpler than a protocol, with no skew between programs. Not chosen: ADR-420 keeps Codex code out of `ways`, which is Claude Code's host, and the protocol carries only data, so its cost is small. It stays the fallback if the protocol's skew proves costly.
- **Ship each harness's spec as a data file in the app, read by `ways manage`.** No host call and no protocol. Not chosen: the hook events a spec registers would live apart from the decoder that handles them, and the two could drift. The adapter-owned spec keeps them in one crate under one test.
- **Let each adapter apply its own plan.** Each harness would then carry its own merge and its own backup and audit, which is the duplication this record removes.
- **Keep capabilities only in `features.yaml`.** Documentation that nothing checks drifts from the code, which is the state today.
- **An open harness kind, a string instead of an enum.** A new harness would then need no edit to `harness-api`. Not chosen: the enum makes every facility table and every match complete at compile time, and the member-id derivation already depends on the kind's stored name, so one registry line per harness is the cheaper rule.

## Open questions

1. Whether Gemini CLI or Antigravity CLI is the third harness worth building. The desk check finds both fit; Gemini CLI now serves only paid API keys and enterprise licences.
2. Whether Codex's hook approval keys shift when a hook before the user's is withdrawn. The record appends ours after the user's, which avoids it on apply; a user hook added after ours would shift on withdrawal.
3. Whether a shell that Gemini CLI or Antigravity CLI runs for the model carries a session id, which decides whether hand-run `attend` can bind there.
4. When the `Rendered` item kind is needed, and whether agent files and commands render per harness or become skills (#1499).

## References

- ADR-420: the harness-neutral core and adapters this record extends; item 1 for the crate kinds and hosts, item 5 for delivery states, item 7 for activation and the versioned plan interface.
- ADR-184: targets as the unit of activation; the default target list this record extends to every detected harness.
- ADR-142, ADR-144: the XDG application and the one reconciler that the driver generalises.
- ADR-511: every mutating `ways manage` verb reports before `--commit`.
- ADR-512: the wanted state of Claude Code's mods, read here as Claude Code's extensions.
- ADR-519: `.agents/` for project files, the stable binary path, and one generation per host.
- ADR-714: the judge bindings under `harnesses.<kind>.judge`.
- ADR-706: the tool catalog per harness.
- ADR-501: the agent-ways MCP server and its registration.
- ADR-415: the session event record whose field names the neutral hook event follows.
- Gemini CLI documentation, read 2026-12-17: hooks, https://geminicli.com/docs/hooks/ ; hooks reference, https://geminicli.com/docs/hooks/reference/ ; configuration, https://geminicli.com/docs/reference/configuration/ ; extensions, https://geminicli.com/docs/extensions/ and https://geminicli.com/docs/extensions/reference/ ; skills, https://geminicli.com/docs/cli/skills/ ; custom commands, https://geminicli.com/docs/cli/custom-commands/ ; GEMINI.md, https://geminicli.com/docs/cli/gemini-md/ ; subagents, https://geminicli.com/docs/core/subagents/ ; MCP servers, https://geminicli.com/docs/tools/mcp-server/ . Read through a fetch tool that summarises each page, not in full.
- Google, "An important update: Transitioning Gemini CLI to Antigravity CLI", 2026-05-19, https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/ : the dates, who keeps Gemini CLI, and what carries over.
- Antigravity documentation, read 2026-12-17: hooks, https://antigravity.google/docs/hooks.md ; migration from Gemini CLI, https://antigravity.google/docs/gcli-migration .
