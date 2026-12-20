#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

: "${STUB_STATE:?missing fixture state}"
# A stand-in for `claude plugin ...`: state in $STUB_STATE, one log line a call.
echo "${CLAUDE_CONFIG_DIR:-unset}|$*" >> "$STUB_STATE/log"
# The fixture's `dest` keeps its lists at the top; any other config dir
# keeps its own beside them.
s="$STUB_STATE"
if [ -n "${CLAUDE_CONFIG_DIR:-}" ] && [ "$(basename "$CLAUDE_CONFIG_DIR")" != dest ]; then
  s="$STUB_STATE/$(basename "$CLAUDE_CONFIG_DIR")"; mkdir -p "$s"
fi
m="$s/markets.json"; p="$s/plugins.json"
[ -f "$m" ] || echo '[]' > "$m"
[ -f "$p" ] || echo '[]' > "$p"
# A call whose arguments are a line of $STUB_STATE/fail fails.
if [ -f "$STUB_STATE/fail" ] && grep -qxF -- "$*" "$STUB_STATE/fail"; then
  echo "stub claude: failing $*" >&2; exit 1
fi
# The installed plugins, one JSON object a line.
entries() { tr -d '[]\n' < "$p" | sed 's/},{/}\
{/g' | grep -v '^$'; }
# Objects on stdin become plugins.json, and the target's enabledPlugins.
save() {
  objs=$(cat)
  printf '[%s]\n' "$(printf '%s\n' "$objs" | grep -v '^$' | paste -sd, -)" > "$p"
  if [ -n "${CLAUDE_CONFIG_DIR:-}" ]; then
    ids=$(printf '%s\n' "$objs" | sed -n 's/.*"id":"\([^"]*\)".*/"\1":true/p' | paste -sd, -)
    printf '{"enabledPlugins":{%s}}\n' "$ids" > "$CLAUDE_CONFIG_DIR/settings.json"
  fi
}
shipped() { case "$1" in attend@*) echo "$STUB_SHIPPED" ;; *) echo "$STUB_JUDGE_SHIPPED" ;; esac; }
case "$*" in
  "mcp add-json --scope user agent-ways "*)
    printf '{"mcpServers":{"personal":{"command":"my-server"},"agent-ways":%s}}\n' "$6" > "$STUB_STATE/../.claude.json" ;;
  "mcp remove --scope user agent-ways")
    printf '{"mcpServers":{"personal":{"command":"my-server"}}}\n' > "$STUB_STATE/../.claude.json" ;;
  "--version") if [ -f "$STUB_STATE/version" ]; then echo "$(cat "$STUB_STATE/version") (Claude Code)"; else echo "2.1.309 (Claude Code)"; fi ;;
  "plugin marketplace list --json") cat "$m" ;;
  # A file $STUB_STATE/preamble prints before the plugin list, as a notice would.
  "plugin list --json") [ -f "$STUB_STATE/preamble" ] && cat "$STUB_STATE/preamble"; cat "$p" ;;
  "plugin marketplace add "*) printf '[{"name":"agent-ways","source":"directory","path":"%s"}]\n' "$4" > "$m" ;;
  # Claude Code uninstalls a marketplace's plugins when it removes the marketplace.
  "plugin marketplace remove agent-ways") echo '[]' > "$m"; entries | grep -v '"id":"[^"]*@agent-ways"' | save ;;
  "plugin marketplace update agent-ways") ;;
  "plugin install "*"@agent-ways --scope user"|"plugin update "*"@agent-ways --scope user")
    { entries | grep -vF "\"id\":\"$3\""; printf '{"id":"%s","version":"%s","scope":"user"}\n' "$3" "$(shipped "$3")"; } | save ;;
  "plugin uninstall "*"@agent-ways --scope user") entries | grep -vF "\"id\":\"$3\"" | save ;;
  *) echo "stub claude: unexpected: $*" >&2; exit 2 ;;
esac
