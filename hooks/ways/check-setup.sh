#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# SessionStart: Check if ways installation is complete.
# Runs as the first startup hook. If setup is incomplete, emits a
# diagnostic and exits cleanly so other hooks don't error.
#
# Checks: ways binary → corpus → embedding engine (functional probe)

# The app (the source, the Makefile, the shipped ways and the binaries)
# lives in $XDG_DATA; repairs run there.
#
# References:
# - ADR-519 item 3: the binaries live at one stable path in the app.
APP_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways"
WAYS_BIN="$APP_DIR/bin/ways"
# Must match paths::cache_root() in the binary so the probe checks where the
# binary actually reads.
_CACHE="${XDG_CACHE_HOME:-$HOME/.cache}"
XDG_WAY="${_CACHE}/agent-ways/user"

# Nothing to check if this isn't a ways-enabled install
[[ -d "$APP_DIR/hooks/ways" ]] || exit 0

if [[ ! -x "$WAYS_BIN" ]]; then
  cat <<MSG

⚠️  Ways setup incomplete — the \`ways\` binary is not installed.

Hooks will be inactive until setup completes. Build the app source and
reproject (call the binary by full path, since it isn't on PATH yet):

    cd "$APP_DIR" && make setup && "$APP_DIR/bin/ways" reconcile

If the app dir doesn't exist, re-run the installer one-liner. Setup
downloads the ways binary, embedding model, and generates the matching
corpus; if you don't have a Rust toolchain, pre-built binaries are
downloaded automatically.

MSG
  exit 0
fi

# Binary exists — check corpus
CORPUS="${XDG_WAY}/ways-corpus.jsonl"
if [[ ! -f "$CORPUS" ]]; then
  cat <<MSG

⚠️  Ways corpus not generated — semantic matching is inactive.

Rebuild it from the app source:

    cd "$APP_DIR" && make setup

MSG
  exit 0
fi

# Embedding engine — a hard dependency (ADR-125). Probe it *functionally* rather
# than checking file paths. The binary resolves way-embed and the model itself,
# so the probe checks the paths it actually reads, and it also catches a
# corrupt model or a binary that loads but errors, which existence checks miss.
# Loud EVERY session while broken (no per-day suppression): a degraded engine means
# only coarse pattern:/commands:/files: triggers fire, and that must not be skimmable.
# Silent when it works.
probe_embed() {
  if command -v timeout >/dev/null 2>&1; then
    timeout 10 "$WAYS_BIN" author match "$1" 2>/dev/null
  else
    "$WAYS_BIN" author match "$1" 2>/dev/null
  fi
}
# Exit 2 is a usage error: a binary older than these scripts, which has no
# `author match` yet (between a pull and the binary refresh, or after a failed
# refresh). The updater reports that binary, so the probe gives no answer here
# rather than calling the engine broken (ADR-507 §6).
PROBE=$(probe_embed "embedding engine health probe"); PROBE_RC=$?
if [[ $PROBE_RC -ne 2 ]] && ! grep -qE '[0-9]\.[0-9]' <<<"$PROBE"; then
  cat <<MSG

⚠  Embedding engine is NOT functional — semantic way matching is OFF.
   Only explicit pattern:/commands:/files: triggers will fire (coarse — expect ways
   to over- and under-fire until this is fixed). It is a hard dependency (ADR-125).

   Repair (rebuild the binary, model, and corpus from the app source, then reproject):
     cd "$APP_DIR" && make setup && "$APP_DIR/bin/ways" reconcile

MSG
fi
