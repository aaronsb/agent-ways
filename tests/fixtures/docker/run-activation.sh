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

check_codex() {
    sha256sum -c hooks.hash
    grep -q '^# keep me' .codex/config.toml
    codex mcp list --json | jq -e 'any(.[]; .name == "personal" and .transport.command == "my-server")'
    if [[ $1 == active ]]; then
        codex mcp list --json | jq -e --arg command "$app/bin/ways-mcp" 'any(.[]; .name == "agent-ways" and .transport.command == $command)'
        test -L .agents/skills
    else
        codex mcp list --json | jq -e 'map(.name) == ["personal"]'
        ! grep -q 'agent-ways' .codex/config.toml || return 1
        test ! -L .agents/skills
    fi
}

bash scripts/install.sh </dev/null > "$HOME/install.log" 2>&1
cd "$HOME"
claude --version
codex --version
ways manage detect
ways manage target list --json | jq -e '[.targets[].harness] == ["claude-code","codex"] and all(.targets[]; .state == "active")'
check_codex active
grep -F '/hooks' install.log
test -x "$app/bin/agent-ways-codex"
touch "$HOME/.ways-test-home"
bash "$app/tests/fixtures/docker/exercise-codex.sh"
timeout 90 python3 -B "$app/tests/fixtures/docker/codex-mcp.py"
test -L .claude/skills
jq -e '.mcpServers.personal.command == "my-server" and (.mcpServers."agent-ways".command | endswith("/bin/ways-mcp"))' .claude.json
jq -e '.hooks.UserPromptSubmit | length > 1' .claude/settings.json
claude plugin list --json | jq -e 'any(.[]; .id == "attend@agent-ways")'
sha256sum .claude/settings.json > claude.hash

sha256sum .codex/config.toml > installed.hash
ways manage target plan "$HOME/.codex" --json | jq -e 'all(.steps[]; .state == "keep")'
ways manage repair --commit
sha256sum -c claude.hash installed.hash
check_codex active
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
