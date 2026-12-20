#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Sourced by the host and guest runners, which supply the probe and use these settings.
# shellcheck disable=SC2034,SC2154
native_provider=openai
provider_file=OPENAI_API_KEY_FILE
router_model=openai/gpt-6.3-astra
client=codex
home_dir=.codex
default_model=gpt-6-luna
review=yes
mount_client() {
    local exe package
    exe=${CODEX_BIN:-$(command -v codex || true)}
    [[ -x "$exe" ]] || { echo "Set CODEX_BIN to the standalone Linux CLI" >&2; exit 2; }
    package=$(dirname "$(dirname "$(realpath "$exe")")")
    [[ -f "$package/codex-package.json" && -x "$package/bin/codex" ]] || {
        echo "Expected the standalone Codex package with its helpers" >&2; exit 2;
    }
    runtime+=(--mount "type=bind,src=$package,dst=/package,readonly")
}
client_path=/package/bin
authenticate() {
    if [[ $provider != openrouter ]]; then
        codex login --with-api-key
        return
    fi
    # The auth command reads a private tmpfs file. Only its path enters TOML.
    cat > /dev/shm/ways-openrouter-key
    local config="$target/config.toml"
    {
        echo 'model_provider = "openrouter"'
        if [[ -f $config ]]; then cat "$config"; fi
        cat <<'TOML'

[model_providers.openrouter]
name = "OpenRouter"
base_url = "https://openrouter.ai/api/v1"
wire_api = "responses"

[model_providers.openrouter.auth]
command = "/usr/bin/cat"
args = ["/dev/shm/ways-openrouter-key"]
TOML
    } > "$config.new"
    mv "$config.new" "$config"
}
# Keep scripted offline and live turns on the same tool and sandbox settings.
exec_options=(--sandbox read-only --json -c model_reasoning_effort=low
              -c web_search=disabled --disable image_generation)
simulate_prompt() {
    check_hooks pending >&2
    # Exercise the nested provider rejection without a network request.
    local denied='This organization cannot be used for Codex usage because it is enrolled in the monthly API Credits benefit.'
    jq -nc --arg reason "$denied" '{type:"turn.failed",error:{message:({status:400,
        error:{type:"invalid_request_error",message:$reason}} | tojson)}}' |
        credits_block_codex >/dev/null
    if jq -nc --arg reason "$denied" '{type:"item.completed",message:$reason}' | credits_block_codex >/dev/null; then
        echo "Misclassified ordinary client output as a provider rejection" >&2
        exit 1
    fi
    # Validate the CLI trace format against the existing local Responses
    # simulator. This calls MCP with the plugin hooks still unreviewed.
    ways settings approvals --set ways_read approve >&2
    PYTHONPATH="$app/tests/fixtures/docker" python3 - "$lookup" "$provider" "$model" "${exec_options[@]}" <<'PY'
from pathlib import Path
import subprocess
import sys

from codex_turn import function, responses

with responses() as endpoint, (Path.home() / "result.jsonl").open("w") as log:
    endpoint.script = [function("lookup", "ways_read", {"id": "interview/lookup"},
                                namespace="mcp__agent_ways")]
    options = endpoint.command()[2:]
    if sys.argv[2] == "openrouter":
        endpoint.expected_model = sys.argv[3]
        options = ["--model", sys.argv[3], "-c",
                   f'model_providers.openrouter.base_url="http://127.0.0.1:{endpoint.server_port}/v1"']
    subprocess.run(["codex", "exec", *options, *sys.argv[4:], "fixture"],
                   stdin=subprocess.DEVNULL, stdout=log, check=True, timeout=35)
    if sys.argv[1] not in endpoint.output("lookup"):
        raise SystemExit("Codex did not receive the MCP lookup code")
PY
    verify_lookup
    jq --arg cwd "$project" '.cwd=$cwd' "$app/tools/harness-codex/tests/fixtures/session-start.json" |
        agent-ways-codex >/dev/null
    jq --arg cwd "$project" --arg prompt "$question" '.cwd=$cwd | .prompt=$prompt' \
        "$app/tools/harness-codex/tests/fixtures/prompt-submit.json" | agent-ways-codex
}
chat() {
    echo "Review the five agent-ways hooks in /hooks before asking the question."
    codex -m "$model"
}
check_hooks() {
    timeout 30 python3 - "$1" <<'PY'
import json
from pathlib import Path
import subprocess
import sys

server = subprocess.Popen(["codex", "app-server"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)


def request(seq, method, **params):
    print(json.dumps(dict(id=seq, method=method, params=params)), file=server.stdin, flush=True)
    for line in server.stdout:
        msg = json.loads(line)
        if msg.get("id") == seq:
            if "error" in msg:
                raise SystemExit(f"{method} failed")
            return msg["result"]
    raise SystemExit("Codex closed the connection")


try:
    request(1, "initialize", clientInfo=dict(name="ways-check", version="1"),
            capabilities=dict(experimentalApi=True))
    print('{"method":"initialized"}', file=server.stdin, flush=True)
    hooks = request(2, "hooks/list", cwds=[str(Path.cwd())])["data"][0]["hooks"]
    ours = [h for h in hooks if h["pluginId"] == "agent-ways@agent-ways"]
    expected = ["postToolUse", "preToolUse", "sessionStart", "stop", "userPromptSubmit"]
    if sorted(h["eventName"] for h in ours) != expected:
        raise SystemExit("Expected all five agent-ways hooks")
    binary = Path.home() / ".local/share/agent-ways/bin/agent-ways-codex"
    for hook in ours:
        if hook["command"] not in (str(binary), f'"{binary}"'):
            raise SystemExit("Unexpected hook command")
        print(hook["eventName"], hook["trustStatus"], hook["command"])
        if sys.argv[1] == "reviewed" and (not hook["enabled"] or hook["trustStatus"] != "trusted"):
            raise SystemExit("Review all five agent-ways hooks in /hooks before testing")
finally:
    server.stdin.close()
    server.wait(timeout=6)
PY
}
# Codex can wrap a provider error as a JSON string in the failed turn.
# Match only failure events, never tool output or assistant prose.
credits_block_codex() {
    jq -es 'any(.[] | select(.type=="turn.failed" or .type=="error")
        | (.error.message // .message // "");
        test("cannot be used for Codex usage"; "i") and test("monthly API Credits benefit"; "i"))'
}
interview() {
    check_hooks pending
    echo "Review the five agent-ways hooks in /hooks, then /quit without sending a prompt."
    codex -m "$model"
    # Check actual native trust before making a paid request.
    check_hooks reviewed
    ways settings approvals --set ways_read approve
    # Each retry requires an explicit choice. Keep native review valid in
    # this home, but never accept an earlier attempt's reply or firing log.
    local attempt retry
    for attempt in 1 2 3; do
        : > "$HOME/answer"
        if [[ -f $events ]]; then mv "$events" "$events.before-$attempt"; fi
        echo "Codex interview attempt $attempt with $model"
        if timeout 150 codex exec --model "$model" "${exec_options[@]}" \
            --output-last-message "$HOME/answer" "$question" </dev/null > "$HOME/result.jsonl" 2> "$HOME/stderr"; then
            break
        fi
        jq -c 'select(.type=="turn.completed") | .usage' "$HOME/result.jsonl"
        if credits_block_codex < "$HOME/result.jsonl" >/dev/null; then
            echo "OpenAI rejected Codex usage for this key's organization due to its monthly API Credits benefit." >&2
            echo "Use a key from an organization with Codex access. Changing models cannot resolve this rejection." >&2
            exit 1
        fi
        report_failure
        if [[ $attempt == 3 ]]; then exit 1; fi
        echo "Retrying can incur more API charges. Enter a model name to retry or press Enter to stop."
        read -rt 300 retry || exit 1
        if [[ $provider == openrouter ]]; then
            [[ $retry =~ ^[a-zA-Z0-9@._~-]+/[a-zA-Z0-9._:~-]+$ ]] || exit 1
        else
            [[ $retry =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || exit 1
        fi
        model=$retry
    done
    jq -c 'select(.type=="turn.completed") | .usage' "$HOME/result.jsonl"
}
verify_lookup() {
    jq -es 'any(.[] | select(.type=="item.completed") | .item;
        .type=="mcp_tool_call" and .server=="agent-ways" and .tool=="ways_read" and
        .arguments.id=="interview/lookup" and .status=="completed")' \
        "$HOME/result.jsonl" >/dev/null || { echo "Missing successful ways_read call" >&2; exit 1; }
}
