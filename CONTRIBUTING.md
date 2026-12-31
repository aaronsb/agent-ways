# Contributing

The recommended setup is to **fork this repo** and customize it for your own workflows. Add ways for your domain, tweak the triggers, build your own Lumon handbooks. Your fork stays yours.

When you build something that would benefit everyone — a new domain, a better trigger pattern, a macro that detects something clever — we'd love a PR back to upstream. The framework improves when people bring different workflows to it.

## Contributions are welcome

Most of the ways in this corpus came from someone meeting a practice outside it and judging that it would help. Your practice is the same kind of source, and it carries situations the maintainer's own work may never meet. [Where ways come from](docs/explanation/where-ways-come-from.md) explains why that variety is valued, how a contribution is weighed against the ways already there, and what can happen to it after review.

## Development setup

**Your dev checkout is not your install.** `~/.claude` is a projection of an XDG application; the app source lives in `$XDG_DATA_HOME/agent-ways`. So you develop from a **separate clone** (e.g. `~/src/agent-ways`) and choose when your changes reach your install — editing `~/.claude` directly no longer "just works." See **[docs/development.md](docs/development.md)** for the full setup, the sandbox/reconcile/worktree testing patterns, and why the worktree must hang off your standalone clone rather than `$XDG_DATA`.

## What belongs upstream

The shared corpus takes ways and skills. Knowledge about one tool belongs in that tool's own instructions, and personal preferences belong in your user-scope ways. [Contribution kinds and the evidence that helps review](docs/reference/contribution-kinds-and-review-evidence.md) defines each kind and the evidence that helps the maintainer review it. [Contribute a way or skill](docs/how-to/contribute-a-way-or-skill.md) takes one from draft to pull request.

## Adding a Way

1. Create `hooks/ways/{domain}/{wayname}/{wayname}.md` with YAML frontmatter. The core root holds ways you will send upstream. A way for your own use goes in `$XDG_CONFIG_HOME/agent-ways/ways/` instead, and needs no PR.
2. Define the trigger. Semantic matching needs both `description:` and `vocabulary:`. `pattern:`, `commands:` and `files:` take regexes. Every way that fires declares `refire:` (`refire: 0.15` will do; it no longer sets when the way returns). `ways author lint --schema` lists every field.
3. Write compact, actionable guidance (every token costs context).
4. Test it: `ways author lint` checks the frontmatter, `ways author match "<prompt>"` shows how a prompt matches, and `/ways-tests score <way> "<prompt>"` scores it inside Claude Code. Try prompts that should match and prompts that should not.

See [docs/hooks-and-ways/extending.md](docs/hooks-and-ways/extending.md) for the full guide.

## Reporting Bugs

Open an issue. Include which hook or way is involved, your OS/shell, and any error output.

## Pull Requests

- Keep changes focused — one way, one skill or one fix per PR
- A way or skill PR carries the kind, the scenario that shows its effect, probe results against held-out prompts with the engine state, and lint and register output ([step 7 of the how-to](docs/how-to/contribute-a-way-or-skill.md#7-open-the-pull-request))
- If adding a new domain, include a brief rationale in the PR description

## Code Style

**Hooks and macros** are bash. Keep them portable (macOS bash 3.2 compatible — no `declare -A`, no `mapfile`, no `grep -P`), use `shellcheck` if available, and keep scripts under 200 lines where possible. Hook scripts should be thin dispatchers to the `ways` binary.

**Prose in `hooks/ways/core.md`** loads into every session, so its register is held to plain construction: `scripts/check-register.sh` fails on antithesis, significance clauses and the other shapes it lists (ADR-178). [development.md](docs/development.md#checks) lists it with the other checks and says how to enable the pre-commit hook that runs it. Way prose follows the same style, and its sentences follow `hooks/ways/writing/plain/plain.md`. The same script fails on a paragraph of prose split over several lines in any way file or `skills/**/SKILL.md`. After rewording markdown, `scripts/check-facts.sh` lists counts, paths, links and identifiers that dropped out.

**The `ways` binary** is Rust (`tools/ways-cli/`). Run `make test` before submitting changes; [development.md](docs/development.md#checks) says what it runs. See [ADR-111](docs/architecture/platform/ADR-111-unified-ways-cli-single-binary-tool-consolidation.md) for the consolidation rationale.

## Clippy and Rust toolchain drift

The Rust toolchain is **deliberately unpinned**. This is an internal tool with no MSRV commitment, and new clippy lints from upstream Rust releases are treated as free code-quality upgrades — `.clamp()` is strictly better than `.max().min()`, and so on.

To make that drift visible instead of silent:

- **Per-PR gate**: `.github/workflows/clippy.yml` runs `cargo clippy --workspace --all-targets -- -D warnings` on every PR touching `tools/**`. A lint triggering means the PR is blocked until the warning is fixed.
- **Weekly drift canary**: the same workflow runs on a schedule against `main` with the latest stable toolchain. On failure it opens (or comments on) a `clippy drift:` issue so new lints become small, targeted follow-up PRs instead of accumulating silently.

Fix drift in small batches. If a lint is genuinely wrong for a specific case, `#[allow(clippy::…)]` with a one-line reason is fine.

## Gitignore: Exclusive by Design

The `.gitignore` uses an **exclusive pattern**: `*` (ignore everything) with explicit `!` exceptions for tracked files. This is intentional, not lazy.

This repo **controls `~/.claude/`** through the projection, the directory that governs how Claude Code thinks and acts. Every file here can influence agent behavior: hooks execute shell commands, ways inject guidance, the instruction file (AGENTS.md) steers reasoning, settings.json controls permissions. An accidental commit of a malicious or poorly-written file could steer Claude to do undesirable things for anyone who pulls it.

The exclusive gitignore ensures:
- **No accidental file inclusion.** New files must be explicitly opted in via `.gitignore`. You can't push a file you didn't mean to track.
- **Clear audit surface.** `git diff .gitignore` shows exactly what's tracked. Reviewers can see the full inclusion list in one place.
- **Defense against ignorance and malice.** Both well-meaning contributors who don't realize their file will affect Claude's behavior, and adversarial PRs that try to slip in steering content.

When adding a new tracked file, add a `!filename` or `!path/` exception to `.gitignore` and explain why it needs to be tracked in your PR description.
