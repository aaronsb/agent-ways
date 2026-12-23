#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-FileCopyrightText: 2026 Jonathan Muse
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Implementation way macro — progressive disclosure of parallelization guidance
#
# Lightweight: the way file always shows the briefing protocol
# This macro adds detailed planning tables only when the project
# signals enough complexity to warrant parallelization thinking.

PROJECT_DIR="$CLAUDE_PROJECT_DIR"

# Claude Code is told which of its own modes and tools to use; another agent
# gets the same advice without them. `ways` leaves WAYS_HARNESS unset when it does not
# know the agent, and the engine's default is Claude Code.
if [[ "${WAYS_HARNESS:-claude-code}" == claude-code ]]; then
  think="Enter plan mode and think"
  hint="enter plan mode first and think"
  worktree='`Agent(isolation: "worktree")`'
  subagent='`Agent(subagent_type: ...)`'
else
  think="Think"
  hint="think first"
  worktree='`git worktree add`, one worktree per task'
  subagent='A read-only subagent where you have one, else in the main context'
fi

# --- Complexity signals ---
has_adrs=false
file_count=0

# Check for ADRs (suggests architectural work, not a quick fix)
if [[ -d "$PROJECT_DIR/docs/architecture" ]]; then
  adr_count=$(find "$PROJECT_DIR/docs/architecture" -name "ADR-*.md" 2>/dev/null | wc -l)
  [[ "$adr_count" -gt 0 ]] && has_adrs=true
fi

# Estimate project size (rough proxy for parallelization relevance)
if command -v find >/dev/null 2>&1; then
  file_count=$(find "$PROJECT_DIR" -maxdepth 3 -name "*.md" -o -name "*.py" -o -name "*.js" -o -name "*.ts" -o -name "*.go" -o -name "*.rs" -o -name "*.sh" -o -name "*.c" -o -name "*.h" 2>/dev/null | wc -l)
fi

# --- Decide disclosure level ---
# Show full parallelization guidance if any complexity signal fires
if $has_adrs || [[ "$file_count" -gt 20 ]]; then
  cat <<EOF

## Safe Parallelization

$think through work collision **before** creating tasks. Defend each parallelization decision — if you can't articulate why two tasks won't collide, they're sequential.

### Collision Analysis

| Risk | Example | Verdict |
|------|---------|---------|
| Same file | Two tasks editing \`config.yaml\` | Sequential — never parallelize |
| Import chain | Task A edits module, Task B edits its caller | Sequential — interface changes cascade |
| Independent modules | New utility + new test fixtures | Safe to parallelize |
| Read-only research | Investigating patterns across codebase | Safe as subagent (no edits) |
| Independent test files | Tests for unrelated features | Safe to parallelize |

### Isolation Strategies

| Strategy | When to Use | How |
|----------|-------------|-----|
| **Worktree** | Tasks editing different file sets with no shared imports | $worktree |
| **Subagent** | Research, review, analysis — read-only work | $subagent |
| **Sequential** | Tasks with file overlap or dependency chains | One after another in main context |

### Rules

- **When in doubt, go sequential.** Collision cost far exceeds waiting cost.
- **Never parallelize tasks that touch the same file.** Not even "different sections."
- **Worktree tasks must be self-contained.** They can't see main-tree edits until merged back.
- **Subagents for research are always safe.** Read-only work can always run in parallel.

### Execution Order

1. Start sequential tasks first (critical path)
2. Launch parallelizable tasks together when dependencies are met
3. Review worktree changes before integrating
4. Run the focal gates for each card, the checks its change can reach, and the full suite once on each wave candidate (code/testing/gates/attention)
EOF
else
  # Lightweight hint — don't dump tables for small/simple projects
  echo ""
  echo "For multi-file work, $hint about whether tasks can safely run in parallel (worktrees for independent file sets, subagents for read-only research, sequential for anything that shares files)."
fi
