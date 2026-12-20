#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""Exercise the installed plugin through the real Codex app server offline."""

import argparse
import itertools
import json
import os
import shutil
import sys
from pathlib import Path
import subprocess
import uuid

from claude_exchange import exchange
from codex_turn import responses, verify_turn


home = Path.home()
app = home / ".local/share/agent-ways"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--reviewed", action="store_true", help="require operator-reviewed plugin hooks")
reviewed = parser.parse_args().reviewed
project = home / ("review" if reviewed else "native-mcp")
if not (Path("/.dockerenv").exists() and (home / ".ways-test-home").exists()
        and os.getuid() != 0 and "CODEX_THREAD_ID" not in os.environ
        and set(os.listdir("/sys/class/net")) == {"lo"}):
    raise SystemExit("Run inside the disposable activation fixture")
project.mkdir(exist_ok=True)
ids = itertools.count(1)
events = []


def messages():
    for line in server.stdout:
        msg = json.loads(line)
        method = msg.get("method")
        if method == "hook/completed":
            run = msg["params"]["run"]
            if run["source"] == "plugin":
                events.append((run["eventName"], run["status"]))
        if method and "id" in msg:
            raise RuntimeError(f"Unexpected interactive request from Codex: {method}")
        yield msg
    raise RuntimeError("Codex closed the connection")


def request(method, **params):
    seq = next(ids)
    print(json.dumps(dict(method=method, id=seq, params=params)), file=server.stdin, flush=True)
    for msg in messages():
        if msg.get("id") == seq:
            if "error" in msg:
                raise RuntimeError(f"{method} failed: {msg['error']}")
            return msg["result"]


def turn(thread):
    # The process runs as tester inside the networkless Docker sandbox.
    # Docker disallows the nested user namespaces bubblewrap would need.
    started = request("turn/start", threadId=thread, input=[dict(type="text", text="fixture")],
                      sandboxPolicy=dict(type="externalSandbox", networkAccess="restricted"))
    for msg in messages():
        if msg.get("method") == "turn/completed":
            result = msg["params"]["turn"]
            assert result["id"] == started["turn"]["id"] and result["status"] == "completed", result.get("error")
            return


def tool(thread, name, **arguments):
    result = request("mcpServer/tool/call", threadId=thread, server="agent-ways",
                     tool=name, arguments=arguments)
    assert not result.get("isError"), result
    return result["structuredContent"]


def replay():
    """Bind two native threads with captured SessionStart events and verify isolation."""
    start = json.loads((app / "tools/harness-codex/tests/fixtures/session-start.json").read_text())
    members = {}
    for _ in range(2):
        thread = request("thread/start", cwd=str(project), approvalPolicy="never", sandbox="read-only")["thread"]["id"]
        assert tool(thread, "ways_status")["session"]["session_id"] is None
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
    return thread, member


def check():
    request("initialize", clientInfo=dict(name="fixture", version="1"),
            capabilities=dict(experimentalApi=True))
    print('{"method":"initialized"}', file=server.stdin, flush=True)
    hooks = request("hooks/list", cwds=[str(project)])["data"][0]["hooks"]
    ours = [h for h in hooks if h["pluginId"] == "agent-ways@agent-ways"]
    assert sorted(h["eventName"] for h in ours) == [
        "postToolUse", "preToolUse", "sessionStart", "stop", "userPromptSubmit"
    ], ours
    expected = "trusted" if reviewed else "untrusted"
    pending = [h["eventName"] for h in ours if not h["enabled"] or h["trustStatus"] != expected]
    if pending:
        raise SystemExit(f"Expected {expected} plugin hooks before starting a turn. Check /hooks for {', '.join(pending)}")
    # Ways can review its own plugin only, even when other hooks are present.
    other = [h for h in hooks if h not in ours]
    assert [(h["source"], h["eventName"], h["command"]) for h in other] == [
        ("user", "sessionStart", "echo USER")
    ], other
    if other[0]["trustStatus"] != "untrusted":
        raise SystemExit("The seeded user hook must remain untrusted")
    print("Hook review state", expected, "for five plugin hooks, user hook", other[0]["trustStatus"])
    thread = request("thread/start", cwd=str(project), approvalPolicy="never", sandbox="read-only")["thread"]["id"]
    verify_turn(endpoint, lambda: turn(thread), events, reviewed)
    session = tool(thread, "ways_status")["session"]
    if reviewed:
        assert session["native_id"] == thread and session["origin_path"] == str(project), session
        assert session["harness"] == "codex", session
        member = session["session_id"]
        listening = endpoint.result("listen")
        assert member and listening["session_id"] == member and listening["listening"], listening
        assert endpoint.result("lookup")["session"] == member
        print("Native guidance received. Attend, the Codex shell and Ways MCP agree on member", member)
    else:
        assert session["session_id"] is None, session
        thread, member = replay()

    def respond(question, answer):
        if reviewed:
            before = len(events)
            result = endpoint.reply(lambda: turn(thread), question, answer)
            stops = [status for name, status in events[before:] if name == "stop"]
            assert stops == ["blocked", "completed"], events[before:]
            print("Codex delivered the direct message at Stop and finished after one continuation")
            return result
        # Only this control run drives the installed hook host directly.
        # Codex still invokes the real MCP reply tool with its own thread ID.
        stop = json.loads((app / "tools/harness-codex/tests/fixtures/stop-initial.json").read_text())
        stop.update(session_id=thread, turn_id=str(uuid.uuid4()), cwd=str(project))
        offer = json.loads(subprocess.check_output(
            [app / "bin/agent-ways-codex"], input=json.dumps(stop), text=True, cwd=project))
        assert offer["decision"] == "block" and question in offer["reason"], offer
        return endpoint.reply(lambda: turn(thread), question, answer, replay=offer["reason"])

    exchange(project, member, respond)


# Keep Codex's diagnostics intact. Its startup check precedes the explicit
# externalSandbox policy in turn(), so explain the expected limitation here.
if not shutil.which("bwrap"):
    print("Fixture image is missing bwrap. Rebuild the tier 1 Docker image.", file=sys.stderr)
print("Scripted turns use networkless Docker. A Codex startup error about nested "
      "Bubblewrap user namespaces is expected here.", file=sys.stderr)
with responses() as endpoint, subprocess.Popen(
        endpoint.command(), cwd=project, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as server:
    try:
        check()
    finally:
        server.stdin.close()
        try:
            server.wait(timeout=5)
        except subprocess.TimeoutExpired:
            server.kill()
