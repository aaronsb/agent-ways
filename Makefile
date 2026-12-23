# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# agent-ways
# Top-level Makefile — build and test.
#
# Quick start:   make setup
# Install/update/uninstall/release live in the binary and scripts:
#   ways manage update | ways manage repair | ways manage uninstall | make cut-release

.DEFAULT_GOAL := help
.PHONY: site site-serve explainer-video explainer-stills setup link relink install update sync-to-home update-binaries dev-install dev-restore _dev_swap _unix_only clean help deps way-embed-rebuild lint test test-unit test-sim test-adr test-statusline test-hooks test-plugins test-lang test-locales test-multilingual test-live test-live-matrix test-interview purge-attend-state tldr-data

ifeq ($(OS),Windows_NT)
    SHELL := C:/Program Files/Git/usr/bin/bash.exe
    .SHELLFLAGS := -c
    LINK := cp -f
    EXE := .exe
    PLACE = cp -f "$(1)" "$(2)"
else
    SHELL := bash
    LINK := ln -sf
    EXE :=
    # A link at $(2) to $(1), made beside it and renamed over it, so $(2)
    # is never missing: hooks run the binaries in bin/.
    PLACE = ln -sf "$(1)" "$(2).tmp" && mv -f "$(2).tmp" "$(2)"
endif

# The suite binaries `link` puts on PATH, `relink` installs when missing, and
# the get-or-build and -rebuild pattern rules below serve. The list is shared
# with scripts/install.sh (tools/suite-bins) and read relative to this Makefile,
# so `make -f <this> -C <app> link` reads it and links the app's bin/. The
# build recipes use paths relative to the working directory and run from the
# checkout.
SUITE_LIST := $(dir $(abspath $(lastword $(MAKEFILE_LIST))))tools/suite-bins
SUITE_BINS := $(shell awk '/^[a-z]/ { print $$1 }' "$(SUITE_LIST)")
ifeq ($(strip $(SUITE_BINS)),)
    $(error no suite binaries read from $(SUITE_LIST))
endif
WAYS_BIN = bin/ways
WAY_EMBED_BIN = bin/way-embed
XDG_BIN = $(or $(XDG_BIN_HOME),$(HOME)/.local/bin)

# --- Primary targets ---

help:
	@echo "agent-ways"
	@echo ""
	@echo "  make setup        Build ways CLI + attend + fetch embedding model + corpus"
	@echo "                    (install, update and removal: ways manage update | repair | uninstall | reinstall)"
	@echo "  make deps         Install the C++ build toolchain (only if a prebuilt binary"
	@echo "                    won't run on your platform and you must build from source)"
	@echo "  make ways         Get ways binary (download or build from source)"
	@echo "  make ways-rebuild Force rebuild ways from source"
	@echo "  make ways-audit   Get ways-audit compliance binary (download or build)"
	@echo "  make attend       Build attend binary"
	@echo "  make attend-rebuild Force rebuild attend from source"
	@echo "  make dev-install  Build every suite binary for this host and swap it into the installed app's bin/"
	@echo "  make dev-restore  Put the installed app's own binaries back in its bin/"
	@echo "  make lint         Run clippy on Rust workspace (warnings = errors)"
	@echo "  make test         Run all tests (lint + smoke + unit + sim + adr + statusline + hooks)"
	@echo "  make test-unit    Run Rust unit tests, the terminal tests included (those need tmux)"
	@echo "  make test-sim     Run session simulator (8 scenarios)"
	@echo "  make test-adr     Run adr tool tests (lint, archive, golden, import, macro) and the feature catalog check"
	@echo "  make test-statusline  Test statusline.sh segments against stub attend builds"
	@echo "  make test-hooks   Test hook scripts against a temp HOME and sessions root"
	@echo "  make tldr-data    Regenerate catalog/commands/tldr from the pinned tldr-pages release"
	@echo "  make test-plugins Validate and test the Claude Code mods in plugins/ (needs claude)"
	@echo "  make test-lang    Validate active language coverage"
	@echo "  make test-locales Check locale files for gaps and duplicates"
	@echo "  make test-multilingual  Verify multilingual way matching (18 languages)"
	@echo "  make test-interview HARNESS=codex|claude-code  Docker Ways probe (MODE=check|live|chat, optional PROVIDER=openrouter)"
	@echo "  make test-live TIER=1  Live install fixture in Docker (ADR-186; FLAVOR=branch|release)"
	@echo "  make test-live-matrix  Tier 2 over arms x models x trials (MATRIX_ARMS, MATRIX_MODELS, MATRIX_TRIALS,"
	@echo "                         MATRIX_MODEL_TRIALS, MATRIX_JOBS, MATRIX_OUT)"
	@echo "  make docs         Regenerate docs/cli/attend.md from the clap definition"
	@echo "  make site         Build the manual (docs/ + ways) into site/ with MkDocs"
	@echo "  make site-serve   Preview the manual at http://127.0.0.1:8000 with live reload"
	@echo "  make explainer-video [EXPLAINER=name]  Render docs/explainers/animations/<name> to build/explainers/<name>.mp4"
	@echo "  make explainer-stills EXPLAINER=name T=5,20,40  PNG stills of an explainer at those seconds"
	@echo "  make cut-release  Open one version-bump PR for one or more components (COMPONENT=\"ways attend\" LEVEL=patch)"
	@echo "  make publish-release  After the bump PR merges: tag + publish each (COMPONENT=\"ways attend\" [PUSH=1])"
	@echo "  make clean        Remove build artifacts"
	@echo "  make purge-attend-state  Wipe attend's runtime cache (peers, instance"
	@echo "                           names, heartbeats) and its messages, channels"
	@echo "                           and seen-sets. Manual recovery only — never"
	@echo "                           invoked by setup or update."
	@echo ""

# Install the C++ build toolchain (cmake + compiler + git) needed to build
# way-embed from source, for platforms with no pre-built binary (or where the
# prebuilt won't launch). This is the ONLY target that installs system packages;
# it uses sudo where the platform requires it and lets the package manager prompt
# for confirmation. `make setup` never calls this — the user runs it explicitly.
deps:
	@echo "Installing build toolchain (cmake, C++ compiler, git)."
	@echo "This installs system packages — you'll be prompted to confirm."
	@echo ""
	@if command -v pacman >/dev/null 2>&1; then \
		sudo pacman -S --needed cmake gcc git; \
	elif command -v apt-get >/dev/null 2>&1; then \
		sudo apt-get update && sudo apt-get install cmake g++ git; \
	elif command -v dnf >/dev/null 2>&1; then \
		sudo dnf install cmake gcc-c++ git; \
	elif command -v zypper >/dev/null 2>&1; then \
		sudo zypper install cmake gcc-c++ git; \
	elif command -v brew >/dev/null 2>&1; then \
		brew install cmake git; \
	else \
		echo "No supported package manager found (pacman/apt/dnf/zypper/brew)."; \
		echo "Install manually: cmake, a C++ compiler (g++ or clang++), and git."; \
		exit 1; \
	fi
	@echo ""
	@echo "Toolchain ready. Now run: make setup"

# Build ways CLI + set up embedding engine + generate initial corpus.
setup: ways ways-audit attend attend-chat agent-ways-codex
	@# The MCP server (ADR-501) is optional until a module depends on it: a
	@# missing prebuilt with no cargo warns instead of failing the install.
	@$(MAKE) -s --no-print-directory ways-mcp || echo "  ⚠ ways-mcp not installed; the agent-ways MCP server stays unregistered."
	@$(MAKE) -s --no-print-directory ways-agent || echo "  ⚠ ways-agent not installed; the relevance gate stays off."
	@echo "Setting up embedding engine..."
	@# Optional accelerator — if its build deps are missing, warn and continue so
	@# the rest of install (incl. the PATH symlinks) still completes. Without it,
	@# ways fall back to regex/keyword matching.
	@$(MAKE) -C tools/way-embed setup || { \
		echo ""; \
		echo "  ⚠ Embedding engine not built — semantic (meaning-based) matching is unavailable."; \
		echo "    Regex/keyword ways still work. To enable it, install the build toolchain"; \
		echo "    with 'make deps', then re-run 'make setup' (or use a platform with a prebuilt binary)."; \
	}
	@echo ""
	@echo "Setting up mmaid diagram renderer..."
	@bash tools/mmaid/download-mmaid.sh || echo "  (mmaid optional — skipping)"
	@echo ""
	@echo "Generating corpus..."
	@# A failed embedding pass keeps the install going like a missing engine
	@# does above: ways fall back to keyword matching until `ways corpus` works.
	@# --ways-dir: the shipped ways, read from the app; the ~/.claude projection
	@# does not exist yet on a fresh install.
	@$(WAYS_BIN) corpus --quiet --ways-dir "$(CURDIR)/hooks/ways" || echo "  ⚠ Corpus built without embeddings (see above); keyword ways still work."

# Idempotent linking of the suite binaries (tools/suite-bins) onto PATH, in
# $(XDG_BIN). Only links what exists in bin/, so it is safe to run before every
# binary is built and safe to re-run. way-embed stays in bin/, where the engine
# finds it; nothing links into ~/.claude (ADR-519).
link:
	@mkdir -p "$(XDG_BIN)"
	@for b in $(SUITE_BINS); do \
		if [ -e "$(CURDIR)/bin/$$b" ]; then \
			$(LINK) "$(CURDIR)/bin/$$b" "$(XDG_BIN)/$$b"; \
		fi; \
	done

# Install any suite binary the install lacks, then link. `ways manage update` runs this
# after every pull, from the freshly pulled Makefile, so a component added to the
# suite reaches an existing install even when the updater predates it: the 1.23.1
# updater refreshes only the components it knew of, and ways-mcp arrives here.
# Each component target is download-first, then cargo; a failure warns and the
# rest of the suite still links.
relink:
	@for b in $(SUITE_BINS); do \
		[ -e "$(CURDIR)/bin/$$b" ] || $(MAKE) -s --no-print-directory $$b \
			|| echo "  ⚠ $$b not installed; run 'make $$b' in $(CURDIR) to retry."; \
	done
	@$(MAKE) -s --no-print-directory link

# transition: removed by #717 (ADR-506)
# Retired targets, kept so an in-flight pre-#715 `make update` finishes: make has
# already parsed the old Makefile, so its recipe still runs `$(MAKE) install`
# against this file after `scripts/update.sh` pulls it.
# The update command bin/ways takes: a ways from before ADR-511 has no
# --commit and updates with the bare form.
UPDATE_CMD = $(shell ./bin/ways manage update --help 2>/dev/null | grep -- '--commit' >/dev/null && echo 'ways manage update --commit' || echo 'ways manage update')

install: link
	@echo "note: 'make install' is retired; use '$(UPDATE_CMD)'."

# transition: removed by #717 (ADR-506)
update:
	@echo "note: 'make update' is retired; running '$(UPDATE_CMD)'."
	@./bin/$(UPDATE_CMD)

# transition: removed by #717 (ADR-506)
sync-to-home:
	@echo "'make sync-to-home' was removed; see https://github.com/aaronsb/agent-ways/blob/ways-v1.8.3/docs/migration-1.0.md" >&2
	@exit 1

# Force-rebuild every binary `ways manage update` is responsible for refreshing.
update-binaries: $(SUITE_BINS:%=%-rebuild) way-embed-rebuild

# Contributor dev cadence (AGENTS.md). dev-install builds every suite
# binary for this host from this checkout and swaps each one in the installed
# app's bin/ for a link to that build, keeping a copy of the installed binary
# in bin/$(DEV_KEPT)/, or a <name>.absent marker when the app has none. The
# hooks, the MCP registration and the PATH links all name the app's bin/, so
# each of them runs the dev build. dev-restore puts each kept binary back,
# removes a dev link the app had no binary for, and repoints a PATH link an
# older dev-install aimed at a checkout. A binary something else replaced
# after dev-install (an update) is left in place, and its stale kept copy is
# dropped. Each link is made beside its path and renamed over it, so a hook
# never finds a binary missing. way-embed is not rebuilt. Unix only: the swap
# is a symlink.
APP_DIR = $(or $(filter /%,$(XDG_DATA_HOME)),$(HOME)/.local/share)/agent-ways
DEV_KEPT = .dev-installed

# The app's physical path. A source-built app links bin/<name> through
# $(CURDIR), which is physical, so a share dir reached through a symlink
# records a path APP_DIR does not spell.
APP_REAL = $(or $(realpath $(APP_DIR)),$(APP_DIR))

# A dev link: $(1) is a symlink to an absolute path outside the app, by
# either of its spellings.
define is_dev_link
{ [ -L "$(1)" ] && case "$$(readlink "$(1)")" in "$(APP_DIR)"/*|"$(APP_REAL)"/*) false ;; /*) true ;; *) false ;; esac; }
endef

# $(2) made a link to $(1) by a rename over it.
define swap_link
ln -sfn "$(1)" "$(2).dev-tmp" && mv -f "$(2).dev-tmp" "$(2)"
endef

dev-install dev-restore _dev_swap: _unix_only
_unix_only:
	@[ "$(OS)" != Windows_NT ] || { echo "error: dev-install and dev-restore are Unix only"; exit 1; }

.PHONY: build-suite
build-suite:
	@bash scripts/check-rust.sh
	cargo build --release --manifest-path tools/Cargo.toml $(SUITE_BINS:%=-p %)

dev-install: build-suite
	@mkdir -p bin
	@for b in $(SUITE_BINS); do ln -sf "$(CURDIR)/tools/target/release/$$b" bin/$$b; done
	@$(MAKE) -s --no-print-directory _dev_swap
	@echo "Running processes keep the old binary: start a new session, and run 'ways-agent unload'."

# The swap alone, on this checkout's bin/: dev-install's last step. A dev
# link already in place keeps the record the first swap made.
_dev_swap:
	@[ -d "$(APP_DIR)/bin" ] || { echo "error: no installed app at $(APP_DIR)"; exit 1; }
	@[ ! "$(CURDIR)" -ef "$(APP_DIR)" ] || { echo "error: this checkout is the installed app; run dev-install in another checkout"; exit 1; }
	@kept="$(APP_DIR)/bin/$(DEV_KEPT)"; mkdir -p "$$kept"; n=0; \
	for b in $(SUITE_BINS); do \
		src="$(CURDIR)/bin/$$b"; dst="$(APP_DIR)/bin/$$b"; \
		[ -e "$$src" ] || { echo "  ⚠ $$src missing; $$b left as it was"; continue; }; \
		if $(call is_dev_link,$$dst); then \
			[ -e "$$kept/$$b" ] || [ -L "$$kept/$$b" ] || : > "$$kept/$$b.absent"; \
		elif [ -e "$$dst" ] || [ -L "$$dst" ]; then \
			rm -f "$$kept/$$b" "$$kept/$$b.absent"; cp -pP "$$dst" "$$kept/$$b" || exit 1; \
		else \
			rm -f "$$kept/$$b"; : > "$$kept/$$b.absent"; \
		fi; \
		$(call swap_link,$$src,$$dst) || exit 1; echo "  $$dst -> $$src"; n=$$((n+1)); \
	done; \
	if [ $$n -eq 0 ]; then echo "  ⚠ no binary swapped: none is built in $(CURDIR)/bin"; exit 1; fi; \
	echo "  swapped $$n binaries; the installed ones are kept in $$kept"

dev-restore:
	@[ -d "$(APP_DIR)/bin" ] || { echo "error: no installed app at $(APP_DIR)"; exit 1; }
	@kept="$(APP_DIR)/bin/$(DEV_KEPT)"; n=0; \
	for b in $(SUITE_BINS); do \
		dst="$(APP_DIR)/bin/$$b"; \
		if [ -e "$$kept/$$b.absent" ] || $(call is_dev_link,$$kept/$$b); then \
			rm -f "$$kept/$$b" "$$kept/$$b.absent"; \
			if $(call is_dev_link,$$dst); then rm -f "$$dst"; echo "  removed $$dst: the app had no $$b"; n=$$((n+1)); fi; \
			continue; \
		fi; \
		{ [ -e "$$kept/$$b" ] || [ -L "$$kept/$$b" ]; } || continue; \
		if $(call is_dev_link,$$dst) || ! { [ -e "$$dst" ] || [ -L "$$dst" ]; }; then \
			mv -f "$$kept/$$b" "$$dst"; echo "  restored $$dst"; n=$$((n+1)); \
		else \
			rm -f "$$kept/$$b"; echo "  $$dst was replaced since dev-install; it stays, and the kept copy goes"; \
		fi; \
	done; \
	for b in $(SUITE_BINS); do \
		lnk="$(XDG_BIN)/$$b"; \
		if $(call is_dev_link,$$lnk) && [ -e "$(APP_DIR)/bin/$$b" ]; then \
			$(call swap_link,$(APP_DIR)/bin/$$b,$$lnk) || exit 1; echo "  $$lnk -> $(APP_DIR)/bin/$$b"; n=$$((n+1)); \
		fi; \
	done; \
	rmdir "$$kept" 2>/dev/null; \
	if [ $$n -eq 0 ]; then echo "  ⚠ nothing restored: no dev build is swapped into $(APP_DIR)/bin"; exit 1; fi; \
	echo "  restored $$n links and binaries"
	@echo "Running processes keep the dev binary: start a new session, and run 'ways-agent unload'."

# --- Build ---

# The attend pair prints the state-reset advisory after a fresh install.
ATTEND_STATE_HINT = $(if $(filter attend attend-chat,$*),$(MAKE) -s --no-print-directory _attend_state_hint;)

# Declared here, after SUITE_BINS is read: .PHONY expands its list when read.
.PHONY: $(SUITE_BINS) $(SUITE_BINS:%=%-rebuild)

# Get a suite binary: keep a working bin/<name>, else download the pre-built
# release, else build from source with cargo. WAYS_REFRESH=1 (the updater's
# refresh) skips the keep, and the download replaces the binary in place.
$(SUITE_BINS): %:
	@if [ -z "$$WAYS_REFRESH" ] && [ -x bin/$* ] && bin/$* --version >/dev/null 2>&1; then \
		echo "$* already installed: $$(bin/$* --version)"; \
	elif bash tools/scripts/download-prebuilt.sh $*; then \
		echo "Pre-built $* binary installed."; \
		$(ATTEND_STATE_HINT) \
	elif command -v cargo >/dev/null 2>&1; then \
		echo "Pre-built unavailable (see above) — building $* from source..."; \
		bash scripts/check-rust.sh || exit 1; \
		cargo build --release --manifest-path tools/Cargo.toml -p $* || exit 1; \
		mkdir -p bin; \
		$(call PLACE,$(CURDIR)/tools/target/release/$*$(EXE),bin/$*) || exit 1; \
		echo "Built: bin/$* ($$(ls -lh bin/$* | awk '{print $$5}'))"; \
		$(ATTEND_STATE_HINT) \
	else \
		echo "error: No pre-built binary and cargo not found."; \
		echo "Install Rust: https://rustup.rs/"; \
		exit 1; \
	fi

# Force a source build of a suite binary (ignores the existing binary and the
# download).
$(SUITE_BINS:%=%-rebuild): %-rebuild:
	@if ! command -v cargo >/dev/null 2>&1; then \
		echo "error: cargo not found. Install Rust: https://rustup.rs/"; \
		exit 1; \
	fi
	@bash scripts/check-rust.sh
	cargo build --release --manifest-path tools/Cargo.toml -p $*
	@mkdir -p bin
	@$(call PLACE,$(CURDIR)/tools/target/release/$*$(EXE),bin/$*)
	@echo "Built: bin/$* ($$(ls -lh bin/$* | awk '{print $$5}'))"
	$(if $(filter attend attend-chat,$*),@$(MAKE) -s --no-print-directory _attend_state_hint)

# Generate the attend CLI markdown reference from the same clap-derive
# `Cli` definition that drives runtime --help (ADR-111 extension). Output
# lives in docs/cli/ alongside other end-user reference material.
docs: attend
	@mkdir -p docs/cli
	@cargo build --release --manifest-path tools/Cargo.toml -p attend --bin gen-docs --quiet
	@./tools/target/release/gen-docs > docs/cli/attend.md
	@echo "Wrote docs/cli/attend.md ($$(wc -l < docs/cli/attend.md) lines)"

# The command describer's tldr summaries (ADR-706 item 7): an extract of the
# pinned tldr-pages release, committed under catalog/commands/tldr/ with its
# CC BY 4.0 NOTICE. Fetches over the network; nothing reads tldr at run time.
tldr-data:
	python3 -I scripts/tldr-extract.py

# The manual published to GitHub Pages (.github/workflows/pages.yml). MkDocs runs
# from a venv under .venv-docs so the build needs only python3.
DOCS_VENV := .venv-docs
DOCS_ENV := DISABLE_MKDOCS_2_WARNING=true

$(DOCS_VENV)/bin/mkdocs: scripts/docs-site/requirements.txt
	python3 -m venv $(DOCS_VENV)
	$(DOCS_VENV)/bin/pip install --quiet -r scripts/docs-site/requirements.txt
	@touch $@

site: $(DOCS_VENV)/bin/mkdocs
	$(DOCS_ENV) $(DOCS_VENV)/bin/mkdocs build

site-serve: $(DOCS_VENV)/bin/mkdocs
	$(DOCS_ENV) $(DOCS_VENV)/bin/mkdocs serve --watch hooks/ways --watch scripts/docs-site

# Animated explainers (docs/explainers/animations/<name>/index.html) rendered to video by
# scripts/explainer/record.mjs: node, chromium and ffmpeg, no npm packages.
# Output lands in build/explainers/, which git ignores.
EXPLAINER ?= a-turn-with-ways

explainer-video:
	node scripts/explainer/record.mjs docs/explainers/animations/$(EXPLAINER)/index.html

explainer-stills:
	@test -n "$(T)" || { echo 'usage: make explainer-stills T=5,20,40 [EXPLAINER=<name>]'; exit 2; }
	node scripts/explainer/record.mjs docs/explainers/animations/$(EXPLAINER)/index.html --stills $(T)

# Internal: post-build advisory printed after every attend / attend-
# chat (re)build. Suggests `make purge-attend-state` for operators
# updating from older attends whose on-disk state schema may have
# drifted (signals format, instance registry, heartbeat layout).
# Phony so it always runs; not a dependency of any user target.
.PHONY: _attend_state_hint
_attend_state_hint:
	@echo ""
	@echo "  Note: if you are updating from an older attend, consider"
	@echo "        \`make purge-attend-state\` to reset attend's runtime"
	@echo "        state and messages. Skip it on a fresh install."

# Refresh the way-embed binary through the way-embed sub-Makefile's
# rebuild-binary target (download-first, source build as the fallback).
way-embed-rebuild:
	$(MAKE) -C tools/way-embed rebuild-binary

# --- Test ---

test: lint test-smoke test-unit test-sim test-adr test-statusline test-hooks
	@echo "All tests passed."

lint:
	@echo "Linting Rust workspace..."
	@cargo clippy --manifest-path tools/Cargo.toml --workspace --all-targets -- -D warnings
	@echo "Lint passed."

test-smoke: ways
	@echo "Smoke testing ways binary..."
	@$(WAYS_BIN) --version
	@$(WAYS_BIN) author lint --check --global && echo "  lint: PASS"
	@$(WAYS_BIN) author match "write a unit test" >/dev/null && echo "  match: PASS"
	@$(WAYS_BIN) author graph --output /dev/null && echo "  graph: PASS"
	@echo "Smoke tests passed."

test-adr:
	@echo "Running adr tool tests (lint, archive, golden output, import round trip)..."
	@python3 hooks/ways/documentation/adr/assemble --check
	@bash tests/adr-lint-test.sh
	@bash tests/adr-archive-test.sh
	@bash tests/adr-golden-test.sh
	@bash tests/adr-import-roundtrip.sh
	@bash tests/adr-macro-test.sh
	@bash tests/adr-conversion-check.sh
	@bash tests/adr-template-test.sh
	@docs/scripts/adr lint --check >/dev/null || { docs/scripts/adr lint; exit 1; }
	@docs/scripts/adr cite --check >/dev/null || { docs/scripts/adr cite; exit 1; }
	@docs/scripts/features check >/dev/null
	@echo "adr tool tests passed."

test-statusline:
	@echo "Running statusline tests..."
	@bash tests/statusline-test.sh

test-plugins:
	@bash scripts/check-plugins.sh

test-hooks:
	@echo "Running hook script tests..."
	@cargo build --manifest-path tools/Cargo.toml -p ways --quiet
	@bash tests/hooks-test.sh
	@bash tests/session-start-cap-test.sh
	@bash tests/make-link-test.sh
	@bash tests/installer-report-test.sh
	@bash tests/upgrade-helper-test.sh
	@bash tests/make-targets-test.sh
	@bash tests/release-plugin-test.sh
	@bash tests/release-bump-test.sh
	@bash tests/prebuilt-lib-test.sh
	@bash tests/download-prebuilt-test.sh
	@bash tests/ci-merge-checksums-test.sh
	@bash tests/ci-release-notes-test.sh
	@bash tests/gh-tasks-test.sh
	@bash tests/workflow-crates-test.sh
	@bash tests/workflow-crates-selftest.sh
	@bash tests/register-wrap-test.sh
	@bash tests/migrate-to-agents-test.sh
	@bash tests/project-files-notice-test.sh

test-unit:
	@echo "Running Rust unit tests..."
	@# Every crate, including agent-theme (and its raw-colour lint over the workspace, ADR-504 §6)
	@# and ways-cli's piped_output test. The terminal tests drive tmux through the tui-harness binary,
	@# so build it and name it: Cargo's build-dir setting can put a test program where it cannot find
	@# the binary. With tmux here a terminal test that would skip fails; without it the last line says
	@# they did not run.
	@set -o pipefail; \
	bin=$$(cargo build --manifest-path tools/Cargo.toml -p tui-harness --message-format=json-render-diagnostics \
		| sed -n 's/.*"executable":"\([^"]*\)".*/\1/p') || exit 1; \
	[ -x "$$bin" ] || { echo "cargo build -p tui-harness named no binary: '$$bin'" >&2; exit 1; }; \
	export TUI_HARNESS_BIN="$$bin"; \
	result="Unit tests passed."; \
	if tmux -V >/dev/null 2>&1; then export TUI_HARNESS_REQUIRE_TMUX=1; \
	else result="Unit tests passed, but the terminal tests were SKIPPED: tmux is not installed."; fi; \
	cargo test --manifest-path tools/Cargo.toml --workspace --no-fail-fast --quiet || exit 1; \
	echo "$$result"

test-sim: ways
	@echo "Running session simulator (8 scenarios)..."
	@cargo test --manifest-path tools/ways-cli/Cargo.toml --test session_sim -- --test-threads=1
	@echo "Simulation tests passed."

test-lang: ways
	@echo "Validating active language coverage..."
	@$(WAYS_BIN) tune language --json | python3 -c "\
	import json,sys; d=json.load(sys.stdin); \
	active=d['locales_found']; \
	print(f'  Active locales in corpus: {len(active)}'); \
	print('  Language coverage: SKIP (no locale data -- dormant per ADR-139)' if len(active)==0 else '  Language coverage: PASS')"

test-locales:
	@echo "Checking locale files for gaps and duplicates..."
	@python3 scripts/test-locales.py

test-multilingual: ways
	@bash tests/test-multilingual.sh

# One harness per fresh home. Only explicit live and chat modes take a key.
test-interview:
	@bash tests/fixtures/docker/test-interview.sh

# Live integration fixture (ADR-186): a Debian container with Claude Code,
# a seeded home, and the installer run unattended. TIER=1 needs no API key.
# The branch flavor mounts the checkout and the four suite binaries.
test-live:
	@TIER="$(or $(TIER),1)" bash tests/fixtures/docker/test-live.sh

test-live-matrix:
	@bash tests/fixtures/docker/matrix.sh

# --- Release ---

# Release Cargo-versioned components (ADR-150). Two steps, because main is
# branch-protected and PR-first:
#   make cut-release COMPONENT="ways attend" LEVEL=patch     # 1) open one version-bump PR
#   (merge that PR, then: git checkout main && git pull)
#   make publish-release COMPONENT="ways attend" [PUSH=1]    # 2) tag the merged bump + publish
# COMPONENT is one component or a list, separated by spaces or commas. An
# entry may name its own level, as in COMPONENT="ways:minor attend:patch";
# LEVEL is the level of an entry that names none. publish-release without
# PUSH=1 creates the tags locally and prints the push commands; PUSH=1 pushes
# them (CI then builds all platforms + creates each Release). Each tag's
# message carries the notes `ways manage release-notes` prints, run from a
# build of this checkout, or from WAYS=<path> when it is given.
cut-release:
	@bash scripts/release.sh bump "$(COMPONENT)" "$(LEVEL)"

publish-release:
	@bash scripts/release.sh tag "$(COMPONENT)" $(if $(PUSH),--push,)

# --- Supporting ---

clean:
	$(MAKE) -C tools/way-embed clean
	cargo clean --manifest-path tools/ways-cli/Cargo.toml 2>/dev/null || true
	cargo clean --manifest-path tools/Cargo.toml 2>/dev/null || true
	rm -rf dist/ site/ $(DOCS_VENV)/

# Wipe attend / attend-chat runtime state: everything under
# $XDG_CACHE_HOME/attend/ (~/.cache/attend/ by default), and the message
# store and seen-sets under $XDG_STATE_HOME/attend/ (~/.local/state/attend/
# by default, ADR-519 item 2). Recovery target only — NEVER a dependency
# of setup, update-binaries, or any rebuild target.
# An advisory hint is printed at the end of attend / attend-chat
# build targets pointing operators here when they update.
#
# Removes from the cache: instances/ (per-cwd session naming, ADR-129),
# heartbeat/ (liveness sidecars, ADR-129), leases, enrollment, the
# keepwarm ledger, and any gen1 signals/ and state/ left in the cache
# (the message store before it moved; that data is not carried over).
# Removes from the state directory: signals/ (peer
# messages, _groups.yaml channel membership, tombstones) and state/
# (seen-sets, drain checkpoints, last-inbound reply targets). Leaves
# members/ (the member registry) and last-build-status in place.
#
# Does NOT touch ~/.claude/sessions/*.json or ~/.claude/projects/ —
# those are Claude Code's own session state, owned outside attend.
#
# The guard's pgrep reads every command line, the recipe's own shell's
# among them, so the recipe never spells the phrase it looks for whole:
# the shell assembles it from $$p when it runs.
#
# The shell resolves both roots, as attend's cache.rs does: an absolute
# XDG value wins, anything else falls back under $HOME. Make's own
# functions split words on spaces, so a path with a space would resolve
# to the wrong directory there.
purge-attend-state:
	@p=attend; if pgrep -f "$$p sensor host" >/dev/null 2>&1; then \
		echo ""; \
		echo "WARNING: an '$$p sensor host' is running."; \
		echo "         Purging cached state under a live attend leaves it"; \
		echo "         operating on stale in-memory views. Stop your"; \
		echo "         attend processes first, then re-run this target."; \
		echo ""; \
		echo "         Aborting."; \
		exit 1; \
	fi
	@c=$${XDG_CACHE_HOME:-}; case "$$c" in /*) ;; *) c="$$HOME/.cache";; esac; \
	s=$${XDG_STATE_HOME:-}; case "$$s" in /*) ;; *) s="$$HOME/.local/state";; esac; \
	echo "Wiping $$c/attend/ (peers, instances, heartbeats, enrollment,"; \
	echo "    and any gen1 signals/ and state/ left in the cache)"; \
	echo "    and $$s/attend/signals/ and state/ (messages, channels, seen-sets)"; \
	rm -rf "$$c/attend" "$$s/attend/signals" "$$s/attend/state"
	@echo "Done. Next attend launch starts from a clean slate."
