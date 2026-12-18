#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Exercise the installed plugin through the real Codex app server offline."""

import itertools
import json
import os
from pathlib import Path
import subprocess

from claude_exchange import exchange


home = Path.home()
app = home / ".local/share/agent-ways"
project = home / "native-mcp"
if not (home / ".ways-test-home").exists() or "CODEX_THREAD_ID" in os.environ:
    raise SystemExit("Run inside the disposable activation fixture")
project.mkdir()
ids = itertools.count(1)


def request(method, **params):
    seq = next(ids)
    print(json.dumps(dict(method=method, id=seq, params=params)), file=server.stdin, flush=True)
    for line in server.stdout:
        msg = json.loads(line)
        if msg.get("id") == seq:
            if "error" in msg:
                raise RuntimeError(f"{method} failed: {msg['error']}")
            return msg["result"]
    raise RuntimeError(f"Codex closed while waiting for {method}")


def tool(thread, name, **arguments):
    result = request("mcpServer/tool/call", threadId=thread, server="agent-ways",
                     tool=name, arguments=arguments)
    assert not result.get("isError"), result
    return result["structuredContent"]


def check():
    request("initialize", clientInfo=dict(name="fixture", version="1"),
            capabilities=dict(experimentalApi=True))
    print('{"method":"initialized"}', file=server.stdin, flush=True)
    hooks = request("hooks/list", cwds=[str(project)])["data"][0]["hooks"]
    ours = [h for h in hooks if h["pluginId"] == "agent-ways@agent-ways"]
    assert sorted(h["eventName"] for h in ours) == [
        "postToolUse", "preToolUse", "sessionStart", "stop", "userPromptSubmit"
    ], ours
    assert all(h["trustStatus"] == "untrusted" for h in ours), ours

    start = json.loads((app / "tools/harness-codex/tests/fixtures/session-start.json").read_text())
    members = {}
    for _ in range(2):
        thread = request("thread/start", cwd=str(project), sandbox="read-only")["thread"]["id"]
        assert tool(thread, "ways_status")["session"]["session_id"] is None
        # Only registration is replayed. Codex starts ways-mcp, supplies
        # the client handshake and routes each call with its own metadata.
        start.update(session_id=thread, cwd=str(project))
        subprocess.run([app / "bin/agent-ways-codex"], input=json.dumps(start),
                       text=True, stdout=subprocess.DEVNULL, check=True)
        session = tool(thread, "ways_status")["session"]
        assert session["native_id"] == thread and session["harness"] == "codex", session
        assert session["origin_path"] == str(project) and session["session_id"], session
        members[thread] = session["session_id"]

    assert len(set(members.values())) == 2, members
    for thread, member in members.items():
        read = tool(thread, "ways_read", id="fixture/probe")
        assert read["session"] == member and "MVP lookup marker" in read["body"], read
    print("Codex app server verified five pending hooks and two independent MCP sessions")
    exchange(app, project, thread, member)


with subprocess.Popen(["codex", "app-server"], cwd=project, text=True,
                      stdin=subprocess.PIPE, stdout=subprocess.PIPE) as server:
    try:
        check()
    finally:
        server.stdin.close()
        try:
            server.wait(timeout=5)
        except subprocess.TimeoutExpired:
            server.kill()
