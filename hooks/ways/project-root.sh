# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Sourced by the macros that read a project's opt-out markers
# (.agents/no-doc-tooling, .agents/no-adr-tooling). project_root prints the project root for a
# directory, by the rule the ways binaries use: walking up from it, the
# nearest directory that holds .agents/, else the nearest that holds .git
# (a directory, or a worktree's file). The walk stops below $HOME, which is
# never a project, also when $HOME is a symlink to it. It prints the
# directory itself when no root is found.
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
