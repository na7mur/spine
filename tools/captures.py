# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Pictures of the real windows in light and dark, for people to judge by looking.

  python tools/captures.py target/release/spine.exe <folder for the pictures>

A copy of the program with demo data runs on its own port and data folder (never the installed Spine).  For each look and
each state it opens the real window, lets it draw, and saves the window's own picture.
"""
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.parse
from pathlib import Path

import click_through as ct

ct.PORT = int(os.environ.get("SPINE_TEST_PORT", "18867"))
STEPS = '["Fetch dependencies","Format check","Lint","Unit tests","Build release"]'
LOGS = {
    "running": "[time] Fetch dependencies: 0:04\r\n[time] Format check: 0:02\r\n[time] Lint: 0:09\r\ntest run::clock_jump ... ok\r\n",
    "passed": "[time] Fetch dependencies: 0:04\r\n[time] Format check: 0:02\r\n[time] Lint: 0:09\r\ntest 36 of 36\r\n[time] Unit tests: 0:38\r\n"
              "[time] Build release: 0:21\r\ntest result: ok. 36 passed; 0 failed\r\nDone: build finished\r\n",
    "failed-with-error": "[time] Fetch dependencies: 0:04\r\n[time] Format check: 0:02\r\n[time] Lint: 0:05\r\nerror[E0382]: borrow of moved value: `config`\r\n"
                         "  --> src/run.rs:214:18\r\nvalue moved on line 209, then used here\r\nDone: FAILED\r\n",
    "failed-no-error-line": "[time] Fetch dependencies: 0:04\r\nok   monitor starts on its own port\r\nok   cargo-pass: state=passed\r\n"
                            "FAIL utf16-ps-bad: bom=b'\\xff\\xfe', state=running (want stopped)\r\nDone: FAILED\r\n",
}
JOBS = ['{"s":"shop","t":"app build with a very long title that will not fit in one line","steps":[["Fetch dependencies","c"],["Format check","c"],["Unit tests","i"],["Build release","p"]]}',
        '{"s":"docs","t":"tests","steps":[["Outline","c"],["Rewrite setup","c"]]}',
        '{"s":"game","t":"docs lint","steps":[["Add examples","i"],["Proofread","p"]]}']


def scenario(exe_src, out, theme, name, log=None, jobs=(), after=None):
    work = Path(tempfile.mkdtemp(prefix="spine-cap-"))
    exe = work / "spine.exe"
    shutil.copy2(exe_src, exe)
    data = work / "data"
    (data / "runs").mkdir(parents=True)
    (data / "profiles.json").write_text(f'[{{"name":"Unit tests","folder":"unit-tests","steps":{STEPS}}}]', "utf-8")
    env = dict(os.environ, SPINE_DEMO="1", SPINE_PORT=str(ct.PORT), SPINE_DATA=str(data), LOCALAPPDATA=str(work / "local"))
    env.pop("SPINE_THEME", None)
    if theme in ("light", "dark"):                      # "auto" follows Windows, so the switch can be pressed for real
        env["SPINE_THEME"] = theme
    (work / "local").mkdir()
    monitor = subprocess.Popen([str(exe), "--background", "--quiet"], env=env, creationflags=0x08000000)
    try:
        for _ in range(40):
            try:
                ct.get("/health")
                break
            except Exception:
                time.sleep(0.25)
        if log:
            (data / "runs" / "unit-tests.log").write_text(LOGS[log], "utf-8")
        for j in jobs:
            ct.get("/job?d=" + urllib.parse.quote(j), "POST")
        time.sleep(7)
        window = subprocess.Popen([str(exe), "--window", "--new"], env=env)
        time.sleep(4)
        found = ct.spine_windows(exe)
        if not found:
            print("no window for", name, theme)
            return
        w = ct.Win(found[0])
        w.shot().save(out / f"{name}-{theme}.png")
        if after:
            after(w, exe, out, theme)
        print("saved", name, theme, flush=True)
        window.kill()
    finally:
        for h in ct.spine_windows(exe):
            ct.user32.PostMessageW(h, 0x0010, 0, 0)
        monitor.kill()
        time.sleep(0.8)
        shutil.rmtree(work, ignore_errors=True)


def tabs_of(w, exe, out, theme):
    for name, x in (("errors", 100), ("details", 160), ("slow", 220), ("adapters", 285)):
        w.click(x, 80)
        time.sleep(0.6)
        w.shot().save(out / f"tab-{name}-{theme}.png")
    w.click(40, 80)


def overview_then(w, exe, out, theme):
    w.click(100, 120)                                   # the session box
    time.sleep(0.6)
    w.shot().save(out / f"session-list-{theme}.png")
    w.click(100, 152)
    w.click(400, 195)                                   # a row: opens that task's window
    time.sleep(3)
    for h in ct.spine_windows(exe):
        if h != w.hwnd:
            t = ct.Win(h)
            t.shot().save(out / f"task-window-{theme}.png")
            t.click(240, 120)                           # Pin
            time.sleep(0.6)
            t.shot().save(out / f"task-window-pinned-{theme}.png")
            ct.user32.PostMessageW(h, 0x0010, 0, 0)
            break


def theme_switch(w, exe, out, theme):
    w.click(190, 35)                                    # the light/dark link
    time.sleep(1.5)
    w.shot().save(out / f"after-switch-{theme}.png")
    w.click(248, 35)                                    # Auto
    time.sleep(1)


def main(exe_src, out):
    out.mkdir(parents=True, exist_ok=True)
    for theme in ("light", "dark"):
        scenario(exe_src, out, theme, "idle")
        scenario(exe_src, out, theme, "running", log="running")
        scenario(exe_src, out, theme, "passed", log="passed")
        scenario(exe_src, out, theme, "failed-with-error", log="failed-with-error", after=tabs_of)
        scenario(exe_src, out, theme, "failed-no-error-line", log="failed-no-error-line")
        scenario(exe_src, out, theme, "main-with-tasks", jobs=JOBS, after=overview_then)
    scenario(exe_src, out, "auto", "switch", log="failed-with-error", after=theme_switch)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]))
