#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways
# A real Claude-only installation with a local origin and local release assets.
set -euo pipefail
test -f /.dockerenv
HOME=$(mktemp -d "$HOME/upgrade.XXXXXXXX")
export HOME PATH="$HOME/.local/bin:$PATH"
export GIT_AUTHOR_NAME=tester GIT_AUTHOR_EMAIL=tester@example.invalid
export GIT_COMMITTER_NAME=tester GIT_COMMITTER_EMAIL=tester@example.invalid
app="$HOME/.local/share/agent-ways"
mkdir -p "$app" "$HOME/.claude"
cd "$app"
trap 'echo "upgrade failed at line $LINENO"; tail -35 "$HOME/log" || true' ERR
tar xf /fixture/old.tar
git init -q -b main
git add -A
git commit -qm old
git clone -q . "$HOME/release"
git remote add origin "$HOME/release"
mkdir -p bin
cp /fixture/old/* bin/
cp /etc/skel/.profile "$HOME/.profile"
cp /fixture/seed.json "$HOME/.claude/settings.json"
echo '{"mcpServers":{"personal":{"type":"stdio","command":"my-server","args":[]}}}' > "$HOME/.claude.json"
setsid --wait bash scripts/install.sh </dev/null >"$HOME/log" 2>&1
cd "$HOME/release"
git rm -qr .
tar xf /fixture/new.tar
git add -A
git commit -qm new
# The two releases need not share a version. The upgrader reads the
# manifest for each component, including the independently built matcher.
ways_version=$(/fixture/new/ways --version | awk '{print $2}')
attend_version=$(/fixture/new/attend --version | awk '{print $2}')
git tag "ways-v$ways_version"
cp scripts/upgrade-1-to-2 "$HOME/"
cd "$HOME"
ways --version | grep '^ways 1\.65\.0'
claude --version
if command -v codex; then exit 1; fi
# The published updater runs reconcile even after a failed refresh (#1521).
if [[ ${1:-} == --failed-refresh ]]; then
    git -C "$app" fetch -q origin
    git -C "$app" branch --set-upstream-to=origin/main main
    printf '#!/bin/sh\nexit 1\n' > .local/bin/gh
    chmod +x .local/bin/gh
    timeout 180 ways manage update --commit </dev/null >log 2>&1
    grep 'ways binary refresh failed' log
    test "$(git -C "$app" rev-parse HEAD)" = "$(git -C release rev-parse HEAD)"
    ways --version | grep '^ways 1\.65\.0'
    python3 - <<'CHECK'
import json, os, subprocess
from pathlib import Path
hooks = json.loads(Path(".claude/settings.json").read_text())["hooks"]
commands = [h["command"] for rows in hooks.values() for row in rows for h in row["hooks"]]
ours = [cmd for cmd in commands if "USER-HOOK" not in cmd]
assert len(commands) == 40 and len(ours) == 37
app = Path.home() / ".local/share/agent-ways"
for cmd in ours:
    assert "{app}" not in cmd and "{bin}" not in cmd, cmd
    exe = subprocess.check_output(["sh", "-c", 'set -- ' + cmd + '; printf %s "$1"'], text=True)
    assert Path(exe).is_relative_to(app) and os.access(exe, os.X_OK), cmd
prompt = next(cmd for cmd in ours if cmd.endswith(" hook prompt"))
subprocess.run(["sh", "-c", prompt], input=json.dumps(dict(session_id="probe", prompt="hi", cwd=str(Path.home()))),
               text=True, check=True, timeout=15)
CHECK
    echo '1.65.0 hooks work after a failed binary refresh'
    exit 0
fi
mkdir -p .cache/agent-ways/user
echo old > .cache/agent-ways/user/way-embed
cat > .local/bin/gh <<'GH'
#!/usr/bin/env bash
set -eu
test "$1" = release
name=${3%-v*}
version=$("/fixture/new/$name" --version | awk '{print $2}')
test "$3" = "$name-v$version"
asset=$name-linux-$(uname -m)
if [[ $2 == view ]]; then
    echo "$asset"
    [[ ${FAULT:-} == missing && "$name" == way-embed ]] || echo checksums.txt
    exit 0
fi
test "$2" = download
if [[ $6 == --dir && $8 == --pattern && $9 == upgrade-1-to-2 ]]; then
    cp "$HOME/release/scripts/upgrade-1-to-2" "$7/"
    (cd "$7"; sha256sum upgrade-1-to-2 > checksums.txt)
    exit 0
fi
if [[ $7 == checksums.txt ]]; then
    (cd "$9"; sha256sum "$asset") > "$9/checksums.txt"
    if [[ ${FAULT:-} == corrupt && "$name" == way-embed ]]; then echo broken >> "$9/$asset"; fi
elif [[ ${FAULT:-} == activate && $name == ways ]]; then
    cat > "$9/$asset" <<'WRAP'
#!/usr/bin/env bash
if [[ "$1" == manage && "$2" != target || "$1 $2 $3" == "manage target add" ]]; then
    /fixture/new/ways "$@" || exit $?
    echo "simulated failure after activation" >&2
    exit 23
fi
exec /fixture/new/ways "$@"
WRAP
else
    cp "/fixture/new/$name" "$9/$asset"
fi
GH
chmod +x .local/bin/gh
sha256sum "$app/bin/ways" .claude/settings.json .claude.json .cache/agent-ways/user/way-embed > before
test ! -e .codex
# Simulate a recognized upstream for the bootstrap guard. No fetch is permitted.
git -C "$app" remote set-url origin https://github.com/aaronsb/agent-ways.git
if (cd release && bash scripts/install.sh) > log 2>&1; then cat log; exit 1; fi
grep 'Stopped before writing 2.x hooks' log
git -C "$app" remote set-url origin "$HOME/release"
# Point the helper's public tag discovery at the fixture as well.
git config --global url."file://$HOME/release".insteadOf https://github.com/aaronsb/agent-ways.git
bash release/scripts/upgrade.sh
sha256sum -c before
for fault in missing corrupt activate; do
    if FAULT=$fault python3 upgrade-1-to-2 --apply >log 2>&1; then exit 1; fi
    case "$fault" in
      missing) grep 'no checksums.txt in way-embed' log ;;
      corrupt) grep 'CHECKSUM MISMATCH' log ;;
      activate) grep 'simulated failure after activation' log ;;
    esac
    sha256sum -c before
    test -x .claude/bin/ways
    test ! -e .local/bin/agent-ways-codex
done
# A different harness on PATH during upgrade must not opt the user in.
printf '#!/bin/sh\nexit 22\n' > .local/bin/codex
chmod +x .local/bin/codex
bash release/scripts/upgrade.sh --apply >log 2>&1
test "$(ways --version | awk '{print $2}')" = "$ways_version"
ways manage target list --json | jq -e '[.targets[].harness] == ["claude-code"] and all(.targets[]; .state == "active")'
test ! -e .codex
test ! -e .cache/agent-ways/user/way-embed
test -x .local/bin/agent-ways-codex
test -L .claude/skills
jq -e --arg mcp "$app/bin/ways-mcp" '.mcpServers.personal.command == "my-server" and .mcpServers."agent-ways".command == $mcp' .claude.json
claude plugin list --json | jq -e --arg version "$attend_version" 'any(.[]; .id == "attend@agent-ways" and .enabled and .version == $version)'
python3 - <<'PY'
import json, os, shlex
from pathlib import Path
hooks = json.loads(Path(".claude/settings.json").read_text())["hooks"]
commands = [h["command"] for rows in hooks.values() for row in rows for h in row["hooks"]]
assert len([cmd for cmd in commands if "USER-HOOK" in cmd]) == 3
ours = [cmd for cmd in commands if "USER-HOOK" not in cmd]
assert len(ours) == 37
assert all(os.access(shlex.split(cmd)[0], os.X_OK) for cmd in ours)
PY
sha256sum .claude/settings.json > after
python3 upgrade-1-to-2 --apply | grep 'already on 2.x'
ways manage repair --commit
sha256sum -c after
echo "1.x to 2.x verified"
