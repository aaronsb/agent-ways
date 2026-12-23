#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Research way macro — show available skills for investigation tasks
#
# Research is mostly greenfield (no official Anthropic skills),
# but some knowledge-work plugins are relevant.

# The table lists Claude Code plugins and how to install them, so another
# agent gets none of it. `ways` leaves WAYS_HARNESS unset when it does not know
# the agent, and the engine's default is Claude Code.
[[ "${WAYS_HARNESS:-claude-code}" == claude-code ]] || exit 0

# `ways` exports the enabled plugin ids, one per line (name@marketplace).
installed="${WAYS_ENABLED_PLUGINS:-}"

echo ""
echo "## Skills for Research"
echo ""
echo "| Task | Skill | Installed | Install command |"
echo "|------|-------|-----------|-----------------|"

for entry in \
  "Research synthesis|research-synthesis|knowledge-work-plugins" \
  "User research|user-research|knowledge-work-plugins" \
  "Data exploration|explore-data|knowledge-work-plugins" \
  "Statistical analysis|statistical-analysis|knowledge-work-plugins"; do

  IFS='|' read -r task skill marketplace <<< "$entry"
  if echo "$installed" | grep -q "$skill"; then
    status="yes"
  else
    status="no"
  fi
  echo "| ${task} | \`${skill}\` | ${status} | \`claude plugin install ${skill}@${marketplace}\` |"
done

echo ""
echo "Most research uses built-in tools (WebSearch, WebFetch, Read, Grep). Skills add structured workflows on top."
