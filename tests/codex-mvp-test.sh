#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Exercise the suite without a Codex account, network, or host configuration.
set -euo pipefail
# The installer looks for running Codex processes, so a Codex session open on
# this machine would block it. A process namespace of its own hides them;
# where the system allows none, close Codex before you run this.
if [[ -z ${CODEX_MVP_ALONE:-} ]] && unshare -Urpf --mount-proc true 2>/dev/null; then
    CODEX_MVP_ALONE=1 exec unshare -Urpf --mount-proc bash "$0" "$@"
fi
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
[[ $CODEX_HOME == "$HOME/.codex" || $CODEX_HOME == "$HOME/profile" ]]
case "$*" in
  'plugin marketplace list --json')
    if [[ -f "$CODEX_HOME/market" ]]; then
        jq -cn --arg root "$(cat "$CODEX_HOME/market")" '{marketplaces:[{name:"agent-ways",root:$root}]}'
    else echo '{"marketplaces":[]}'; fi ;;
  'plugin list --marketplace agent-ways --json')
    if [[ -f "$CODEX_HOME/plugin" ]]; then
        jq -cn --arg v "$(cat "$CODEX_HOME/plugin")" '{installed:[{pluginId:"agent-ways@agent-ways",version:$v}]}'
    else echo '{"installed":[]}'; fi ;;
  'plugin marketplace add '*) echo "$4" > "$CODEX_HOME/market"; echo market-add >>"$HOME/writes" ;;
  'plugin add agent-ways@agent-ways')
    root=$(cat "$CODEX_HOME/market")
    jq -er .version "$root/plugins/agent-ways/.codex-plugin/plugin.json" > "$CODEX_HOME/plugin"
    echo add >>"$HOME/writes" ;;
  'plugin remove agent-ways@agent-ways') rm "$CODEX_HOME/plugin"; echo remove >>"$HOME/writes" ;;
  'plugin marketplace remove agent-ways') rm "$CODEX_HOME/market"; echo market-remove >>"$HOME/writes" ;;
  *) exit 2 ;;
esac
STUB
chmod +x "$app/bin/codex"
fixture() { env -i HOME="$home" PATH="$app/bin:/usr/bin:/bin" XDG_RUNTIME_DIR="$home/run" "$@"; }
mkdir "$home/run"
# A separate Codex process blocks writes to the plugin tables. Force
# here exercises only the stub in the scratch home.
(exec -a codex sleep 30) &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$home"' EXIT
fixture ways manage target plan "$home/.codex" --json |
    jq -e 'any(.steps[]; .kind=="extension" and .state=="blocked" and .review==null)'
test ! -e "$home/writes"
# A blocked installation must not record a home or report success to the TUI.
rc=0
fixture ways manage target add "$home/.codex" --harness codex --commit > "$home/blocked" || rc=$?
test "$rc" -eq 3
grep -q 'blocked:' "$home/blocked"
grep -q '4 Install and press F' "$home/blocked"
test ! -e "$home/writes"
fixture ways manage target list --json | jq -e 'all(.targets[]; .harness != "codex")'
test ! -e "$home/.codex/config.toml.bak"
chmod 600 "$home/.codex/config.toml"
# Enabling a disabled home is blocked too. enable takes no --force, so the
# message names the command for this home that does.
printf 'targets:\n  - path: %s\n    harness: codex\n    enabled: false\n' "$home/.codex" > "$home/.config/agent-ways/config.yaml"
force_one="ways manage target add --force $home/.codex --harness codex --commit"
for flag in --commit --what-if; do
    fixture ways manage target enable "$home/.codex" "$flag" > "$home/enable" 2>&1 || test "$flag" = --commit
    grep -q 'Close Codex and run this again' "$home/enable"
    grep -Fq "$force_one" "$home/enable"
    if grep -v 'target add --force' "$home/enable" | grep -e '--force'; then
        echo 'target enable offers a flag it does not have' >&2
        exit 1
    fi
done
test ! -e "$home/writes"
fixture ways manage target add "$home/.codex" --commit --force > "$home/plan"
# The forced commands rewrite config.toml, so a copy with the same mode
# comes first, and the plan names it.
cmp "$home/.codex/config.toml" "$home/.codex/config.toml.bak"
test -n "$(find "$home/.codex/config.toml.bak" -perm 600)"
grep -Fq "$home/.codex/config.toml.bak" "$home/plan"
# Disabling is blocked as well. Forcing an add would enable the home, so the
# message only says to close Codex.
if fixture ways manage target disable "$home/.codex" --commit > "$home/disable" 2>&1; then exit 1; fi
grep -q 'Close Codex and run this again' "$home/disable"
if grep -e '--force' "$home/disable"; then exit 1; fi
kill "$pid"
wait "$pid" || true
trap 'rm -rf "$home"' EXIT
grep -Fq 'Open Codex and review the agent-ways hooks in /hooks.' "$home/plan"
for event in SessionStart UserPromptSubmit PreToolUse PostToolUse Stop; do
    grep -q "$event .* /hooks" "$home/plan"
done
root=$(cat "$home/.codex/market")/plugins/agent-ways
jq -e --arg cmd "\"$app/bin/agent-ways-codex\"" '(.hooks|length)==5 and all(.hooks[][]; .hooks[0].command==$cmd)' "$root/hooks/hooks.json"
jq -e --arg cmd "$app/bin/ways-mcp" '.mcpServers."agent-ways".command==$cmd' "$root/.mcp.json"
fixture ways manage repair --commit
# --force on that repair does two things, and its help names both.
fixture ways manage repair --help > "$home/help"
grep -q 'ways-backup' "$home/help"
grep -q 'every recorded Codex home' "$home/help"
grep -q 'ways manage target add <dir> --commit --force' "$home/help"
# An open Codex that writes back an older config.toml drops our plugin table,
# and in the second case our marketplace table too. The repair of every home
# reads that as a removal by hand. Adding this one home asks for it again.
left_out() {
    fixture ways manage repair --commit 2> "$home/repair"
    grep -q 'was removed by hand' "$home/repair"
    test ! -e "$home/.codex/plugin"
}
version=$(cat "$home/.codex/plugin")
rm "$home/.codex/plugin"
left_out
fixture ways manage target add "$home/.codex" --commit
test "$(cat "$home/.codex/plugin")" = "$version"
rm "$home/.codex/plugin" "$home/.codex/market"
left_out
test ! -e "$home/.codex/market"
fixture ways manage target add "$home/.codex" --commit --force
test "$(cat "$home/.codex/plugin")" = "$version"
test -e "$home/.codex/market"
# The Claude-specific MCP and mod probes would report false drift here.
fixture ways status > "$home/status"
if grep -E '^  (mcp|mod):' "$home/status"; then
    echo 'Claude Code registration checks ran against a Codex-only target' >&2
    exit 1
fi
fixture ways status --json | jq -e '.install.targets | length==1 and .[0].harness=="codex" and .[0].state=="active" and .[0].mods==null'
fixture bash tests/fixtures/docker/exercise-codex.sh
# Start two MCP connections without sending a prompt or firing any hooks.
# The adapter vouches for a different terminal in each directory. Only the
# active project should ask for an idle-delivery host.
mkdir -p "$home/roster" "$home/active/.agents" "$home/dormant"
cp "$app/bin/ways-mcp" "$home/roster/"
cat > "$home/roster/agent-ways-codex" <<'ADAPTER'
#!/usr/bin/env bash
[[ $1 == discover ]] || exit 1
# The test connection itself stands in for the local terminal.
process=null
if [[ -r /proc/$PPID/stat ]]; then
    process=$(jq -cn --argjson pid "$PPID" --argjson start "$(awk '{print $22}' "/proc/$PPID/stat")" '{pid:$pid,start:$start}')
fi
jq -cn --arg id "cold-${PWD##*/}" --argjson proc "$process" '{native_id:$id,attachment:$id,process:$proc}'
ADAPTER
cat > "$home/roster/attend" <<'HOST'
#!/usr/bin/env bash
[[ $1 == sensor && $2 == host ]] || exit 1
echo "$ATTEND_WAKE_ATTACHMENT" >> "$HOME/hosts"
HOST
chmod +x "$home/roster/agent-ways-codex" "$home/roster/attend"
fixture ways settings set attend.listening active --project "$home/active"
fixture python3 - <<'PY'
from contextlib import ExitStack
import json
from pathlib import Path
import subprocess
import time

home = Path.home()
projects = {str(home / name) for name in ("active", "dormant")}
with ExitStack() as stack:
    for cwd in projects:
        child = stack.enter_context(subprocess.Popen(
            [home / "roster/ways-mcp"], cwd=cwd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))
        print(json.dumps(dict(jsonrpc="2.0", method="initialize", id=1,
                              params=dict(clientInfo=dict(name="codex-mcp-client", version="0.179.0")))),
              file=child.stdin, flush=True)
        assert "result" in json.loads(child.stdout.readline())
        print(json.dumps(dict(jsonrpc="2.0", method="notifications/initialized")), file=child.stdin, flush=True)
    for _ in range(100):
        peers = json.loads(subprocess.check_output(["attend", "peer", "list", "--json"]))["peers"]
        seen = {p["cwd"] for p in peers if p["harness"] == "codex"}
        if projects <= seen and (home / "hosts").exists():
            break
        time.sleep(.05)
    assert projects <= seen, seen
    assert (home / "hosts").read_text().splitlines() == ["cold-active"]

if Path("/etc/machine-id").exists() and Path("/proc/self/ns/pid").exists():
    peers = json.loads(subprocess.check_output(["attend", "peer", "list", "--json"]))["peers"]
    assert projects.isdisjoint(p["cwd"] for p in peers), peers
PY

# A second target shares the skills link. Removing the first leaves it.
mkdir "$home/profile"
fixture ways manage target add "$home/profile" --harness codex --commit
fixture ways manage target remove "$home/.codex" --commit
test -L "$home/.agents/skills"
fixture ways manage target remove "$home/profile" --commit
test ! -L "$home/.agents/skills"
diff -u <(printf 'market-add\nadd\nadd\nmarket-add\nadd\nmarket-add\nadd\nremove\nmarket-remove\nremove\nmarket-remove\n') "$home/writes"
sha256sum -c "$home/user.hash"
