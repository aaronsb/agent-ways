# Developing agent-ways

Your install is an XDG application whose source lives in `$XDG_DATA_HOME/agent-ways`, with the shipped ways, the hook scripts and the binaries. `~/.claude` holds what Claude Code reads from it: links to the skills, agents and commands, the merged hooks, the MCP registration and the mods. Development happens in a **separate checkout**, and you choose when your changes reach your install.

## Three places

| Role | Where it lives | Do you edit it? |
|---|---|---|
| **Your install** | `$XDG_DATA_HOME/agent-ways` (the app) + `~/.claude` (activation) | **No.** `ways manage update --commit` stashes local changes, fast-forwards, and pops them back, so an edit there can conflict with an update or block it. `ways manage update` alone lists them. |
| **Your dev checkout** | a standalone clone, e.g. `~/src/agent-ways` (not `~/.claude`, not `$XDG_DATA`) | **Yes.** Branch, edit, commit, PR here. |
| **A sandbox** | a throwaway `$HOME`/`$XDG_*` under `/tmp` | Only the test harness writes here. |

## Setup

```bash
git clone https://github.com/aaronsb/agent-ways ~/src/agent-ways   # or your fork
cd ~/src/agent-ways
make setup     # every suite binary into bin/, way-embed, the model, the corpus
make test      # every suite; see Checks below
```

There is no `Cargo.toml` at the repo root. The Rust workspace is `tools/Cargo.toml`, so cargo commands take `--manifest-path tools/Cargo.toml`:

```bash
cargo build --release --manifest-path tools/Cargo.toml -p ways
cargo test --manifest-path tools/Cargo.toml --workspace
```

`cargo build` writes `tools/target/release/<name>`. A Makefile source build symlinks `bin/<name>` to that file (on Linux and macOS), and the projection and the `PATH` links point at `bin/<name>`.

## Workspace crates

Each suite binary in `tools/suite-bins` is a package of the same name, so `-p <name>` builds it. The `ways` package lives in `tools/ways-cli`. The rest are libraries and dev tools.

| Crate | Kind | What it holds |
|---|---|---|
| `ways` (`tools/ways-cli`) | binary | The CLI and every hook entry point (`ways hook <event>`) |
| `ways-core` | library | Way discovery, frontmatter, paths, config |
| `ways-audit` | binary | Compliance claims and findings (ADR-151, ADR-200) |
| `ways-agent` | binary | The resident daemon: relevance judge and key custody (ADR-196, ADR-502) |
| `ways-agent-core` | library | What the agent shares with its clients: profiles, the key store, the protocol. No network code, so the hook links no TLS |
| `ways-mcp` | binary | The agent-ways MCP server (ADR-501) |
| `attend` | binary | The awareness loop and its sensors |
| `attend-chat` | binary | The chat terminal on the signal bus (ADR-120) |
| `attend-config` | library | attend's settings schema |
| `attend-groups`, `attend-instances`, `attend-presence`, `attend-state` | library | attend's focus groups, instance registry, session identity and heartbeat, and per-session sensor state |
| `sensor-trait`, `sensor-peers`, `sensor-processes`, `sensor-keepwarm` | library | The sensor interface and the compiled sensors |
| `agent-settings` | library | The settings registry: layered load, lint, emit, the atomic writer (ADR-503) |
| `agent-tui`, `agent-theme` | library | The ratatui app shell and the theme engine every screen uses (ADR-504) |
| `agent-fmt`, `agent-identity` | library | Shared terminal formatting; stable nicknames and the colour palette |
| `claude-sessions` | library | Finds Claude Code config directories, projects, sessions and transcripts |
| `tui-harness` | dev binary | Drives a TUI in a detached tmux pane and screenshots it as PNG. Dev only, never released |

`way-embed` (C++, `tools/way-embed`, built from the bundled `llama.cpp`) sits outside the workspace and has its own Makefile.

## Build plumbing

- `tools/suite-bins` lists the suite binaries. The Makefile builds and links each one, `scripts/install.sh` puts each on `PATH`, and each has a `build-<name>.yml` release workflow. Add a binary here and it joins all three.
- `make <name>` keeps a working `bin/<name>`, else runs `tools/scripts/download-prebuilt.sh <name>`, else builds with cargo. The downloader needs a logged-in `gh`. It picks the newest `<name>-v*` release that carries a binary for your platform (the macOS binaries attach to a release after the Linux ones) and checks it against the release's `checksums.txt`, installing with a warning when the release has none; `<NAME>_RELEASE` (for example `WAYS_AUDIT_RELEASE`) pins a tag. Its logic lives in `tools/scripts/prebuilt-lib.sh`.
- `make <name>-rebuild` forces a source build. `make update-binaries` rebuilds every suite binary and `way-embed`.
- `make dev-install` builds every suite binary from source and swaps each one in the installed app's `bin/` for a link to the checkout's build, keeping a copy of the installed binary in `bin/.dev-installed/`, or a `<bin>.absent` marker when the app has none. `make dev-restore` puts each kept binary back, removes a dev link the app had no binary for, and points a `~/.local/bin/<bin>` link that names a checkout back at the app. `AGENTS.md` gives the cadence these serve.
- `make site` builds the published manual into `site/`, and `make site-serve` previews it with live reload. MkDocs renders `docs/`, with the nav taken from `scripts/docs-site/nav.md`. `scripts/docs-site/gen_ways.py` adds a page for every way under `hooks/ways/`, and `scripts/docs-site/links.py` points repository links outside the site at GitHub. `.github/workflows/pages.yml` deploys the site to GitHub Pages when a component release tag is pushed, and builds it without deploying on pull requests that touch these sources.
- `make deps` installs cmake, a C++ compiler and git through the system package manager, with `sudo`. Only `way-embed` needs them.

## Checks

| Command | What it checks |
|---|---|
| `make lint` | clippy on the workspace, warnings as errors |
| `make test-unit` | every crate's tests. It builds `tui-harness` for the tests that drive a terminal. Those need tmux: where it is installed they fail rather than skip, and where it is not the last line says they were skipped |
| `make test` | lint, then the smoke, unit, simulation, ADR tool, statusline and hook suites |
| `scripts/check-register.sh` | `hooks/ways/core.md` has none of the register shapes ADR-178 bans, and no way file or `skills/**/SKILL.md` keeps a paragraph of prose on more than one line; `--corpus` adds an advisory register report over every way |
| `scripts/check-facts.sh [REV]` | Counts, paths, identifiers, headings and links that left a markdown file you reworded. Advisory |
| `scripts/check-portability.sh` | CRLF endings, non-portable shebangs, hard-coded home paths |
| `scripts/check-rust.sh` | Rust 1.89 or later; every source build runs it first |

`hooks/pre-commit` scans staged files for secrets and runs `check-portability.sh` and `check-register.sh`. Git does not run it until you link it in your clone:

```bash
ln -s ../../hooks/pre-commit .git/hooks/pre-commit
```

It needs `python3`, `bc` and a `grep` with `-P` (GNU grep; on macOS, `brew install grep` and put its gnubin first on `PATH`).

To look at a screen without a terminal of your own:

```bash
cargo build --manifest-path tools/Cargo.toml -p tui-harness
th=tools/target/debug/tui-harness
$th launch demo -- ways settings
$th send demo Tab
$th shot demo     # prints the PNG path
$th down demo
```

See `tools/tui-harness/README.md` for every command.

Each TUI has a scenario script that reaches its screen states with real keys at 80x25 and 120x35 and writes PNGs and text captures under `target/tui-verify/`: `tools/ways-cli/shots/verify.sh` for the `ways` screens and `tools/attend-chat/shots/shots.sh` for attend-chat, each under `target/tui-verify/<tui>/<cols>x<rows>/`. The attend-chat script waits on the screen's text (polling `tui-harness text`) rather than sleeping. `cargo test -p ways --test tui_smoke` checks key states of the `ways` screens through the harness in CI.

## Testing your changes, by blast radius

1. **Sandbox (default, zero-risk).** Point `$HOME` and the `$XDG_*` vars at a tmpdir and run your binary against it. Nothing touches your real install. The test suite and every demo work this way:

   ```bash
   SB=$(mktemp -d)
   HOME="$SB" XDG_DATA_HOME="$SB/.local/share" XDG_CONFIG_HOME="$SB/.config" \
     XDG_CACHE_HOME="$SB/.cache" XDG_STATE_HOME="$SB/.local/state" \
     ./tools/target/release/ways <subcommand>
   ```

   `ways manage repair` honours these env vars too, so a fake install under `$SB/.claude` exercises activation without touching `~/.claude`.

2. **Dogfood via reconcile.** Project your dev tree into your live install:

   ```bash
   ways manage repair --commit --source ~/src/agent-ways --dest ~/.claude
   ```

   This links skills, agents and commands from the dev tree, and points the hook commands and the MCP registration at its scripts and its `bin/`. After `make ways-rebuild` (or `make update-binaries`), `bin/<name>` is a symlink into `tools/target/release/`, so later `cargo build --release` runs reach the hooks too. A `bin/<name>` that `make setup` downloaded stays the prebuilt until you run a `-rebuild` target. The engine reads the shipped ways from the app whatever `--source` names. To evaluate a corpus change, start the session with `XDG_DATA_HOME` set to a directory whose `agent-ways` entry is a link to the checkout. That variable moves the XDG data of every program the session starts, not only agent-ways, so another tool there that keeps its data under `~/.local/share` does not find it. Revert by reconciling from the app: `ways manage repair --commit --dest ~/.claude`. Without `--commit` either command reports what it would change and changes nothing.

3. **Worktree (parallel branches).** `git worktree add` from your standalone clone, never from `$XDG_DATA/agent-ways`. A worktree hung off the app dir ties your branches to the install, and a reinstall that replaces the app dir orphans it.

## Conventions

- **ADR-driven:** architectural changes get an ADR first (`docs/scripts/adr new …`); reference the ADR number in the branch and commits. Status flips to `Accepted` once the implementation lands.
- **Branch → PR → review → merge.** Even solo. The `code-reviewer` pass has caught real "the code claims X but does Y" bugs that green tests didn't.
- **Releases are versioned per component and cut in two steps**, because `main` takes changes only through a PR. `make cut-release COMPONENT="<name> <name>…" LEVEL=patch|minor|major` opens one version-bump PR for every listed component. After it merges, `make publish-release COMPONENT="<name> <name>…" PUSH=1` tags each one, and CI builds the platform artifacts and the GitHub Release for each tag. Components are the six suite binaries. Release Mechanics in the project-health way (`.agents/ways/meta/project-health/`) has the details, and the `release` skill walks through it.
- **Paths have one location.** `paths::cache_root()` and `events_log()` resolve to the XDG location only; the pre-1.0 fallbacks were removed (ADR-506). Do not add a read of an old name or path for compatibility.

## References

- [ADR-150](architecture/platform/ADR-150-version-truth-and-downgrade-safe-self-update.md): `main` takes changes only through a PR, so a release bumps versions in a PR and tags `main` after the merge.
- [ADR-519](architecture/platform/ADR-519-gen2-keeps-project-files-in-agents-attend-s-message-history-in-xdg-state-and-its-binaries-at-one-stable-path.md): `~/.claude` holds only what Claude Code reads, so the shipped ways, the hook scripts and the binaries stay in the app.

## See also

- [ADR-142](architecture/platform/ADR-142-agent-ways-1-0-xdg-application-distribution.md): the XDG application distribution
- [ADR-143](architecture/practice/ADR-143-three-root-way-runtime-core-user-project.md): core / user / project way roots
- [ADR-144](architecture/platform/ADR-144-install-repair-migrate-as-one-manifest-reconciler.md): the reconciler
- [CONTRIBUTING.md](../CONTRIBUTING.md): contribution norms and the security bar for changes
