# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""What a person is left with after Spine-Setup.exe: pressed by hand, run again over a running Spine, and as an update.

  python tools/installer_test.py NEW\\Spine-Setup.exe [OLD\\Spine-Setup.exe]

It installs, updates and removes the real Spine of this Windows user, so it only runs on a PC that may be thrown away:
set SPINE_THROWAWAY_PC=1 (the workflows do, on their own machine).  The Install button is pressed with a posted click.
"""
import ctypes
import json
import os
import subprocess
import sys
import time
import urllib.request
from ctypes import wintypes
from pathlib import Path

LOCAL = Path(os.environ.get("LOCALAPPDATA", ""))
APP, DATA = LOCAL / "Programs" / "Spine", LOCAL / "Spine"
EXE = APP / "spine.exe"
QUIET = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.OpenProcess.restype = wintypes.HANDLE
user32.FindWindowW.restype = wintypes.HWND
EnumProc = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
failures = []


def check(ok, what, detail=""):
    print(f"{'ok  ' if ok else 'FAIL'} {what}{f' ({detail})' if detail and not ok else ''}", flush=True)
    if not ok:
        failures.append(what)


def health():
    try:
        port = int((DATA / "port").read_text().strip())
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{port}/health", timeout=3) as r:
            return json.load(r)
    except (OSError, ValueError):
        return {}


def wait_for(what, seconds=30):
    end = time.time() + seconds
    while time.time() < end:
        if found := what():
            return found
        time.sleep(0.2)
    return None


def text_of(hwnd, call):
    buf = ctypes.create_unicode_buffer(256)
    call(hwnd, buf, 256)
    return buf.value


def install_button():
    """The wizard's own Install button, once it can be pressed."""
    found = []

    @EnumProc
    def button(hwnd, _):
        if text_of(hwnd, user32.GetWindowTextW).replace("&", "") == "Install" and user32.IsWindowVisible(hwnd) and user32.IsWindowEnabled(hwnd):
            found.append(hwnd)
        return True

    @EnumProc
    def wizard(hwnd, _):
        if text_of(hwnd, user32.GetClassNameW) == "TWizardForm":
            user32.EnumChildWindows(hwnd, button, 0)
        return True

    user32.EnumWindows(wizard, 0)
    return found[0] if found else None


def processes():
    """(number, the program's whole path in small letters, whether Windows' redirection guard is on in it)."""
    ids, used = (wintypes.DWORD * 4096)(), wintypes.DWORD()
    ctypes.WinDLL("psapi").EnumProcesses(ids, ctypes.sizeof(ids), ctypes.byref(used))
    for pid in ids[: used.value // 4]:
        handle = kernel32.OpenProcess(0x1000, False, pid)
        if not handle:
            continue
        name, size, flags = ctypes.create_unicode_buffer(520), wintypes.DWORD(520), wintypes.DWORD()
        kernel32.QueryFullProcessImageNameW(wintypes.HANDLE(handle), 0, name, ctypes.byref(size))
        # 16: ProcessRedirectionTrustPolicy; its lowest bit says it is enforced.
        known = kernel32.GetProcessMitigationPolicy(wintypes.HANDLE(handle), 16, ctypes.byref(flags), 4)
        kernel32.CloseHandle(wintypes.HANDLE(handle))
        yield pid, name.value.lower(), bool(flags.value & 1) if known else None


def spine_processes():
    return [(pid, guarded) for pid, name, guarded in processes() if name == str(EXE).lower()]


def press_install(setup):
    began = subprocess.Popen([str(setup)])
    button = wait_for(install_button, 60)
    if not button:
        began.kill()
        return False
    time.sleep(1)
    user32.PostMessageW(wintypes.HWND(button), 0x00F5, 0, 0)            # BM_CLICK
    return began.wait(180) == 0


def left_running(when, version, window=True):
    """Spine is up and stays up: looked at after a pause, because a stop that is still on its way comes late."""
    wait_for(lambda: health().get("version") == version, 20)
    time.sleep(6)
    now = health()
    check(now.get("version") == version, f"{when}: Spine {version} is running", f"answer {now}, stopped mark {(DATA / 'stopped').exists()}")
    if window:
        check(bool(user32.FindWindowW("SpineWindow", "Spine")), f"{when}: its window is open")
    running = spine_processes()
    check(bool(running) and not any(guarded for _, guarded in running),
          f"{when}: it can run linked programs such as rustup's cargo", f"processes and redirection guard: {running}")


def version_of():
    return subprocess.run([str(EXE), "--version"], capture_output=True, text=True, timeout=30).stdout.strip()


def remove():
    if not (APP / "unins000.exe").exists():
        return
    subprocess.run([str(APP / "unins000.exe"), *QUIET[:3]], timeout=120)
    # The uninstaller goes on from a copy of itself (a .tmp): it must be done before anything is installed again.
    wait_for(lambda: not EXE.exists() and not any(name.endswith(".tmp") for _, name, _ in processes()), 60)


def main(new, old):
    if os.environ.get("SPINE_THROWAWAY_PC") != "1":
        print("This installs and removes the real Spine of this user. Set SPINE_THROWAWAY_PC=1 on a PC made for that.")
        return 2
    if EXE.exists():
        print("Spine is installed here already: not touched.")
        return 2
    try:
        check(press_install(new), "first install: the Install button was pressed and Setup ended well")
        version = version_of()
        left_running("first install", version)
        before = {pid for pid, _ in spine_processes()}
        check(press_install(new), "installed again over a running Spine: Setup ended well")
        left_running("installed again", version)
        check(not before & {pid for pid, _ in spine_processes()}, "installed again: none of the old processes is left")
        if old:
            remove()
            subprocess.run([str(old), *QUIET], timeout=180, check=True)
            check(bool(wait_for(lambda: health().get("version"), 30)), "the last release is running before the update")
            subprocess.Popen([str(EXE)])                 # its window, which the update must bring back
            wait_for(lambda: user32.FindWindowW("SpineWindow", "Spine"), 15)
            subprocess.run([str(new), *QUIET], timeout=180, check=True)
            left_running("quiet update from the last release", version)
        remove()
        time.sleep(3)
        check(not EXE.exists() and not health() and not spine_processes(), "removed: no program and no process is left")
        check(DATA.exists(), "removed: the history is kept")
    finally:
        remove()
    print("FAILED: " + "; ".join(failures) if failures else "the installer leaves Spine as it should")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None))
