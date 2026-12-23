#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Gates for the Claude Code mods under plugins/ (ADR-406):
#
#   1. the attend plugin carries attend's version (the plugin is released
#      with attend, since it depends on attend's verbs, though a session can
#      run it against the last released attend: docs/attend-and-monitor/
#      mod.md), and the mod's
#      MOD_VERSION constant in hooks/lib.ts equals the plugin's version;
#      the ways-judge, ways-theme and images plugins carry ways' version,
#      for the same reason (they call `ways judge host|take|answer`, ADR-708,
#      `ways settings theme export`, ADR-514, and `ways settings list`,
#      ADR-517); and the images mod and ways-theme each test the frame
#      contract between them with one copy of its fixture (ADR-517 item 6);
#   2. `claude plugin validate` on the marketplace and on each plugin;
#   3. `claude plugin test` on each plugin, and the attend mod's
#      process.hookEnv test where the Claude Code on PATH has that event;
#   4. a TypeScript check against Claude Code's declarations, where they can
#      be found, in this order: $CLAUDE_CODE_TYPES (the API's
#      claude-code.d.ts); the copy the plugin-authoring skill writes for the
#      Claude Code this machine runs, each time the skill loads; or the copy
#      the engine lays in <plugin>/.claude-plugin/types/ when it loads the
#      plugin from a folder it hot-reloads. Each check names the version the
#      declarations came from, and warns when it is not the version this
#      machine runs. Claude Code ships no command that writes them, so a CI
#      runner reports this step skipped.
#
# Usage: scripts/check-plugins.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

fail() { echo "check-plugins: $*" >&2; exit 1; }

plugin_version() {
  grep -oE '"version"[[:space:]]*:[[:space:]]*"[^"]*"' "$1" | head -n1 | sed -E 's/.*"([^"]*)"$/\1/'
}
cargo_version() {
  grep -m1 -E '^version *= *"' "$1" | sed -E 's/.*"([^"]+)".*/\1/'
}

# 1. Version lockstep with attend.
PV="$(plugin_version plugins/attend/.claude-plugin/plugin.json)"
AV="$(cargo_version tools/attend/Cargo.toml)"
[[ -n "$PV" ]] || fail "plugins/attend/.claude-plugin/plugin.json has no version"
[[ "$PV" == "$AV" ]] || fail "the attend plugin is at $PV but attend is at $AV; they release together (scripts/release.sh bump attend moves both)"
echo "version: attend plugin $PV matches attend $AV"

# The mod sends MOD_VERSION with its beat; it cannot read plugin.json, so the
# two are held equal here.
MV="$(grep -oE "^export const MOD_VERSION = '[^']*'" plugins/attend/hooks/lib.ts | sed -E "s/.*'([^']*)'/\\1/")"
[[ -n "$MV" ]] || fail "plugins/attend/hooks/lib.ts has no MOD_VERSION"
[[ "$MV" == "$PV" ]] || fail "MOD_VERSION in plugins/attend/hooks/lib.ts is $MV but the plugin is at $PV; scripts/release.sh bump attend moves both"
echo "version: MOD_VERSION $MV matches the plugin"

# The ways-judge, ways-theme and images mods call ways verbs and are released with ways.
WV="$(cargo_version tools/ways-cli/Cargo.toml)"
for mod in ways-judge ways-theme images; do
  JV="$(plugin_version "plugins/$mod/.claude-plugin/plugin.json")"
  [[ -n "$JV" ]] || fail "plugins/$mod/.claude-plugin/plugin.json has no version"
  [[ "$JV" == "$WV" ]] || fail "the $mod plugin is at $JV but ways is at $WV; they release together (scripts/release.sh bump ways moves both)"
  echo "version: $mod plugin $JV matches ways $WV"
done

# ways-theme frames the pictures the images mod draws. A test's inline
# plugin closes over nothing of its file, so neither mod's tests can load the
# other's register(); each holds a copy of the contract's fixture, kept as one
# text here, and tests its own side against it.
CONTRACT=tests/picture-frame.ts
for mod in images ways-theme; do
  [[ -f "plugins/$mod/$CONTRACT" ]] || fail "plugins/$mod/$CONTRACT is missing; the frame contract is tested from both mods"
done
cmp -s "plugins/images/$CONTRACT" "plugins/ways-theme/$CONTRACT" || fail "plugins/ways-theme/$CONTRACT differs from plugins/images/$CONTRACT; the frame contract is kept as one text"
echo "contract: images and ways-theme hold one text of $CONTRACT"

# Where an organization manages Claude Code (Team and Enterprise, or a
# machine with managed settings), the built-in cc-plugin-sec-default sits
# outermost and sends classic.*, session.compact and other events past the
# plugins a person installs, so a mod's hook on one never runs there. Each
# mod's tests record what its register() hooks and check it against that
# list (passedOverHits, plugins/attend/tests/passed-over.ts), and
# `claude plugin test` below runs it. This step holds every mod with hooks
# to having that test: one that runs its register() through the recorder
# and checks the result, not one that only names the helper.
mods=0
for dir in plugins/*/hooks; do
  [ -d "$dir" ] || continue
  mods=$((mods + 1))
  plugin="${dir%/hooks}"
  found=0
  for t in "$plugin"/tests/*.test.ts "$plugin"/tests/*.test.tsx; do
    [ -f "$t" ] || continue
    if grep -q -F -e 'registrationsOf(register' "$t" && grep -q -F -e 'passedOverHits(' "$t"; then
      found=1
    fi
  done
  [ "$found" -eq 1 ] || fail "$plugin has no test that runs its register() through registrationsOf and checks it with passedOverHits"
done
[ "$mods" -gt 0 ] || fail "no plugins/*/hooks directory to check"
# A plugin's tests import only from its own folder, so each mod carries a
# copy of the passed-over list, held to attend's text.
for copy in plugins/*/tests/passed-over.ts; do
  cmp -s "$copy" plugins/attend/tests/passed-over.ts || fail "$copy differs from plugins/attend/tests/passed-over.ts; the passed-over list is kept as one text"
done
echo "hooks: $mods mod(s) test their hooks against the events the policy plugin passes over"

# The ways-judge mod hooks tool.call only for the tools whose settings hooks
# run a judged lane (`ways hook <lane>` for one of those lanes), since a hook
# on a tool turns off its move to the background. Its list is held to
# settings.json's PreToolUse, PostToolUse and PostToolUseFailure matchers;
# settings.json names the Agent tool by its former name, Task.
command -v jq >/dev/null || fail "jq is not on PATH; it reads settings.json's tool hooks"
judged_lanes='file|command|task|tool|post-tool'
want=""
while IFS=$'\t' read -r matcher cmd; do
  [[ "$cmd" =~ /ways\ hook\ ($judged_lanes)$ ]] || continue
  want+="${matcher//|/$'\n'}"$'\n'
done < <(jq -r '.hooks | to_entries[] | select(.key == "PreToolUse" or .key == "PostToolUse" or .key == "PostToolUseFailure")
  | .value[] | .matcher as $m | .hooks[] | "\($m)\t\(.command)"' settings.json)
want="$(printf '%s' "$want" | sed 's/^Task$/Agent/' | grep -v '^$' | sort -u | tr '\n' ' ')"
[[ -n "$want" ]] || fail "settings.json has no tool hook that runs a judged lane; the check reads nothing"
have="$(grep -oE "^export const JUDGED_TOOLS = \[[^]]*\]" plugins/ways-judge/hooks/lib.ts | grep -oE "'[^']+'" | tr -d "'" | sort -u | tr '\n' ' ')"
[[ -n "$have" ]] || fail "plugins/ways-judge/hooks/lib.ts has no JUDGED_TOOLS on one line"
[[ "$want" == "$have" ]] || fail "the ways-judge mod hooks tool.call for [ $have] but settings.json's judged tool hooks match [ $want]; change JUDGED_TOOLS in plugins/ways-judge/hooks/lib.ts"
echo "tools: the ways-judge mod hooks the tools settings.json judges: $have"

command -v claude >/dev/null || fail "claude is not on PATH"

# 2. and 3.
claude plugin validate plugins >/dev/null || { claude plugin validate plugins; fail "the marketplace does not validate"; }
echo "validate: plugins (marketplace agent-ways)"
for dir in plugins/*/; do
  dir="${dir%/}"
  [[ -f "$dir/.claude-plugin/plugin.json" ]] || continue
  claude plugin validate "$dir" >/dev/null || { claude plugin validate "$dir"; fail "$dir does not validate"; }
  echo "validate: $dir"
  if compgen -G "$dir/tests/*.test.ts" >/dev/null || compgen -G "$dir/tests/*.test.tsx" >/dev/null; then
    claude plugin test "$dir"
  else
    fail "$dir has no tests"
  fi
done

# 3b. The attend mod passes Claude Code's pid to its sensor host as --parent,
# from $.process.hookEnv(). A Claude Code without that event, such as 2.1.312,
# refuses to load a test module that hooks it, so the test is not named
# *.test.ts: it runs here as one, alone, from a copy of the plugin. Only the
# refusal of that event reports it skipped; any other failure fails.
hookenv="$(mktemp -d)"
cp -R plugins/attend "$hookenv/attend"
rm -f "$hookenv"/attend/tests/*.test.ts "$hookenv"/attend/tests/*.test.tsx
mv "$hookenv/attend/tests/hook-env.check.ts" "$hookenv/attend/tests/hook-env.test.ts"
if out="$(claude plugin test "$hookenv/attend" 2>&1)"; then
  rm -rf "$hookenv"
  printf '%s\n' "$out"
  echo "hookenv: the attend mod passes CLAUDE_PID to its sensor host as --parent"
elif grep -qF '"process.hookEnv" is not an event' <<<"$out"; then
  rm -rf "$hookenv"
  version="$(claude --version 2>/dev/null | awk '{print $1}')"
  # A run that exists to check this test, such as CI's plugins-current job,
  # sets HOOKENV_REQUIRED so a build without the event fails it.
  [[ -z "${HOOKENV_REQUIRED:-}" ]] || fail "Claude Code $version has no process.hookEnv, and HOOKENV_REQUIRED is set"
  echo "hookenv: skipped, Claude Code $version has no process.hookEnv"
else
  rm -rf "$hookenv"
  printf '%s\n' "$out"
  fail "the attend mod's process.hookEnv test (plugins/attend/tests/hook-env.check.ts) failed"
fi

# 4. Type check. One scratch directory holds each plugin's tsconfig in turn.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
# The Claude Code this machine runs, and the declarations the plugin-authoring
# skill wrote for it, under <tmp>/claude-<uid>/bundled-skills/<version>/. Claude
# Code's tmp folder is CLAUDE_CODE_TMPDIR, from the environment or from the env
# block of its user settings, else TMPDIR, else /tmp.
running="$(claude --version 2>/dev/null | awk '{print $1}' || true)"
settings_tmp=""
if command -v jq >/dev/null; then
  settings_tmp="$(jq -r '.env.CLAUDE_CODE_TMPDIR // empty' "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json" 2>/dev/null || true)"
fi
skill_dirs=()
for base in "${CLAUDE_CODE_TMPDIR:-}" "$settings_tmp" "${TMPDIR:-}" /tmp; do
  [[ -n "$base" && -n "$running" ]] && skill_dirs+=("$base/claude-$(id -u)/bundled-skills/$running")
done
skill_decl=""
for d in ${skill_dirs[@]+"${skill_dirs[@]}"}; do
  for f in "$d"/*/plugin-authoring/types/claude-code.d.ts; do
    [[ -f "$f" ]] && skill_decl="$f"
  done
  [[ -n "$skill_decl" ]] && break
done
for dir in plugins/*/; do
  dir="${dir%/}"
  [[ -f "$dir/.claude-plugin/plugin.json" ]] || continue
  decl="${CLAUDE_CODE_TYPES:-$skill_decl}"
  [[ -n "$decl" ]] || decl="$dir/.claude-plugin/types/claude-code/index.d.ts"
  if [[ ! -f "$decl" ]]; then
    echo "typecheck: $dir skipped, no Claude Code declarations: none in $dir/.claude-plugin/types/ or under ${skill_dirs[*]:-a skill folder (claude --version gave no version)}; load the plugin-authoring skill in a session, or set CLAUDE_CODE_TYPES to claude-code.d.ts"
    continue
  fi
  written="$(sed -n '1s|^// Written by Claude Code \(.*\)\.$|\1|p' "$decl")"
  if [[ -n "$running" && "$written" != "$running" ]]; then
    echo "typecheck: warning: $dir is checked against declarations from Claude Code ${written:-of an unknown version}, and this machine runs $running; load the plugin-authoring skill in a session to write current ones, or set CLAUDE_CODE_TYPES"
  fi
  abs="$ROOT/$dir"
  cat > "$tmp/tsconfig.json" <<EOF
{
  "compilerOptions": {
    "target": "es2023", "lib": ["es2023"], "types": [],
    "module": "esnext", "moduleResolution": "bundler",
    "allowImportingTsExtensions": true,
    "strict": true, "noUncheckedIndexedAccess": true,
    "noEmit": true, "skipLibCheck": true,
    "jsx": "react", "jsxFactory": "h", "jsxFragmentFactory": "Fragment"
  },
  "include": ["$(cd "$(dirname "$decl")" && pwd)/$(basename "$decl")", "$abs/hooks", "$abs/types", "$abs/tests"]
}
EOF
  if command -v tsc >/dev/null; then
    tsc -p "$tmp/tsconfig.json"
  else
    npx --yes --package typescript@5.6.3 -- tsc -p "$tmp/tsconfig.json"
  fi
  echo "typecheck: $dir, against Claude Code ${written:-of an unknown version}"
done
