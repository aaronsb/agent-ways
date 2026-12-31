#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Postcheck for documentation/markdown/reflow (#415).
#
# Reads the PostToolUse input on stdin. Exit 0 = "freshly written markdown is
# hard-wrapped — fire the way." Exit 1 = no match, which is the default and the
# right outcome on anything unfamiliar.
#
# Note the inversion: this file's exit 0 means "fire", while `ways author reflow`
# follows lint convention where exit 0 means "clean". One flag can't serve both
# conventions, so the inversion lives here, in the wrapper that exists anyway.
#
# ADR-123's amendment (2026-07-29) permits the state writes below: a postcheck
# may record session-scoped findings for its own way's macro.sh to read, because
# the post-tool scan discards postcheck stdout and macro.sh gets no stdin. The
# constraints there are honored — session scope, own way, bounded, and never an
# input to this predicate. The exit code is a pure function of the observed
# post-state; .seen only suppresses *re-disclosure*, never detection.
set -euo pipefail

INPUT=$(cat)

# One jq pass: this runs on every Edit/Write/Bash/Task PostToolUse, so keep
# forks minimal and bail before doing anything expensive.
#
# A path that holds a control character or a backtick reads as empty, and so
# as no match. The macro prints the path in a code span, where a backtick
# could add text of its own, and a tab or a newline ends its field here and in
# the queue.
{ read -r tool; read -r path; read -r session; } < <(
  printf '%s' "$INPUT" | jq -r '.tool_name // "",
    (.tool_input.file_path // "" | if explode | any(. < 32 or . == 96 or (. >= 127 and . < 160)) then "" else . end),
    (.session_id // "")'
)

case "$tool" in Write | Edit | MultiEdit) ;; *) exit 1 ;; esac
[[ "$path" == *.md ]] || exit 1
[[ -n "$session" ]] || exit 1

# Don't fire on this way's own files: the way body and these scripts necessarily
# discuss wrapped prose, and the fixtures contain it deliberately.
[[ "$path" == */documentation/markdown/* ]] && exit 1

WAYS_BIN="${XDG_DATA_HOME:-$HOME/.local/share}/agent-ways/bin/ways"
[[ -x "$WAYS_BIN" ]] || exit 1

STATE_DIR="${WAYS_SESSION_DIR:-${WAYS_SESSIONS_ROOT:?}/${session}}/markdown-reflow"
SEEN="${STATE_DIR}/seen"
PENDING="${STATE_DIR}/pending"

# Already surfaced this file in this context window — stay quiet. The gate
# keeps a record of the way, not of the file. It holds the way once shown, so
# this saves a request on every later edit of a file the operator left wrapped.
[[ -f "$SEEN" ]] && grep -qxF "$path" "$SEEN" 2>/dev/null && exit 1

# Inspect the text that was just written, not the file on disk. Reading the file
# would fire on pre-existing drift in any file merely touched — false
# attribution, and a nag with no exit.
CONTENT=$(printf '%s' "$INPUT" \
  | jq -r '[.tool_input.content, .tool_input.new_string, (.tool_input.edits[]?.new_string)]
           | map(select(. != null)) | join("\n")' 2>/dev/null || true)
[[ -n "$CONTENT" ]] || exit 1

# Lint convention: 0 = clean, 1 = wrapped prose found, 2 = error. Check for
# exactly 1 — anything else is the binary failing (an install predating
# `ways author reflow` exits 2 on the unknown subcommand, an unreadable input also
# exits 2), and an error must read as "no finding" rather than firing the way on
# every markdown write.
set +e
FINDINGS=$(printf '%s' "$CONTENT" | "$WAYS_BIN" author reflow --json 2>/dev/null)
verdict=$?
set -e
(( verdict == 1 )) || exit 1

# Line numbers are only meaningful when the content IS the file. A Write carries
# the whole document; an Edit carries a fragment, where line 3 of new_string is
# not line 3 of anything. Reporting fragment offsets as file lines would send the
# reader to the wrong place, so for an Edit we name the file and stop.
RANGES=""
if [[ "$tool" == "Write" ]]; then
  RANGES=$(printf '%s' "$FINDINGS" \
    | jq -r '[.paragraphs[]? | "\(.start)-\(.end)"] | join(", ")' 2>/dev/null || true)
fi

mkdir -p "$STATE_DIR"
printf '%s\n' "$path" >>"$SEEN"
printf '%s\t%s\t%s\n' "$(date +%s)" "$path" "$RANGES" >>"$PENDING"

# Bound both files. Unconsumed entries are normal, not exceptional: the inward
# gate may deny the fire this request is asking for.
#
# The temp name carries $$: parallel Edit or Task calls mean parallel PostToolUse
# hooks, and a shared temp name let two trimmers truncate the same file and then
# `mv` a partial result over the state — which emptied the seen-set outright, so
# the way re-nagged about every file the operator had already declined. The
# rename is atomic, so the worst case is now losing an append that lands between
# the read and the rename: an entry that could re-fire once, not wiped state.
for f in "$SEEN" "$PENDING"; do
  if [[ -f "$f" ]] && (( $(wc -l <"$f") > 200 )); then
    tmp="${f}.trim.$$"
    tail -n 100 "$f" >"$tmp" 2>/dev/null && mv -f "$tmp" "$f"
    rm -f "$tmp"
  fi
done

exit 0
