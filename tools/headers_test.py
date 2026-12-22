# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Other websites cannot frame Spine's page or use its routes from the browser (harsh check W11).

  python tools/headers_test.py target/release/spine.exe
"""
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

PORT = int(os.environ.get("SPINE_TEST_PORT", "18863"))


def raw(path, extra="", method="GET"):
    s = socket.create_connection(("127.0.0.1", PORT), timeout=5)
    s.sendall(f"{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\n{extra}\r\n".encode())
    out = b""
    try:
        while b"\r\n\r\n" not in out:
            piece = s.recv(65536)
            if not piece:
                break
            out += piece
    except OSError:
        pass
    s.close()
    return out.decode("utf-8", "replace")


def main(exe: str) -> int:
    work = Path(tempfile.mkdtemp(prefix="spine-headers-"))
    copy = work / "spine.exe"
    shutil.copy2(exe, copy)
    env = dict(os.environ, SPINE_DATA=str(work / "data"), SPINE_PORT=str(PORT))
    child = subprocess.Popen([str(copy), "--background", "--quiet"], env=env, creationflags=0x08000000,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    problems = []
    try:
        for _ in range(60):
            if '"app":"spine"' in raw("/health"):
                break
            time.sleep(0.25)
        page = raw("/").lower()
        for need in ("x-frame-options: deny", "frame-ancestors 'none'"):
            if need not in page:
                problems.append(f"the page lacks {need!r}")
        if "200 ok" not in raw("/status").lower():
            problems.append("a plain request to /status is refused")
        for site in ("cross-site", "same-site"):
            for route in ("/status", "/events", "/wait?run=0123456789abcdef&seconds=30"):
                answer = raw(route, f"Sec-Fetch-Site: {site}\r\n")
                if "403" not in answer.split("\r\n")[0]:
                    problems.append(f"{route} answers a page from another site ({site}): {answer.splitlines()[:1]}")
        if "200 ok" not in raw("/", "Sec-Fetch-Site: cross-site\r\n").lower():
            problems.append("a link from another site cannot open the page")
        for site in ("same-origin", "none"):
            if "200 ok" not in raw("/status", f"Sec-Fetch-Site: {site}\r\n").lower():
                problems.append(f"Spine's own page ({site}) is refused")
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
