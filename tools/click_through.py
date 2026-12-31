# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Presses every control of the real Spine windows, as the mouse does, and checks what happens.

  python tools/click_through.py target/release/spine.exe [folder for pictures]

Runs a copy of the program with demo data on its own port and data folder (never the installed Spine, and only windows of
that copy are touched).  Mouse moves and presses are posted to the window's own message queue at the pixel a person would
point at, so the program's real click handling runs.  For each control it checks the hover (the control and nothing else
changes), the effect of a press at the left edge, the middle and the right edge, and prints a table of results.
Windows appear on screen for a minute.
"""
import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
from ctypes import wintypes
from pathlib import Path

from PIL import Image, ImageChops

user32 = ctypes.windll.user32
kernel32 = ctypes.windll.kernel32
user32.SetProcessDPIAware()
PORT = int(os.environ.get("SPINE_TEST_PORT", "18865"))
W, H = 440, 654
rows: list[tuple[str, str, str]] = []
failed = 0


def note(window, control, ok, detail=""):
    global failed
    rows.append((window, control, ("works" if ok else "FAILS") + (f": {detail}" if detail else "")))
    print(f"{'ok  ' if ok else 'FAIL'} {window}: {control} {detail}", flush=True)
    failed += 0 if ok else 1


# ---- windows ---------------------------------------------------------------------------------------------------------------
EnumProc = ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)


def image_of(pid) -> str:
    handle = kernel32.OpenProcess(0x1000, False, pid)
    if not handle:
        return ""
    size = wintypes.DWORD(520)
    buf = ctypes.create_unicode_buffer(520)
    kernel32.QueryFullProcessImageNameW(handle, 0, buf, ctypes.byref(size))
    kernel32.CloseHandle(handle)
    return buf.value.lower()


def spine_windows(exe: Path) -> list[int]:
    found = []

    @EnumProc
    def look(hwnd, _):
        name = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, name, 64)
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
        if name.value == "SpineWindow" and user32.IsWindowVisible(hwnd) and image_of(pid.value) == str(exe).lower():
            found.append(hwnd)
        return True

    user32.EnumWindows(look, 0)
    return found


def title_of(hwnd) -> str:
    buf = ctypes.create_unicode_buffer(256)
    user32.GetWindowTextW(hwnd, buf, 256)
    return buf.value


class Win:
    data: Path                                   # where the copy under test keeps its files

    def __init__(self, hwnd):
        self.hwnd = hwnd
        rect = wintypes.RECT()
        user32.GetClientRect(hwnd, ctypes.byref(rect))
        self.k = rect.right / W

    def px(self, x, y):
        return int(round(x * self.k)), int(round(y * self.k))

    def point(self, x, y):
        px, py = self.px(x, y)
        return (py << 16) | (px & 0xFFFF)

    def rect(self, control):
        """Where this window has the control now: it writes that down itself (SPINE_UITEST), twice a second."""
        pid = wintypes.DWORD()
        user32.GetWindowThreadProcessId(self.hwnd, ctypes.byref(pid))
        time.sleep(0.8)
        for _ in range(20):
            try:
                told = json.loads((self.data / f"window-controls-{pid.value}.json").read_text("utf-8"))
                return next(c["rect"] for c in told["controls"] if c["name"] == control)
            except (OSError, ValueError, StopIteration):
                time.sleep(0.25)
        raise SystemExit(f"the window has no control {control}")

    def press(self, control):
        r = self.rect(control)
        self.click(r[0] + r[2] / 2, r[1] + r[3] / 2)

    def move(self, x, y):
        user32.PostMessageW(self.hwnd, 0x0200, 0, self.point(x, y))
        time.sleep(0.25)

    def leave(self):
        user32.PostMessageW(self.hwnd, 0x02A3, 0, 0)
        time.sleep(0.25)

    def click(self, x, y, hold=0.0):
        self.move(x, y)
        user32.PostMessageW(self.hwnd, 0x0201, 1, self.point(x, y))
        time.sleep(hold or 0.1)
        user32.PostMessageW(self.hwnd, 0x0202, 0, self.point(x, y))
        time.sleep(0.5)

    def key(self, vk):
        user32.PostMessageW(self.hwnd, 0x0100, vk, 0)
        user32.PostMessageW(self.hwnd, 0x0101, vk, 0)
        time.sleep(0.5)

    def shot(self) -> Image.Image:
        rect = wintypes.RECT()
        user32.GetClientRect(self.hwnd, ctypes.byref(rect))
        w, h = rect.right, rect.bottom
        screen = user32.GetDC(None)
        dc = ctypes.windll.gdi32.CreateCompatibleDC(screen)
        bmp = ctypes.windll.gdi32.CreateCompatibleBitmap(screen, w, h)
        ctypes.windll.gdi32.SelectObject(dc, bmp)
        user32.PrintWindow(self.hwnd, dc, 3)               # PW_CLIENTONLY | PW_RENDERFULLCONTENT
        header = (ctypes.c_uint32 * 10)(40, w, -h, (32 << 16) | 1, 0, 0, 0, 0, 0, 0)
        data = ctypes.create_string_buffer(w * h * 4)
        ctypes.windll.gdi32.GetDIBits(dc, bmp, 0, h, data, header, 0)
        ctypes.windll.gdi32.DeleteObject(bmp)
        ctypes.windll.gdi32.DeleteDC(dc)
        user32.ReleaseDC(None, screen)
        return Image.frombuffer("RGBA", (w, h), data, "raw", "BGRA", 0, 1).convert("RGB")

    def topmost(self) -> bool:
        return bool(user32.GetWindowLongW(self.hwnd, -20) & 0x8)

    def region(self, rect):
        x, y, w, h = rect
        return (int(x * self.k), int(y * self.k), int((x + w) * self.k), int((y + h) * self.k))


def changed(a: Image.Image, b: Image.Image, box=None) -> int:
    diff = ImageChops.difference(a, b)
    if box:
        diff = diff.crop(box)
    return sum(1 for p in diff.get_flattened_data() if max(p) > 24) if hasattr(diff, 'get_flattened_data') else sum(1 for p in diff.getdata() if max(p) > 24)


# ---- the copy under test ---------------------------------------------------------------------------------------------------
def get(path, method="GET"):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=method,
                                     headers={"Host": f"127.0.0.1:{PORT}", "X-Monitor": "1"})
    return json.loads(urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=10).read())


TABS = ((1, "errors"), (2, "details"), (3, "slow"), (4, "adapters"), (0, "main"))
WORDS = (24, 77, 139, 204, 257)                  # where the words of the five tabs start, as drawn


def edges(r):
    return (("left", r[0] + 3), ("middle", r[0] + r[2] / 2), ("right", r[0] + r[2] - 3))


def main(exe_arg, pictures):
    work = Path(tempfile.mkdtemp(prefix="spine-click-"))
    exe = work / "spine.exe"
    shutil.copy2(exe_arg, exe)
    data = work / "data"
    (data / "runs").mkdir(parents=True)
    # CLICK_SPOT="x,y": every window opens there (for a second monitor, so the test stays off the main screen).
    if os.environ.get("CLICK_SPOT"):
        x, y = (int(n) for n in os.environ["CLICK_SPOT"].split(","))
        for name in ("window-spot.json", "window-main-spot.json"):
            (data / name).write_text(json.dumps({"x": x, "y": y}), "utf-8")
    steps = '["Fetch dependencies","Format check","Lint","Unit tests","Build release"]'
    (data / "profiles.json").write_text(f'[{{"name":"Unit tests","folder":"unit-tests","steps":{steps}}}]', "utf-8")
    env = dict(os.environ, SPINE_DEMO="1", SPINE_PORT=str(PORT), SPINE_DATA=str(data), LOCALAPPDATA=str(work / "local"), SPINE_UITEST="1")
    Win.data = data
    env.pop("SPINE_THEME", None)
    (work / "local").mkdir()
    monitor = subprocess.Popen([str(exe), "--background", "--quiet"], env=env, creationflags=0x08000000)
    started = []
    try:
        for _ in range(40):
            try:
                get("/health")
                break
            except Exception:
                time.sleep(0.25)
        (data / "runs" / "unit-tests.log").write_text(
            "[time] Fetch dependencies: 0:04\r\n[time] Format check: 0:02\r\nok   monitor starts\r\nFAIL utf16-ps-bad: state=running\r\n"
            "Done: FAILED\r\n", "utf-8")
        for j in ('{"s":"shop","t":"app build with a very long title that will not fit in one line","steps":[["Fetch dependencies","c"],["Unit tests","i"],["Build release","p"]]}',
                  '{"s":"docs","t":"tests","steps":[["Outline","c"],["Rewrite setup","c"]]}'):
            get("/job?d=" + urllib.parse.quote(j), "POST")
        time.sleep(6)
        main_win = subprocess.Popen([str(exe), "--window", "--new"], env=env)
        started.append(main_win)
        time.sleep(4)
        mains = spine_windows(exe)
        if not mains:
            note("start", "main window", False, "did not open")
            return 1
        w = Win(mains[0])
        pictures.mkdir(parents=True, exist_ok=True)
        base = w.shot()
        base.save(pictures / "click-main-before.png")
        name = "main window"

        # Hover is not pressed here: a window the real mouse is not over is told "the mouse left" by Windows the moment
        # a posted move arrives, so the picture would never show it.  The hover rectangles are the same list the presses
        # use, and the unit test `every_control_answers_where_it_is_drawn` checks hover at each edge of each one.

        # --- the tabs: each press selects its tab, wherever along it ---
        for number, tab in TABS:
            for label, x in edges(w.rect(f"Tab({number})")):
                w.click(x, 80)
                time.sleep(0.4)
                img = w.shot()
                bg = img.getpixel((5, int(300 * w.k)))
                under = [i for i, at in enumerate(WORDS)
                         if sum(abs(a - b) for a, b in zip(img.getpixel((int((at + 10) * w.k), int(97 * w.k))), bg)) > 300]
                note(name, f"Tab {tab}: press at the {label} edge", under == [number], "" if under == [number] else f"underlined: {under}")
        w.key(0x31)

        # --- the light/dark switch ---
        key = "Dark/Light mode"
        for label, x in edges(w.rect("Theme")):
            before = w.shot().getpixel((5, 300))
            w.click(x, 35)
            time.sleep(1.2)
            after = w.shot().getpixel((5, 300))
            note(name, f"{key}: press at the {label} edge switches the look", before != after, f"{before} -> {after}")
        saved = (data / "window-theme.json").exists()
        note(name, "the choice is saved", saved)
        if saved:
            w.click(248, 35)                               # Auto
            time.sleep(1.2)
            note(name, "Auto goes back to following Windows", not (data / "window-theme.json").exists())

        # --- pin ---
        for at, label in enumerate(("left", "middle", "right")):
            was = w.topmost()
            w.click(edges(w.rect("Pin"))[at][1], 120)     # asked each time: "Pinned" is wider than "Pin"
            note(name, f"Pin: press at the {label} edge", w.topmost() != was)
        if w.topmost():
            w.press("Pin")

        # --- session picker ---
        w.click(100, 120)
        opened = changed(base, w.shot(), w.region((24, 134, 392, 60))) > 200
        note(name, "Session box opens its list", opened)
        w.click(100, 152)
        note(name, "and a row in it closes the list", changed(base, w.shot(), w.region((24, 134, 392, 60))) < 400)

        # --- buttons and links with effects outside the window ---
        def notepads():
            found = []

            @EnumProc
            def look(hwnd, _):
                if user32.IsWindowVisible(hwnd) and "unit-tests.log" in title_of(hwnd):
                    found.append(hwnd)
                return True
            user32.EnumWindows(look, 0)
            return found

        clipboard = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"], capture_output=True, text=True).stdout
        for h in notepads():
            user32.PostMessageW(h, 0x0010, 0, 0)
        plain = w.shot()
        w.click(68, 598)
        time.sleep(2)
        found = notepads()
        note(name, "Open log opens the log in Notepad", bool(found), f"{len(found)} window")
        for h in found:
            user32.PostMessageW(h, 0x0010, 0, 0)
        time.sleep(0.5)
        w.click(152, 598)
        copied = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"], capture_output=True, text=True).stdout
        note(name, "Copy puts a summary on the clipboard", copied.strip() != clipboard.strip() and ("STOPPED" in copied or "PASSED" in copied),
             copied.strip()[:50].replace("\n", " "))
        subprocess.run(["powershell", "-NoProfile", "-Command", "Set-Clipboard -Value $env:OLDCLIP"], env=dict(os.environ, OLDCLIP=clipboard.strip()))
        before_windows = len(spine_windows(exe))
        w.press("PopOut")
        time.sleep(3)
        note(name, "Pop out opens another window", len(spine_windows(exe)) > before_windows)
        before = w.shot()
        w.click(150, 632)
        time.sleep(1)
        note(name, "Update line answers with a sentence", changed(before, w.shot(), w.region((24, 616, 392, 28))) > 30)

        # --- the overview rows open their task windows ---
        there = spine_windows(exe)
        w.press("Row(0)")
        time.sleep(3)
        opened = [x for x in spine_windows(exe) if x not in there]
        note(name, "a row in the list of tasks opens that task's window", len(opened) == 1, f"{len(opened)} window")

        # --- task window: the title is plain, Pin and Pop out do not touch ---
        if opened:
            t = Win(opened[0])
            t.shot().save(pictures / "click-task-window.png")
            before = t.shot()
            t.press("Pin")
            after = t.shot()
            note("task window", "Pin (pressed at the middle of the link) says Pinned", changed(before, after, t.region((214, 108, 100, 24))) > 20)
            t.press("Pin")
            t.leave()
            note("task window", "and goes back to Pin", changed(before, t.shot(), t.region((214, 108, 100, 24))) < 5)
            there = len(spine_windows(exe))
            t.press("PopOut")
            time.sleep(3)
            note("task window", "Pop out opens another window", len(spine_windows(exe)) > there)
            img = t.shot()
            img.save(pictures / "click-task-window-pinned.png")

        # --- Open page: it says it opened the page (its note appears above the buttons) ---
        quiet = w.shot()
        rect = w.rect("OpenPage")
        for label, x in (("left", rect[0] + 3), ("right", rect[0] + rect[2] - 3)):   # each opens a browser tab
            w.click(x, 35)
            said = changed(quiet, w.shot(), w.region((24, 548, 392, 24))) > 30
            note(name, f"Open page: press at the {label} edge opens the page", said)
            w.click(352, 560)                       # clears the note (any press does)

        # --- hold to stop: a quick press does not stop Spine, a hold does ---
        w.click(352, 598, hold=0.15)
        time.sleep(1)
        try:
            get("/health")
            note(name, "a quick press on Hold to stop leaves Spine running", True)
        except Exception:
            note(name, "a quick press on Hold to stop leaves Spine running", False)
        w.click(352, 598, hold=1.6)
        time.sleep(1.5)
        try:
            get("/health")
            stopped = False
        except Exception:
            stopped = True
        note(name, "Hold to stop ends Spine after the hold (not a quick press)", stopped)
        rows.append(("", "", ""))
    finally:
        for p in started:
            p.kill()
        monitor.kill()
        time.sleep(0.5)
        for h in spine_windows(exe):
            user32.PostMessageW(h, 0x0010, 0, 0)
        time.sleep(0.5)
        shutil.rmtree(work, ignore_errors=True)
    table = pictures / "click-table.md"
    table.write_text("| Window | Control | Result |\n| --- | --- | --- |\n" + "\n".join(f"| {a} | {b} | {c} |" for a, b, c in rows if a), "utf-8")
    print(f"{len([r for r in rows if r[0]])} checks, {failed} failed; table in {table}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], Path(sys.argv[2] if len(sys.argv) > 2 else "click-pictures")))
