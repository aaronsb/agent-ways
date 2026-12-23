# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Sourced by the macros that read a project's opt-out markers
# (.agents/no-doc-tooling, .agents/no-adr-tooling) or print a path from the
# project. project_root prints the project root for a directory, by the rule
# the ways binaries use: walking up from it, the nearest directory that holds
# .agents/, else the nearest that holds .git (a directory, or a worktree's
# file). The walk stops below $HOME, which is never a project, also when
# $HOME is a symlink to it. It prints the directory itself when no root is
# found.
#
# A marker is read and created at that root, never in a subdirectory: a
# .agents/ created in a subdirectory would make it a project root of its
# own.

# Whether <dir> is the home directory, by name or by file identity.
is_home() {  # is_home <dir>
  [[ "$1" == "$HOME" || "$1" -ef "$HOME" ]]
}

project_root() {  # project_root <dir>
  local start="$1" d probe
  for probe in agents git; do
    d="$start"
    while [[ -n "$d" && "$d" != "/" ]] && ! is_home "$d"; do
      if [[ $probe == agents && -d "$d/.agents" ]] || [[ $probe == git && -e "$d/.git" ]]; then
        echo "$d"
        return
      fi
      d="${d%/*}"
    done
  done
  echo "$start"
}

# Whether <path> can be printed in a code span. A path that holds a control
# character or a backtick could add text of its own to the agent's context.
printable() {  # printable <path>
  [[ "$1" != *[[:cntrl:]\`]* ]]
}

# How to remove, and how to create, the opt-out marker .agents/<name> at
# <root>, the project root of <dir>. A line gives the marker's full path when
# <dir> is printable, else its path from the project root. <dir> is checked
# because <root> comes from $(...), which drops a newline that ends its name.
enable_hint() {  # enable_hint <dir> <root> <name>
  if printable "$1"; then
    printf 'Remove `%s` to enable.\n' "$2/.agents/$3"
  else
    printf 'Remove `.agents/%s` at the project root to enable.\n' "$3"
  fi
}
decline_hint() {  # decline_hint <dir> <root> <name>
  # A single quote in the root closes the quoted path, adds an escaped quote
  # and opens the path again.
  local quote="'\\''"
  local agents="${2//\'/$quote}/.agents"
  if printable "$1"; then
    printf "To decline permanently: \`mkdir -p '%s' && touch '%s'\`\n" "$agents" "$agents/$3"
  else
    printf 'To decline permanently, create `.agents/%s` at the project root.\n' "$3"
  fi
}
