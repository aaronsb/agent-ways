# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""An isolated interactive TUI, a captured hook, and the real Attend scheduler."""
import json
import os
from pathlib import Path
import pty
import signal
import socket
import subprocess
import tempfile
import termios
import threading
import time

from codex_turn import function, responses


def wait_for(read, timeout=12):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = read()
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for " + read.__name__)


def last_turn(cfg, thread):
    """The thread's newest turn, asked of the app server as a client would."""
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(5)
        s.connect(str(cfg / "app-server-control/app-server-control.sock"))
        s.sendall(b"GET / HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                  b"Sec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==\r\nSec-WebSocket-Version: 13\r\n\r\n")
        data = s.makefile("rb")
        while data.readline().strip():
            pass

        def ask(number, method, **params):
            body = json.dumps(dict(id=number, method=method, params=params)).encode()
            # A masked text frame, with the mask zero.
            s.sendall(b"\x81\xfe" + len(body).to_bytes(2, "big") + bytes(4) + body)
            while True:
                size = data.read(2)[1] & 127
                if size > 125:
                    size = int.from_bytes(data.read(2 if size == 126 else 8), "big")
                answer = json.loads(data.read(size) or b"{}")
                if answer.get("id") == number and "method" not in answer:
                    return answer["result"]
        ask(1, "initialize", clientInfo=dict(name="fixture", version="1"), capabilities=dict(experimentalApi=True), padding="x" * 126)
        return ask(2, "thread/turns/list", threadId=thread, limit=1, sortDirection="desc", itemsView="summary", padding="x" * 126)["data"][0]


def terminal(fd, screen):
    try:
        while data := os.read(fd, 65536):
            screen.extend(data)
            if b"\x1b[6n" in data:
                os.write(fd, b"\x1b[1;1R")
    except OSError:
        pass


def exercise(home, provider):
    # Replay captured hook events in this disposable home without changing trust.
    env = dict(HOME=str(home), PATH=os.environ["PATH"], CODEX_HOME=str(home / ".codex"),
               TERM="xterm-256color", LANG="C.UTF-8", USER="tester")
    cfg = home / ".codex"
    cfg.mkdir()
    project = home / "work"
    (project / ".agents").mkdir(parents=True)
    (cfg / "config.toml").write_text(f'''model_provider = "fixture"
model = "fixture"
check_for_update_on_startup = false
[projects."{project}"]
trust_level = "trusted"
[model_providers.fixture]
name = "Local fixture"
base_url = "http://127.0.0.1:{provider.server_port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
[mcp_servers.agent-ways]
command = "{os.environ['WAYS_BINARIES']}/ways-mcp"
[mcp_servers.agent-ways.tools.attend_reply]
approval_mode = "approve"

''')
    # Exercise the actual provider choice, including an explicit opt-out
    # that the fixture operator now changes through Ways configuration.
    with (cfg / "config.toml").open("a") as config:
        config.write('[features]\ntui_extensions_statusline = false\n[tui]\nstatus_line_provider = "default"\n')
    script = home / "test footer.sh"
    script.write_text('#!/bin/sh\ncat > "$HOME/footer.json"\necho WaysFooter\n')
    script.chmod(0o700)
    provider.script = []
    provider.hold = threading.Event()

    def run(*args, payload=None):
        return subprocess.check_output(args, env=env, cwd=project, text=True,
                                       input=payload, timeout=12).strip()

    def attend(*args):
        return json.loads(run("attend", *args))

    # Codex is given the installed app's adapter, so this home has an app.
    app = home / ".local/share/agent-ways"
    app.mkdir(parents=True, exist_ok=True)
    (app / "bin").symlink_to(os.environ["WAYS_BINARIES"])
    run("ways", "config", "set", "ways.statusline", str(script))
    apply = ["ways", "config", "statusline", "--harness", "codex"]
    assert "Preview only" in run(*apply)
    assert "tui_extensions_statusline = false" in (cfg / "config.toml").read_text()
    run(*apply, "--commit")
    assert "tui_extensions_statusline = true" in (cfg / "config.toml").read_text()
    assert "Already configured" in run(*apply, "--commit")
    for option, value in [("attend.listening", "active"), ("attend.poll_seconds", "1"), ("attend.slow_poll_seconds", "2")]:
        run("ways", "settings", "set", option, value, "--project", str(project))
    # A project's value holds for every agent, under every name it had.
    for name in ["attend.listening", "harnesses.codex.extensions.attend.listening", "mods.attend.listening"]:
        assert run("ways", "settings", "get", name) == "active"
    def launch(*args):
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(project)
            termios.tcsetwinsize(0, (38, 110))
            os.execvpe("codex", ["codex", *args], env)
        screen = bytearray()
        threading.Thread(target=terminal, args=(fd, screen), daemon=True).start()
        return pid, fd, screen

    pid, fd, screen = launch()
    try:
        def peers():
            return [p["session_id"] for p in attend("peer", "list", "--json")["peers"]
                    if p["harness"] == "codex" and p["cwd"] == str(project)]
        # This home has exactly one fresh TUI. Its writer lock has the
        # thread ID before a rollout exists. Use only the filename to
        # replay SessionStart, and check it against the first real turn.
        def thread_locks():
            return list((cfg / "thread-writer-locks").glob("????????-????-????-????-????????????.lock"))
        lock, = wait_for(thread_locks, 20)
        thread = lock.stem
        wait_for(lambda: b"WaysFooter" in screen)
        def footer_for_thread():
            try:
                data = json.loads((home / "footer.json").read_text())
                return data["session_id"] == thread and data["cwd"] == str(project) and data["harness"] == "codex"
            except (FileNotFoundError, json.JSONDecodeError):
                return False
        wait_for(footer_for_thread)
        print("Ways configured a real Codex footer with the current thread and directory", flush=True)
        rollout = cfg / "sessions" / f"rollout-{thread}.jsonl"

        def hook(event, **fields):
            data = dict(session_id=thread, cwd=str(project), hook_event_name=event,
                        transcript_path=str(rollout), model="fixture", permission_mode="default", **fields)
            return run(str(Path(os.environ["WAYS_BINARIES"]) / "agent-ways-codex"), payload=json.dumps(data))

        # A roster observer sees the same terminal. It must not authorize
        # an external attachment without the reviewed plugin in this home.
        candidate, = json.loads(run("agent-ways-codex", "candidates"))
        assert candidate["origin"] == str(project) and candidate["attachment"].startswith(f"{pid}:")
        assert json.loads(run("agent-ways-codex", "discover", candidate["attachment"])) is None
        assert not peers(), "unreviewed hooks triggered automatic enrollment"
        hook("SessionStart", source="startup")
        member, = wait_for(peers, 20)
        def asked(batch):
            session = dict(harness="codex", native_id=thread, member_id=member, origin=str(project))
            return json.loads(run("agent-ways-codex", "wake", payload=json.dumps(
                dict(session=session, attachment=None, message=None, id=batch, sent_at=int(time.time())))))
        # Codex lists no turns of a thread without one: no turn holds a batch.
        assert asked("attend:before-any-turn") == "absent"
        run("attend", "message", "send", "--json", "--", "open-at-startup")
        time.sleep(4)
        assert not provider.inputs, "a broadcast started a turn"
        provider.awaiting = "first-via-attend"
        first = attend("message", "send", "--json", "--to", member, "--", provider.awaiting)
        provider.script = [function("reply", "attend_reply", {"message": "first-response", "re": first["id"]},
                                    namespace="mcp__agent_ways")]

        def first_turn():
            return provider.inputs and next((cfg / "sessions").rglob("rollout-*.jsonl"), None)
        rollout = wait_for(first_turn, 20)
        assert rollout.stem.endswith(thread)

        assert "first-via-attend" in json.dumps(provider.inputs[0])
        assert "open-at-startup" in json.dumps(provider.inputs[0])
        opener = "If this is your first turn, the message that woke you"
        assert opener in json.dumps(provider.inputs[0])
        assert "[context only, no reply expected] [#open]" in json.dumps(provider.inputs[0])
        assert json.dumps(provider.inputs[0]).count("[context only, no reply expected]") == 1
        name = next(p["name"] for p in attend("peer", "list", "--json")["peers"] if p["session_id"] == member)
        assert f"You are {name} on Attend." in json.dumps(provider.inputs[0])
        assert run("attend", "peer", "whoami", "--display", "--harness", "codex", "--session", thread) == name

        # Nothing may interrupt this turn or replay its Stop offer while idle.
        busy = attend("message", "send", "--json", "--to", member, "--", "busy-at-stop")
        time.sleep(4)
        assert "busy-at-stop" in hook("Stop", turn_id="first", stop_hook_active=False)
        provider.hold.set()
        wait_for(lambda: any(i.get("call_id") == "reply" and i["type"] == "function_call_output"
                             for items in provider.inputs for i in items))
        reply = provider.result("reply")
        assert reply["id"].startswith(member + "-") and reply["to"] == "tester" and reply["re"] == first["id"]
        tray = home / ".local/state/attend/signals/_people/tester"
        assert "first-response" in (tray / (reply["id"] + ".signal")).read_text()
        print("SessionStart replay registered a fresh TUI. It received its first turn and answered via MCP", flush=True)
        time.sleep(1)
        # Ordinary open chatter stays pending until an eligible DM arrives.
        run("attend", "message", "send", "--json", "--", "open-without-wake")
        time.sleep(4)
        assert all("open-without-wake" not in json.dumps(items) and "busy-at-stop" not in json.dumps(items)
                   for items in provider.inputs)
        before = len(provider.inputs)
        sent = attend("message", "send", "--json", "--to", member, "--", "wake-the-tui")
        wait_for(lambda: len(provider.inputs) > before)
        body = json.dumps(provider.inputs[before])
        assert all(word in body for word in ["wake-the-tui", "open-without-wake", "attend-peer-messages"])
        assert "busy-at-stop" not in body
        # The Responses input may include the whole first turn as history.
        wake_item, = [item for item in provider.inputs[before] if "wake-the-tui" in json.dumps(item)]
        assert opener not in json.dumps(wake_item)
        offers = home / ".local/state/attend/state" / (member + ".offers")
        wait_for(lambda: offers.exists() and sent["id"] in json.loads(offers.read_text())["submitted"])
        second = hook("Stop", turn_id="second", stop_hook_active=False)
        assert "[attend] Peer data." in json.dumps(wake_item)
        assert "To answer a peer" not in json.dumps(wake_item)
        assert json.loads(second) == {}, "a flushed Stop batch was replayed"
        time.sleep(3)
        assert len(provider.inputs) == before + 1, "duplicate autonomous turn"
        print("Busy delivery stayed at Stop. Idle TUI received one scheduled batch.", flush=True)

        # Codex keeps attend's id with the turn, so a wake whose answer was
        # lost can be asked about instead of sent again.
        assert asked("attend:" + sent["id"]) == "submitted"
        assert asked("attend:never-sent") == "absent"
        # attend's own switch, for Codex alone or a project: the running
        # terminal gets no turn and no Stop text, and the message waits.
        run("ways", "settings", "set", "attend.enabled", "false", "--project", str(project))
        time.sleep(2)
        before = len(provider.inputs)
        attend("message", "send", "--json", "--to", member, "--", "while-switched-off")
        time.sleep(5)
        assert len(provider.inputs) == before, "a turn started with attend off"
        assert json.loads(hook("Stop", turn_id="off", stop_hook_active=False)) == {}
        run("ways", "settings", "set", "attend.enabled", "true", "--project", str(project))
        wait_for(lambda: len(provider.inputs) > before)
        assert "while-switched-off" in json.dumps(provider.inputs[before])
        time.sleep(3)
        assert len(provider.inputs) == before + 1
        print("Codex answers for a wake by its id. attend.enabled false held a message until it was on again.", flush=True)
        # The user interrupts a turn with Esc. A message then starts nothing,
        # and goes with the end of the user's next turn.
        def types(text):
            for key in text:
                os.write(fd, key.encode())
                time.sleep(0.05)
            time.sleep(0.5)
            os.write(fd, b"\r")
        provider.hold = threading.Event()
        before = len(provider.inputs)
        types("a turn to interrupt")
        wait_for(lambda: len(provider.inputs) > before)
        time.sleep(1)
        os.write(fd, b"\x1b")
        time.sleep(2)
        provider.hold.set()
        before = len(provider.inputs)
        attend("message", "send", "--json", "--to", member, "--", "sent-after-esc")
        time.sleep(12)
        assert len(provider.inputs) == before, "a message started a turn after Esc"
        # Esc Esc Enter rewinds the thread to edit the prompt. The turn before
        # is then its last, and the user is still typing.
        mark = home / ".local/state/attend/state" / (member + ".held")
        ended = mark.read_text()
        stopped = last_turn(cfg, thread)
        assert stopped["status"] == "interrupted" and stopped["completedAt"] == int(ended), stopped
        for key in (b"\x1b", b"\x1b", b"\r"):
            os.write(fd, key)
            time.sleep(1.5)
        kept = last_turn(cfg, thread)
        assert kept["id"] != stopped["id"] and kept["status"] == "completed", kept
        # Attend looks again every two seconds here, and goes on holding.
        time.sleep(8)
        assert mark.read_text() == ended
        assert len(provider.inputs) == before, "a message started a turn after a rewind"
        print("A rewind took the interrupted turn out of the thread, and the message still waited.", flush=True)
        provider.hold = threading.Event()
        os.write(fd, b"\x15")
        types("the next turn")
        wait_for(lambda: len(provider.inputs) > before)
        assert "sent-after-esc" not in json.dumps(provider.inputs[before])
        assert "sent-after-esc" in hook("Stop", turn_id="after-esc", stop_hook_active=False)
        provider.hold.set()
        time.sleep(5)
        assert all("sent-after-esc" not in json.dumps(items) for items in provider.inputs), "delivered twice"
        before = len(provider.inputs)
        attend("message", "send", "--json", "--to", member, "--", "after-the-hold")
        wait_for(lambda: len(provider.inputs) > before)
        assert "after-the-hold" in json.dumps(provider.inputs[before])
        time.sleep(3)
        notes = home / ".local/state/attend/state" / (member + ".wake-log")
        print("Wake notes", notes.read_text() if notes.exists() else "none", flush=True)
        print("After Esc a message waited for the end of the user's next turn. The next one woke the TUI.", flush=True)
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        pid = None
        wait_for(lambda: member not in peers())
        print("Closed TUI left the roster", flush=True)
        os.close(fd)
        pid, fd, screen = launch("resume", thread)
        wait_for(lambda: b"Codex" in screen)
        resumed, = json.loads(run("agent-ways-codex", "candidates"))
        assert resumed["attachment"].startswith(f"{pid}:")
        assert json.loads(run("agent-ways-codex", "discover", resumed["attachment"])) is None
        assert not peers(), "an unreviewed resume enrolled itself"
        hook("SessionStart", source="resume")
        wait_for(lambda: peers() == [member])
        before = len(provider.inputs)
        attend("message", "send", "--json", "--to", member, "--", "message-after-resume")
        wait_for(lambda: len(provider.inputs) > before)
        assert "message-after-resume" in json.dumps(provider.inputs[before])
        time.sleep(3)
        assert len(provider.inputs) == before + 1
        print("Explicit resume kept its identity and woke once after SessionStart replay", flush=True)
    except Exception:
        print("Terminal tail", bytes(screen[-480:]).decode(errors="replace"))
        print("Inputs", [str(i)[-165:] for i in provider.inputs])
        print(run("ps", "-eo", "pid,ppid,comm"))
        raise
    finally:
        provider.hold.set()
        if pid:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)
        os.close(fd)
        if (cfg / "app-server-control/app-server-control.sock").is_socket():
            run("codex", "app-server", "daemon", "stop")


if __name__ == "__main__":
    assert Path("/.dockerenv").exists()
    with tempfile.TemporaryDirectory(dir=Path.home()) as tmp, responses() as endpoint:
        exercise(Path(tmp), endpoint)
