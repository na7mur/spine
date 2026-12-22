# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The update script's own rules, with no internet (harsh check W10):
a tag such as v0.9.1-rc1 is still a version, used installers are cleaned up, a failure is said in plain words.

  python tools/update_script_test.py
"""
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "update.ps1"


def powershell(body: str) -> list[str]:
    text = f". '{SCRIPT}' -Current 0.0.0\n{body}"
    done = subprocess.run(["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", text],
                          capture_output=True, text=True, timeout=120)
    if done.returncode:
        raise SystemExit(f"FAIL: powershell said {done.stderr or done.stdout}")
    return [line for line in done.stdout.splitlines() if line.strip()]


def main() -> int:
    problems = []
    got = powershell("foreach ($t in 'v0.9.1','0.9.1','v0.9.1-rc1','v1.0.0-beta.2','nightly','v2.0') { "
                     "$v = Read-Version $t; if ($v) { $v.ToString() } else { 'none' } }")
    if got != ["0.9.1", "0.9.1", "0.9.1", "1.0.0", "none", "2.0"]:
        problems.append(f"tags read as {got}")
    folder = Path(tempfile.mkdtemp(prefix="spine-update-"))
    for name in ("0.8.1", "0.9.0", "0.9.1", "0.9.2"):
        (folder / f"Spine-Setup-{name}.exe").write_bytes(b"x")
    (folder / "notes.txt").write_text("keep", "utf-8")
    powershell(f"Remove-UsedInstallers '{folder}' ([version]'0.9.1')")
    left = sorted(p.name for p in folder.iterdir())
    if left != ["Spine-Setup-0.9.2.exe", "notes.txt"]:
        problems.append(f"installers left: {left}")
    said = powershell("$e = [pscustomobject]@{ Exception = [System.Net.WebException]::new('The remote name could not be resolved') }; Explain $e")
    if not said or "Could not reach GitHub" not in said[0]:
        problems.append(f"no-internet message: {said}")
    for p in problems:
        print("FAIL:", p)
    print("PASS" if not problems else "FAILED")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
