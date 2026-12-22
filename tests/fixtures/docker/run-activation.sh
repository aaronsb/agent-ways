#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# The cached CLI may have initialized files in the image user's home.
# Run under a new home so only this test's own seeds are present.
set -euo pipefail
[[ -e /.dockerenv && $HOME == /home/tester && -f /fixture/source.tar ]] || {
    echo "Use test-activation.sh to run this inside the tier 1 fixture" >&2
    exit 2
}
# Codex creates helper executables under its home and refuses to do so
# under the system temporary directory.
HOME=$(mktemp -d "$HOME/activation.XXXXXXXX")
export HOME PATH="$HOME/.local/bin:$PATH"
app="$HOME/.local/share/agent-ways"
trap 'echo "Activation failed at line $LINENO" >&2; tail -60 "$HOME/install.log" >&2 || true' ERR

# Use a snapshot so the run works from a linked worktree whose git
# directory is outside the checkout. Keep the supplied binaries at setup.
mkdir -p "$app" "$HOME/.claude" "$HOME/.codex"
# A Debian login shell reads this after /etc/profile resets PATH.
cp /etc/skel/.profile "$HOME/.profile"
cd "$app"
tar xf /fixture/source.tar
git init -q
git add -A
git -c user.name=tester -c user.email=tester@example.invalid commit -qm fixture
mkdir -p bin
cp /fixture/binaries/* bin/
cp tests/fixtures/docker/seed/claude/settings.json "$HOME/.claude/settings.json"
echo '{"mcpServers":{"personal":{"type":"stdio","command":"my-server","args":[]}}}' > "$HOME/.claude.json"
echo '{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"echo USER"}]}]}}' > "$HOME/.codex/hooks.json"
printf '# keep me\n[mcp_servers.personal]\ncommand = "my-server"\n' > "$HOME/.codex/config.toml"
sha256sum "$HOME/.codex/hooks.json" > "$HOME/hooks.hash"

trust_snapshot() {
    python3 - <<'PY'
import json, tomllib
with open(".codex/config.toml", "rb") as config:
    doc = tomllib.load(config)
print(json.dumps(doc.get("hooks", {}).get("state", {}), sort_keys=True))
PY
}
(cd "$HOME" && trust_snapshot > trust.json)

check_codex() {
    sha256sum -c hooks.hash
    trust_snapshot | cmp - trust.json
    grep -q '^# keep me' .codex/config.toml
    codex mcp list --json | jq -e 'any(.[]; .name == "personal" and .transport.command == "my-server")'
    if [[ $1 == active ]]; then
        codex mcp list --json | jq -e --arg command "$app/bin/ways-mcp" 'any(.[]; .name == "agent-ways" and .transport.command == $command)'
        test -L .agents/skills
    else
        codex mcp list --json | jq -e 'map(.name) == ["personal"]'
        # User approvals may still name a plugin after its withdrawal.
        python3 - <<'PY'
import tomllib
with open(".codex/config.toml", "rb") as config:
    doc = tomllib.load(config)
assert "agent-ways@agent-ways" not in doc.get("plugins", {})
assert "agent-ways" not in doc.get("marketplaces", {})
PY
        test ! -L .agents/skills
    fi
}

# The installer probes /dev/tty for optional judge setup. Reserve the
# interactive terminal for the operator's Codex review.
setsid --wait bash scripts/install.sh </dev/null > "$HOME/install.log" 2>&1
cd "$HOME"
claude --version
codex --version
ways manage detect
ways manage target list --json | jq -e '[.targets[].harness] == ["claude-code","codex"] and all(.targets[]; .state == "active")'
check_codex active
grep -F 'Open Codex and review the agent-ways hooks in /hooks.' install.log
grep -F 'ways settings approvals --approve-missing' install.log
ways settings approvals --harness codex --list > choices
grep -Fx 'approvals_reviewer=inherit' choices
test "$(grep -v '^approvals_reviewer=' choices | grep -c '=inherit$')" = 8
# Exercise the installer's exact opt-in on a disposable terminal. The
# first response declines, the second grants only this plugin's tools.
python3 - <<'PY'
import os, pty, subprocess
from pathlib import Path
config = Path(".codex/config.toml")
before = config.read_bytes()
for answer in (b"\n", b"y\n"):
    master, slave = pty.openpty()
    try:
        with subprocess.Popen(["ways", "settings", "approvals", "--harness", "codex", "--setup"],
                              stdin=slave, stdout=slave) as process:
            os.write(master, b"\n" + answer)  # leave hooks pending, answer the MCP prompt
            assert process.wait(timeout=8) == 0
    finally:
        os.close(master)
        os.close(slave)
    if answer == b"\n":
        assert config.read_bytes() == before
PY
test "$(ways settings approvals --harness codex --list | grep -c '=approve$')" = 8
# Exercise an actual version change. A remove/add cycle loses native
# choices, including explicit prompts. Keep both choices across repair.
manifest=$(find .local/state/agent-ways/targets -path '*/.codex-plugin/plugin.json' -type f)
version=$(jq -er '.version' "$manifest")
sed -i 's/"version":"[^"]*"/"version":"1.0.0-fixture"/' "$manifest"
codex plugin add agent-ways@agent-ways --json | jq -e '.version == "1.0.0-fixture"'
ways manage approvals --harness codex --set attend_send prompt
ways manage approvals --harness codex --list > choices
ways manage repair --commit
codex plugin list --marketplace agent-ways --json | jq -e --arg v "$version" 'any(.installed[]; .version == $v)'
ways manage approvals --harness codex --list | cmp - choices
ways manage approvals --harness codex --set attend_send approve
check_codex active
for event in SessionStart UserPromptSubmit PreToolUse PostToolUse Stop; do
    grep -F "$event of agent-ways@agent-ways awaits review in /hooks" install.log
done
trap 'echo "Activation fixture failed at line $LINENO" >&2' ERR
test -x "$app/bin/agent-ways-codex"
touch "$HOME/.ways-test-home"
bash "$app/tests/fixtures/docker/exercise-codex.sh"
timeout 90 python3 -B "$app/tests/fixtures/docker/codex-mcp.py"
check_codex active
if [[ ${1:-} == --review ]]; then
    mkdir -p "$HOME/review/.agents"
    echo 'Manual review in the disposable container. No login or prompt needed.'
    echo 'Review the five agent-ways hooks through Ways. The separate user hook stays untouched.'
    ways manage approvals --target "$HOME/.codex" --review-hooks
    # A new app server and a different working directory must see the same grants.
    (cd "$HOME/review" && ways manage approvals --harness codex --hooks) >review.log
    test "$(grep -c '  trusted  ' review.log)" = 5
    trust_snapshot > trust.json
    timeout 90 python3 -Bu "$app/tests/fixtures/docker/codex-mcp.py" --reviewed
    check_codex active
fi
test -L .claude/skills
jq -e '.mcpServers.personal.command == "my-server" and (.mcpServers."agent-ways".command | endswith("/bin/ways-mcp"))' .claude.json
jq -e '.hooks.UserPromptSubmit | length > 1' .claude/settings.json
claude plugin list --json | jq -e 'any(.[]; .id == "attend@agent-ways")'
sha256sum .claude/settings.json > claude.hash

# A second home of the same harness has its own native permissions.
alt="$HOME/claude-work"
mkdir -p "$alt"
ways manage target add --commit --harness claude-code "$alt"
ways manage approvals --target "$alt" --set ways_read approve
(cd "$app" && ways settings approvals --target "$alt" --list | grep -Fx 'ways_read=approve')
jq -e '.permissions.allow | index("mcp__agent-ways__ways_read") != null' "$alt/settings.json"
sha256sum -c claude.hash
# Reproduce Claude treating the default home as project settings.
test "$PWD" = "$HOME"
ways manage target disable "$alt" --commit
sha256sum -c claude.hash
if ways manage approvals --target "$alt" --set ways_read prompt; then
    echo 'Disabled Claude home unexpectedly accepted an approval' >&2
    exit 1
fi
ways manage target remove "$alt" --commit
sha256sum -c claude.hash

sha256sum .codex/config.toml > installed.hash
ways manage target plan "$HOME/.codex" --json | jq -e 'all(.steps[]; .state == "keep")'
ways manage repair --commit
sha256sum -c claude.hash installed.hash
check_codex active
if [[ ${1:-} == --review ]]; then
    echo 'Checking a fresh native exchange after repair'
    timeout 90 python3 -Bu "$app/tests/fixtures/docker/codex-mcp.py" --reviewed
    check_codex active
fi
ways manage target remove "$HOME/.codex" --commit
sha256sum -c claude.hash
check_codex withdrawn

ways manage uninstall --commit
test ! -L .claude/skills
test ! -e "$app"
claude plugin list --json | jq -e 'all(.[]; .id | endswith("@agent-ways") | not)'
jq -e '.mcpServers.personal.command == "my-server" and (.mcpServers | has("agent-ways") | not)' .claude.json
jq -e '.hooks.UserPromptSubmit | length == 1 and .[0].hooks[0].command == "echo USER-HOOK-PROMPT"' .claude/settings.json
check_codex withdrawn
echo 'Gen 2 installation and withdrawal passed'
