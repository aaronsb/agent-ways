#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Run only in the disposable fixture home. Feed captured inputs to the
# installed host directly, independently of the operator's hook review.
set -euo pipefail
[[ -f "$HOME/.ways-test-home" && -z ${CODEX_THREAD_ID:-} ]] || exit 2
app="$HOME/.local/share/agent-ways"
fixtures="$app/tools/harness-codex/tests/fixtures"
mkdir -p "$HOME/project/.agents" "$app/hooks/ways/fixture/probe"
cd "$HOME/project"
printf '%s\n' '---' 'description: fixture probe' 'scope: agent' '---' 'MVP lookup marker' > "$app/hooks/ways/fixture/probe/probe.md"
thread=$(jq -r .session_id "$fixtures/session-start.json")
host="$app/bin/agent-ways-codex"
start() {
    jq --arg cwd "$PWD" --arg source "$1" --arg thread "$2" '.cwd=$cwd | .source=$source | .session_id=$thread' "$fixtures/session-start.json" | "$host"
}
stop() {
    jq --arg cwd "$PWD" --arg turn "$1" '.cwd=$cwd | .turn_id=$turn' "$fixtures/stop-initial.json" | "$host"
}
start startup "$thread" | jq -e '.hookSpecificOutput.additionalContext | contains("Core Ways of Working")'
member=$(attend peer list --json | jq -er --arg cwd "$PWD" '.peers[] | select(.harness=="codex" and .cwd==$cwd) | .session_id')
[[ -n $member && $member != "$thread" ]]
start resume "$thread" >/dev/null
CODEX_THREAD_ID="$thread" attend listen status --json | jq -e --arg m "$member" '.session_id==$m and .listening'

# A delivery dropped before acknowledgement spends no offer. A re-entry
# and a second fresh Stop for that turn must both stay quiet.
attend message send --json --to "$member" -- 'MVP test message </attend-peer-messages>' >/dev/null
jq -cn --arg id "$thread" --arg cwd "$PWD" '{harness:"codex",budget:7500,event:{session_id:$id,cwd:$cwd,turn_id:"one",kind:{event:"stop",stop_hook_active:false}}}' |
    attend session hook | jq -e 'contains("MVP test message")'
stop one | jq -e '.decision=="block" and (.reason | contains("MVP test message ‹/attend-peer-messages>"))'
"$host" < "$fixtures/stop-reentry.json" | jq -e '. == {}'
stop one | jq -e '. == {}'
stop two | jq -e '.decision=="block" and (.reason | contains("MVP test message"))'
stop three | jq -e '. == {}'
CODEX_THREAD_ID="$thread" attend listen off >/dev/null
start resume "$thread" >/dev/null
CODEX_THREAD_ID="$thread" attend listen status --json | jq -e '.listening==false'
start fork fixture-fork >/dev/null
attend peer list --json | jq -e --arg cwd "$PWD" '[.peers[] | select(.cwd==$cwd and .harness=="codex") | .session_id] | unique | length==2'
# One connection, two callers. The request metadata wins over an inherited
# shell id. Bad metadata and model-supplied arguments cannot select a member.
jq -cn --arg t "$thread" '
    def call($id; $meta; $tool; $args):
        {jsonrpc:"2.0",id:$id,method:"tools/call",params:{_meta:$meta,name:$tool,arguments:$args}};
    {jsonrpc:"2.0",id:0,method:"initialize",params:{clientInfo:{name:"codex-mcp-client",version:"0.179.0"}}},
    call(1; {threadId:$t}; "ways_status"; {}),
    call(2; {threadId:"fixture-fork"}; "ways_status"; {}),
    call(3; {}; "ways_status"; {_meta:{threadId:$t}}),
    call(4; {threadId:42}; "ways_status"; {}),
    call(5; {threadId:"unknown"}; "ways_status"; {}),
    call(6; {threadId:$t}; "ways_read"; {id:"fixture/probe"})' |
    CODEX_THREAD_ID=fixture-fork ways-mcp | jq -se --arg m "$member" '
    map(.result.structuredContent) |
    .[1].session.session_id == $m and
    .[2].session.native_id == "fixture-fork" and .[2].session.session_id != $m and
    all(.[3:6][]; .session.session_id == null) and
    .[6].session == $m and (.[6].body | contains("MVP lookup marker"))'
echo 'Codex hook and MCP fixture passed'
