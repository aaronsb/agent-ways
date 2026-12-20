#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

# Sourced by the host and guest runners, which supply the probe and use these settings.
# shellcheck disable=SC2034,SC2154
native_provider=anthropic
provider_file=ANTHROPIC_API_KEY_FILE
router_model=anthropic/claude-haiku-5.5
client=claude
home_dir=.claude
default_model=haiku
review=no
mount_client() { :; } # Native CLI in the tier 1 image.
authenticate() {
    if [[ $provider == openrouter ]]; then
        ANTHROPIC_AUTH_TOKEN=$(tr -d '\r\n')
        [[ -n $ANTHROPIC_AUTH_TOKEN ]]
        export ANTHROPIC_AUTH_TOKEN ANTHROPIC_API_KEY="" ANTHROPIC_BASE_URL=https://openrouter.ai/api
        return
    fi
    ANTHROPIC_API_KEY=$(tr -d '\r\n')
    [[ -n $ANTHROPIC_API_KEY ]]
    export ANTHROPIC_API_KEY
}
simulate_prompt() {
    # Capture the first request before the scripted MCP response. No provider
    # credentials or network access are available in this mode.
    PYTHONPATH="$app/tests/fixtures/docker" python3 - "$lookup" "$question" "$provider" "$model" <<'PY'
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import threading

from claude_exchange import stream

requests = []
tool = "mcp__agent-ways__ways_read"


class Messages(BaseHTTPRequestHandler):
    def do_POST(self):
        if self.path.split("?")[0] != "/v1/messages":
            self.send_error(404)
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if sys.argv[3] == "openrouter" and (body["model"] != sys.argv[4] or
                self.headers.get("Authorization") != "Bearer offline-fixture" or self.headers.get("x-api-key")):
            self.send_error(403)
            return
        requests.append(json.dumps(body["messages"]))
        step = len(requests)
        payload = stream(body["model"], step, tool=tool if step == 1 else None,
                         arguments={"id": "interview/lookup"})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


with HTTPServer(("127.0.0.1", 0), Messages) as server:
    worker = threading.Thread(target=server.serve_forever, daemon=True)
    worker.start()
    try:
        env = dict(os.environ,
                   ANTHROPIC_BASE_URL=f"http://127.0.0.1:{server.server_port}",
                   CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1")
        if sys.argv[3] != "openrouter":
            env["ANTHROPIC_API_KEY"] = "offline-fixture"
        with (Path.home() / "result.jsonl").open("w") as log:
            subprocess.run(["claude", "-p", "--model", sys.argv[4], "--max-turns", "3", "--tools", "", "--allowedTools",
                            tool, "--verbose", "--output-format", "stream-json", "--", sys.argv[2]],
                           env=env, stdin=subprocess.DEVNULL, stdout=log, check=True, timeout=35)
    finally:
        server.shutdown()
        worker.join()
if len(requests) != 2 or sys.argv[1] not in requests[1]:
    raise SystemExit("Claude Code did not receive the MCP lookup code")
print(requests[0])
PY
    verify_lookup
}
chat() { claude --model "$model"; }
interview() {
    timeout 150 claude -p --model "$model" --max-turns 3 --max-budget-usd 0.50 \
        --tools "" --allowedTools mcp__agent-ways__ways_read --verbose --output-format stream-json \
        -- "$question" </dev/null > "$HOME/result.jsonl" 2> "$HOME/stderr" || failed_run
    jq -er 'select(.type=="result" and .is_error==false) | .result' "$HOME/result.jsonl" > "$HOME/answer" || failed_run
    jq -c 'select(.type=="result") | {model:(.modelUsage|keys),num_turns,cli_cost_usd:.total_cost_usd,
        input_tokens:.usage.input_tokens,output_tokens:.usage.output_tokens}' "$HOME/result.jsonl"
}
verify_lookup() {
    jq -es 'any(.[] | select(.type=="assistant") | .message.content[];
        .type=="tool_use" and .name=="mcp__agent-ways__ways_read" and .input.id=="interview/lookup")' \
        "$HOME/result.jsonl" >/dev/null || { echo "Missing ways_read call" >&2; exit 1; }
}
