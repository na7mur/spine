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

    # ---- abandoned waits cannot take every place ------------------------------------------------------------------------
    said, _ = c.call("run_start", folder=str(PROJ), profile="slow", window=False, request_id="many-waits")
    many = said["run"]
    pending = [c.start("run_wait", run=many, seconds=60, until="end") for _ in range(9)]
    time.sleep(1.5)
    refused = [n for n in pending if c.has_answer(n)]
    check(len(refused) == 1, f"the ninth wait is turned away at once ({len(refused)} answered early)")
    if refused:
        got, _ = c.parse(c.take(refused[0], 5)["result"])
        check(got.get("error") == "busy" and "hint" in got, "and told to wait for one to finish")
    said, _ = c.call("service", action="status")
    check(said["up"] and c.took < 3, "while a status question still gets through")
    said, _ = c.call("run_stop", run=many)
    check(said["ok"] and said["result"] == "stopped", "and so does a stop")
    for n in pending:
        if n not in refused:
            c.take(n, 30)

    # ---- a work folder, approved once for the project --------------------------------------------------------------------------
    repo, trees, away = work / "wt-proj", work / "wt-trees", work / "wt-away"
    for d in (repo, trees, away):
        d.mkdir()

    def git(*args, folder=repo):
        return subprocess.run(["git", "-C", str(folder), "-c", "user.name=t", "-c", "user.email=t@example.com", *args],
                              capture_output=True, text=True)

    git("init", "-q")
    git("config", "core.autocrlf", "true")                    # a worktree may get the same file with CRLF line ends
    (repo / ".spine.json").write_text(json.dumps({"full": py("print('from a worktree')"), "commands": {"lint": py("print('lint')")}}) + "\n", "utf-8")
    git("add", "-A")
    git("commit", "-qm", "x")
    check("Allowed" in cli("--allow", str(repo), "--any-command", "--worktrees", str(trees)), "the person approves the project and its work folder once")
    check(str(trees.resolve()) in cli("--allowed"), "--allowed lists the work folder")
    python_check("trust", "--in", str(repo))

    def start_in(folder, **kw):
        return c.call("run_start", folder=str(folder), profile=kw.pop("profile", "full"), window=False, **kw)

    git("worktree", "add", "-q", "-b", "a", str(trees / "a"))
    said, err = start_in(trees / "a")
    check(not err and said["ok"], f"a new worktree inside the work folder runs, with no further question ({said})")
    done, _ = c.call("run_wait", run=said["run"], seconds=60, until="end")
    check(done["state"] == "passed", f"and passes ({done.get('state')})")
    git("worktree", "add", "-q", "-b", "b", str(trees / "b"))
    said, err = start_in(trees / "b")
    check(not err and said["ok"], "and so does the next one")
    c.call("run_wait", run=said["run"], seconds=60, until="end")
    said, err = c.call("run_start", folder=str(trees / "a"), command=[sys.executable, "-c", "print(1)"], window=False)
    check(err and said["error"] == "raw_command_not_allowed", "a raw command never runs in a worktree, though the project allows it")
    said, err = c.call("run_start", folder=str(repo), command=[sys.executable, "-c", "print(1)"], window=False)
    check(not err and said["ok"], "while in the project folder itself it still does")
    c.call("run_wait", run=said["run"], seconds=60, until="end")
    git("worktree", "add", "-q", "-b", "c", str(away / "c"))
    said, err = start_in(away / "c")
    check(err and said["error"] == "worktree_not_approved" and "--worktrees" in said["hint"], "a worktree outside the work folder is refused, and the answer names the approval that would fix it")
    check(str(away) not in json.dumps(said) and str(repo) not in json.dumps(said), "the refusal does not echo any path")
    said, err = start_in(trees / "a" / ".." / ".." / "wt-away" / "c")
    check(err and said["error"] == "worktree_not_approved", "a path with .. does not climb out of the work folder")
    link = trees / "sneaky"
    subprocess.run(["cmd", "/C", "mklink", "/J", str(link), str(away / "c")], capture_output=True)
    said, err = start_in(link)
    check(err and said["error"] in ("worktree_not_approved", "worktree_not_verified"), f"a junction inside the work folder that leads out is refused ({said.get('error')})")
    subprocess.run(["cmd", "/C", "rmdir", str(link)], capture_output=True)
    plain_dir = trees / "plain"
    plain_dir.mkdir()
    (plain_dir / ".spine.json").write_text((repo / ".spine.json").read_text("utf-8"), "utf-8")
    said, err = start_in(plain_dir)
    check(err and said["error"] == "worktree_not_verified", "a plain folder in the work folder is not a worktree")
    git("worktree", "remove", "--force", str(trees / "b"))
    (trees / "b").mkdir()
    (trees / "b" / ".spine.json").write_text((repo / ".spine.json").read_text("utf-8"), "utf-8")
    said, err = start_in(trees / "b")
    check(err and said["error"] == "worktree_not_verified", "a worktree replaced by another folder is refused")
    (trees / "a" / ".spine.json").write_text(json.dumps({"full": py("print('changed')"), "commands": {"lint": py("print('changed')")}}) + "\n", "utf-8")
    said, err = start_in(trees / "a", profile="lint")
    check(err and said["error"] == "untrusted_profile" and "spine --trust" in said["hint"], "a changed .spine.json needs fresh approval, and the answer says how")
    said, err = c.call("run_start", folder=str(trees / "a"), profile="nope", window=False)
    check(err, "an unknown name is still refused there")
    check("Trusted" in cli("--trust", str(trees / "a")), "spine --trust says yes to this version of the file")
    said, err = start_in(trees / "a", profile="lint")
    check(not err and said["ok"], f"and then it runs ({said})")
    cli("--disallow", str(repo))
    said, err = start_in(trees / "a")
    check(err and said["error"] == "folder_not_allowed", "taking the project off the list takes its work folder with it")

    # ---- the connector and the monitor agree on a version -------------------------------------------------------------------
    import http.server
    import threading
    fake_says = {}

    class Fake(http.server.BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def reply(self, body):
            data = json.dumps(body).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/health":
                self.reply({"ok": True, "app": "spine", "version": "9.9.9", "uptime": 5, **fake_says})
            elif path == "/tasks":
                self.reply({"ok": True, "tasks": [], "started": []})
            else:
                self.reply({})

        def do_POST(self):
            path = self.path.split("?")[0]
            if path == "/run/start":
                self.reply({"ok": True, "run": "0123456789abcdef", "state": "starting"})
            elif path == "/run/stop":
                self.reply({"ok": True, "run": "0123456789abcdef", "result": "stopped"})
            else:
                self.reply({"ok": True})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 8796), Fake)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    other = work / "other-data"
    other.mkdir()
    fake_env = dict(ENV, SPINE_PORT="8796", SPINE_DATA=str(other))
    old_client = Connector(env=fake_env)
    for says, what, can_start, level in (
            ({"control": 2, "control_min": 1}, "a monitor of this version", True, 2),
            ({"control": 1}, "an older monitor that says only its own level", True, 1),
            ({"control": 3, "control_min": 1}, "a newer monitor that still speaks ours", True, 2)):
        fake_says.clear()
        fake_says.update(says)
        said, err = old_client.call("run_start", folder=str(PROJ), profile="full", request_id="v", window=False)
        check(not err and said["ok"] and said["retry_safe"] is (level >= 2), f"{what}: a start goes through, retry_safe says {said.get('retry_safe')}")
        said, _ = old_client.call("tasks")
        check(said["ok"] and said["speaks"] == level, f"{what}: they speak version {said.get('speaks')}")
    for says, what, code in (({"control": 5, "control_min": 4}, "a monitor that no longer speaks any version of ours", "connector_old"),
                             ({"control": 0}, "a monitor from before the control tools", "update_needed")):
        fake_says.clear()
        fake_says.update(says)
        said, err = old_client.call("run_start", folder=str(PROJ), profile="full", window=False)
        check(err and said["error"] == code and "hint" in said, f"{what}: starting is refused as {said.get('error')}")
        said, err = old_client.call("tasks")
        check(not err and said["ok"], "reading still works")
        said, err = old_client.call("run_stop", run="0123456789abcdef")
        check(not err and said["ok"], "and so does stopping")
        said, err = old_client.call("label", run="0123456789abcdef", title="x")
        check(err and said["error"] == code, "but not changing things")
    old_client.close()
    server.shutdown()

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
