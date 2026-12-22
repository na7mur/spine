# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""A password or key a build prints must not come out of Spine's local page, its answers or its saved files (W5).

  python tools/secrets_http_test.py target/release/spine.exe

Runs a copy of the program on its own port and data folder (never the installed Spine), wraps a failing command that
prints a fake password and token with check.py, then reads every route and every saved file.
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

PORT = int(os.environ.get("SPINE_TEST_PORT", "18862"))
SECRETS = ["Hunter2-SECRET", "ghp_abcdefghijklmnopqrstuvwxyz0123", "hunter3-key"]
HERE = Path(__file__).resolve().parent.parent


def get(path):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", headers={"Host": f"127.0.0.1:{PORT}"})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=10) as reply:
        return reply.read().decode("utf-8", "replace")


def main(exe: str) -> int:
    work = Path(tempfile.mkdtemp(prefix="spine-secrets-"))
    copy = work / "spine.exe"
    shutil.copy2(exe, copy)
    data = work / "data"
    env = dict(os.environ, SPINE_DATA=str(data), SPINE_PORT=str(PORT), SPINE_EXE=str(copy))
    env.pop("SPINE_NO_START", None)
    child = subprocess.Popen([str(copy), "--background", "--quiet"], env=env, creationflags=0x08000000,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    problems = []
    try:
        for _ in range(60):
            try:
                if json.loads(get("/health")).get("app") == "spine":
                    break
            except Exception:
                time.sleep(0.25)
        script = ("import sys\n"
                  "print('Traceback (most recent call last):')\n"
                  f"print('AssertionError: login failed password={SECRETS[0]} token={SECRETS[1]} key={SECRETS[2]}')\n"
                  "sys.exit(1)\n")
        subprocess.run([sys.executable, str(HERE / "check.py"), "run", "--in", str(work), "--name", "secrets", "--",
                        sys.executable, "-c", script], env=env, capture_output=True, text=True, timeout=120)
        time.sleep(3)
        for route in ("/errors/latest", "/status", "/runs", "/view", "/slow"):
            body = get(route)
            for secret in SECRETS:
                if secret in body:
                    problems.append(f"{route} shows {secret[:6]}...")
        shown = get("/view")
        if "AssertionError" not in shown:
            problems.append("the test run did not reach the page, so the test proves nothing")
        for name in ("incidents.md", "incidents.jsonl"):
            try:
                body = (data / name).read_text("utf-8", "replace")
            except OSError:
                continue
            for secret in SECRETS:
                if secret in body:
                    problems.append(f"{name} keeps {secret[:6]}...")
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
