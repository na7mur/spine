# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The light/dark choice: saved by the monitor, seen by every window and the web page, gone when set back to Auto.

  python tools/theme_test.py target/release/spine.exe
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

PORT = int(os.environ.get("SPINE_TEST_PORT", "18864"))
opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def call(path, method="GET"):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=method,
                                     headers={"Host": f"127.0.0.1:{PORT}", "X-Monitor": "1"})
    return json.loads(opener.open(request, timeout=10).read())


def main(exe):
    work = Path(tempfile.mkdtemp(prefix="spine-theme-"))
    shutil.copy2(exe, work / "spine.exe")
    data = work / "data"
    env = dict(os.environ, SPINE_DATA=str(data), SPINE_PORT=str(PORT))
    child = subprocess.Popen([str(work / "spine.exe"), "--background", "--quiet"], env=env, creationflags=0x08000000,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    problems = []
    try:
        for _ in range(60):
            try:
                call("/health")
                break
            except Exception:
                time.sleep(0.25)
        if call("/view").get("theme") != "auto" or (data / "window-theme.json").exists():
            problems.append("a fresh Spine (or an update from a version without the choice) does not follow Windows")
        for mode in ("dark", "light"):
            said = call(f"/theme?mode={mode}", "POST")
            if said.get("theme") != mode or call("/view").get("theme") != mode or call("/task?key=x&place=0").get("theme") != mode:
                problems.append(f"{mode} is not seen by every window's view")
        if not (data / "window-theme.json").exists():
            problems.append("the choice is not saved in the data folder")
        if call("/theme?mode=purple", "POST").get("ok") or call("/view").get("theme") != "light":
            problems.append("a made-up mode changed something")
        call("/theme?mode=auto", "POST")
        if call("/view").get("theme") != "auto" or (data / "window-theme.json").exists():
            problems.append("Auto does not go back to following Windows")
        for p in problems:
            print("FAIL:", p)
        print("PASS" if not problems else "FAILED")
        return 1 if problems else 0
    finally:
        child.kill()
        time.sleep(0.5)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
