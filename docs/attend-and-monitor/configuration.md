# Configuration

Attend reads a two-layer YAML configuration following the same overlay pattern as ways (ADR-115). User-scope config applies to every attend invocation; project-scope config layers on top to add or override specific settings for work in that project.

This page is the reference for the full config surface: where files live, what every key does, and how the overlay works. Each sensor is a YAML file of its own, layered the same way; [`authoring-sensors.md`](authoring-sensors.md) has their spec.

## File locations

```
~/.config/attend/config.yaml                    # user scope — always loaded
<cwd>/.agents/attend.yaml                       # project scope — layered on top
```

Both files are optional. Attend ships with sensible defaults in code, so running with no config at all works. User-scope is for your persistent defaults; project-scope is for per-repo overrides.

The user-scope path respects `XDG_CONFIG_HOME` if set; otherwise it falls back to `$HOME/.config/`.

## Reading and changing it

The keys are described by one schema, `attend-config`, which `ways settings` composes with ways' own (ADR-503). Every key is named `attend.<section>.<key>`:

```bash
ways settings                                   # the settings screens
ways settings list attend                       # every attend key in effect, as key=value
ways settings get attend.engagement.decay_per_minute
ways settings set attend.governor.base_cooldown 30 --project .   # writes .agents/attend.yaml
ways settings help attend.governor.base_cooldown   # what a key does, its type, range and default
ways settings lint                              # findings in every settings file and sensor file; exit 3 with any
ways settings fix attend.engagement             # repair what that section's findings point at

attend config init      # write the default config to ~/.config/attend/config.yaml, if none is there
attend config show      # every attend key in effect, as key=value
attend config path      # the file paths attend loads from
attend config lint      # the findings in attend's two files; exit 3 with any
```

Every write goes through the one settings writer: it takes a lock beside the file, changes only the keys it sets, keeps every comment and the order of the rest, and renames a temporary file into place. `attend config tune --apply` and `ways settings set` leave the same bytes.

A value of the wrong type or out of range is a finding, never clamped. A section with a finding is ignored in that file, so its keys resolve from the layers beneath, ending at the defaults. A switch fails closed: a `cleanup` whose `enabled` holds anything but `true` in a section with a finding reads as off. A file that does not parse sets nothing; `cleanup` is off in its scope until its syntax is fixed by hand. Each finding is one line on stderr of `attend config show` and of the sensor host, whose stderr goes to the attend mod's debug log, naming the file, line and section.

`attend config init` creates the user-scope file with fully commented defaults, and never overwrites one that exists.

## Complete schema

```yaml
# Disclosure governor — global rate limiting across all sensors
governor:
  base_cooldown: 15          # seconds between any two disclosures
  max_per_window: 3          # max disclosures in rate_window
  rate_window: 120           # seconds of the rolling rate window

# Action potential engagement model (ADR-123)
# Run `attend config tune` to auto-derive these from real session history
engagement:
  burst_threshold: 3         # disclosures before refractory kicks in
  step_multiplier: 1.25      # per-disclosure threshold elevation past burst_threshold
  absolute_refractory: 60    # seconds of complete suppression after burst
  decay_per_minute: 0.1      # rate at which elevated threshold returns to baseline

# Background cleanup of the signals base
cleanup:
  enabled: true              # master switch
  interval: 600              # seconds between auto-sweeps (10 minutes)

# Projects whose own command and mcp sensor files run (user file only)
project_sensors: []
```

The `governor` block governs the event lane. A sensor whose file declares the message lane uses a fixed permissive governor with no keys (see [`loop.md`](loop.md#disclosure-and-the-governor)).

## Section reference

### `governor`

Global rate limiting for disclosures. Even if every sensor is ready to fire, the governor caps how many actually reach the conversation.

- **`base_cooldown`** (seconds, default 15): minimum time between any two consecutive disclosures. A burst of sensors all ready at the same time will have their disclosures serialized with at least this gap.
- **`max_per_window`** (count, default 3): maximum disclosures allowed within the rolling `rate_window`. Additional ready sensors are held; their magnitudes stay in the accumulator. 0 holds every disclosure, which mutes attend without stopping it.
- **`rate_window`** (seconds, default 120): length of the rolling window for `max_per_window`.

With defaults: at most 3 disclosures per 2 minutes, with at least 15 seconds between each.

### `engagement`

The action potential model parameters. Governs per-sensor refractory behavior. See [`engagement.md`](engagement.md) for the full model and the ADR-123 reframing; the short version is:

- **`burst_threshold`** (count, default 3): number of recent fires that count toward triggering refractory. After the threshold is hit, the sensor enters the elevated-threshold state.
- **`step_multiplier`** (float, default 1.25): contributes to the peak refractory multiplier as `peak_multiplier = 1.0 + step_multiplier`. At the default, the peak multiplier is 2.25 — the effective threshold just after a burst is 2.25× the base threshold.
- **`absolute_refractory`** (seconds, default 60): complete suppression after a burst. No events fire during this window regardless of magnitude. Directly mapped to `Curve::ActionPotential::absolute_refractory` in ticks (= seconds for attend).
- **`decay_per_minute`** (float, default 0.1): exponential decay rate for the relative-refractory multiplier. At load time attend converts this to `multiplier_half_life = ln(0.5) / ln(1 - decay_per_minute) × 60` seconds. At `0.1`, the half-life is ≈ 395 s (~6.6 min); at `0.0256` (typical tune output), ≈ 1611 s (~27 min).
- **`peer_activity_window`** is retired. It sized the peers sensor's per-peer boost on message lines, which went when that sensor stopped reading messages. A file that still sets it gets a finding, `retired with the peers sensor's message scanning and is ignored; delete it`, and the value is ignored. `ways settings fix attend.engagement` removes it and keeps the section's other values.

> **`burst_window`.** Pre-ADR-123 configs carried a `burst_window` key. It is an unknown key now: the `engagement` section it sits in falls back to the layers beneath, and `ways settings fix attend.engagement` removes it.

**Yaml field stability.** The yaml keys are deliberately preserved from pre-ADR-123 attend configs, so existing tuned configs keep loading without changes. Internally the keys are translated to the `Curve::ActionPotential` parameters attend actually runs on. The doc-level mapping is:

| yaml key              | runtime parameter                                  |
|-----------------------|----------------------------------------------------|
| `burst_threshold`     | `burst_threshold`                                  |
| `step_multiplier`     | `peak_multiplier = 1.0 + step_multiplier`          |
| `absolute_refractory` | `absolute_refractory` (seconds)                    |
| `decay_per_minute`    | `multiplier_half_life = ln(0.5)/ln(1-rate) × 60`   |

**Auto-tuning.** Run `attend config tune` to derive these from real session history. See [`engagement.md`](engagement.md#tuning-with-attend-config-tune) for how tuning works and how the linear-derived `decay_per_minute` relates to the engine's exponential half-life.

### `cleanup`

Background signal-file cleanup. Prevents the signals base from accumulating indefinitely. Scoped strictly to `$XDG_STATE_HOME/attend/signals/`; never touches ways data or anything else.

Reaping is by **project liveness** (ADR-136), not by age: a signal is removed when the project that owns it is gone, mirroring Claude Code's notion of a live project. A project-tray signal belongs to the recipient's project; a `#open` or channel signal belongs to the sender's. There is no age cutoff and no `retention` dial. See [`signals.md`](signals.md#the-full-lifecycle).

- **`enabled`** (bool, default true): master switch. If false, auto-cleanup is skipped and you must run `attend message cleanup` manually to reclaim space.
- **`interval`** (seconds, default 600): how often the auto-sweep runs inside each sensor host ([`loop.md`](loop.md)). At this interval the loop scans the signals base and reaps signals whose owning project is no longer live. Without a listening session no host runs, so the sweep waits for `attend message cleanup` or the next host.

The sweep also removes empty encoded-cwd project subdirectories left as shells after their signals are reaped. Reserved names (`_broadcast`, `@groups`, anything starting with `_` or `@`) are never removed.

`attend message cleanup` can be run manually:

```bash
attend message cleanup                        # reap signals of dead projects
attend message cleanup --dry-run              # list what would be removed
attend message cleanup --all                  # nuke everything (ignore liveness)
```

### `project_sensors`

The projects whose own `command` and `mcp` sensor files attend runs. A list of project directories; entries expand `~`, `$HOME` and `$XDG_*`. Only the user file sets it. A project's `.agents/attend/sensors/` file of either kind is `refused` until its project is listed; [`authoring-sensors.md`](authoring-sensors.md#project-files-and-the-allow-list) says what runs meanwhile.

```yaml
project_sensors:
  - ~/Projects/example
```

### Sensors

Each sensor is a file under `attend/sensors/` in the user and project layers, not a section of these files. The `sensors:` section these files once held, its `+name:` and `-name:` prefixes and its inline `script:` sensors are retired with no reader. `ways settings lint`, `attend config lint` and the sensor host's log report each of their keys with the sensor file to write and the field to set there ([`authoring-sensors.md`](authoring-sensors.md#the-retired-forms)).

## Overlay semantics

The overlay layers project-scope on top of user-scope, key by key: a project value replaces the user value for that key, and every key the project leaves out keeps the user's. `project_sensors` is read from the user file alone.

Example. User-scope:

```yaml
governor:
  base_cooldown: 15
  max_per_window: 3
```

Project-scope at `<repo>/.agents/attend.yaml`:

```yaml
governor:
  max_per_window: 1      # at most one event-lane disclosure per window in this repo
```

Merged result in that project: `base_cooldown` 15 (from user), `max_per_window` 1 (from project), `rate_window` 120 (the default).

## Permissions (ADR-116)

A sensor file's `requires:` list declares the harness permissions the sensor needs. `attend sensor permissions` checks each one against `~/.claude/settings.json`:

```bash
$ attend sensor permissions

  Attend Permissions Audit (ADR-116)

  Sensor          Requires       Status
  ──────────────────────────────────────
  context         Read           granted
  git             Bash(git:*)    granted
  peers           Read           granted
  processes       Bash(ps:*)     granted
  ways-update     Bash(ways:*)   granted

  All permissions granted.
```

A missing grant prints as `MISSING`, with the line to add to `settings.json`.

## The schema

The files are YAML, read by `serde_yaml` and checked against attend's schema in the `attend-config` crate. Flow and block lists read the same (`project_sensors: [~/a, ~/b]`, or one `- item` per line). Anchors, block scalars and any other YAML work; a key the schema does not name is a finding.

Removed with the hand-written parser (ADR-506; the release notes say how to move a file by hand):

- the `x-` escape hatch for keys of your own: any key the schema does not name is a finding;
- `attend config lint --fix` and `--check`: `attend config lint` exits 3 with findings, and `ways settings fix <section>` repairs them;
- the startup refusal of `burst_window`: it is an unknown key like any other.

## Options for every agent

How attend runs in a session, `attend.listening`, the poll timing, `attend.keepwarm` and `attend.continuity.*`, is set in the ways config, not in these files. Each option has one name, one meaning and one default for every agent:

```yaml
attend:
  listening: active
```

| Where | File | Holds for |
|---|---|---|
| `ways settings set <option> <value>` | `~/.config/agent-ways/config.yaml` | every agent |
| `... --target <home>`, such as `~/.codex` | the settings file of that agent's home | that agent |
| `... --project <dir>` | the project's `.agents/ways.yaml` | every agent in that project |

A lower row wins over a higher one. A project has no file for one agent. A home whose settings file is the user file, or is another agent's too, has none either: `--target` refuses attend's options there until the home has a file of its own.

Two values let attend start turns, which are billed: `attend.listening: active` and `attend.continuity.relay: on`. A `ways settings` command that does not set the option itself brings neither into force. These write nothing where they would, and name that value and the command that takes it out:

- `ways settings set`, `apply` and the settings screens, for another option in a section that a bad value kept from being read. `apply` refuses the keys of that file and writes the others.
- `ways settings unset`, also where it would uncover the value in a file beneath.
- `ways settings fix`, which leaves that entry and repairs the others.
- `ways manage mod install attend` and `uninstall attend`. An uninstall goes through where the only agent the value would reach runs attend by the mod it removes.

attend-chat asks before such a write. No other option is guarded: `keepwarm` and `continuity.keepalive` are on by default, so an `unset` of their off turns them on again. An edit by hand is not checked. `ways manage target add <dir> --commit` and `ways manage mod install attend --commit` name each of the two values already in force in the home they add to.

`ways settings agents [option]` shows, for each agent, the value in force, the file it came from, and whether that harness can honour it. Codex honours `listening`, `poll_seconds`, `slow_poll_seconds` and `quiet_minutes` on Linux, and `preamble_every_turns`. The other options have no effect in Codex, and setting one says so.

### Attend's switch

`attend.enabled` says whether attend runs in an agent's sessions, and is on unless you set it. It is apart from `ways.enabled`, so either one runs without the other:

```bash
ways settings set attend.enabled false --target ~/.codex   # attend off in Codex, ways as before
ways settings set ways.enabled false --target ~/.codex     # ways off in Codex, attend as before
```

With it off, attend delivers no message to a session, starts no turn in it and keeps no cache warm. Its hooks return nothing, and a session that starts then joins no roster. Messages wait unread in the inbox and arrive once it is on again. A running Codex session follows a change at its next look; one that started with attend off gets its messages at the end of a turn, and is woken while idle from its next start. In a running Claude Code session deliveries and cache wakes stop at the next poll, and the attend mod itself goes, or comes back, with the next session. The commands and MCP tools still send and read when they are called. `attend listen status` and `attend message unread` then say that attend is off and which file says so, and `attend listen on` is refused.

A ways config or a project's `.agents/ways.yaml` that does not parse switches attend off as well, in Claude Code and in Codex: attend cannot tell what the file meant to switch off, so every switch in it reads as off, the ways among them. The same holds for a value of `attend.enabled` that is neither `true` nor `false`. Each hook that reads such a file prints one line on stderr with the file, the line and the error, and the two commands above name them too. Fix the file by hand and the messages that waited arrive.

Off is more than dormant: a dormant Codex session still gets its messages at the end of a turn. `attend.install` is another matter: it says whether a repair installs the mod in Claude Code. An unset of `attend.enabled` that would let an `active` start an agent is refused, as for listening. `ways settings set attend.enabled true` says it by name, so it goes through.

### Former names

Each harness had names of its own for these options. They are still read, for the agent they were for:

| Former name | Now | Read by |
|---|---|---|
| `mods.attend.<option>` | `attend.<option>` | Claude Code |
| `harnesses.claude-code.extensions.attend.<option>` | `attend.<option>` | Claude Code |
| `harnesses.codex.extensions.attend.<option>`, for `listening`, `poll_seconds`, `slow_poll_seconds` and `quiet_minutes` | `attend.<option>` | Codex |
| `mods.attend.keepalive.<option>` | `attend.continuity.<option>`, with `enabled` now `keepalive` | Claude Code |

Every agent reads `preamble_every_turns` and `wake_on_cold` under Claude Code's former names too, as it did before. Codex had four options under its own name: another key beside them makes that entry fall back, as it did, and the other options are reached by their core names alone. `ways settings help <option>` lists an option's former names.

- Within one file, the core name wins over a former one, also where the core value is refused. Across files, the higher file wins, whichever name it uses.
- In the settings of an agent's home, that agent's own former names count, and another agent's are read by nobody. `ways settings lint` names each of those, with the commands that set it where it counts.
- `ways settings set` by the core name writes the user file, or with `--project` the project's, for every agent. It removes the former names from that file and says which went, since one of them could be another agent's value.
- `ways settings set` by a former name reaches the one agent that had it. It writes the core name in the settings of that agent's home, as `--target` does, and names the command that sets every agent. Where that home is not a target or its settings file is another agent's too, or with `--project`, it writes nothing and says what to run. The two names every agent read are written for every agent.
- `ways settings apply` holds each key of its object to the same rules, and refuses an option the object gives two values for one file. Where one value of an option is refused, no value of it is written.
- The settings screens and attend-chat know the core names alone, so they write for every agent. The review names the agents an option reaches and the former values the write removes. attend-chat names them on its bottom line and asks before it writes, where an agent could then start turns, more than one is reached or a value is replaced, also with `attend.chat.confirm` off. The home rows of the install tab set one home.
- `ways settings unset` by the core name removes the option from the file under every name. By a former name it removes that agent's own value alone, from the user file and from its home's settings, or with `--project` from that file. A value for every agent stays, and exit 4 says what is in force and names the command that removes it.
- `ways settings fix` by a former name repairs that agent's own entry. `ways settings fix attend.session` covers the options under every name.
- `ways settings lint` names each file that holds the `mods.attend.keepalive` section, and `ways settings fix attend.session`, with `--project <dir>` or `--target <home>` for another file than the user's, moves it. A value the file already holds stays, and fix says what it dropped.
- Where one file holds two names with different values, `ways settings` and `ways settings lint` say which is read.
- An attend or attend-chat that was running through an update knows the former names alone. Restart sessions after an update.

#### Updating from 2.3.0

2.3.0 ignored these, and they count now. `listening: active` and `continuity.relay: on` among them start turns, which are billed, once this release is installed:

- Every option written by hand under `attend:` in the ways config or a project's `.agents/ways.yaml`. It holds for every agent. Look for `continuity.relay: on` first, since relay starts turns nobody watches.
- Every option under `attend:` in the settings file of an agent's home. It holds for that home.
- `harnesses.codex.extensions.attend.*` in the settings file of the Codex home itself. It holds for that home.

One place counted and does not now: a Codex value, such as `listening: dormant`, in the settings file of a Claude Code home. Codex then reads what lies beneath, so an `active` in the user file counts for it. `ways settings lint` names each such value, with the command that sets it where it counts.

After the update, run `ways settings lint`, then `ways settings agents attend.listening` and `ways settings agents attend.continuity.relay`. `agents` shows the value each agent reads and the file it came from, for the project you run it in alone. Run it in each project whose `.agents/ways.yaml` sets either option.

#### Going back to an older version

A `ways` from before the core names ignores everything under `attend:`. Two of the values it then reads can start turns, which are billed:

- `attend.keepwarm: off` reads as on, and `attend.continuity.keepalive: false` as true, so an idle Claude Code session is kept warm again.
- `attend.listening: dormant` is not read. A former name that still says `active` in another file counts again.

Before you go back, `ways settings list attend.session --json` prints what your files set. Close your sessions. After you go back, run these first, before you start an agent:

```bash
ways settings set mods.attend.keepwarm off
ways settings set mods.attend.continuity.keepalive false
ways settings set mods.attend.listening dormant
ways settings set harnesses.codex.extensions.attend.listening dormant
```

A command that exits 4 names the file that still decides the option. For a project's file, run it again with `--project <dir>`; edit any other by hand. Then set the other values again, under `mods.attend` for Claude Code. When you update again, a file that holds both names is read by the core one, and `ways settings lint` lists each pair that differs.

## The retired `attend_mod` section

The section of these options was `attend_mod` first, then `mods.attend`, and is `attend` now. Nothing reads `attend_mod`: a project that set `listening: active` there starts its sessions dormant, and each other value reads as its default.

`ways settings lint` names each file that holds it, with the command that clears it, and changes none of them. So do `ways manage update --what-if` and `ways manage update --commit` once this release is installed. The update that installs this release runs the previous release's updater, which does not know the section is retired and reports neither. Run `ways settings lint` after that update to see every file:

```bash
ways settings fix attend.session                   # the user config
ways settings fix attend.session --target <dir>    # a target's own config
ways settings fix attend.session --project <dir>   # a project's .agents/ways.yaml
```

fix removes the section with the comments inside it, and writes none of its values, since a forgotten one could start turns. It names each value it dropped, with the `ways settings set` command that sets it now. Comments outside the section stay.

## Related

- **ADR-115** — declarative config with project-scope overlay (the pattern this implements)
- **ADR-116** — permission requirements
- **ADR-117** — sensor crate extraction (feature flags for compile-time sensor selection)
- **ADR-123** — action potential engagement (the `engagement` block)
- [`engagement.md`](engagement.md) — engagement model in depth
- **ADR-403** — sensors as files under one spec
- [`authoring-sensors.md`](authoring-sensors.md) — the sensor file spec, its layers and the project allow-list
- [`sensors.md`](sensors.md) — the shipped sensors and their values

## References

- ADR-512: the move from `attend_mod` to `mods.attend`.
- ADR-521: one name for each option in every agent, and the former names.
