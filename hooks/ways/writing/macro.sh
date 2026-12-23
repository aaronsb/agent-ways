#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Writing way macro — show available skills for content creation
#
# Skills are not required to be installed. This tells Claude what exists
# and how to invoke it. The user installs on first use.

# The table lists Claude Code plugins and how to install them, so another
# agent gets none of it. `ways` leaves WAYS_HARNESS unset when it does not know
# the agent, and the engine's default is Claude Code.
[[ "${WAYS_HARNESS:-claude-code}" == claude-code ]] || exit 0

# Check which writing-relevant skills are installed
# `ways` exports the enabled plugin ids, one per line (name@marketplace).
installed="${WAYS_ENABLED_PLUGINS:-}"

echo ""
echo "## Skills for Writing"
echo ""
echo "These official Anthropic skills handle file creation. Reference by name — if not installed, tell the user how to install."
echo ""
echo "| Task | Skill | Installed | Install command |"
echo "|------|-------|-----------|-----------------|"

# Check each skill
for entry in \
  "Structured doc co-authoring|doc-coauthoring|anthropic-agent-skills" \
  "Slide deck / presentation|pptx|anthropic-agent-skills" \
  "Word document output|docx|anthropic-agent-skills" \
  "PDF creation|pdf|anthropic-agent-skills" \
  "Status reports, newsletters|status-report|knowledge-work-plugins" \
  "Process documentation|process-doc|knowledge-work-plugins"; do

  IFS='|' read -r task skill marketplace <<< "$entry"
  if echo "$installed" | grep -q "$skill"; then
    status="yes"
  else
    status="no"
  fi
  echo "| ${task} | \`${skill}\` | ${status} | \`claude plugin install ${skill}@${marketplace}\` |"
done

echo ""
echo "Invoke installed skills naturally: \"Use the pptx skill to create a presentation about X.\""
echo "For uninstalled skills, tell the user: \"This task would benefit from the \`<skill>\` skill. Install with \`claude plugin install <skill>@<marketplace>\`.\""
