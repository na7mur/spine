# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The control tools, end to end, on a throwaway data folder and port: the real `spine.exe --mcp` over stdio, a real
monitor, real runs through check.py.  The installed Spine is not touched.

  python tools/control_test.py [spine.exe] [--windows]

--windows also opens, raises and closes a real window (it appears on screen for a moment).
Exit code 0 only if every check passed.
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
PORT = "8794"
work = Path(tempfile.mkdtemp(prefix="spine-control-"))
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
    """`spine --mcp` as a client sees it."""

    def __init__(self, exe=EXE):
        self.p = subprocess.Popen([str(exe), "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, env=ENV, text=True, encoding="utf-8")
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
        text = got["content"][0]["text"]
        try:
            return json.loads(text), got["isError"]
        except ValueError:
            return {"text": text}, got["isError"]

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


def main():
    PROJ.mkdir(parents=True)
    OTHER.mkdir()
    DATA.mkdir()
    rules = {"full": py("print('hello from the project')"),
             "commands": {"fail": py("import sys; print('boom: it broke'); sys.exit(1)"),
                          "slow": py(f"import time; time.sleep(120)  # {TAG}")}}
    (PROJ / ".spine.json").write_text(json.dumps(rules), "utf-8")
    c = Connector()

    # ---- the tool list -------------------------------------------------------------------------------------------
    names = [t["name"] for t in c.rpc("tools/list")["tools"]]
    check(len(names) == 19 and len(set(names)) == 19, "19 tools, the old twelve and seven new")
    for old in ("build_status", "wait_for_first_error", "latest_failure", "affected_plan", "watch_log"):
        check(old in names, f"{old} is still there")
    stop_tool = next(t for t in c.rpc("tools/list")["tools"] if t["name"] == "service")
    check(stop_tool["annotations"]["destructiveHint"] is True and stop_tool["annotations"]["readOnlyHint"] is False,
          "service says it can end things")

    # ---- the service, from nothing ---------------------------------------------------------------------------------
    check(not up(), "the monitor is not running to begin with")
    said, err = c.call("service", action="status")
    check(said["up"] is False and not err and not up(), "status when down says so and starts nothing")
    said, err = c.call("service", action="stop")
    check(said["ok"] and said.get("already"), "stop when down is fine")
    said, err = c.call("tasks")
    check(err and said["error"] == "stopped" and not up(), "after a stop, reading does not start Spine again")
    said, err = c.call("build_status")
    check(err and said["error"] == "stopped" and not up(), "the old reading tools do not bring it back either")
    said, err = c.call("service", action="start")
    check(said["ok"] and said["up"] and said["started"] and up(), "start works when it was stopped")
    check(c.took < 12, f"start answered in {c.took:.1f}s")
    said, _ = c.call("service", action="start")
    check(said["ok"] and said["already"], "start twice is fine")
    said, _ = c.call("service", action="status")
    check(said["up"] and said["control"] >= 2 and said["version"], "status says up, version and control level")
    check(c.took < 1.0, f"status in {c.took * 1000:.0f} ms")
    said, _ = c.call("tasks")
    check(said["ok"] and said["tasks"] == [] and c.took < 1.0, f"tasks, empty, in {c.took * 1000:.0f} ms")

    # ---- who may start what -------------------------------------------------------------------------------------------
    said, err = c.call("run_start", folder=str(PROJ), profile="full")
    check(err and said["error"] == "folder_not_allowed" and "hint" in said, "a folder nobody allowed is refused, with what to do")
    check(str(PROJ) not in json.dumps(said), "the refusal does not echo the path")
    check("Allowed" in cli("--allow", str(PROJ)), "the person allows the folder from the command line")
    check(str(PROJ.resolve()) in cli("--allowed"), "--allowed lists it")
    said, err = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(err and said["error"] == "untrusted_profile", "a rule file nobody trusted does not run")
    python_check("trust", "--in", str(PROJ))
    said, err = c.call("run_start", folder=str(PROJ / ".." / "other"), profile="full", window=False)
    check(err and said["error"] == "folder_not_allowed", "..\\ cannot climb out of an allowed folder")
    said, err = c.call("run_start", folder=str(PROJ), command=["cmd", "/c", "echo hi"], window=False)
    check(err and said["error"] == "raw_command_not_allowed", "a raw command needs its own yes")
    said, err = c.call("run_start", folder=str(PROJ), profile="nope", window=False)
    check(err and said["error"] == "no_such_profile", "an unknown profile name is refused")
    said, err = c.call("run_start", folder=str(PROJ), profile="a b; c", window=False)
    check(err and said["error"] == "bad_profile", "a profile name with odd characters is refused")
    said, err = c.call("run_start", folder=str(PROJ), profile="full", command=["x"], window=False)
    check(err and said["error"] == "give_a_profile_or_a_command", "both a profile and a command is refused")
    said, err = c.call("run_start", folder=str(work / "nothere"), profile="full", window=False)
    check(err and said["error"] == "no_such_folder", "a folder that is not there is refused")
    said, err = c.call("run_start", folder=r"\\server\share\x", profile="full", window=False)
    check(err and said["error"] in ("bad_folder", "no_such_folder"), "a network path is refused")

    # ---- a run that passes ------------------------------------------------------------------------------------------------
    began = time.time()
    said, err = c.call("run_start", folder=str(PROJ), profile="full", title="Fix login bug", job="Running tests", window=False)
    check(not err and said["ok"] and len(said["run"]) == 16 and said["state"] == "starting", "run_start returns a run id")
    check(time.time() - began < 3.0, f"run_start took {time.time() - began:.2f}s")
    run = said["run"]
    said, err = c.call("run_wait", run=run, seconds=60)
    check(not err and said["state"] == "passed" and said["woke"] == "end" and said["exit"] == 0,
          f"run_wait returned the pass ({said.get('state')}, woke {said.get('woke')})")
    check(len(json.dumps(said)) < 600, f"the pass summary is {len(json.dumps(said))} bytes")
    said, _ = c.call("run_wait", run=run, seconds=5)
    check(said["state"] == "passed", "waiting on a finished run answers at once")
    check(c.took < 1.0, f"in {c.took * 1000:.0f} ms")

    # ---- a run that fails ------------------------------------------------------------------------------------------------
    said, _ = c.call("run_start", folder=str(PROJ), profile="fail", window=False)
    bad = said.get("run", "0123456789abcdef")
    if "run" not in said:
        print("start fail:", said)
    said, err = c.call("run_wait", run=bad, seconds=60)
    check(c.took < 12, f"the failing run was reported in {c.took:.1f}s, not held back by its own notification")
    check(said["state"] == "failed" and said["woke"] in ("error", "end"), f"a failing run is reported ({said.get('state')}, {said.get('woke')})")
    check("boom" in json.dumps(said), "its first error says what broke")
    check(len(json.dumps(said)) < 1500, f"the failure summary is {len(json.dumps(said))} bytes")

    # ---- the same thing twice, caps, stopping ------------------------------------------------------------------------------
    said, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False)
    slow = said["run"]
    again, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False)
    check(again["run"] == slow and again.get("already") is True, "asking for the same run again returns the same run")
    again, _ = c.call("run_start", folder=str(PROJ).upper(), profile="slow", window=False)
    check(again["run"] == slow, "spelled in capitals it is still the same run")
    said, _ = c.call("run_wait", run=slow, seconds=2)
    check(said["state"] in ("running", "starting") and said["woke"] == "timeout" and 1.5 < c.took < 6, f"wait times out as asked ({c.took:.1f}s)")
    said, _ = c.call("run_wait", run=slow, seconds=1)
    check(said["woke"] == "timeout", "and can be asked again")
    said, _ = c.call("tasks", run=slow)
    check(said["ok"] and said["state"] in ("running", "starting"), "tasks(run) says it is going")
    # three at once is the most
    (PROJ / "a").mkdir(exist_ok=True)
    for name in ("a", "b"):
        rules["commands"][f"s{name}"] = py(f"import time; time.sleep(120)  # {TAG}{name}")
    (PROJ / ".spine.json").write_text(json.dumps(rules), "utf-8")
    python_check("trust", "--in", str(PROJ))
    a, _ = c.call("run_start", folder=str(PROJ), profile="sa", window=False)
    b, _ = c.call("run_start", folder=str(PROJ), profile="sb", window=False)
    check(a["ok"] and b["ok"], "three runs at once are fine")
    d, err = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(err and d["error"] == "too_many_runs", "a fourth is refused")
    said, _ = c.call("service", action="stop")
    check(said["ok"] is False and said["error"] == "busy" and said["runs"] >= 1, "stop refuses while runs are going")
    check(up(), "and Spine is still up")
    for r in (a["run"], b["run"]):
        c.call("run_stop", run=r)
    said, _ = c.call("run_stop", run=slow)
    check(said["ok"] and said["result"] == "stopped", "run_stop ends a run")
    check(c.took < 5, f"in {c.took:.1f}s")
    said, _ = c.call("run_stop", run=slow)
    check(said["ok"] and said["result"] == "not_running", "stopping it again is fine")
    said, err = c.call("run_stop", run="0123456789abcdef")
    check(err and said["error"] == "unknown_run", "an unknown run id is said plainly")
    said, _ = c.call("run_wait", run=slow, seconds=10)
    check(said["state"] == "cancelled", "a stopped run reads as cancelled")
    said, err = c.call("run_wait", run="0123456789abcdef", seconds=1)
    check(err and said["state"] == "unknown", "waiting on a run nobody knows ends at once")
    time.sleep(1)
    left = tagged()
    if left:
        print(subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -in @(" + ",".join(map(str, left)) + ") } | Select ProcessId,ParentProcessId,Name,CommandLine | Format-List | Out-String -Width 250; Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -in (Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -in @(" + ",".join(map(str, left)) + ") }).ParentProcessId } | Select ProcessId,Name,CommandLine | Format-List | Out-String -Width 250"], capture_output=True, text=True).stdout)
    check(not left, f"no stray process of the stopped runs ({len(left)} left)")

    # ---- raw commands, only where allowed ---------------------------------------------------------------------------------
    cli("--allow", str(PROJ), "--any-command")
    said, err = c.call("run_start", folder=str(PROJ), command=[sys.executable, "-c", "print('raw ok')"], window=False)
    check(not err and said["ok"], "a raw command runs in a folder that allows it")
    said, _ = c.call("run_wait", run=said["run"], seconds=60)
    check(said["state"] == "passed", "and passes")
    # Stop asks first: a command that cleans up when asked to end gets to, and is then reported as stopped.
    marker = work / "cleaned-up"
    gentle = ("import signal, sys, time, pathlib\n"
              "def bye(*a):\n    pathlib.Path(sys.argv[1]).write_text('cleaned')\n    sys.exit(0)\n"
              "signal.signal(signal.SIGBREAK, bye)\nprint('ready', flush=True)\n"
              f"while True:  # {TAG}gentle (short sleeps: Python runs a signal handler between bytecodes, not inside one long sleep)\n    time.sleep(0.1)\n")
    said, err = c.call("run_start", folder=str(PROJ), command=[sys.executable, "-c", gentle, str(marker)], window=False)
    check(not err and said["ok"], "a command that handles Ctrl+Break starts")
    gentle_run = said["run"]
    time.sleep(3)
    said, _ = c.call("run_stop", run=gentle_run)
    check(said["ok"] and said["result"] == "stopped" and c.took < 6, f"it is stopped in {c.took:.1f}s")
    check(marker.exists(), "and it was asked first: it cleaned up before it ended")
    said, _ = c.call("run_wait", run=gentle_run, seconds=10)
    check(said["state"] == "cancelled", "a stopped run still reads as cancelled")
    time.sleep(3)                                              # time for the monitor to read the run's last words
    told = (DATA / "incidents.jsonl").read_text("utf-8")       # there: an earlier run failed for real
    check(gentle_run not in told and bad in told, "a run stopped on request is not reported as a problem")
    cli("--disallow", str(PROJ))
    said, err = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(err and said["error"] == "folder_not_allowed", "taking the folder off the list takes effect at once")
    cli("--allow", str(PROJ))

    # ---- stop, restart, and what survives --------------------------------------------------------------------------------
    said, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False)
    keep = said["run"]
    said, _ = c.call("service", action="restart", force=True)
    check(said["ok"] and said["up"] and up(), f"restart (forced) brings it back ({said})")
    said, _ = c.call("tasks", run=keep)
    check(said["state"] in ("running", "starting", "lost"), f"the run survived the restart ({said.get('state')})")
    said, _ = c.call("run_stop", run=keep)
    check(said["ok"] and said["result"] == "stopped", "and can still be stopped afterwards")
    said, _ = c.call("service", action="stop")
    if not (said["ok"] and not said["up"] and not up()):
        print("STOPFAIL", said, c.took, c.call("tasks")[0], urlget("/runs"))
    check(said["ok"] and not said["up"] and not up(), "stop stops it")
    said, _ = c.call("service", action="stop")
    check(said["ok"] and said["already"], "twice is fine")
    said, err = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(err and said["error"] == "stopped", "run_start with Spine stopped says stopped, and starts nothing")
    check(not up(), "still stopped")
    said, _ = c.call("service", action="start")
    check(said["ok"] and up(), "start again")
    shutil.rmtree(DATA / "control.token", ignore_errors=True)
    (DATA / "control.token").write_text("deadbeef", "utf-8")
    said, err = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(err and said["error"] == "refused", "a connector without the monitor's token is refused")
    c.call("service", action="restart", force=True)
    said, _ = c.call("run_start", folder=str(PROJ), profile="full", window=False)
    check(said["ok"], "after a restart the token is new and the connector reads it again")

    # ---- the monitor refuses outsiders ----------------------------------------------------------------------------------------
    import http.client
    for headers, what in (({}, "no headers"), ({"X-Monitor": "1"}, "X-Monitor only"),
                          ({"X-Monitor": "1", "X-Spine-Control": "wrong"}, "a wrong token"),
                          ({"X-Monitor": "1", "X-Spine-Control": "x", "Origin": "http://evil.example"}, "a web page")):
        h = http.client.HTTPConnection("127.0.0.1", int(PORT), timeout=5)
        h.request("POST", f"/run/start?folder={PROJ}&profile=full", headers=headers)
        r = h.getresponse()
        check(r.status == 403, f"POST /run/start with {what} is refused")
    h = http.client.HTTPConnection("127.0.0.1", int(PORT), timeout=5)
    h.request("GET", "/health", headers={"Host": "evil.example"})
    check(h.getresponse().status == 403, "a request for another host name is refused")

    # ---- windows ----------------------------------------------------------------------------------------------------------------
    said, err = c.call("window", action="open", target="0123456789abcdef")
    check(err and said["ok"] is False, "a window for an unknown run is said plainly")
    said, _ = c.call("label", run="0123456789abcdef", title="x")
    check(said["ok"] is False, "so is a label for one")
    if WINDOWS:
        (DATA / "window-spot.json").write_text('{"x": 300, "y": 200}', "utf-8")
        said, _ = c.call("run_start", folder=str(PROJ), profile="slow", title="Fix login bug", job="Running tests")
        shown = said["run"]
        end = time.time() + 40
        seen = False
        while time.time() < end and not seen:
            got, _ = c.call("tasks")
            seen = any(t["run"] == shown and t["window"] for t in got["tasks"])
            time.sleep(1)
        check(seen, "the window opened by itself when the run started")
        spots = [(x, y) for x, y, name in spine_windows() if "Fix login bug" in name]
        check(spots == [(300, 200)], f"the window opened where the person last left one ({spots})")
        # The person moves it and lets go (Windows says so with WM_EXITSIZEMOVE): that is the new spot.
        import ctypes
        user32 = ctypes.windll.user32
        hwnd = user32.FindWindowW("SpineWindow", next(n for _, _, n in spine_windows() if "Fix login bug" in n))
        user32.SetWindowPos(hwnd, 0, 410, 260, 0, 0, 0x0001 | 0x0004 | 0x0010)
        user32.SendMessageW(hwnd, 0x0232, 0, 0)
        time.sleep(0.5)
        saved = json.loads((DATA / "window-spot.json").read_text("utf-8"))
        check(saved == {"x": 410, "y": 260}, f"moving a window is remembered ({saved})")
        got, _ = c.call("tasks")
        mine = next(t for t in got["tasks"] if t["run"] == shown)
        check(mine["title"] == "Fix login bug \u00b7 Running tests", f"its title is plain words ({mine['title']})")
        said, _ = c.call("label", run=shown, title="Ship 0.8.0", job="Building Spine")
        got, _ = c.call("tasks")
        check(next(t for t in got["tasks"] if t["run"] == shown)["title"] == "Ship 0.8.0 \u00b7 Building Spine", "label renames it")
        said, _ = c.call("window", action="open", target=shown)
        check(said["window"] == "already", "opening an open window does nothing more")
        # Spine restarts (an update, say) and the words before the mark have changed: the window is still found.
        c.call("service", action="restart", force=True)
        c.call("label", run=shown, title="Ship 0.8.0 for real", job="Final checks")
        end = time.time() + 20
        while time.time() < end and not any(t["window"] for t in c.call("tasks")[0].get("tasks", [])):
            time.sleep(1)
        said, _ = c.call("window", action="focus", target=shown)
        check(said["window"] == "raised", f"after a restart the window is still found ({said})")
        said, _ = c.call("window", action="focus", target=shown)
        check(said["window"] == "raised", "focus raises it")
        said, _ = c.call("window", action="close", target=shown)
        check(said["window"] == "closed", "close closes it")
        time.sleep(1.5)
        got, _ = c.call("tasks")
        check(not next(t for t in got["tasks"] if t["run"] == shown)["window"], "and it stays closed")
        said, _ = c.call("window", action="open", target=shown)
        check(said["window"] == "opened", "open brings it back")
        c.call("window", action="close", target=shown)
        c.call("run_stop", run=shown)
        said, _ = c.call("window", action="open", target="main")
        check(said["ok"], "Spine's own window opens")
        time.sleep(1.5)
        said, _ = c.call("window", action="close", target="main")
        check(said["ok"] and said["window"] == "closed", "and closes")

    # An unfinished several-command run is offered for resuming even though the command that ran passed.
    (DATA / "checkpoints.json").write_text(json.dumps({
        "a": {"name": "half", "when": "now", "done": ["1"], "failed": [], "exit": 0, "pending": True},
        "b": {"name": "whole", "when": "now", "done": [], "failed": [], "exit": 0, "pending": False}}), "utf-8")
    said, _ = c.call("resume_plan")
    names = [e["name"] for e in said.get("unfinished", [])]
    check(names == ["half"], f"resume_plan lists an unfinished run that exited 0, and only that ({names})")

    c.call("service", action="stop", force=True)
    time.sleep(1.0)
    if up():
        print(subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'spine.exe' -or $_.Name -like 'python*' } | ForEach-Object { $par = Get-CimInstance Win32_Process -Filter ('ProcessId=' + $_.ParentProcessId); '{0} {1} <- {2} {3} :: {4}' -f $_.ProcessId, $_.Name, $_.ParentProcessId, $par.Name, $_.CommandLine }"], capture_output=True, text=True).stdout[:3000])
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
