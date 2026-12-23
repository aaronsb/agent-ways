---
description: Managing agent-ways as a project — upstream tracking against Claude Code releases, ADR reconciliation, release discipline, maintaining relevance
vocabulary: upstream changelog release version claude-code update adr status reconcile drift stale dormant shipped implemented current behind project pulse health review audit recently changed since last relevance feature gap opportunity
scope: agent
refire: 0.15
---
<!-- epistemic: convention -->
# Project Health

## This Project's Relationship to Claude Code

agent-ways is an opinionated framework built *on top of* Claude Code. It adds ways, skills, hooks, ADR tooling, governance, and structured thinking — none of which ship with Claude Code itself. But every capability we build depends on Claude Code's primitives (hooks, settings, skills, MCP, permissions).

When Claude Code changes, we may need to adapt, adopt, or deliberately ignore.

## Project Pulse Tool

Run `scripts/project-pulse` for systematic awareness:

| Mode | What it does |
|------|-------------|
| `scripts/project-pulse` | Compare upstream Claude Code releases against our commits |
| `scripts/project-pulse --inward` | Compare our ADRs against our shipped code |
| `scripts/project-pulse --since DATE` | Widen the window |
| `scripts/project-pulse --full` | Full history (rare) |

The default window is feathered: anchored at our last release tag, expanded to include all commits since, with upstream releases mapped to the same period plus context bleed.

## When to Run

- Starting a new feature — check if upstream shipped something relevant
- After a burst of commits — check if ADR statuses still match reality
- Periodically, when you wonder "are we current?"
- When the user asks about upstream changes or project status

## ADR Discipline

- Reference ADR numbers in branch names (e.g., `feature/ADR-106-project-pulse`)
- Reference ADR numbers in commit messages when implementing a decision
- Update ADR status when implementation lands, not when the ADR is written
- Draft = intent not yet committed to. Accepted = we're building or built it.

## Release Mechanics

A release ships a batch of merged changes that has been evaluated on this host with `make dev-install` (the cadence is in `AGENTS.md`). Do not cut one to try a fix. A regression in the current release, such as a missing platform asset or a broken binary, ships as a patch at once.

A release takes two steps, because `main` is branch-protected and takes changes only through a PR. One bump PR carries every component the release ships, so CI runs once for the whole release:

```bash
make cut-release COMPONENT="ways attend attend-chat" LEVEL=minor   # opens one version-bump PR
# after that PR merges:
make publish-release COMPONENT="ways attend attend-chat" PUSH=1    # tags each <c>-vX.Y.Z on main
```

`COMPONENT` lists the components, separated by spaces or commas. An entry can name its own level, as in `COMPONENT="ways:minor attend:patch"`, and `LEVEL` sets the level of each entry that names none. A release of several components gets the branch `release/<date>-<n>components`, and the PR title lists each `<c> vX.Y.Z`. A release of one component gets the branch `release/<c>-vX.Y.Z`. `publish-release` checks every listed component before it creates any tag, then pushes the tags one at a time, because GitHub starts no workflow for a push that creates more than three tags.

A release that includes a change under `plugins/attend/` needs a new plugin version, and attend's bump sets that version. When the range since a component's last tag changed the mod, include attend in the same release. Without attend, `cut-release` refuses each component whose last tag has the mod's current version.

The mod reaches users before that release. Sessions read it in place from the app checkout, which `ways manage update --commit` moves to `main`, while attend stays at the last released binary. So a merge to `main` that makes the mod send attend a new flag, or read a new exit code or output, also carries a fallback for the released attend, and is tried against that binary before it merges (`docs/attend-and-monitor/mod.md`).

When anything under `hooks/ways` changed since the last tag, the `ways` and `ways-core` tests must have passed on the tree you cut from, because the committed probe samples under `tests/probes` derive from the golden sidecars, and a corpus-only change can fail them on the bump PR. CI already ran those tests on that tree when its PR merged, so check for a passing CI run on the commit first. Run `cargo test --manifest-path tools/Cargo.toml -p ways -p ways-core` before `cut-release` only when that tree has no passing CI run, for example when it changed after the last green run.

A merge to `main` also starts the test suite again on a tree its PR already passed. Until CI skips that run, cancelling the duplicate run on the push to `main` is acceptable (delivery/ci(softwaredev)).

Components are the six suite binaries in `tools/suite-bins`: `ways`, `ways-audit`, `ways-mcp`, `ways-agent`, `attend`, `attend-chat`. `way-embed` versions through its own Makefile.

Pushing the tag is the one outward step. `build-<c>.yml` then builds every platform. It creates the GitHub Release with `checksums.txt` once linux-x86_64 and linux-aarch64 have built and the tests on Linux runners have passed. The macOS builds (darwin-x86_64, darwin-arm64) are best effort: their binaries attach to the Release together once both macOS builds and the tests on macOS runners have passed, and the attach adds their lines to `checksums.txt`. A Release without the darwin assets means a macOS leg is still queued or failed. Check the tag's run before cutting anything new, and rerun a failed leg with `gh run rerun <id> --failed`.

Each tag's message carries the component's release notes after its subject: `publish-release` builds this checkout's `ways` and runs its `ways manage release-notes <c>` over the commits since the component's previous tag, and it stops before it creates any tag when the build or the verb fails; `WAYS=<path>` names another `ways` binary instead of the build. The release job in `reusable-build.yml` puts the tag message's body ahead of the workflow's fixed `release-notes` text, so `ways manage update --what-if` shows what each release changed. When the job cannot read the tag, it warns and publishes the fixed text alone.

Tags are signed with the operator's SSH key (`gpg.format=ssh`, `tag.gpgsign=true`), which ssh-agent holds, so `publish-release` runs from an agent's shell once the operator has asked for the release. When signing fails or waits on a passphrase, stop and hand the operator the command. Check the pushed tag with `git tag -v <c>-vX.Y.Z`.

Bump level follows the commit types, against the *binary*. A corpus-only change with a `fix:` commit is a patch even when it changes what every session sees; the CLI interface is what the version tracks.

The live fixture is an optional staging step, run locally when what changed warrants it (ADR-508). Tier 1, `make test-live TIER=1`, is worth running when the release touches the installer, `ways manage repair` or targets, the `settings.json` merge, hook wiring, or follows a Claude Code version jump. Tier 2, `make test-live TIER=2`, spends API tokens; run it when the release changes what fires in a live session, such as matching, disclosure or hook output. A corpus-only, docs-only or attend-only release skips both. Say in the release PR which tier ran, or why neither did.

## What to Adopt vs Ignore

Filter upstream changes through what this project cares about:
- **Hooks, settings, config** — core to our way system
- **Skills, slash commands** — we author these
- **Context window, compaction** — our epoch tracking depends on this
- **Plugins, marketplace** — we build on this
- **Subagents, teams** — we have agent definitions
- **Permissions model** — we configure these
- **MCP integration** — we use these

Things we typically ignore: UI polish, voice mode, IDE integrations, API proxy fixes.

This is not a checklist. Use judgment. A "tiny" upstream change (200K to 1M context) can reshape entire subsystems.

## References

- ADR-150: `main` takes changes only through a PR, so a release bumps versions in a PR and tags `main` after the merge.
