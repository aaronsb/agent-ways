# SPDX-FileCopyrightText: 2026 Aaron Bockelie
# SPDX-License-Identifier: AGPL-3.0-or-later
# From agent-ways: https://github.com/aaronsb/agent-ways

"""An isolated interactive TUI, a captured hook, and the real Attend scheduler."""
import json
import os
from pathlib import Path
import pty
import signal
import subprocess
import tempfile
import termios
import threading
import time

from codex_turn import responses


def wait_for(read, timeout=12):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        result = read()
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for " + read.__name__)


def terminal(fd, screen):
    try:
        while data := os.read(fd, 65536):
            screen.extend(data)
            if b"\x1b[6n" in data:
                os.write(fd, b"\x1b[1;1R")
    except OSError:
        pass


def exercise(home, provider):
    # No plugin trust edits. Feed the captured SessionStart by hand as in
    # exercise-codex.sh, using the actual TUI thread in this private home.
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
''')
    provider.script = []
    provider.hold = threading.Event()

    def run(*args, payload=None):
        return subprocess.check_output(args, env=env, cwd=project, text=True,
                                       input=payload, timeout=12).strip()

    def attend(*args):
        return json.loads(run("attend", *args))

    key = "harnesses.codex.extensions.attend."
    for field, value in [("listening", "active"), ("poll_seconds", "1")]:
        run("ways", "settings", "set", key + field, value, "--project", str(project))
    assert run("ways", "settings", "get", key + "listening") == "active"
    assert run("ways", "settings", "get", "mods.attend.listening") == "dormant"
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(project)
        termios.tcsetwinsize(0, (38, 110))
        os.execvpe("codex", ["codex", "--no-alt-screen", "hello-fixture"], env)
    screen = bytearray()
    threading.Thread(target=terminal, args=(fd, screen), daemon=True).start()
    try:
        def first_turn():
            return provider.inputs and next((cfg / "sessions").rglob("rollout-*.jsonl"), None)
        rollout = wait_for(first_turn, 20)
        thread = rollout.stem[-36:]

        def hook(event, **fields):
            data = dict(session_id=thread, cwd=str(project), hook_event_name=event,
                        transcript_path=str(rollout), model="fixture", permission_mode="default", **fields)
            return run(str(Path(os.environ["WAYS_BINARIES"]) / "agent-ways-codex"), payload=json.dumps(data))

        hook("SessionStart", source="startup")

        def peers():
            return [p["session_id"] for p in attend("peer", "list", "--json")["peers"]
                    if p["harness"] == "codex" and p["cwd"] == str(project)]
        member, = peers()
        assert member != thread
        # Registration happens inside the busy first turn. Nothing may
        # interrupt it or redeliver an offer already made at Stop.
        busy = attend("message", "send", "--json", "--to", member, "--", "busy-at-stop")
        time.sleep(4)
        assert "busy-at-stop" in hook("Stop", turn_id="first", stop_hook_active=False)
        provider.hold.set()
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
        offers = home / ".local/state/attend/state" / (member + ".offers")
        wait_for(lambda: offers.exists() and sent["id"] in json.loads(offers.read_text())["submitted"])
        second = hook("Stop", turn_id="second", stop_hook_active=False)
        assert "wake-the-tui" not in second and busy["id"] in second
        time.sleep(3)
        assert len(provider.inputs) == before + 1, "duplicate autonomous turn"
        print("Busy delivery stayed at Stop. Idle TUI received one scheduled batch.", flush=True)
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        pid = None
        wait_for(lambda: member not in peers())
        print("Closed TUI left the roster", flush=True)
    except Exception:
        print("Terminal tail", bytes(screen[-300:]).decode(errors="replace"))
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
