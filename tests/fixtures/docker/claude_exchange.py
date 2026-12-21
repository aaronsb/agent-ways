# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Drive Claude Code against a loopback Messages endpoint in the offline fixture."""

from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
import shlex
import subprocess
import threading
import uuid


def stream(model, step, command=None, *, tool=None, arguments=None):
    """One scripted tool call or an assistant turn ending at the Stop hook."""
    message = dict(type="message", id=f"msg_{step}", role="assistant", content=[],
                   model=model, usage=dict(input_tokens=10, output_tokens=1), stop_reason=None)
    if command:
        tool, arguments = "Bash", dict(command=command)
    if tool:
        block = dict(type="tool_use", id=f"toolu_{step}", name=tool, input={})
        delta = dict(type="input_json_delta", partial_json=json.dumps(arguments))
    else:
        block = dict(type="text", text="")
        delta = dict(type="text_delta", text="finished")
    stop = dict(stop_reason="tool_use" if tool else "end_turn", stop_sequence=None)
    events = [
        dict(type="message_start", message=message),
        dict(type="content_block_start", index=0, content_block=block),
        dict(type="content_block_delta", index=0, delta=delta),
        dict(type="content_block_stop", index=0),
        dict(type="message_delta", delta=stop, usage=dict(output_tokens=2)),
        dict(type="message_stop"),
    ]
    return "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode()


def exchange(project, member, respond):
    """Keep Claude running until the Codex member has answered its message."""
    peers = json.loads(subprocess.check_output(["attend", "peer", "list", "--json"], cwd=project))
    name = next(p["name"] for p in peers["peers"] if p["session_id"] == member)
    sid = str(uuid.uuid4())
    question, answer = f"question-{sid}", f"answer-{sid}"
    commands = {
        1: "attend listen on --host mod",
        2: shlex.join(["attend", "message", "send", "--json", "--to", name, "--", question]),
    }
    requests = []
    errors = []

    def reply():
        reason, sent = respond(question, answer)
        # The notification carries a short reply handle. Check the full
        # parent ID against Claude's actual send result in the third request.
        assert question + " ~" in reason and sent["re"] not in reason, reason
        assert sent["id"].startswith(member + "-") and sent["to"] == sid, sent
        assert sent["threading"] == "threaded", sent
        assert sent["re"].startswith(sid + "-") and sent["re"] in requests[2], sent

    class Messages(BaseHTTPRequestHandler):
        def do_POST(self):
            if self.path.split("?")[0] != "/v1/messages":
                self.send_error(404)
                return
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            requests.append(json.dumps(body["messages"]))
            step = len(requests)
            if step == 3:
                # The send has finished. Queue the answer before Claude's
                # next Stop so the real installed drain must continue it.
                try:
                    reply()
                except Exception as error:
                    errors.append(error)
            payload = stream(body["model"], step, commands.get(step))
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    with HTTPServer(("127.0.0.1", 0), Messages) as endpoint:
        worker = threading.Thread(target=endpoint.serve_forever, daemon=True)
        worker.start()
        try:
            env = dict(os.environ, ANTHROPIC_API_KEY="offline-fixture",
                       ANTHROPIC_BASE_URL=f"http://127.0.0.1:{endpoint.server_port}",
                       CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1")
            subprocess.run(["claude", "-p", "--session-id", sid, "--", "fixture"],
                           cwd=project, env=env, stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, check=True, timeout=35)
        finally:
            endpoint.shutdown()
            worker.join()
    if errors:
        raise errors[0]
    assert "Core Ways of Working" in requests[0], "Claude did not receive Ways guidance"
    assert len(requests) == 4 and answer in requests[3], "Claude did not receive the threaded reply"
    print("Claude Code received the Codex member's threaded reply through its Stop hook")
