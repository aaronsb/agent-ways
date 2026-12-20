# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Script deterministic Responses turns over loopback. Codex runs the tools and hooks."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import threading


def function(call, name, arguments, **fields):
    return dict(type="function_call", id=f"fc_{call}", call_id=call, name=name,
                arguments=json.dumps(arguments), **fields)


class Provider(HTTPServer):
    def __init__(self):
        super().__init__(("127.0.0.1", 0), Handler)
        self.inputs = []
        self.script = [
            function("lookup", "ways_read", {"id": "fixture/probe"}, namespace="mcp__agent_ways"),
            function("listen", "exec_command", {"cmd": "attend listen status --json"}),
        ]

    def command(self):
        config = ('model_providers.fixture={name="Fixture",wire_api="responses",'
                  f'base_url="http://127.0.0.1:{self.server_port}/v1",'
                  'request_max_retries=0,stream_max_retries=0}')
        return ["codex", "app-server", "-c", 'model_provider="fixture"', "-c", 'model="fixture"', "-c", config]

    def output(self, call):
        for items in self.inputs:
            for item in items:
                if item.get("type") == "function_call_output" and item.get("call_id") == call:
                    return item["output"]
        raise AssertionError(f"Codex returned no result for {call}")

    def result(self, call):
        """Read a single JSON object after Codex's tool timing and exit status."""
        output = self.output(call)
        for line in output.splitlines():
            if line.startswith("{"):
                return json.loads(line)
        raise AssertionError(output)

    def reply(self, turn, question, answer, *, replay=None):
        # Finish the next turn immediately. Only a blocking Stop can
        # cause another request carrying the freshly generated question.
        self.script = [function("reply", "attend_reply", {"message": answer}, namespace="mcp__agent_ways")]
        self.awaiting = None if replay is not None else question
        if replay is None:
            self.script.insert(0, None)
        before = len(self.inputs)
        turn()
        requests = self.inputs[before:]
        if replay is None:
            assert len(requests) == 3, f"Expected a single Stop continuation and reply, got {len(requests)} requests"
            assert question not in json.dumps(requests[0])
            reason = json.dumps(requests[1])
        else:
            assert len(requests) == 2, len(requests)
            reason = replay
        assert question in reason and "attend-peer-messages" in reason
        return reason, self.result("reply")


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        # Command-based gateway auth makes Codex refresh its catalog.
        # An empty list keeps the explicit model and avoids network retries.
        if self.path.split("?")[0] != "/v1/models":
            self.send_error(404)
            return
        payload = b'{"models":[]}'
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_POST(self):
        if self.path != "/v1/responses":
            self.send_error(404)
            return
        provider = self.server
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if hasattr(provider, "expected_model") and (body["model"] != provider.expected_model or
                self.headers.get("Authorization") != "Bearer offline-fixture"):
            self.send_error(403)
            return
        provider.inputs.append(body["input"])
        if getattr(provider, "hold", None) is not None:
            provider.hold.wait(timeout=15)
        n = len(provider.inputs)
        item = provider.script.pop(0) if provider.script else None
        # Never issue a reply on the reviewed path unless Codex actually
        # carried the unique message into the continuation.
        if item and item["call_id"] == "reply" and provider.awaiting:
            context = json.dumps(body["input"])
            if provider.awaiting not in context or "attend-peer-messages" not in context:
                item = None
        if item is None:
            item = dict(type="message", role="assistant", id=f"msg_{n}",
                        content=[dict(type="output_text", text="done")])
        events = [
            dict(type="response.created", response=dict(id=f"resp_{n}", status="in_progress", output=[])),
            dict(type="response.output_item.done", item=item, output_index=0),
            dict(type="response.completed", response=dict(id=f"resp_{n}", status="completed", output=[item],
                 usage=dict(input_tokens=5, output_tokens=2, total_tokens=7))),
        ]
        payload = "".join(f"data: {json.dumps(e)}\n\n" for e in events).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


@contextmanager
def responses():
    with Provider() as endpoint:
        worker = threading.Thread(target=endpoint.serve_forever, daemon=True)
        worker.start()
        try:
            yield endpoint
        finally:
            endpoint.shutdown()
            worker.join()


def verify_turn(endpoint, turn, events, reviewed):
    turn()
    assert len(endpoint.inputs) == 3, len(endpoint.inputs)
    assert ("Core Ways of Working" in json.dumps(endpoint.inputs[0])) == reviewed
    assert "MVP lookup marker" in endpoint.output("lookup")
    if reviewed:
        print("Codex plugin hook completions", events)
        assert {name for name, status in events if status == "completed"} == {
            "sessionStart", "userPromptSubmit", "preToolUse", "postToolUse", "stop"}
        assert "Process exited with code 0" in endpoint.output("listen")
    else:
        assert not events, events
        assert "unbound_session" in endpoint.output("listen"), endpoint.output("listen")
        print("Unreviewed Codex turn used MCP without running hooks or registering with Attend")
