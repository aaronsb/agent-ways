#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Emit one line per new GitHub notification. A burst is collapsed to one line.
# State lives in ../.state/github-seen, so a re-armed monitor does not repeat.
#
# The fence (../fence.conf, way scope/fence) decides what is reported.
# A notification from a repository whose owner is inside the fence is always
# reported. From outside, only a direct ask of the operator (a review request,
# a mention or an assignment) is reported, labelled "outside the fence".
# fence.conf is read on every poll, so an edit applies at the next poll.
set -u
root="$(cd "$(dirname "$0")/.." && pwd)"
conf="$root/fence.conf"
dir="$root/.state"
mkdir -p "$dir"
seen="$dir/github-seen"
touch "$seen"
interval="${GITHUB_POLL_SECONDS:-120}"
once="${1:-}"
warned=""

# Print the entries of one section of fence.conf, one per line.
section() {
  awk -v want="[$1]" '
    /^[[:space:]]*(#|$)/ { next }
    /^\[/ { cur = $1; next }
    cur == want { sub(/^[[:space:]]+/, ""); sub(/[[:space:]]+$/, ""); print }
  ' "$conf"
}

# Succeed when the owner is inside the fence.
inside() {
  local owner="$1"
  printf '%s\n' "$owner" | grep -Eiq -f <(printf '%s\n' "$exclude") && return 1
  printf '%s\n' "$client" | grep -Fxiq -- "$owner" && return 0
  printf '%s\n' "$owner" | grep -Eiq -f <(printf '%s\n' "$include")
}

while true; do
  if [ -r "$conf" ]; then
    include="$(section include)"; exclude="$(section exclude)"; client="$(section client)"
    # An empty pattern list would match everything; use one that matches nothing.
    [ -n "$include" ] || include='^$'
    [ -n "$exclude" ] || exclude='^$'
    fenced=1; warned=""
  else
    fenced=""
    if [ -z "$warned" ]; then
      echo "github: cannot read $conf, so only direct asks are reported until it is back"
      warned=1
    fi
  fi

  new=()
  while IFS=$'\t' read -r key reason type repo title; do
    [ -n "$key" ] || continue
    grep -qxF "$key" "$seen" && continue
    if [ -n "$fenced" ] && inside "${repo%%/*}"; then
      line="github $reason $type $repo: $title"
    else
      case "$reason" in
        review_requested|mention|team_mention|assign) line="github outside the fence: $reason $type $repo: $title" ;;
        # Without the fence, leave the item unseen so it is judged once fence.conf is back.
        *) [ -n "$fenced" ] && echo "$key" >> "$seen"; continue ;;
      esac
    fi
    echo "$key" >> "$seen"
    new+=("$line")
  done < <(gh api notifications \
      --jq '.[] | [.id + "@" + .updated_at, .reason, .subject.type, .repository.full_name, .subject.title] | @tsv' \
      2>/dev/null || true)

  if [ "${#new[@]}" -gt 8 ]; then
    echo "github: ${#new[@]} new notifications; list them with: gh api notifications"
  elif [ "${#new[@]}" -gt 0 ]; then
    printf '%s\n' "${new[@]}"
  fi
  [ "$once" = "--once" ] && exit 0
  sleep "$interval"
done
