#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Exercise the suite without a Codex account, network, or host configuration.
set -euo pipefail
cd "$(dirname "$0")/.."
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
app="$home/.local/share/agent-ways"
mkdir -p "$app/bin" "$app/skills" "$app/hooks/ways" "$app/tools/harness-codex/tests" "$home/.codex" "$home/.config/agent-ways"
touch "$home/.ways-test-home"
for bin in agent-ways-codex ways attend ways-mcp; do
    ln -s "$(realpath "${WAYS_BINARIES:-tools/target/debug}/$bin")" "$app/bin/$bin"
done
cp -R tools/harness-codex/tests/fixtures "$app/tools/harness-codex/tests/"
printf '%s\n' '---' 'name: core' '---' '# Core Ways of Working' > "$app/hooks/ways/core.md"
printf 'targets: []\n' > "$home/.config/agent-ways/config.yaml"
printf '# my server\n[mcp_servers.mine]\ncommand="echo"\n' > "$home/.codex/config.toml"
echo '{"hooks":{}}' > "$home/.codex/hooks.json"
sha256sum "$home"/.codex/{config.toml,hooks.json} > "$home/user.hash"
cat > "$app/bin/codex" <<'STUB'
#!/usr/bin/env bash
set -eu
[[ $CODEX_HOME == "$HOME/.codex" ]]
case "$*" in
  'plugin marketplace list --json')
    if [[ -f "$HOME/market" ]]; then
        jq -cn --arg root "$(cat "$HOME/market")" '{marketplaces:[{name:"agent-ways",root:$root}]}'
    else echo '{"marketplaces":[]}'; fi ;;
  'plugin list --json')
    if [[ -f "$HOME/plugin" ]]; then
        jq -cn --arg v "$(cat "$HOME/plugin")" '{installed:[{pluginId:"agent-ways@agent-ways",version:$v}]}'
    else echo '{"installed":[]}'; fi ;;
  'plugin marketplace add '*) echo "$4" > "$HOME/market"; echo market-add >>"$HOME/writes" ;;
  'plugin add agent-ways@agent-ways')
    root=$(cat "$HOME/market")
    jq -er .version "$root/plugins/agent-ways/.codex-plugin/plugin.json" > "$HOME/plugin"
    echo add >>"$HOME/writes" ;;
  'plugin remove agent-ways@agent-ways') rm "$HOME/plugin"; echo remove >>"$HOME/writes" ;;
  'plugin marketplace remove agent-ways') rm "$HOME/market"; echo market-remove >>"$HOME/writes" ;;
  *) exit 2 ;;
esac
STUB
chmod +x "$app/bin/codex"
fixture() { env -i HOME="$home" PATH="$app/bin:/usr/bin:/bin" XDG_RUNTIME_DIR="$home/run" "$@"; }
mkdir "$home/run"
fixture ways manage target add "$home/.codex" --commit > "$home/plan"
for event in SessionStart UserPromptSubmit PreToolUse PostToolUse Stop; do
    grep -q "$event .* /hooks" "$home/plan"
done
root=$(cat "$home/market")/plugins/agent-ways
jq -e --arg cmd "\"$app/bin/agent-ways-codex\"" '(.hooks|length)==5 and all(.hooks[][]; .hooks[0].command==$cmd)' "$root/hooks/hooks.json"
jq -e --arg cmd "$app/bin/ways-mcp" '.mcpServers."agent-ways".command==$cmd' "$root/.mcp.json"
fixture ways manage repair --commit
fixture bash tests/fixtures/docker/exercise-codex.sh
fixture ways manage target remove "$home/.codex" --commit
diff -u <(printf 'market-add\nadd\nremove\nmarket-remove\n') "$home/writes"
sha256sum -c "$home/user.hash"
