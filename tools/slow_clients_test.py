# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Slow or stuck clients must not lock Spine out (harsh check W3).

  python tools/slow_clients_test.py target/release/spine.exe

Runs a copy of the program in a temporary data folder on its own port (never the installed Spine), opens many
40 connections that send one byte every half second and come back when they are cut off, and asks /health the whole time.  Before the fix every answer failed
for as long as the connections dripped; now the request has one overall deadline and a few places are kept for /health.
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

PORT = int(os.environ.get("SPINE_TEST_PORT", "18861"))


def health(timeout=2.0):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}/health", headers={"Host": f"127.0.0.1:{PORT}"})
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=timeout) as reply:
            return json.loads(reply.read()).get("app") == "spine"
    except Exception:
        return False


def drip(stop):
    while not stop.is_set():
        try:
            s = socket.create_connection(("127.0.0.1", PORT), timeout=2)
            s.sendall(b"GET /heal")
            while not stop.is_set():
                time.sleep(0.5)
                s.sendall(b"t")                       # a byte now and then keeps a plain read timeout alive for ever
        except OSError:
            time.sleep(1.0)                           # a patient program, not a flood


def main(exe: str) -> int:
    work = tempfile.mkdtemp(prefix="spine-slow-")
    copy = os.path.join(work, "spine.exe")
    shutil.copy2(exe, copy)
    env = dict(os.environ, SPINE_DATA=os.path.join(work, "data"), SPINE_PORT=str(PORT))
    child = subprocess.Popen([copy, "--background", "--quiet"], env=env, creationflags=0x08000000,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(40):
            if health():
                break
            time.sleep(0.25)
        else:
            print("FAIL: the test copy did not start")
            return 1
        stop = threading.Event()
        threads = [threading.Thread(target=drip, args=(stop,), daemon=True) for _ in range(40)]
        for t in threads:
            t.start()
        time.sleep(1.5)
        answered = 0
        began = time.time()
        asks = 12
        for _ in range(asks):
            ok = health()
            answered += ok
            print(f"  t+{time.time()-began:4.1f}s health {ok}")
            time.sleep(0.7)
        stop.set()
        time.sleep(1)
        after = health()
        print(f"/health answered {answered} of {asks} while 40 clients dripped bytes; after they left: {after}")
        if answered < asks - 1 or not after:
            print("FAIL: Spine stopped answering while slow clients held its connections")
            return 1
        print("PASS")
        return 0
    finally:
        try:
            urllib.request.build_opener(urllib.request.ProxyHandler({})).open(urllib.request.Request(
                f"http://127.0.0.1:{PORT}/quit", method="POST", headers={"Host": f"127.0.0.1:{PORT}", "X-Monitor": "1"}), timeout=3)
        except Exception:
            pass
        child.kill()
        time.sleep(0.5)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
