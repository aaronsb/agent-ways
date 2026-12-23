#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Dynamic context for the start way: whisper the current context-window gauge so
# /start can immediately judge whether this really is a beginning-of-session moment.
# Best-effort and fast — if the gauge can't be read, emit nothing.

# The gauge reads Claude Code transcripts only, so `ways context` refuses a
# session of another agent. Say so, since the way tells the agent to use the
# gauge. `ways` leaves WAYS_HARNESS unset when it does not know the agent, and
# the engine's default is Claude Code.
if [ "${WAYS_HARNESS:-claude-code}" != claude-code ]; then
  echo "**Context gauge**: unavailable for this session, since \`ways context\` reads Claude Code transcripts only. Treat the fill level as unknown."
  exit 0
fi

command -v ways >/dev/null 2>&1 || exit 0

gauge=$(ways context ${CLAUDE_SESSION_ID:+--session "$CLAUDE_SESSION_ID"} 2>/dev/null) || exit 0
[ -z "$gauge" ] && exit 0

echo "## Context gauge at start"
echo ""
echo '```'
echo "$gauge"
echo '```'
echo ""
echo "Starting is a beginning-of-session act. If the window is already half or more spent, dissuade a fresh start — prefer \`/wrap\` or \`/clear\` + a new window (see the start skill, Step 0)."
echo ""
