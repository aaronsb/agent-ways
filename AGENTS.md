# Working on agent-ways

agent-ways gives a coding agent contextual ways of working, disclosed by hooks, with GitHub-first collaboration. Architecture decisions are recorded as ADRs, which is one thread among several in the method.

This file is for contributors, whichever harness they work in. The install does not copy it into a harness's home, so it loads only for a session opened in a checkout or in the app dir (`$XDG_DATA_HOME/agent-ways`, itself a git clone). Claude Code reads it only while the checkout and the directories above it hold no `CLAUDE.md`, `.claude/CLAUDE.md` or `CLAUDE.local.md`, so add none of them here. Your own `~/.claude/CLAUDE.md` does not count: it loads alongside this file, also for a checkout under your home directory.

## Where the guidance lives

**Hooks inject the guidance; this file does not carry it.** It loads when a session starts, and again after a compaction, so the relevant ways stay live in the conversation.

The live guidance is installed in the app dir, outside this repo's working tree. `$XDG_DATA_HOME/agent-ways/hooks/ways/core.md` holds the base posture, and the other files under `$XDG_DATA_HOME/agent-ways/hooks/ways/` hold the contextual ways that disclose themselves when triggered.

The active output style governs register, meaning how output reads. The ways corpus carries method. `hooks/ways/core.md` is prepended to every session, so its own prose is a style sample the model imitates, and `scripts/check-register.sh` holds it to plain construction.

## Build cadence

A local build for this host takes about a minute. A tagged release takes a bump PR, CI, a tag and a four-platform build on GitHub runners. Evaluate on this host first.

1. **Evaluate locally.** On the branch, or on main:

   ```bash
   make dev-install
   ```

   It builds every binary in `tools/suite-bins` for this host and swaps each one in the app's `bin/` (`$XDG_DATA_HOME/agent-ways/bin/<bin>`) for a link to this checkout's build, keeping a copy of the installed binary in `bin/.dev-installed/`, or a `<bin>.absent` marker when the app has none. The hook commands, the MCP registration and `~/.local/bin` all name the app's `bin/`, so each of them runs the dev build. It prints each binary it swapped and fails when it swapped none. Running processes keep the old binary, so start a new agent session and run `ways-agent unload`. Run `make dev-install` again after each change. `way-embed` is not rebuilt. The targets are Unix only.

   `dev-install` changes binaries only. The hook scripts, skills and the attend mod still come from the app. To evaluate those, project the checkout with `ways manage repair --commit --source <checkout>`, which links its skills, agents and commands and points the hook commands and the MCP registration at its scripts and `bin/`, or load a branch's mod for one session with `claude --plugin-dir <checkout>/plugins/attend`. The mod calls `attend` on `PATH`, so it runs against the dev-install build. The engine reads the shipped ways from the app whatever `--source` names. To evaluate a corpus change, start the session with `XDG_DATA_HOME` set to a directory whose `agent-ways` entry is a link to the checkout; that moves the XDG data of every program the session starts.

   `ways manage update --commit` replaces each binary it refreshes in the app's `bin/`, dev link included. Without `--commit` it names the dev links it finds. Run `make dev-install` again after an update.

2. **Restore the released install.**

   ```bash
   make dev-restore
   ```

   It puts each kept binary back in the app's `bin/`, removes a dev link for a binary the app did not have, and points a `~/.local/bin/<bin>` link that names a checkout back at the app. A binary an update replaced since the swap stays, and its kept copy is dropped. It does not undo a `repair --source <checkout>` projection; `ways manage repair --commit` with no `--source` projects the app again. Restore before removing a worktree the links point into.

3. **Go to CI once the behaviour holds.** Push and open the PR. The PR runs `test.yml`, `clippy.yml`, and `build-<bin>.yml` for each binary the change touches, which builds linux-x86_64, linux-aarch64, darwin-x86_64 and darwin-arm64. Fix platform-specific breakage on the branch.

4. **Release.** When to cut a release and how are under Release Mechanics in the project-health way (`.agents/ways/meta/project-health/`).

## Gates

Gates come in two kinds. A focal gate checks what one change can reach, and the worker runs it on the branch. The ambient gate is one full pass over the combined tree where branches come together, and it runs once per tree. The gates way, code/testing/gates(softwaredev), defines both, and code/testing/gates/attention(softwaredev) covers how the worker picks the focal set. The cargo workspace is `tools/Cargo.toml`.

### Focal gates

Before the push, run each row below that the change reaches. Leave a row the change does not reach unrun, and record it in the gates way's deselected state with the reason "the change does not reach it".

| Command | Checks |
|---|---|
| `cargo test --manifest-path tools/Cargo.toml -p <crate>` | the crate you changed |
| `cargo test --manifest-path tools/Cargo.toml -p ways -p ways-core` | a change under `hooks/ways` or to a way's vocabulary; the committed probe samples under `tests/probes` derive from the golden sidecars, so a corpus change can fail them. Regenerate them with `ways author golden --ways-dir hooks/ways --probes` (also `--joined` and `--pleasantry`) |
| `cargo test --manifest-path tools/Cargo.toml -p attend --no-default-features` | attend without its sensors, as CI runs it, when attend changes |
| `cargo test --manifest-path tools/Cargo.toml -p attend --no-default-features --features sensor-keepwarm` | attend with keepwarm only, as CI runs it, when attend changes |
| `cargo test --manifest-path tools/Cargo.toml -p harness-conformance` | any Rust change outside the harness crates; it fails when shared code names a harness's own paths more or less often than its allowlist says |
| `make lint` | clippy over the workspace, `-D warnings`, when Rust code changes |
| `make test-hooks` | the hook scripts and the Makefile targets, when either changes |
| `CLAUDE_CODE_TYPES=<path>/claude-code.d.ts make test-plugins` | the mods, when a mod changes; the type check needs the `claude-code.d.ts` that Claude Code bundles, and skips without it |
| `ways author lint <way-dir>`, `scripts/check-register.sh` | a changed way |
| `docs/scripts/adr cite --check --since origin/main` | ADR citations resolve and sit in a References block on the lines you changed, as CI's citation-placement job runs it |
| `reuse lint` | every file carries copyright and license information (REUSE 3.3); add a header to a new source file with `scripts/spdx-header FILE`, or `--license MIT` for the ADR and doc tooling |
| `scripts/check-portability.sh` | line endings, shebangs and hardcoded home paths in shell scripts and fixtures, as CI's portability job runs it |

### Ambient gate

| Command | Checks |
|---|---|
| `make test` | lint, smoke, unit, simulation, ADR tool, statusline and hook suites; `make test-unit` runs every crate, and builds `tui-harness` for the terminal tests, which fail rather than skip when tmux is installed |

Run `make test` once per tree: on the combined tree at integration, or leave it to CI. A fix round on a branch does not re-run it. A tree that passed it, locally or in CI, is not tested again until the tree changes (delivery/ci(softwaredev)).

### macOS checks never gate

The macOS runners are best-effort. A macOS check gates neither a merge nor a release, whether it is queued, running or failed. Green CI here is every other check at pass or skipping:

```bash
gh pr checks <n> --json name,bucket -q '[.[] | select(.name | test("macos|darwin"; "i") | not)] | all(.bucket=="pass" or .bucket=="skipping")'
```

Read a failed macOS check before the merge. Fix it on the branch when it points at the change, and file it otherwise. A release publishes on the Linux builds and tests; a macOS binary attaches when its build completes, and a release without one stands.

A TUI change gets its scenario script: `tools/ways-cli/shots/verify.sh` or `tools/attend-chat/shots/shots.sh`. The tui-verification way has the procedure.

`docs/development.md` covers the checkout, the sandbox and the build plumbing.

## References

- ADR-178: `core.md` carries policy, and its prose sets the register by example.
