# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Sourced by the adr way's macro and the record way's macro, so both read a
# project's tool version and declared contract the same way.

# Capture is shape-restricted: a stamp that isn't a plain version string is
# treated as unversioned rather than echoed into disclosed context.
# sed -E rather than grep -P, which BSD grep (macOS) lacks.
#
# References:
# - ADR-177: the TOOL_VERSION stamp a vendored copy carries.
tool_version() {
  sed -nE 's/^TOOL_VERSION = "([0-9]+(\.[0-9]+)*(-[0-9A-Za-z.]+)?)"$/\1/p' "$1" 2>/dev/null | head -1
}

# declared_contract PROJECT — the `contract:` in the project's adr.yaml,
# optionally quoted and optionally followed by a comment; nothing without one.
declared_contract() {
  sed -nE "s/^contract:[[:space:]]*[\"']?([A-Za-z0-9/._-]+)[\"']?[[:space:]]*(#.*)?\$/\\1/p" \
    "$1/docs/architecture/adr.yaml" 2>/dev/null | head -1
}

# v1_capable VERSION — whether a tool of this version writes adr/v1 records:
# 2.x and later.
v1_capable() {
  local major=${1%%[!0-9]*}
  [[ -n "$major" ]] && (( 10#$major >= 2 ))
}
