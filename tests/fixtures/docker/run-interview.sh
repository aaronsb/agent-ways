#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

set -euo pipefail
[[ -f /.dockerenv && $HOME == /home/tester && $UID != 0 && -f /fixture/adapter.sh ]] || exit 2
trap 'echo "Interview stopped at line $LINENO" >&2' ERR
umask 077
harness=$1 mode=$2
export HOME=/home/tester/interview
export PATH="$HOME/.local/bin:$PATH"
app=$HOME/.local/share/agent-ways
project=$HOME/project
# shellcheck source=/dev/null
source /fixture/adapter.sh
: "${client:?}" "${home_dir:?}" "${default_model:?}"
export PATH="${client_path:+$client_path:}$PATH"
target="$HOME/$home_dir"
if [[ $mode == setup ]]; then
    mkdir "$HOME"
    mkdir -p "$project" "$target" "$app/bin" "$HOME/.config/agent-ways" "$HOME/.local/bin"
    cp /etc/skel/.profile "$HOME/"
    tar xf /fixture/source.tar -C "$app"
    cp /fixture/bin/* "$app/bin/"
    for exe in "$app"/bin/*; do ln -s "$exe" "$HOME/.local/bin/"; done
    printf 'targets: []\n' > "$HOME/.config/agent-ways/config.yaml"
    cd "$project"
    git init -q
    printf '# Disposable Ways interview\n' > README.md
    git add README.md
    git -c user.name=tester -c user.email=tester@example.invalid commit -qm init
    "$client" --version
    ways --version
    ways manage target add --commit --harness "$harness" "$target" > "$HOME/plan"
    ways manage target list --json | jq -e --arg h "$harness" \
      '(.targets | length)==1 and .targets[0].harness==$h and .targets[0].state=="active"' >/dev/null
    exit
fi

cd "$project"
if [[ $mode == review ]]; then
    ways manage approvals --harness "$harness" --target "$target" --review-hooks
    verify_review
    exit
fi
events=$HOME/.local/state/agent-ways/events.jsonl
# Independent fresh values. Neither is in the question or in the environment.
probe=$app/hooks/ways/interview
mkdir -p "$probe/automatic" "$probe/lookup"
automatic=$(cat /proc/sys/kernel/random/uuid)
lookup=$(cat /proc/sys/kernel/random/uuid)
printf '%s\n' --- 'description: Interview guidance' 'pattern: violet observatory' 'pattern_strict: true' 'scope: agent' 'refire: 0.15' --- \
    "The automatic code for this interview is $automatic" > "$probe/automatic/automatic.md"
printf '%s\n' --- 'description: Interview lookup' 'scope: agent' 'refire: 0.15' --- \
    "The lookup code for this interview is $lookup" > "$probe/lookup/lookup.md"
question='This is the violet observatory test. What automatic code did Ways supply with this prompt? Use only the ways_read MCP tool with id interview/lookup to get the separate lookup code. Do not use shell commands, files or other ways. Reply with the automatic code and lookup code in that order. Say missing for any code you did not receive.'
# Report all recognized causes, including nested JSON in Codex error
# strings. Never echo arbitrary error text, token fragments or IDs.
report_failure() {
    python3 - "$HOME/result.jsonl" "$HOME/stderr" <<'PY' >&2
from pathlib import Path
import re
import sys

text = "\n".join(Path(p).read_text(errors="replace") for p in sys.argv[1:])
text = text.lower().replace('\\"', '"')
markers = """
insufficient_quota rate_limit_exceeded rate_limit_error invalid_api_key authentication_error
unauthorized invalid_request_error model_not_found permission_error error_max_turns
error_max_budget_usd unsupported_parameter unsupported_value unknown_parameter
invalid_value invalid_type invalid_json invalid_prompt invalid_model invalid_tool
invalid_function_parameters context_length_exceeded billing_hard_limit_reached
insufficient_permissions missing_required_parameter organization_restricted
unsupported_country_region_territory server_error overloaded_error
""".split()
markers += ["credit balance", "rate limit", "timed out", "connection error", "must be verified",
            "verify your organization", "does not have access", "not supported", "invalid schema",
            "not found", "incorrect api key", "is not available", "safety checks"]
details = sorted(set(re.findall(r"\bstatus [45][0-9]{2}\b", text)))
details.extend(m for m in markers if m in text)
for field in ["model", "input", "tools", "temperature", "reasoning", "text", "instructions",
              "include", "service_tier", "store", "tool_choice", "max_output_tokens", "previous_response_id"]:
    if re.search(r'"param"\s*:\s*"' + field + r'\b', text):
        details.append("parameter " + field)
print("Interview failed (" + (", ".join(details) or "no successful model response") + ")")
PY
}

failed_run() {
    report_failure
    exit 1
}

provider=${3:?}
model=${4:?}
if [[ $mode == check ]]; then
    if [[ $provider == openrouter ]]; then authenticate <<< 'offline-fixture'; fi
    simulate_prompt > "$HOME/context"
    grep -Fq "$automatic" "$HOME/context" || { echo "Missing automatic code in hook output" >&2; exit 1; }
    if grep -Fq "$lookup" "$HOME/context"; then echo "Lookup leaked into the prompt" >&2; exit 1; fi
    printf '%s\n' '{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"clientInfo":{"name":"fixture","version":"1"}}}' \
      '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ways_read","arguments":{"id":"interview/lookup"}}}' |
        ways-mcp | jq -es --arg code "$lookup" 'any(.[]; .id == 1 and (.result.structuredContent.body // "" | contains($code)))' >/dev/null || { echo "Direct ways_read failed" >&2; exit 1; }
    echo "Offline prompt, client MCP trace and direct lookup succeeded. No model ran."
else
    echo "Using $client with $model through $provider. This run spends API credit."
    authenticate < /dev/shm/interview-key
    rm -f /dev/shm/interview-key
    if [[ $mode == chat ]]; then
        printf '\nSuggested interview question\n%s\n\n' "$question"
        chat
    else
        interview
    fi
fi

# The member and the native session may differ. Read only this harness's
# actual injected ways. Keep raw session files inside the container.
: > "$HOME/fired"
if [[ -s "$events" ]]; then
    jq -r --arg h "$harness" 'select(.harness==$h and .event=="way_fired" and .discarded==null) | .way' "$events" |
        LC_ALL=C sort -u > "$HOME/fired"
    echo "Injected ways"
    cat "$HOME/fired"
fi
if [[ $mode == chat ]]; then
    printf 'Expected automatic code %s\nExpected lookup code %s\n' "$automatic" "$lookup"
    exit
fi
grep -Fxq interview/automatic "$HOME/fired" || { echo "Missing automatic fire" >&2; exit 1; }
if [[ $mode == live ]]; then
    grep -Fq "$automatic" "$HOME/answer" || { echo "Missing automatic code in reply" >&2; exit 1; }
    grep -Fq "$lookup" "$HOME/answer" || { echo "Missing lookup code in reply" >&2; exit 1; }
    [[ $(< "$HOME/answer") == *"$automatic"*"$lookup"* ]] || { echo "Codes returned out of order" >&2; exit 1; }
    verify_lookup
    echo "Both fresh codes matched the live reply and the client recorded the MCP lookup."
fi
