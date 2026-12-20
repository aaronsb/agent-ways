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

## Interview one Gen 2 harness

Use the Linux image and suite build from [Gen 2 activation](#gen-2-activation-with-both-clis).
Set `WAYS_BINARIES=tools/target/debug` if you followed that debug build. The default
is `tools/target/release`. Codex also needs the standalone Linux package on PATH.
Each invocation creates a disposable home and Git project, installs the committed
corpus and local binaries, and activates just the requested target with
`ways manage target add`. The runner and its selected adapter come from the working tree.

Start with the network off. These commands require no keys.

```bash
make test-interview HARNESS=claude-code
make test-interview HARNESS=codex
```

The default `MODE=check` runs the real CLI against a scripted loopback provider.
It checks the native MCP trace and the lookup result that reached the client.
Claude Code runs its hooks during that turn. Codex leaves hook trust untouched,
so its adapter separately replays captured startup and prompt events through the
installed hook host. The shared checks require a fresh automatic code in prompt
context, a second code absent from that context but available by direct MCP
lookup, and a firing event for the selected harness. Use a live run to verify
native Codex hook dispatch and model behavior.

### Use one OpenRouter key across harnesses

Choose the CLI with `HARNESS`, the service with `PROVIDER`, and the model with
`INTERVIEW_MODEL`. For OpenRouter, supply a full model ID. The defaults are
`openai/gpt-6.3-astra` for Codex and `anthropic/claude-haiku-5.5` for Claude Code.
Use the same key file with different models. Run only the commands you want to
pay for. Omitting `MODE=live` runs the offline checks with a dummy credential.

```bash
export OPENROUTER_API_KEY_FILE="$HOME/.config/agent-ways/keys/openrouter"
make test-interview PROVIDER=openrouter HARNESS=codex MODE=live
make test-interview PROVIDER=openrouter HARNESS=claude-code MODE=live
make test-interview PROVIDER=openrouter HARNESS=claude-code MODE=live INTERVIEW_MODEL=openai/gpt-oss-120b
```

The adapter configures [Codex Responses](https://openrouter.ai/blog/tutorials/codex-cli-openrouter/)
or [Claude Code Messages](https://openrouter.ai/docs/cookbook/coding-agents/claude-code-integration)
inside the disposable container. Codex reads the key from private container memory
through its provider auth command. Claude Code receives a bearer token. The offline
gateway tests verify the requested model ID and bearer token at a loopback server.
Live tests send synthetic context to OpenRouter and its upstream provider. The
CLI's cost estimate can differ from OpenRouter billing. Pick a model that supports
tool calls. A passing probe covers this one prompt and MCP interaction.

### Use the native providers

Omit `PROVIDER` for the native service, or select `openai` for Codex and
`anthropic` for Claude Code. Supply one key as a plain text file outside the checkout. Use
`INTERVIEW_KEY_FILE` for either harness, or set `ANTHROPIC_API_KEY_FILE` or
`OPENAI_API_KEY_FILE` for its provider. The generic setting takes precedence, including for OpenRouter.

```bash
make test-interview HARNESS=claude-code MODE=live INTERVIEW_KEY_FILE="$HOME/.config/agent-ways/keys/anthropic"
make test-interview HARNESS=codex MODE=live INTERVIEW_KEY_FILE="$HOME/.config/agent-ways/keys/openai"
```

### Run and interpret the interview

- `MODE=live` submits one scripted question. The answer must contain both fresh codes,
  the firing log must show `interview/automatic`, and the native client must record
  the `ways_read` call for `interview/lookup`. The runner reports usage and injected
  way IDs. It keeps the raw response in the disposable container.
- With native providers, Claude Code defaults to `haiku` with three turns and a $0.50 CLI budget.
  Codex defaults to `gpt-6-luna`. Each scripted attempt times out after 150 seconds.
  Codex has no dollar cap here. Set `INTERVIEW_MODEL` to select another available model.
- **Codex needs a terminal.** Ways lists the five plugin hooks for review before
  the host sends a key. Check that each invokes the disposable home's
  `.local/share/agent-ways/bin/agent-ways-codex`. Enter the numbers you trust,
  separated by commas or spaces. The runner verifies all five in a fresh Codex process.
  In live mode it approves `ways_read` in that home and runs
  `codex exec` in read-only mode with low reasoning effort, web search disabled and
  image generation disabled. It stops before the scripted turn if review is incomplete.
- If the scripted Codex command fails, the runner reports recognized error categories
  and any completed turn usage. If OpenAI reports that the organization's monthly
  API Credits benefit blocks Codex, the runner stops. Use a key from an organization
  that allows Codex. Listing models successfully does not test this permission.
  For retryable errors, enter a model name to try the question again in
  the same container. Each attempt starts a new thread and checks its own answer
  and firing log. A blank line, five minutes without input or three total attempts
  ends the run. Each attempt may incur charges. The runner never retries a failed
  evidence check.

To ask your own questions, change `MODE=live` to `MODE=chat`. Review the native
prompts and stay in the CLI. Try “This is the violet observatory test. What
automatic code did you receive? Call ways_read with id interview/lookup and
give me the lookup code.” On exit the runner prints the two expected codes and
the observed injections for comparison. Chat has no automated verdict or spending
cap. The container lifetime is 30 minutes including setup and review.

Live and chat runs enable networking and send prompts and context to the provider.
Use a trusted build and a limited test key. The host streams just that file over
stdin after activation. The key is available to processes in the disposable home
through the client's authentication mechanism. No host login directory or key file
is mounted. The wrapper removes the container on exit.

### Add an interview adapter

For a harness supported by Ways, add `interview/<harness>.sh`. The host discovers
it by filename. Define `client`, `home_dir`, `native_provider`, `provider_file`,
`default_model`, `router_model` (if the adapter supports OpenRouter) and
`review` (whether live mode needs a terminal). Use `mount_client` for read-only CLI
mounts and optional `client_path` for the guest PATH. Implement `verify_review` if review is required, `simulate_prompt`
to emit prompt context, `authenticate` to read one key on stdin, `chat` to open the
CLI, `interview` to run `$question` and write the final reply to `$HOME/answer`,
and `verify_lookup` to validate the native tool trace. Keep the synthetic ways,
question, event checks and answer checks in `run-interview.sh`.

## From a native 1.65.0 installation to 2.0.0

Use the tier 1 Linux image above and binaries compatible with its C library. Set `WAYS_1_BINARIES` to a directory holding Ways 1.65.0 and its six-tool suite, `WAYS_BINARIES` to the candidate suite directory, and `WAY_EMBED_BIN` to the candidate matcher. Run `tests/fixtures/docker/test-upgrade.sh`. It uses the local `ways-v1.65.0` tag and committed HEAD. In the disposable container the origin and release assets are local, the CLI is real Claude Code, and the network is off.

The fixture runs the published 1.65.0 updater with all downloads failing and checks all 37 hook executables and a real prompt. A second clean installation checks the installer guard, preview, missing checksums, a corrupted download, rollback after activation, the eight-package upgrade, a second invocation and repair. It checks that Claude hooks run executable paths, that user hooks and MCP entries survive, and that Codex stays unconfigured when its CLI appears on PATH.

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

The unprivileged, networkless Docker container provides the sandbox for scripted Codex turns. Codex checks for `bwrap` at startup, so the image installs Debian's `bubblewrap` package. The app server can still log an error about creating user namespaces before the first turn. That diagnostic is expected here because Docker blocks nested namespaces and the scripted turns explicitly use `externalSandbox`. This fixture does not verify the native Linux sandbox. If Codex reports that it cannot find Bubblewrap on PATH, rebuild the cached image with the command above. The test uses Debian's default login profile so Codex finds the installed commands on PATH.

### Review the hooks and exercise native delivery

Run the same fixture in a terminal with the optional review step.

```bash
WAYS_BINARIES=tools/target/debug tests/fixtures/docker/test-activation.sh --review
```

1. Inspect the five `agent-ways@agent-ways` hooks in the Ways terminal review. Each should run the installed `agent-ways-codex` binary. The test needs no login.
2. Enter the numbers of the commands you trust, separated by commas or spaces. The full test needs all five. An unrelated `echo USER` hook must remain untrusted.
3. The fixture checks the review state from another working directory in a new process before starting a fresh thread.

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
