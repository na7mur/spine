# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""A connector that is attached while Spine updates must still answer afterwards.

  python tools/update_keeps_connector.py [new spine.exe] [old spine.exe]

Does to a throwaway folder what the installer does (stop, move the old program aside, copy the new one, start),
twice, with one `spine.exe --mcp` attached throughout.  Uses its own port and data folder; the installed Spine is
not touched.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NEW = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target" / "release" / "spine.exe").resolve()
OLD = Path(sys.argv[2] if len(sys.argv) > 2 else NEW).resolve()
# With no older program given, the connector is of this very version: it leaves a Spine that was stopped on purpose
# stopped (0.8.0 and later), and the installer always starts the new one itself, so only an older connector is ever
# left to start it.  Then the stop marker is cleared after each stop, as the installer's start does.
SAME = OLD.read_bytes() == NEW.read_bytes()


def version_of(path):
    """(major, minor) of a program, from its --version."""
    try:
        text = subprocess.run([str(path), "--version"], capture_output=True, text=True, timeout=30).stdout
        major, minor = text.strip().split(".")[:2]
        return int(major), int(minor)
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return (0, 0)


def full_version(path):
    try:
        return tuple(int(n) for n in subprocess.run([str(path), "--version"], capture_output=True, text=True, timeout=30).stdout.strip().split("."))
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return (0, 0, 0)


# A connector of 0.8.0 or later leaves a Spine that was stopped on purpose stopped, like this version's; only an older
# one starts it again by itself.  So against 0.8.0 and later the stop marker is cleared, as the installer's start does.
KEEPS_STOPPED = SAME or version_of(OLD) >= (0, 8)
PORT = "8792"
work = Path(tempfile.mkdtemp(prefix="spine-update-"))
app = work / "app"
app.mkdir()
exe = app / "spine.exe"
env = dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(work / "data"))
env.pop("SPINE_DEMO", None)
failures = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what)
    if not ok:
        failures.append(what)


def health():
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{PORT}/health", timeout=2) as r:
            return json.load(r)
    except OSError:
        return None


def wait(up):
    for _ in range(50):
        if bool(health()) == up:
            return True
        time.sleep(0.2)
    return False


def stop():
    subprocess.run([str(exe), "--stop"], env=env, timeout=30)
    return wait(False)


def start():
    subprocess.Popen([str(exe), "--background", "--quiet"], env=env)
    return wait(True)


lines = None


def pump(mcp):
    """One reader for the connector's output, so an answer that arrives after a timeout is not lost."""
    import queue
    import threading
    global lines
    lines = queue.Queue()
    threading.Thread(target=lambda: [lines.put(line) for line in mcp.stdout], daemon=True).start()


def ask(mcp, number, method, params=None):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params or {}}) + "\n")
    mcp.stdin.flush()
    try:
        line = lines.get(timeout=30)
    except Exception:
        return {}
    return json.loads(line)["result"] if line else {}


def send(mcp, number, method, params=None):
    mcp.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params or {}}) + "\n")
    mcp.stdin.flush()


def read_answer(mcp, within):
    """The next answer the connector writes, or None when it says nothing in `within` seconds."""
    try:
        return json.loads(lines.get(timeout=within))
    except Exception:
        return None


def answers(mcp, number):
    result = ask(mcp, number, "tools/call", {"name": "build_status", "arguments": {}})
    return mcp.poll() is None and result.get("isError") is False


def update(round_):
    """The installer's steps, in its order."""
    check(stop(), f"update {round_}: the old monitor stopped")
    if KEEPS_STOPPED:
        (work / "data" / "stopped").unlink(missing_ok=True)
    for old in app.glob("spine.exe*.old"):
        try:
            old.unlink()
        except OSError:
            pass                        # a connector still runs from it
    try:
        exe.unlink()
    except OSError:
        exe.rename(app / f"spine.exe.{round_}.old")
    shutil.copy2(NEW, exe)


iss = (ROOT / "installer" / "spine.iss").read_text("utf-8")
check("\nCloseApplications=no" in iss, "the installer closes nothing by force")

shutil.copy2(OLD, exe)
mcp = None
try:
    check(start(), "the monitor started")
    mcp = subprocess.Popen([str(exe), "--mcp"], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
    pump(mcp)
    ask(mcp, 1, "initialize", {"protocolVersion": "2024-11-05"})
    check(answers(mcp, 2), "the connector answers before the update")
    version = subprocess.run([str(NEW), "--version"], capture_output=True, text=True, timeout=30).stdout.strip()

    # A wait is pending while Spine is replaced: the connector must answer it afterwards, not hang or die.
    send(mcp, 20, "tools/call", {"name": "wait_for_first_error", "arguments": {"minutes": 0.25}})
    time.sleep(1)
    update(1)
    check(start(), "update 1: the new monitor started")
    late = read_answer(mcp, 60)
    check(late is not None and late.get("id") == 20 and "result" in late, "update 1: the wait that was pending during the update was answered")
    check(answers(mcp, 3), "update 1: the same connector still answers")

    # A connector of this version answers a status question and a stop while a wait is pending; an older one answers
    # one call at a time, so it is only asked to survive.
    if SAME or full_version(OLD) >= (0, 9, 2):
        send(mcp, 30, "tools/call", {"name": "wait_for_first_error", "arguments": {"minutes": 0.5}})
        time.sleep(1)
        began = time.time()
        send(mcp, 31, "tools/call", {"name": "service", "arguments": {"action": "status"}})
        quick = read_answer(mcp, 15)
        check(quick is not None and quick.get("id") == 31 and time.time() - began < 6, "a status question is answered while a wait is pending")
        send(mcp, 32, "tools/call", {"name": "run_stop", "arguments": {"run": "0123456789abcdef"}})
        quick = read_answer(mcp, 15)
        check(quick is not None and quick.get("id") == 32 and time.time() - began < 8, "and so is a stop")
        rest = read_answer(mcp, 60)
        check(rest is not None and rest.get("id") == 30, "and then the wait itself ends")

    update(2)                                   # the connector's file is now a copy moved aside last time
    # Nothing is running: the old connector must start the new program, not the copy it runs from.
    check(answers(mcp, 4), "update 2: the connector starts the monitor again and answers")
    try:
        with open(exe, "r+b"):
            running = False             # nothing runs from the new file, so an older copy was started
    except PermissionError:
        running = True
    check(running, "update 2: the monitor runs from the new file, not a copy moved aside")
    found = health() or {}
    check(found.get("version") == version, f"update 2: it started the new program ({found.get('version')}, want {version})")
finally:
    if mcp:
        mcp.stdin.close()
        try:
            mcp.wait(10)
        except subprocess.TimeoutExpired:
            mcp.kill()
    stop()
    time.sleep(0.5)
    shutil.rmtree(work, ignore_errors=True)

print("FAILED: " + "; ".join(failures) if failures else "the connector survives updates")
sys.exit(1 if failures else 0)
