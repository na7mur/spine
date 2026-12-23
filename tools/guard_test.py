# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The restart-after-crash guard, end to end: a copy of the built program in a throwaway folder, its own port and data
folder.  The installed Spine is not touched.

  python tools/guard_test.py [spine.exe]

A monitor that is killed comes back by itself; Stop and an uninstall (the program file gone) leave it stopped; a crash
loop is given up on.  Exit code 0 only if every check passed.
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
SOURCE = Path(next((a for a in sys.argv[1:] if not a.startswith("--")), ROOT / "target" / "release" / "spine.exe")).resolve()
PORT = "8797"
work = Path(tempfile.mkdtemp(prefix="spine-guard-"))
inst = work / "inst"
data = work / "data"
inst.mkdir()
data.mkdir()
EXE = inst / "spine.exe"
shutil.copy(SOURCE, EXE)
ENV = dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(data), SPINE_GUARD="1", LOCALAPPDATA=str(work / "local"))
ENV.pop("SPINE_DEMO", None)
ENV.pop("SPINE_NO_GUARD", None)
failures = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok:
        failures.append(what)


def health():
    try:
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        return json.load(opener.open(f"http://127.0.0.1:{PORT}/health", timeout=2))
    except (OSError, ValueError):
        return None


def processes():
    """[(pid, command line)] of every process running a spine.exe from this test's folder."""
    script = ("Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -like '" + str(inst).replace("'", "''") + "*' } "
              "| ForEach-Object { '{0}|{1}' -f $_.ProcessId, $_.CommandLine }")
    out = subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True).stdout
    return [(int(l.split("|", 1)[0]), l.split("|", 1)[1]) for l in out.splitlines() if "|" in l]


def monitor_pid():
    found = [p for p, c in processes() if "--background" in c]
    return found[0] if found else None


def guards():
    return [(p, c) for p, c in processes() if "--guard" in c]


def wait_for(test, seconds):
    end = time.time() + seconds
    while time.time() < end:
        got = test()
        if got:
            return got
        time.sleep(0.5)
    return None


def kill(pid):
    subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True)


def start():
    subprocess.Popen([str(EXE), "--background", "--quiet"], env=ENV, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return wait_for(lambda: health() and monitor_pid(), 20)


def main():
    first = start()
    check(first, "the monitor starts")
    check(wait_for(lambda: any(f"--guard {first}" in c for _, c in guards()), 10), "and a guard watches that very process")
    # A crash: the process is ended from outside, nobody pressed Stop.
    kill(first)
    back = wait_for(lambda: (p := monitor_pid()) and p != first and health() and p, 25)
    check(back, "killed with nothing open, it comes back by itself")
    check(wait_for(lambda: any(f"--guard {back}" in c for _, c in guards()), 10), "the new monitor has its own guard")
    check("the guard started it again" in (data / "service.log").read_text("utf-8", "replace"), "and the service log says what happened")
    # Stop is left alone.
    subprocess.run([str(EXE), "--stop"], env=ENV, capture_output=True, timeout=30)
    time.sleep(8)
    check(health() is None and monitor_pid() is None, "Stop stays stopped: the guard does not bring it back")
    check(wait_for(lambda: not guards(), 10), "and the guard is gone with it")
    # A crash loop is given up on: three restarts in ten minutes, the fourth crash stays down.
    (data / "guard.json").unlink(missing_ok=True)
    (data / "stopped").unlink(missing_ok=True)
    pid = start()
    check(pid, "started again")
    for n in range(1, 4):
        wait_for(lambda: guards(), 10)
        kill(pid)
        pid = wait_for(lambda: (p := monitor_pid()) and p != pid and health() and p, 25)
        check(pid, f"crash {n}: back again")
        if not pid:
            break
    if pid:
        wait_for(lambda: guards(), 10)
        kill(pid)
        time.sleep(12)
        check(health() is None, "the fourth crash in ten minutes stays down")
        check("gave up" in (data / "service.log").read_text("utf-8", "replace"), "and the log says the guard gave up")
        check(not guards(), "and no guard is left")
    # An uninstall: the program file is gone (here moved aside, as an update does with a running copy).
    for stale in ("stopped", "guard.json"):
        (data / stale).unlink(missing_ok=True)
    pid = start()
    check(pid, "started once more")
    wait_for(lambda: guards(), 10)
    aside = inst / "spine.exe.20260101000000.old"
    try:
        EXE.rename(aside)
    except OSError as problem:
        check(False, f"the running program can be moved aside ({problem})")
        return
    kill(pid)
    time.sleep(10)
    check(health() is None, "with no spine.exe left beside it, the guard starts nothing")
    check(not guards(), "and goes away")


try:
    main()
except Exception as error:
    import traceback
    traceback.print_exc()
    failures.append(f"crashed: {error}")
finally:
    for pid, _ in processes():
        kill(pid)
    time.sleep(1)
    shutil.rmtree(work, ignore_errors=True)
print(f"\n{len(failures)} failed" if failures else "\nall passed")
sys.exit(1 if failures else 0)
