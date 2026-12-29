# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""An older and a newer Spine must understand each other, whichever one is attached or running.

  python tools/compat_test.py NEW_spine.exe OLD_spine.exe

  1. the old connector's twelve tools: same list, same answers from the new monitor as from the old one
  2. the new connector against an old monitor: old tools work, new ones say "update_needed"
Uses its own port and data folders; the installed Spine is not touched.  Exit code 0 only if every check passed.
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

NEW, OLD = (Path(a).resolve() for a in sys.argv[1:3])
PORT = "8797"
work = Path(tempfile.mkdtemp(prefix="spine-compat-"))
failures: list[str] = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok:
        failures.append(what)


def env_for(name):
    data = work / name
    data.mkdir(exist_ok=True)
    return dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(data))


def up():
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{PORT}/health", timeout=2) as r:
            return json.load(r)
    except OSError:
        return None


def stop(exe, env):
    subprocess.run([str(exe), "--stop"], env=env, capture_output=True, timeout=30)
    for _ in range(50):
        if not up():
            return
        time.sleep(0.2)


class Connector:
    def __init__(self, exe, env):
        self.p = subprocess.Popen([str(exe), "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  env=env, text=True, encoding="utf-8")
        self.n = 0
        self.rpc("initialize", {"protocolVersion": "2024-11-05"})

    def rpc(self, method, params=None):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        return json.loads(self.p.stdout.readline())["result"]

    def call(self, name, **args):
        got = self.rpc("tools/call", {"name": name, "arguments": args})
        text = got["content"][0]["text"]
        try:
            return json.loads(text), got["isError"]
        except ValueError:
            return text, got["isError"]

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=10)


def steady(value):
    """Without the numbers that move with the clock between two calls."""
    if isinstance(value, dict):
        return {k: steady(v) for k, v in value.items() if k not in ("quiet_for", "seconds_to_finish", "elapsed")}
    if isinstance(value, (list, tuple)):
        return [steady(v) for v in value]
    return value


READING = ["build_status", "latest_failure", "run_errors", "runs_history", "watch_status", "resume_plan", "slow_spots"]


def answers(monitor_exe, connector_exe, name):
    env = env_for(name)
    subprocess.Popen([str(monitor_exe), "--background", "--quiet"], env=env)
    for _ in range(50):
        if up():
            break
        time.sleep(0.2)
    c = Connector(connector_exe, env)
    out = {"list": c.rpc("tools/list")["tools"], "answers": {n: c.call(n) for n in READING}}
    return env, c, out


try:
    env_a, c_a, base = answers(OLD, OLD, "a")          # old connector, old monitor
    c_a.close()
    stop(OLD, env_a)
    env_b, c_b, mixed = answers(NEW, OLD, "b")         # old connector, new monitor
    check(mixed["list"] == base["list"][:12] and len(base["list"]) == 12, "the old connector lists its twelve tools as before")
    for n in READING:
        same = steady(mixed["answers"][n]) == steady(base["answers"][n])
        check(same, f"{n}: the new monitor answers the old connector as the old one did")
        if not same:
            a, b = json.dumps(steady(base["answers"][n]), sort_keys=True), json.dumps(steady(mixed["answers"][n]), sort_keys=True)
            at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), 0)
            print("   old:", a[max(0, at - 60):at + 80], "\n   new:", b[max(0, at - 60):at + 80])
    c_b.close()
    stop(NEW, env_b)

    env_c, c_c, new = answers(NEW, NEW, "c")           # new connector, new monitor, for the list
    first_twelve = [t for t in new["list"] if t["name"] in {x["name"] for x in base["list"]}]
    check(first_twelve == base["list"], "the new connector lists the old twelve unchanged (names, schemas, hints)")
    check(len(new["list"]) == 19, "and seven more")
    c_c.close()
    stop(NEW, env_c)

    env_d = env_for("d")                                # new connector, old monitor
    subprocess.Popen([str(OLD), "--background", "--quiet"], env=env_d)
    for _ in range(50):
        if up():
            break
        time.sleep(0.2)
    check(bool(up()) and not up().get("control"), "an old monitor says nothing of control")
    c_d = Connector(NEW, env_d)
    for n in READING:
        said, err = c_d.call(n)
        check(not err, f"{n}: the new connector still answers against an old monitor")
    for n, args in (("tasks", {}), ("run_start", {"folder": str(work), "profile": "full"}), ("run_wait", {"run": "0123456789abcdef"}),
                    ("window", {"action": "open", "target": "main"}), ("label", {"run": "0123456789abcdef", "title": "x"})):
        said, err = c_d.call(n, **args)
        check(err and said.get("error") == "update_needed" and said.get("need"), f"{n}: an old monitor is told apart, with what is needed")
    said, _ = c_d.call("service", action="status")
    check(said["up"] and said["version"] == subprocess.run([str(OLD), "--version"], capture_output=True, text=True).stdout.strip(), "service status works against an old monitor")
    said, _ = c_d.call("service", action="stop")
    check(said["ok"] and not said["up"] and not up(), "service stop ends an old monitor")
    said, _ = c_d.call("service", action="start")
    check(said["ok"] and said["up"] and up().get("control", 0) >= 1, "service start brings the new one")
    c_d.close()
    stop(NEW, env_d)
finally:
    for e in ("a", "b", "c", "d"):
        try:
            stop(NEW, env_for(e))
        except Exception:
            pass
    time.sleep(0.5)
    shutil.rmtree(work, ignore_errors=True)

print("FAILED: " + "; ".join(failures) if failures else "old and new understand each other")
sys.exit(1 if failures else 0)
