# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Spine 0.9.2's harness fixes, end to end on a throwaway data folder and port: the real `spine.exe --mcp` over stdio,
a real monitor, real runs through check.py.  The installed Spine is not touched.

  python tools/harness_test.py [spine.exe]

A retry after a lost reply, helpers that must not escape a run, a stop or status answered while a wait is pending,
and the work-folder approval.  Exit code 0 only if every check passed.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = Path(next((a for a in sys.argv[1:] if not a.startswith("--")), ROOT / "target" / "release" / "spine.exe")).resolve()
WINDOWS = "--windows" in sys.argv
TAG = "tag" + os.urandom(4).hex()
PORT = "8795"
work = Path(tempfile.mkdtemp(prefix="spine-harness-"))
DATA = work / "data"
PROJ = work / "proj"
OTHER = work / "other"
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
    """`spine --mcp` as a client sees it.  Calls can be in flight at the same time: answers are matched by id."""

    def __init__(self, exe=EXE, env=None):
        import threading
        self.p = subprocess.Popen([str(exe), "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, env=env or ENV, text=True, encoding="utf-8")
        self.n = 0
        self.answers = {}
        self.arrived = threading.Condition()
        threading.Thread(target=self._read, daemon=True).start()
        self.rpc("initialize", {"protocolVersion": "2024-11-05"})

    def _read(self):
        for line in self.p.stdout:
            try:
                message = json.loads(line)
            except ValueError:
                continue
            with self.arrived:
                self.answers[message["id"]] = message
                self.arrived.notify_all()

    def send(self, method, params=None):
        self.n += 1
        number = self.n
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        return number

    def take(self, number, within=120):
        end = time.time() + within
        with self.arrived:
            while number not in self.answers:
                if time.time() > end:
                    return None
                self.arrived.wait(0.2)
            return self.answers.pop(number)

    def has_answer(self, number):
        with self.arrived:
            return number in self.answers

    def rpc(self, method, params=None):
        return self.take(self.send(method, params))["result"]

    def parse(self, got):
        text = got["content"][0]["text"]
        try:
            return json.loads(text), got["isError"]
        except ValueError:
            return {"text": text}, got["isError"]

    def start(self, name, **args):
        return self.send("tools/call", {"name": name, "arguments": args})

    def call(self, name, **args):
        began = time.time()
        got = self.rpc("tools/call", {"name": name, "arguments": args})
        self.took = time.time() - began
        return self.parse(got)

    def close(self):
        self.p.stdin.close()
        self.p.wait(timeout=10)


def cli(*args):
    done = subprocess.run([str(EXE), *args], env=ENV, capture_output=True, text=True, encoding="utf-8", timeout=30)
    return done.stdout.strip()


def python_check(*args):
    return subprocess.run([sys.executable, str(ROOT / "check.py"), *args], env=ENV, capture_output=True, text=True,
                          encoding="utf-8", timeout=60)


def spine_windows():
    """(left, top, title) of every open window of class SpineWindow."""
    import ctypes
    from ctypes import wintypes
    found = []
    user32 = ctypes.windll.user32

    @ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    def each(hwnd, _):
        name = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, name, 64)
        if name.value == "SpineWindow":
            rect = wintypes.RECT()
            user32.GetWindowRect(hwnd, ctypes.byref(rect))
            title = ctypes.create_unicode_buffer(200)
            user32.GetWindowTextW(hwnd, title, 200)
            found.append((rect.left, rect.top, title.value))
        return True

    user32.EnumWindows(each, 0)
    return found


def tagged():
    """Processes of this test: sleepers with its tag, wrappers working in its folder, windows of the built program."""
    script = ("Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and ($_.CommandLine -like '*" + TAG + "*' "
              "-or $_.CommandLine -like '*" + work.name + "*') } | ForEach-Object { $_.ProcessId }")
    out = subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True).stdout
    return [int(x) for x in out.split()]


def sweep():
    """Ends what this test started, so one failing run leaves nothing behind."""
    script = ("Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -ne $PID -and ($_.CommandLine -like '*" + TAG + "*' "
              "-or $_.CommandLine -like '*" + work.name + "*' -or ($_.ExecutablePath -eq '" + str(EXE) + "' -and $_.CommandLine -like '*--window*')) } "
              "| ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }")
    subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True)


def urlget(path):
    try:
        import urllib.request
        return json.load(urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{PORT}{path}", timeout=3))
    except Exception as e:
        return repr(e)


def up():
    try:
        import urllib.request
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        return json.load(opener.open(f"http://127.0.0.1:{PORT}/health", timeout=2)).get("app") == "spine"
    except (OSError, ValueError):
        return False


def py(code):
    return f'python -c "{code}"'




def alive(pid):
    import ctypes
    handle = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)
    if not handle:
        return False
    code = ctypes.c_ulong()
    ctypes.windll.kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
    ctypes.windll.kernel32.CloseHandle(handle)
    return code.value == 259


def read_pids(prefix):
    return [int(p.read_text()) for p in sorted(work.glob(prefix + "*.pid"))]


def main():
    PROJ.mkdir(parents=True)
    DATA.mkdir()
    rules = {"full": py("print('hello from the project')"),
             "commands": {"slow": py(f"import time; time.sleep(120)  # {TAG}")}}
    (PROJ / ".spine.json").write_text(json.dumps(rules), "utf-8")
    c = Connector()
    check("Allowed" in cli("--allow", str(PROJ), "--any-command"), "the person allows the folder, raw commands too")
    python_check("trust", "--in", str(PROJ))
    said, _ = c.call("service", action="start")
    check(said["ok"] and up(), "Spine started")

    # ---- a retry after a lost reply ----------------------------------------------------------------------------------------
    fast = [sys.executable, "-c", f"print('quick')  # {TAG}"]
    first, err = c.call("run_start", folder=str(PROJ), command=fast, request_id="lost-1", window=False)
    check(not err and first["ok"] and first.get("already") is not True, "the first start is a new run")
    ended, _ = c.call("run_wait", run=first["run"], seconds=60)
    check(ended["state"] == "passed", f"the run ended ({ended.get('state')})")
    again, err = c.call("run_start", folder=str(PROJ), command=fast, request_id="lost-1", window=False)
    check(not err and again["run"] == first["run"] and again.get("already") is True,
          "the reply was lost, the run had ended: the same request gives back the original run")
    other, err = c.call("run_start", folder=str(PROJ), command=[sys.executable, "-c", f"print('other')  # {TAG}"],
                        request_id="lost-1", window=False)
    check(err and other["error"] == "request_id_reused" and "hint" in other, "the same id for another request is refused")
    fresh, err = c.call("run_start", folder=str(PROJ), command=fast, request_id="lost-2", window=False)
    check(not err and fresh["run"] != first["run"], "a new id is a deliberate rerun")
    c.call("run_wait", run=fresh["run"], seconds=60)
    for _ in range(20):                      # the wrappers of the runs above may still be finishing up
        said, _ = c.call("service", action="restart")
        if said.get("ok"):
            break
        time.sleep(1)
    check(said["ok"] and up(), f"Spine restarts ({said})")
    after, err = c.call("run_start", folder=str(PROJ), command=fast, request_id="lost-1", window=False)
    check(not err and after["run"] == first["run"], "and after the restart the same request still gives back the original run")
    tools = c.rpc("tools/list")["tools"]
    start_tool = next(t for t in tools if t["name"] == "run_start")
    check(start_tool["annotations"]["idempotentHint"] is False and "Not safe to repeat" in start_tool["description"],
          "run_start no longer says it is safe to repeat")
    check(all(t["annotations"].get("idempotentHint", True) for t in tools if t["name"] in ("run_stop", "label", "window")),
          "the ones that really are safe to repeat still say so")

    # ---- helpers cannot escape their run ----------------------------------------------------------------------------------------
    unrelated = subprocess.Popen([sys.executable, "-c", f"import time; time.sleep(120)  # {TAG}-server"])
    sleeper = f"import time; time.sleep(120)  # {TAG}-helper"
    script = (
        "import subprocess, sys, pathlib\n"
        f"work = pathlib.Path({str(work)!r})\n"
        "def helper(name, args, **kw):\n"
        "    p = subprocess.Popen(args, **kw)\n"
        "    (work / (name + '.pid')).write_text(str(p.pid))\n"
        f"helper('helperA', [sys.executable, '-c', {sleeper!r}])\n"                       # in the first instant
        f"helper('helperB', 'start /b \"\" \"' + sys.executable + '\" -c \"{sleeper}\"', shell=True)\n"   # a plain start /b
        "print('main done')\n")
    said, err = c.call("run_start", folder=str(PROJ), command=[sys.executable, "-c", script], window=False)
    check(not err and said["ok"], "a command that starts helpers runs")
    done, _ = c.call("run_wait", run=said["run"], seconds=60, until="end")
    check(done["state"] == "passed", f"it passed ({done.get('state')})")
    time.sleep(1.5)
    pids = read_pids("helper")
    check(len(pids) == 2 and not any(alive(p) for p in pids), f"both helpers ended with their run ({pids})")
    check(alive(unrelated.pid), "a server nobody started through Spine is still running")
    unrelated.kill()

    # ---- a stop and a status answer while a wait is pending ---------------------------------------------------------------------
    said, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False)
    slow = said["run"]
    time.sleep(1)
    began = time.time()
    waiting = c.start("run_wait", run=slow, seconds=30, until="end")
    time.sleep(1)
    said, _ = c.call("service", action="status")
    check(said["up"] and c.took < 3, f"status answered in {c.took:.1f}s while a wait is pending")
    said, _ = c.call("tasks")
    check(said["ok"] and c.took < 3, f"tasks answered in {c.took:.1f}s while a wait is pending")
    check(not c.has_answer(waiting), "and the wait is still pending")
    said, _ = c.call("run_stop", run=slow)
    check(said["ok"] and said["result"] == "stopped" and time.time() - began < 25, f"stop answered during the wait ({said.get('result')}, {time.time() - began:.1f}s in)")
    got = c.take(waiting, 30)
    ended, _ = c.parse(got["result"]) if got else ({}, False)
    check(ended.get("state") == "cancelled" and time.time() - began < 25, f"the wait itself ended when the run did ({ended.get('state')})")

    c.call("service", action="stop", force=True)
    time.sleep(1.0)
    check(not up(), "everything ends with Spine stopped")
    c.close()


try:
    main()
except Exception as error:  # a crash is a failure, with the reason
    import traceback
    traceback.print_exc()
    failures.append(f"crashed: {error}")
finally:
    subprocess.run([str(EXE), "--stop"], env=ENV, capture_output=True, timeout=30)
    sweep()
    time.sleep(0.5)
    if not os.environ.get("SPINE_TEST_KEEP"):
        shutil.rmtree(work, ignore_errors=True)
    else:
        print("kept", work)
print(f"\n{len(failures)} failed" if failures else "\nall passed")
sys.exit(1 if failures else 0)
