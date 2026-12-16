# Working on agent-ways

These instructions are for contributors. The install does not project `.claude/` into `~/.claude`, so this file loads only for a session opened in a checkout or in the app dir (`$XDG_DATA_HOME/agent-ways`, itself a git clone). The root `CLAUDE.md` describes the product.

## Build cadence

A local build for this host takes about a minute. A tagged release takes a bump PR, CI, a tag and a four-platform build on GitHub runners. Evaluate on this host first.

1. **Evaluate locally.** On the branch, or on main:

   ```bash
   make dev-install
   ```

   It builds every binary in `tools/suite-bins` for this host and points the live install's links at this checkout's `bin/`: `~/.local/bin/<bin>`, and `~/.claude/bin/<bin>` where the projection has a link. It prints each link it repointed and fails when it repointed none. It writes nothing in the app dir. Running processes keep the old binary, so start a new Claude Code session and run `ways-agent unload`. Run `make dev-install` again after each change. `way-embed` is not rebuilt. The targets are Unix only.

   On gen2, until #1515 card 2 lands, `make dev-install` and `ways manage repair --commit --source` do not reach what the hooks run or read. The hook scripts run `$XDG_DATA_HOME/agent-ways/bin/ways`, the engine reads the shipped ways from `$XDG_DATA_HOME/agent-ways/hooks/ways`, and neither command writes there. To evaluate a gen2 checkout, start the session with `XDG_DATA_HOME` set to a directory whose `agent-ways` entry is a link to the checkout, with the checkout's `bin/` built by `make dev-install` or `make update-binaries`, or wait for card 2. That variable moves the XDG data of every program the session starts, not only agent-ways, so another tool there that keeps its data under `~/.local/share` does not find it.

   `dev-install` changes binaries only. Hooks, ways, skills and the attend mod still come from the app. To evaluate those, project the checkout with `ways manage repair --commit --source <checkout>`, or load a branch's mod for one session with `claude --plugin-dir <checkout>/plugins/attend`. The mod calls `attend` on `PATH`, so it runs against the dev-install build.

   Two commands undo part of a dev install when given `--commit`. `ways manage repair --commit` relinks `~/.claude/bin/<bin>` to the app. `ways manage update --commit` runs `make relink`, which relinks `~/.local/bin/<bin>` to the app. Without `--commit` both report the dev links they would move and change nothing. Do not run either with `--commit` during an evaluation, or run `make dev-install` again after them.

2. **Restore the released install.**

   ```bash
   make dev-restore
   ```

   It points the binary links back at `$XDG_DATA_HOME/agent-ways/bin/`. It does not undo a `repair --source <checkout>` projection; `ways manage repair --commit` with no `--source` projects the app again, binaries included. Restore before removing a worktree the links point into.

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
| `make test` | lint, smoke, unit, simulation, ADR tool, statusline and hook suites; `make test-unit` runs every crate |

Run `make test` once per tree: on the combined tree at integration, or leave it to CI. A fix round on a branch does not re-run it. A tree that passed it, locally or in CI, is not tested again until the tree changes (delivery/ci(softwaredev)).

### macOS checks never gate

The macOS runners are best-effort. A macOS check gates neither a merge nor a release, whether it is queued, running or failed. Green CI here is every other check at pass or skipping:

```bash
gh pr checks <n> --json name,bucket -q '[.[] | select(.name | test("macos|darwin"; "i") | not)] | all(.bucket=="pass" or .bucket=="skipping")'
```

Read a failed macOS check before the merge. Fix it on the branch when it points at the change, and file it otherwise. A release publishes on the Linux builds and tests; a macOS binary attaches when its build completes, and a release without one stands.

A TUI change gets its scenario script: `tools/ways-cli/shots/verify.sh` or `tools/attend-chat/shots/shots.sh`. The tui-verification way has the procedure.

`docs/development.md` covers the checkout, the sandbox and the build plumbing.
