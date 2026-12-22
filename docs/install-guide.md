# Installation Guide

For a fresh install, close active sessions and run the [Quick Start](../README.md#quick-start) command. Already using 1.x? Follow the [standalone upgrade procedure](#from-1x-to-2x) first.

```bash
curl -sL https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/install.sh | bash -s -- --bootstrap
```

This guide covers fresh installs, additional Claude Code and Codex homes, upgrades and forks. It also explains what the relevance judge sends off your machine.

## What an install touches

agent-ways is an XDG application whose source lives in `$XDG_DATA_HOME/agent-ways`. The shipped ways, the hook scripts and the binaries stay there, and `~/.claude` holds only what Claude Code reads. The installer performs the following steps for enabled homes.

- Stages the app source in `$XDG_DATA_HOME/agent-ways` and builds or downloads the binaries.
- Links the suite binaries listed in `tools/suite-bins` into `~/.local/bin`.
- For Claude Code, links `skills/`, `agents/` and `commands/` into `~/.claude` and registers the `agent-ways` MCP server in `~/.claude.json`.
- Merges Claude hooks and permissions into `settings.json`. It allows the suite binaries and denies access to common secret paths such as `~/.ssh`, `~/.aws` and `.env`. To opt out of the deny list, use `ways settings set install.secret_path_deny false`.
- For Codex, installs the local plugin with its hooks and MCP server and links shared skills under `~/.agents/skills`.
- Offers [MCP tool choices for each home](#review-each-harness-home) and reports which Codex hooks need native review.
- Checks for a [relevance judge](#the-relevance-judge) key and offers to add one on a terminal.

Everything else in `~/.claude` (`settings.json` values you set, `.credentials.json`, `projects/`, `memory/`, `CLAUDE.md`) is preserved, because the install never replaces your directory. `settings.json` is backed up before the merge. `scripts/`, `tools/` and the rest of the app stay in `$XDG_DATA` and are not projected.

The hook commands the merge writes name the app's `bin/ways` and scripts by their absolute paths. On a host where an earlier install projected `~/.claude/hooks/ways` and links under `~/.claude/bin`, the repair replaces that install's hooks in `settings.json` and removes each of those links that points into the app; a link of yours that points elsewhere stays.

The one case that needs your attention: if a projected root path (`~/.claude/skills`, `agents` or `commands`) is already a real directory of your own, `ways manage repair` stops before touching anything and names it. Nothing is deleted. Move it aside yourself (copy anything you want to keep into a project's `.claude/skills/`), or run `ways manage repair --commit --force` to rename each such path to a timestamped sibling (`skills.ways-backup-<seconds>`) and then link.

`ways manage uninstall` reverses all of this, including the MCP registration. It lists what it would do; `ways manage uninstall --commit` does it. Your own ways, API keys and event log stay unless you add `--purge`. `ways manage reinstall --commit` puts the installed version back the same way, keeping what is yours, and fetches the copy before it removes anything; without `--commit` it prints the plan.

## Activation is separate from installation

Installation puts the app and its binaries on disk. Activation connects a harness to the app. Each configured home is a **target**. With no `targets` key, the first repair includes `~/.claude` and also includes `~/.codex` when `codex` is on PATH or that directory exists. Once recorded, the target list controls activation. The standalone 1.x upgrader preserves your Claude Code targets and leaves Codex opt-in.

Before activating a directory, ask what it would do:

```
ways manage target plan ~/.claude-work
```

The plan lists every projected root as linked, to link, to relink, or refused, and shows the settings merge: the hook entries of yours it keeps, the entries it adds, and anything it would replace or remove. `ways manage target add <dir>` prints the same plan and changes nothing; with `--commit` it records the target and projects into it, and stops when something of yours would be refused or removed. `ways manage target disable <dir> --commit` withdraws the links and our hooks block through the same merge base that wrote them, and `ways manage target list` shows where agent-ways is active. `ways status` says the same on its first line.

Each target can carry its own configuration set, a `config.yaml` under `$XDG_CONFIG_HOME/agent-ways/targets/<key>/` with the same keys as the user config, layered over it for sessions under that directory. Two profiles on one machine can run different languages or disabled domains.

### Set up agents in Ways Manage

If possible, close the agents you want to configure before running `ways manage`. **4 Install** lists recorded and detected Claude Code and Codex homes. Each row shows the configuration directory and its status.

1. Select an available home. Press `p` for a preview or `i` to install Ways and Attend. Confirm with `y`. To set up several homes, select the targets heading and press `t`.
2. Press `w` to review the queue and `a` to apply it. A home marked **needs repair** offers `r` to retry setup.
3. On the installed row, press `R` to review permissions for that home. Choose which hooks and tools to allow. Press Enter to skip. The Approvals tab also lets you change individual tools.
4. To let eligible messages start billable turns while idle, press `L` and review the change. This sets the user default across that harness's homes. Individual projects can override it. Restart the agent to load your choices.

**If Codex is running**, you can close it and retry, or press `F` on its home to force installation, re-enrollment or repair. Confirm with `y`, review with `w` and apply with `a`. This replaces an earlier queued installation for that home. In the multi-home or manual picker, use Space on the confirmation screen to opt in for each home separately.

Open Codex sessions can overwrite configuration changes. The reverse can happen too: a forced install runs `codex plugin` commands that rewrite `config.toml` whole, so settings or approvals you save in Codex during the install can be lost, and a command that is killed can leave the file cut short. Before those commands run, the installer copies `config.toml` to `config.toml.bak` in the same directory, with the same permissions, and prints the path. The copy holds the file as it was before the install, and the next forced install replaces it. After a forced install, restart all Codex processes, including any managed app server, and check the home in **4 Install**. If it needs repair, press `r`. Review permissions separately with `R`. The override leaves running processes alone and grants no permissions.

The targets heading offers `M` to check a configuration directory and `s` to search your home and XDG configuration directory recursively. Press `s` again to stop. The search skips Git internals and directory symlinks. It checks for multiple signs of a user profile to avoid mistaking project settings for an installation. Use manual entry for a sparse profile or a path outside those roots.

Press `D` on an installed home to disable it. Use `i` to re-enable it. These actions go through the same review queue. **7 Mod** shows how many homes have each integration and the available Attend settings.

### Review each harness home

One CLI can use several configuration directories. Each is a separate target. Run `ways manage target list` to find them. A user approval applies to future invocations in that home across projects. Selecting a different `CLAUDE_CONFIG_DIR` or `CODEX_HOME` selects that home's decisions. Enabling one home leaves the others alone. Disabling a target withdraws Ways and keeps the user's permissions for that home.

```sh
ways manage approvals --list
ways manage approvals --harness codex --review
ways manage approvals --target "$HOME/.claude-work" --review
ways settings approvals --target "$HOME/.claude-work" --set ways_read approve
```

Use `--target` when more than one enabled home matches. The installer offers separate choices for each home. `ways settings approvals` groups the MCP tools by home. Existing choices stay in place with `--approve-missing`. Use `inherit` to remove an exact override. Restart the selected harness to load edits. Broader rules and managed policy still apply.

In Codex, the reviewer decides who handles eligible approval requests, including shell commands and MCP calls. Ways sets the default for the home. A trusted project's `.codex/config.toml`, a selected profile, a command-line override or managed policy can replace it. To review them yourself, run `ways manage approvals --harness codex --set-reviewer user`. Choose `auto_review` for automatic review or `inherit` to remove the user setting. The approvals screen offers the same choices on the `approvals_reviewer` row. The list shows the saved value. It shows `auto_review` for the older name `guardian_subagent`, and `unrecognized` for a value Ways does not know, which you change in the file itself. This setting leaves the approval policy, individual grants, and hook trust in place. See [Codex approvals](https://developers.openai.com/codex/agent-approvals-security/).

Codex runs lifecycle commands outside the sandbox. Use `--hooks` to inspect them or `--review-hooks` to review just those commands. Verify each command, enter the numbers you trust on one line with commas or spaces, or press Enter to skip. Codex records the decision for that home. Changes to the plugin can require another review. The command points to a stable binary path that updates can replace. Use Codex's `/hooks` for native controls or if the app server cannot verify the review. Claude Code configures hooks during activation.

If repair reports a running Codex process, close active sessions first. On a machine running the managed Codex app server, stop it with `codex app-server daemon stop`, run `ways manage repair --commit`, then restart it with `codex app-server daemon start`. A plugin update keeps the existing MCP choices. Check `ways manage approvals --harness codex --hooks` for any hooks that need review.

## The relevance judge

The judge decides which of the ways matched on your prompt are injected ([ADR-196](architecture/ways/ADR-196-a-yes-no-relevance-gate-on-way-injection-judged-by-a-hosted-model.md)). It runs in `ways-agent`, a per-user daemon that holds the key, and it calls a hosted model.

**What leaves your machine.** For each prompt, and each message you queue while Claude works, that matches at least one way, `ways-agent` sends one request to the provider whose key you stored: Anthropic (`api.anthropic.com`) or OpenRouter (`openrouter.ai`). With the shipped profiles the request carries that text and, for each matched way, its path in the ways tree and its `description`. Ways matched on commands and file edits are never judged. [What the judge sends and costs](explanation/relevance-judge/what-the-judge-sends-and-costs.md) lists every field, what is never sent, and the cost.

**Defaults.** The judge runs once a stored key passes its check, and its mode defaults to `enforce`: a way it judges irrelevant is held back. With no key the gate is off and every matched way is injected. If a call fails, the matcher's decision stands. Only the key file counts: an agent started by a hook never reads `$ANTHROPIC_API_KEY` or `$OPENROUTER_API_KEY`.

**Setup.** The installer and `ways manage update --commit` end by checking each stored key with a call that costs nothing. When none passes, they say so and, on a terminal, offer to add an Anthropic or OpenRouter key; the installer reads that answer from `/dev/tty`, so it works under `curl … | bash`. Off a terminal they print the fix instead. `ways --help` repeats the warning until the judge works or you turn it off.

Where Claude Code is 2.1.304 or later, setup also offers Claude Code internal, which judges inside Claude Code through the ways-judge mod and takes no key. Choosing it sets `gate.engine: claude-code` and `mods.ways-judge.install: true`, and repair installs the mod in every enabled target. `ways settings set gate.engine claude-code` makes the same choice on an older Claude Code; the mod then stays pending, and the first `ways manage update --commit` after Claude Code is upgraded installs it. `ways manage mod check ways-judge` says where the mod stands ([ADR-512](architecture/platform/ADR-512-each-shipped-claude-code-mod-has-one-wanted-state-in-settings-under-mods-name-and-ways-manage-converges-every-target-to-it.md)).

```bash
ways agent key add --provider anthropic    # or openrouter
ways agent status                          # engine, model, requests, fallbacks
ways settings set gate.mode shadow         # judge and log, block nothing
ways settings set gate.mode off            # no calls at all
```

`shadow` still calls and bills the provider. Only `gate.mode off` or removing the key (`ways agent key remove`) stops the calls. The `gate.*` settings live in `$XDG_CONFIG_HOME/agent-ways/agent.yaml`.

## Scenario: you already have a `~/.claude` you value

**Signs:** `~/.claude/` has `settings.json`, `projects/`, credentials, or sessions — with or without its own `.git/`.

Run the one-liner. The projection coexists with your directory: your files are untouched and your `settings.json` keeps its model, theme, plugins, and your own permissions. The one exception is a `skills/`, `agents/` or `commands/` directory of your own in `~/.claude`; reconcile stops and tells you, as described above.

If `~/.claude/` is your **own** git repo (you version-control your config), that still works: the projection adds symlinks alongside your tracked files, as long as the repo does not itself track directories at the projected root paths. If it does, reconcile refuses rather than replacing them. Add the projected roots to your `.gitignore` if you don't want them tracked.

## Scenario: a previous agent-ways install

### From 1.x to 2.x

Check `ways --version`. On a native 1.x install, use the standalone upgrader once. The 1.x updater can report success with a mixture of new source and old binaries if a download fails. The compatibility hook commands keep 1.65.0 working in this case. Run the standalone upgrader to finish the upgrade. Avoid `ways manage update --commit` and pulling the app checkout yourself during this transition.

On Linux or macOS, use Python 3, Git, Bash and an authenticated GitHub CLI (`gh auth login`). If you used `make dev-install`, run `make dev-restore` in your development checkout first.

In an empty directory, download the [upgrade helper](https://github.com/aaronsb/agent-ways/blob/main/scripts/upgrade.sh) and preview your migration.

```bash
curl -fsSLO https://raw.githubusercontent.com/aaronsb/agent-ways/main/scripts/upgrade.sh && bash upgrade.sh
```

The helper downloads the latest stable Ways 2.x upgrader and its checksums into a temporary directory. It verifies the upgrader with Python's SHA-256 support and removes the downloads on exit. The preview leaves your installation unchanged.

Review the version and enabled homes. Close Claude Code, Codex and attend-chat, then run the helper again from the same directory.

```bash
bash upgrade.sh --apply
```

The helper checks for the latest release on each run. If you prefer to fetch the standalone upgrader yourself, download `upgrade-1-to-2` and `checksums.txt` from the latest stable Ways 2.x release. Verify its SHA-256 checksum, then run `python3 upgrade-1-to-2` to preview and `python3 upgrade-1-to-2 --apply` to install.

The upgrader selects the newest stable Ways 2.x tag on the installed origin, checks that the old commit is in its history on main, and downloads the exact component versions it names. All eight packages must pass checksum and version checks on your platform before anything switches. If a platform asset is late, retry later. The previous checkout and private settings backup stay beside the app in `agent-ways-v1.*`. Treat the backup as sensitive. Untracked files in the old checkout stay there. A failed activation attempts to restore 1.x. A power loss during the directory switch can require manual recovery from that backup.

Claude Code keeps its targets. The upgrader leaves Codex inactive even when its CLI is installed. To add it later, [use the Install tab](#set-up-agents-in-ways-manage). For command-line setup, close Codex, run `ways manage target add --commit --harness codex "${CODEX_HOME:-$HOME/.codex}"`, review its plugin hooks and tools with `ways manage approvals --target "${CODEX_HOME:-$HOME/.codex}" --review`.

**For each existing project** run the following from its root. Review the preview before applying it.

```bash
migrate="${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/scripts/migrate-to-agents"
"$migrate"
"$migrate" --apply
```

2.x reads project ways, configuration, sensor specs and opt-out markers under `.agents/`. Review any skipped conflicts and the Git diff. Existing 1.x Attend history and session handoffs stay in their old locations. Start fresh sessions after the upgrade.

### Updating within 2.x

For a native install in `$XDG_DATA_HOME/agent-ways`, update in place.

```bash
ways manage update                       # what would change; nothing is changed
ways manage update --commit              # pull, refresh binaries, regenerate the corpus, reproject
ways manage update --ref REF --commit    # pin to a branch, tag or commit; build the suite from source
ways manage update --ref main --commit   # return to the release channel
```

Without `--commit` the command fetches and reports: versions installed and at the target, the release notes in between, the commits grouped by area, local changes, the actions `--commit` would take, and any binary links that point into a dev checkout. `--verbose` lists every commit. `ways manage update --commit` pulls with `--ff-only`, stashing local changes in the app dir first and restoring them after. It refreshes the binaries (prebuilt first, source build as fallback), regenerates the corpus, relinks, and reprojects `~/.claude`. Use it rather than `make setup`, which skips binaries that already exist and would leave you on the old build.

**An install last updated before ways 1.28.0.** 1.28.0 removed the readers for pre-1.0 locations ([ADR-506](architecture/platform/ADR-506-the-consolidation-ends-with-no-legacy-compatibility.md)). If any of these still exist, move them by hand; the commands spell out the XDG defaults:

| Old location | Move it |
|---|---|
| `${XDG_CACHE_HOME:-$HOME/.cache}/claude-ways/` | Derived data. Run `make setup` in the app dir, then `rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/claude-ways"`. |
| `~/.claude/stats/events.jsonl` | `s=${XDG_STATE_HOME:-$HOME/.local/state}; mkdir -p "$s/agent-ways" && cat ~/.claude/stats/events.jsonl >> "$s/agent-ways/events.jsonl"` |
| `~/.claude/ways.json` | Copy `disabled` to `disabled_domains` and `output_language` to `language` in `${XDG_CONFIG_HOME:-$HOME/.config}/agent-ways/config.yaml`. |
| `${XDG_CONFIG_HOME:-$HOME/.config}/ways/config.yaml` | Copy its keys into `agent-ways/config.yaml`; a key already there wins. Do not `mv` it over that file, which holds your `targets:`. |
| `~/.claude/.claude-upstream` | Nothing reads it. Delete it. |

attend's config files keep their paths and are now read through the settings schema. `ways settings lint` names any old form by file and line, and `ways settings fix attend.<section>` repairs most of them. [attend's configuration page](attend-and-monitor/configuration.md) says how each retired form reads now. Its `sensors:` section, `+name:` and `-name:` prefixes included, is retired: each sensor is a file under `attend/sensors/`, and lint names the file and field for each old key. The `claude-projects` script is now `ways projects`, with the same subcommands.

**A pre-1.0 in-place clone** (`~/.claude` *is* the agent-ways git repo). Do not `git pull` it. The migrator ships only at the `ways-v1.8.3` tag; its [migration guide](https://github.com/aaronsb/agent-ways/blob/ways-v1.8.3/docs/migration-1.0.md) at that tag has the steps.

## Scenario: you want a fork

Fork when you want to change the shipped corpus. For ways of your own, the user root `$XDG_CONFIG_HOME/agent-ways/ways/` is enough and needs no fork. To install *from your fork*, make it the app source:

```bash
# 1. Fork on GitHub (web UI), then clone your fork as the app source
git clone https://github.com/YOUR-USERNAME/agent-ways "$XDG_DATA_HOME/agent-ways"
cd "$XDG_DATA_HOME/agent-ways"

# 2. Track upstream for later
git remote add upstream https://github.com/aaronsb/agent-ways

# 3. Install from the fork — builds, links the binaries onto PATH, and projects into ~/.claude
./scripts/install.sh
```

Running the installer from inside the app dir is what links the suite binaries in `tools/suite-bins` (`ways`, `ways-audit`, `ways-mcp`, `ways-agent`, `attend`, `attend-chat`) onto your `PATH`; `make setup` alone builds them but does not. Pull upstream improvements later:

```bash
cd "$XDG_DATA_HOME/agent-ways"
git fetch upstream && git merge upstream/main   # resolve conflicts in your custom ways
make update-binaries && ways manage repair --commit # force-rebuild (make setup would skip existing binaries)
```

If you're actively *developing* agent-ways, use a standalone dev checkout instead and dogfood via reconcile. See [development.md](development.md).

## After installing

1. **Restart Claude Code.** Ways activate on session start.
2. **Check status.** `ways status` shows the install target, the engine, the judge (`Gate:`), the binaries, the model and the corpus.
3. **Finish semantic matching if needed.** If `ways status` says `Engine: none`, follow [Finishing an install](finish-install.md).
4. **Configure.** `ways settings` on a terminal opens the settings screens; `ways settings list` prints every key.

## What gets downloaded

`make setup` acquires binaries and the embedding model. Downloads go through `gh`, so it must be installed and logged in (`gh auth login`); without it every binary builds from source. Downloaded artifacts live in XDG locations, outside `~/.claude/`. A suite binary or `way-embed` is checked against the release's `checksums.txt` when the release has one, and installs with a warning when it does not. The model is checked against a SHA-256 pinned in `tools/way-embed/download-model.sh`.

| Artifact | Location | Source | Required |
|----------|----------|--------|----------|
| `ways`, `ways-audit`, `attend`, `attend-chat` | `$XDG_DATA_HOME/agent-ways/bin/` (linked onto `PATH`) | GitHub Releases, or built from source | Yes |
| `ways-agent` | same | same | No: without it the judge stays off |
| `ways-mcp` | same | same | No: without it the MCP server stays unregistered |
| `way-embed` binary | XDG cache (`agent-ways/user/`) | GitHub Releases, or built from source | No: without it only pattern, command and file triggers fire |
| `minilm-l6-v2.gguf` model (~21MB) | XDG cache (`agent-ways/user/`) | GitHub Releases (or HuggingFace) | With `way-embed` |
| `mmaid` diagram renderer | XDG cache (`agent-ways/user/`) | `aaronsb/mmaid-go` releases, through `gh` | No |

If the embedding engine or model is missing, [Finishing an install](finish-install.md) walks through building it.

## References

- [ADR-152](architecture/platform/ADR-152-framework-default-secret-path-deny-baseline.md) describes the default Claude Code deny list.
- [ADR-184](architecture/platform/ADR-184-installation-and-activation-are-separate-states-targets-as-the-unit-of-activation.md) defines activation targets.
- [ADR-142](architecture/platform/ADR-142-agent-ways-1-0-xdg-application-distribution.md): the app is an XDG application, and `~/.claude` links into it.
- [ADR-519](architecture/platform/ADR-519-gen2-keeps-project-files-in-agents-attend-s-message-history-in-xdg-state-and-its-binaries-at-one-stable-path.md): `~/.claude` holds only what Claude Code reads, so the shipped ways, the hook scripts and the binaries stay in the app.
