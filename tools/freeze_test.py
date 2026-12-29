# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Nothing may hang: every call comes back within a time limit, however Spine or the PC is doing.

  python tools/freeze_test.py [spine.exe] [--windows] [--quick]

  1. a monitor that accepts connections and never answers: every tool still returns in time
  2. the service down, and stopped on purpose: every tool answers at once
  3. forty waits open at once, then a stop: Spine still answers, and a stop still works
  4. a run printing a flood of output: Spine and (with --windows) its window stay responsive
  5. stop, start and restart again and again while calls arrive from other threads: no deadlock
  6. nothing of this test is left running

Uses its own port and data folders.  Exit code 0 only if every check passed.
"""
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = Path(next((a for a in sys.argv[1:] if not a.startswith("--")), ROOT / "target" / "release" / "spine.exe")).resolve()
WINDOWS = "--windows" in sys.argv
QUICK = "--quick" in sys.argv                     # without part 1, which takes minutes
PORT = "8796"
work = Path(tempfile.mkdtemp(prefix="spine-freeze-"))
DATA = work / "data"
PROJ = work / "proj"
ENV = dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(DATA))
ENV.pop("SPINE_DEMO", None)
# Spine also looks for logs in Claude's scratch folders under LOCALAPPDATA: a test monitor must not see anyone else's.
(Path(DATA).parent / "localappdata").mkdir(parents=True, exist_ok=True)
ENV["LOCALAPPDATA"] = str(Path(DATA).parent / "localappdata")
failures: list[str] = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok:
        failures.append(what)


class Connector:
    def __init__(self, env=ENV):
        self.p = subprocess.Popen([str(EXE), "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  env=env, text=True, encoding="utf-8")
        self.n = 0
        self.rpc("initialize", {"protocolVersion": "2024-11-05"})

    def rpc(self, method, params=None):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        return json.loads(self.p.stdout.readline())["result"]

    def call(self, name, **args):
        began = time.time()
        got = self.rpc("tools/call", {"name": name, "arguments": args})
        self.took = time.time() - began
        try:
            return json.loads(got["content"][0]["text"]), got["isError"]
        except ValueError:
            return {"text": got["content"][0]["text"]}, got["isError"]

    def close(self):
        try:
            self.p.stdin.close()
            self.p.wait(timeout=15)
        except Exception:
            self.p.kill()


def health(timeout=3):
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{PORT}/health", timeout=timeout) as r:
            return json.load(r)
    except Exception:
        return None


def up():
    return bool(health())


def cli(*args, timeout=60):
    return subprocess.run([str(EXE), *args], env=ENV, capture_output=True, text=True, encoding="utf-8", timeout=timeout).stdout.strip()


def py(code):
    return f'python -c "{code}"'


def leftovers():
    script = ("Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and ($_.CommandLine -like '*" + work.name + "*' "
              "-or ($_.ExecutablePath -eq '" + str(EXE) + "')) } | ForEach-Object { $_.ProcessId }")
    out = subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True).stdout
    return [int(x) for x in out.split()]


def sweep():
    for pid in leftovers():
        subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True)


ALL = [("service", {"action": "status"}), ("run_start", {"folder": "x"}), ("run_stop", {"run": "0123456789abcdef"}),
       ("run_wait", {"run": "0123456789abcdef", "seconds": 2}), ("tasks", {}), ("label", {"run": "0123456789abcdef", "title": "x"}),
       ("window", {"action": "open", "target": "main"}), ("build_status", {}), ("latest_failure", {}), ("run_errors", {}),
       ("runs_history", {}), ("watch_status", {}), ("resume_plan", {}), ("slow_spots", {}), ("wait_for_first_error", {"minutes": 0.05}),
       ("affected_plan", {"folder": str(work)}), ("slowness_log", {})]


def main():
    PROJ.mkdir(parents=True)
    DATA.mkdir()
    (PROJ / "flood.py").write_text("import sys\nfor i in range(1500000):\n    print('line %d of a very noisy build, nothing wrong here' % i)\n    if i % 100000 == 0:\n        print('warning: slow step %d' % i)\nsys.stdout.flush()\n", "utf-8")
    rules = {"full": py("print('ok')"), "commands": {"slow": py("import time; time.sleep(300)"), "flood": "python flood.py"}}
    (PROJ / ".spine.json").write_text(json.dumps(rules), "utf-8")

    # ---- 1. a monitor that never answers ---------------------------------------------------------------------------
    hung = socket.socket()
    hung.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    hung.bind(("127.0.0.1", int(PORT)))
    hung.listen(64)
    held = []
    stop_accepting = threading.Event()

    def swallow():
        hung.settimeout(0.2)
        while not stop_accepting.is_set():
            try:
                held.append(hung.accept()[0])
            except OSError:
                pass

    threading.Thread(target=swallow, daemon=True).start()
    c = Connector()
    worst = ("", 0.0)
    for name, args in ([] if QUICK else ALL):
        began = time.time()
        c.call(name, **args)
        took = time.time() - began
        limit = 30 if name != "run_wait" else 45
        if took > worst[1]:
            worst = (name, took)
        if took > limit:
            check(False, f"{name} against a monitor that never answers took {took:.0f}s")
    check(worst[1] <= 30, f"against a monitor that never answers every tool came back in time (slowest {worst[0]}, {worst[1]:.1f}s)")
    c.close()
    stop_accepting.set()
    time.sleep(0.5)
    hung.close()
    for s in held:
        s.close()
    time.sleep(0.5)

    # ---- 2. down, and stopped on purpose -------------------------------------------------------------------------------
    cli("--stop")
    (DATA / "stopped").write_text("")
    c = Connector()
    slowest = 0.0
    for name, args in ALL:
        if name == "service":
            continue
        c.call(name, **args)
        slowest = max(slowest, c.took)
    check(slowest < 2.0 and not up(), f"stopped on purpose: every tool answers at once (slowest {slowest:.2f}s) and starts nothing")
    # A start nobody asked for (a session's call that found Spine just gone) can still be on its way when Stop is pressed.
    late = subprocess.Popen([str(EXE), "--background", "--unless-stopped"], env=ENV)
    for _ in range(50):
        if late.poll() is not None or up():
            break
        time.sleep(0.1)
    check(late.poll() is not None and not up(), "a start that nobody asked for does not undo a Stop")
    c.call("service", action="start")
    check(up(), "and start brings it back")
    cli("--allow", str(PROJ))
    python = subprocess.run([sys.executable, str(ROOT / "check.py"), "trust", "--in", str(PROJ)], env=ENV, capture_output=True)

    # ---- 3. forty waits open at once -----------------------------------------------------------------------------------
    started, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False)
    run = started["run"]
    waiters = [Connector() for _ in range(10)]
    answers = []

    def wait_long(conn):
        for _ in range(4):
            answers.append(conn.call("run_wait", run=run, seconds=25)[0].get("woke"))

    threads = [threading.Thread(target=wait_long, args=(w,)) for w in waiters]
    [t.start() for t in threads]
    time.sleep(4)
    slowest, bad = 0.0, 0
    for _ in range(5):
        began = time.time()
        h = health(timeout=5)
        slowest = max(slowest, time.time() - began)
        bad += 0 if h else 1
        time.sleep(0.3)
    began = time.time()
    status, _ = c.call("service", action="status")
    check(bad == 0 and slowest < 2.0 and status.get("up"), f"with 40 waits open Spine still answers (slowest {slowest:.2f}s, status {c.took:.2f}s)")
    began = time.time()
    stopped, _ = c.call("service", action="stop", force=True)
    check(stopped.get("ok") and not up() and time.time() - began < 15, f"and a stop still works with them open ({time.time() - began:.1f}s)")
    [t.join(timeout=120) for t in threads]
    check(not any(t.is_alive() for t in threads), "every waiting call came back after the stop")
    check(all(a in ("timeout", "end", None) for a in answers), f"with a plain answer ({sorted(set(map(str, answers)))})")
    [w.close() for w in waiters]
    c.call("service", action="start")
    c.call("run_stop", run=run)

    # ---- 4. a flood of output ------------------------------------------------------------------------------------------
    flood, _ = c.call("run_start", folder=str(PROJ), profile="flood", window=WINDOWS, title="Noisy build", job="Flooding the log")
    check(flood.get("ok"), "a very noisy build starts")
    worst_health = worst_tasks = 0.0
    fails = 0
    end = time.time() + 40
    seen_end = False
    while time.time() < end and not seen_end:
        began = time.time()
        h = health(timeout=8)
        worst_health = max(worst_health, time.time() - began)
        fails += 0 if h else 1
        got, _ = c.call("tasks", run=flood["run"])
        worst_tasks = max(worst_tasks, c.took)
        seen_end = got.get("state") in ("passed", "failed", "ended", "unsure")
        time.sleep(0.5)
    check(fails == 0 and worst_health < 3.0, f"Spine answers while a log floods in (slowest health {worst_health:.2f}s, tasks {worst_tasks:.2f}s)")
    check(seen_end, "and the noisy run is seen to the end")
    if WINDOWS:
        import ctypes
        user32 = ctypes.windll.user32
        hwnds = []

        @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
        def each(hwnd, _):
            name = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(hwnd, name, 64)
            if name.value == "SpineWindow":
                hwnds.append(hwnd)
            return True

        user32.EnumWindows(each, 0)
        slow = 0.0
        for hwnd in hwnds:
            began = time.time()
            ok = user32.SendMessageTimeoutW(hwnd, 0, 0, 0, 2, 3000, None)  # SMTO_ABORTIFHUNG
            slow = max(slow, time.time() - began)
            check(ok != 0, "a window answers Windows within 3 seconds")
        check(hwnds, "there was a window to ask")
        # A side copy on its own port leaves windows open when it stops (they are not the everyday ones): close ours.
        c.call("window", action="close", target=flood["run"])

    # ---- 5. stop, start, restart, again and again, with calls from other threads -------------------------------------
    c.call("service", action="start")
    errors, stop_all = [], threading.Event()

    def noise(conn):
        while not stop_all.is_set():
            for name, args in (("tasks", {}), ("service", {"action": "status"}), ("build_status", {})):
                began = time.time()
                try:
                    conn.call(name, **args)
                except Exception as e:
                    errors.append(repr(e))
                    return
                if time.time() - began > 30:
                    errors.append(f"{name} took {time.time() - began:.0f}s")

    noisy = [Connector() for _ in range(3)]
    threads = [threading.Thread(target=noise, args=(n,), daemon=True) for n in noisy]
    [t.start() for t in threads]
    longest = 0.0
    for i in range(12):
        c.call("run_start", folder=str(PROJ), profile="slow", window=False, request_id=f"r{i % 3}")
        for action in ("restart", "stop", "start"):
            began = time.time()
            said, _ = c.call("service", action=action, force=True)
            took = time.time() - began
            longest = max(longest, took)
            if not said.get("ok"):
                errors.append(f"round {i} {action}: {said}")
            elif action == "stop":
                time.sleep(0.7)
                if up():
                    errors.append(f"round {i}: Spine came back by itself after a stop")
        time.sleep(0.2)
    stop_all.set()
    [t.join(timeout=60) for t in threads]
    check(not errors, f"12 rounds of restart, stop and start under load: no failure, none stuck ({errors[:2]})")
    check(longest < 20, f"the slowest of them took {longest:.1f}s")
    check(not any(t.is_alive() for t in threads), "no caller was left hanging")
    [n.close() for n in noisy]

    # ---- 6. nothing left ---------------------------------------------------------------------------------------------
    # A forced stop leaves runs going (unwatched) by design; a test cleans up its own.
    for entry in c.call("tasks")[0].get("started", []):
        if entry.get("alive"):
            c.call("run_stop", run=entry["run"])
    c.call("service", action="stop", force=True)
    c.close()
    cli("--stop")
    time.sleep(1.5)
    sweep_first = leftovers()
    check(not up(), "Spine is stopped at the end")
    return sweep_first


try:
    extra = main()
    time.sleep(1)
    left = leftovers()
    if left:
        print("left behind:", subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -in @(" + ",".join(map(str, left)) + ") } | Select ProcessId,Name,CommandLine | Format-List | Out-String -Width 250"], capture_output=True, text=True).stdout)
    check(not left, f"nothing of this test is left running ({len(left)} left)")
except Exception as error:
    import traceback
    traceback.print_exc()
    failures.append(f"crashed: {error}")
finally:
    subprocess.run([str(EXE), "--stop"], env=ENV, capture_output=True, timeout=60)
    sweep()
    time.sleep(0.5)
    shutil.rmtree(work, ignore_errors=True)
print(f"\n{len(failures)} failed" if failures else "\nall passed")
sys.exit(1 if failures else 0)
