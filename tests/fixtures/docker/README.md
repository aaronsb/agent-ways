# Live integration fixture

A Debian container with Claude Code installed, a home seeded with a user's own files, and the agent-ways installer run unattended. ADR-186 sets the two tiers; this directory holds tier 1.

```bash
make test-live TIER=1                    # branch flavor: this checkout, your built binaries
make test-live TIER=1 FLAVOR=release     # the documented one-liner against the latest release
make test-live TIER=1 CLAUDE_VERSION=latest CLAUDE_INSTALLER=npm
```

The branch flavor needs the four suite binaries under `tools/target/release`:

```bash
cargo build --release --manifest-path tools/Cargo.toml -p ways -p ways-audit -p attend -p attend-chat
```

The branch flavor clones the checkout, so it tests the committed HEAD. Commit before running to test an edit to a hook or a script. The mounted binaries are whatever is on disk.

The release-asset downloads go through `gh`, so the wrapper exports `GH_TOKEN` from `gh auth token` when it is unset.

## From a native 1.65.0 installation to 2.0.0

Use the tier 1 Linux image above and binaries compatible with its C library. Set `WAYS_1_BINARIES` to a directory holding Ways 1.65.0 and its six-tool suite, `WAYS_BINARIES` to the candidate suite directory, and `WAY_EMBED_BIN` to the candidate matcher. Run `tests/fixtures/docker/test-upgrade.sh`. It uses the local `ways-v1.65.0` tag and committed HEAD. In the disposable container the origin and release assets are local, the CLI is real Claude Code, and the network is off.

The fixture checks the installer guard, preview, missing checksums, a corrupted download, rollback after activation, the eight-package upgrade, a second invocation and repair. It checks that Claude hooks run executable paths, that user hooks and MCP entries survive, and that Codex stays unconfigured when its CLI appears on PATH.

## Gen 2 scheduled delivery

Run `tests/fixtures/docker/test-activation.sh --idle` with a complete standalone Linux Codex package on PATH. This uses the committed source and release binaries. A private terminal runs against a scripted Responses endpoint in the offline image. The fixture replays SessionStart and Stop with the terminal's real thread ID, without changing hook trust. It checks busy delivery, quiet broadcast traffic, a direct message waking one turn, deduplication and shutdown. The separate review run exercises native plugin hook dispatch.

## Gen 2 activation with both CLIs

On a Linux host, run the following from the repository root with the standalone Codex executable on PATH. Use a cached tier 1 image with Claude Code new enough to install the Attend and images plugins. The example builds that image once.

```bash
docker build --build-arg CLAUDE_VERSION=2.1.306 -t agent-ways-fixture:tier1-native-2.1.306 tests/fixtures/docker
cargo build --locked --manifest-path tools/Cargo.toml -p ways -p ways-audit -p ways-mcp -p ways-agent -p attend -p attend-chat -p agent-ways-codex
WAYS_BINARIES=tools/target/debug tests/fixtures/docker/test-activation.sh
```

The runner takes the committed source from `git archive HEAD`. Rebuild the suite after a Rust change. Set `ACTIVATION_IMAGE` for a different local image or `CODEX_BIN` to select the Codex executable. The mounts are read-only, networking is disabled, and the container receives no credentials. Downloads of optional tools can fail here. The test covers installation, repair and withdrawal without calling a model or changing hook trust.

The installer activates both targets. A noninteractive installation leaves tool approvals unset. The fixture declines and then accepts the optional approval prompt on a disposable terminal. It checks that Codex discovers the plugin's MCP server, that a repeat repair leaves the eight choices intact, and that removing Codex leaves Claude Code alone. It checks the user's hooks and personal MCP server throughout.

The runtime check feeds captured payloads directly to the installed host. It exercises guidance, registration, a direct message, a lost acknowledgement, a bounded retry, resume, fork and an MCP lookup.

The Docker run starts the real Codex app server and scripts a turn with a loopback Responses endpoint. It verifies that all five plugin hooks await review and that Codex can read a way without receiving hook guidance or registering with Attend. It then starts two threads in the same project, checks that each starts unbound, replays SessionStart for each and calls `ways_status` and `ways_read`. Codex supplies the thread ID in each call's `params._meta.threadId`.

The same run drives Claude Code with scripted responses from a loopback Messages endpoint. Claude Code receives Ways guidance, turns on the mod's Stop delivery through the CLI and sends a direct message by name. The default test replays Codex Stop. Codex invokes the plugin's `attend_reply` MCP tool and supplies the thread ID. The test checks the sender and parent IDs and observes the reply in Claude Code's next request.

The unprivileged, networkless Docker container provides the sandbox for scripted Codex turns. Nested Bubblewrap namespaces are unavailable in this fixture. The test uses Debian's default login profile so Codex finds the installed commands on PATH.

### Review the hooks and exercise native delivery

Run the same fixture in a terminal with the optional review step.

```bash
WAYS_BINARIES=tools/target/debug tests/fixtures/docker/test-activation.sh --review
```

1. At the Codex startup prompt choose **Review hooks** or open `/hooks`. The test needs no login.
2. Inspect the five `agent-ways@agent-ways` hooks. Each should run the installed `agent-ways-codex` binary. Trust them only if satisfied. The separate `echo USER` hook represents an existing user hook. Either review choice for that command is valid.
3. Exit Codex with `/quit`. The fixture checks the review state before it starts a fresh thread.

The new thread must receive Ways guidance and register through native hooks. MCP and the shell must report the same member. Claude Code sends a fresh message. Codex must receive it through exactly one Stop continuation before replying. The test repeats the exchange in a fresh thread after repair and compares hook approvals through repair, target removal and uninstall. Both model endpoints are scripted. The logged-in acceptance run in ADR-520 remains separate.

Run `bash tests/codex-mvp-test.sh` after the same build for the CI version. It uses a disposable home and a stub Codex program, with no Docker requirement.

## Files

| Path | Role |
|------|------|
| `CLAUDE.md` | How to run, change, and debug the fixture ([here](CLAUDE.md)) |
| `Dockerfile` | Debian trixie, the installer prerequisites, `gh`, an unprivileged user, Claude Code at `CLAUDE_VERSION` through `CLAUDE_INSTALLER`. No C++ toolchain |
| `compose.yaml` | The `tier1` service: mounts the checkout at `/src`, the binaries at `/binaries`, this directory at `/fixture` |
| `test-live.sh` | Host-side entry point behind `make test-live`. Holds the Claude Code version pin |
| `run-tier1.sh` | The runner inside the container: seed, install, assert |
| `seed/claude/` | What `~/.claude` holds before the install: a real `skills/` directory, three user hooks, a `model` key |
| `seed/claude-work/` | A second Claude Code config directory, asserted untouched |
| `payloads/` | Synthetic hook payloads for `SessionStart`, `UserPromptSubmit`, and `PreToolUse` |

## What tier 1 asserts

1. The installer runs unattended, exits 1 on the real `skills/` directory, and leaves the skill, `settings.json`, and the hooks directory as they were. `way-embed` arrived as a release download; the image cannot build it.
2. `ways manage repair --commit --force` moves the directory to a timestamped sibling with the skill intact, links the projection roots, and merges `settings.json` with every user hook kept by identity and the `model` key kept.
3. The target is recorded in the user config. `ways manage target list --json` and `ways status --json` report one enabled target, active, with the embedding engine up.
4. `ways manage repair --what-if` twice prints identical output and reports up to date. A committed repair changes nothing.
5. The second config directory hashes the same as its seed.
6. `attend peer status` and `claude --version` exit 0. The version is the pinned one unless `latest` was requested.
7. Hooks run the way Claude Code runs them. The runner reads each event's commands out of the merged `settings.json`, keeps the entries whose matcher matches the source or tool name, expands `${HOME}`, and pipes the payload to stdin. It asserts the ways table and core guidance on `SessionStart`, the ADR way on an ADR prompt, the gitconfig way on `git config --global`, the validate way on an edit to `README.md`, the user's own hooks still running, and a zero exit from every hook.

The payloads name `/home/tester/project` as the working directory. The runner creates it as a git repository before any hook runs.

## Tier 2

Tier 2 runs tier 1, then drives the scenarios under `scenarios/` through `claude -p` with a real key, and checks the fired ways and the answer. It spends tokens, so it runs locally with `make test-live TIER=2`, or on GitHub only when `live-fixture.yml` is dispatched by hand (ADR-508). How to run it and add a scenario is in [CLAUDE.md](CLAUDE.md#tier-2).
