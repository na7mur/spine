# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Windows end-to-end checks for 0.8.1: real builds through check.py, PowerShell (UTF-16) logs, a second monitor,
SPINE_PORT=0, logs with the same name, error files, a receipt followed by silence.

  python tools/win_081_test.py [path to spine.exe]     (own ports and data folders; the installed Spine is not touched)
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PY = sys.executable
PORT = "8796"
work = Path(tempfile.mkdtemp(prefix="spine-w81-"))
data = work / "data"
env = dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(data))
env.pop("SPINE_DEMO", None)
(work / "localappdata").mkdir()
env["LOCALAPPDATA"] = str(work / "localappdata")  # no scratch folders of anyone else
project = work / "project"
project.mkdir()
results = []


def get(path, port=PORT):
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(f"http://127.0.0.1:{port}{path}", timeout=10) as r:
        return json.load(r)


def up(port=PORT, tries=40):
    for _ in range(tries):
        time.sleep(0.25)
        try:
            if get("/health", port)["app"] == "spine":
                return True
        except OSError:
            pass
    return False


def report(ok, what):
    results.append(ok)
    print(f"{'ok  ' if ok else 'FAIL'} {what}", flush=True)


def settled(match, tries=60):
    """The first run whose log or id matches, once it is no longer running."""
    state = "missing"
    for _ in range(tries):
        time.sleep(0.5)
        found = [r for r in get("/runs") if match(r)]
        if found:
            state = found[0]["state"]
            if state != "running":
                break
    return state


def run(label, command, want, code, cwd=None):
    before = {r["id"] for r in get("/runs")}
    done = subprocess.run([PY, str(ROOT / "check.py"), "run", "--in", str(cwd or project), "--name", label, "--", *command],
                          env=env, capture_output=True, text=True, timeout=300)
    seen = settled(lambda r: r["id"] not in before)
    ok = seen == want and done.returncode == code
    report(ok, f"{label}: state={seen} (want {want}), exit={done.returncode} (want {code})")
    if not ok:
        print((done.stdout + done.stderr)[-700:])


def main():
    exe = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "target" / "release" / "spine.exe")
    server = subprocess.Popen([exe, "--background", "--quiet"], env=env)
    try:
        report(up(), "monitor starts on its own port")
        # --- check 3: real builds, passing and failing --------------------------------------------------------
        crate = work / "crate"
        (crate / "src").mkdir(parents=True)
        (crate / "Cargo.toml").write_text('[package]\nname="t"\nversion="0.1.0"\nedition="2021"\n', "utf-8")
        (crate / "src" / "lib.rs").write_text("#[test]\nfn a(){}\n#[test]\nfn b(){}\n", "utf-8")
        run("cargo-pass", ["cargo", "test", "--offline"], "passed", 0, crate)
        (crate / "src" / "lib.rs").write_text("#[test]\nfn a(){}\n#[test]\nfn b(){ assert_eq!(1,2); }\n", "utf-8")
        run("cargo-fail", ["cargo", "test", "--offline"], "stopped", 1, crate)
        npm = shutil.which("npm.cmd") or shutil.which("npm")
        if npm:
            pkg = work / "npmpkg"
            pkg.mkdir()
            (pkg / "package.json").write_text(json.dumps({"name": "t", "version": "1.0.0", "scripts": {"test": "node ok.js"}}), "utf-8")
            (pkg / "ok.js").write_text("console.log('1 passing');\n", "utf-8")
            run("npm-pass", [npm, "test"], "passed", 0, pkg)
            (pkg / "ok.js").write_text("console.error('1 failing'); process.exit(1);\n", "utf-8")
            run("npm-fail", [npm, "test"], "stopped", 1, pkg)
        else:
            print("skip npm: not installed")
        ps = shutil.which("powershell")
        run("powershell-pass", [ps, "-NoProfile", "-Command", "Write-Output 'all good'"], "passed", 0)
        run("powershell-fail", [ps, "-NoProfile", "-Command", "Write-Output 'working'; exit 3"], "stopped", 1)
        # PowerShell exits 0 after a non-terminating error: Spine must not call that a pass (unsure, exit 2).
        run("powershell-error", [ps, "-NoProfile", "-Command", "Get-Item C:\\no\\such\\file-w81; Write-Output 'Done'"], "unsure", 2)
        pwsh = shutil.which("pwsh")
        if pwsh:
            run("pwsh-pass", [pwsh, "-NoProfile", "-Command", "Write-Output 'all good'"], "passed", 0)
            run("pwsh-fail", [pwsh, "-NoProfile", "-Command", "Write-Output 'working'; exit 3"], "stopped", 1)
        # go is not installed here, so only its output format can be checked: a pass and a failure.
        if shutil.which("go"):
            print("go is installed: run a real go test here")
        (project / "gopass.py").write_text("print('ok  \\texample.com/x\\t0.003s')\n", "utf-8")
        (project / "gofail.py").write_text("print('--- FAIL: TestX (0.00s)')\nprint('FAIL\\texample.com/x\\t0.003s')\nprint('FAIL')\nraise SystemExit(1)\n", "utf-8")
        run("go-format-pass", [PY, "gopass.py"], "passed", 0)
        run("go-format-fail", [PY, "gofail.py"], "stopped", 1)
        # --- check 4: a PowerShell redirect writes UTF-16 and no marker ----------------------------------------
        (data / "runs").mkdir(parents=True, exist_ok=True)
        (project / "test_bad.py").write_text("def test_a():\n    assert 0\n", "utf-8")
        (project / "test_good.py").write_text("def test_a():\n    pass\n", "utf-8")
        # pytest must be importable: the interpreter running this script has to have it.
        names = (("ps-bad", "test_bad.py", "stopped"), ("ps-good", "test_good.py", "passed"))
        for name, test, _ in names:
            logfile = data / "runs" / f"{name}.log"
            subprocess.run([ps, "-NoProfile", "-Command", f"& '{PY}' -m pytest -p no:cacheprovider {test} > '{logfile}' 2>&1"],
                           cwd=project, env=env, capture_output=True, timeout=120)
        # The same output as UTF-8 beside each, so the two can be compared.  What is checked is how the log is READ (the
        # summary line and the failed test, whatever the encoding), not the final verdict: a log with no end marker
        # only gets one once no build tool is running anywhere on the PC (any pytest, cargo or npm of anyone), so on a
        # busy machine it can stay "running" for as long as that lasts, which says nothing about the encoding.
        for name, test, _ in names:
            plain = data / "runs" / f"{name}-utf8.log"
            with open(plain, "wb") as out:
                subprocess.run([PY, "-m", "pytest", "-p", "no:cacheprovider", test], cwd=project, env=env, stdout=out,
                               stderr=subprocess.STDOUT, timeout=120)
        time.sleep(12)

        def read_of(log_name):
            found = [r for r in get("/runs") if r["log"].endswith(log_name)]
            if not found:
                return None
            view = get("/view?run=" + urllib.parse.quote(found[0]["id"]))["run"]
            # Each log is a run of its own, so the time it took is not part of the comparison.
            return [re.sub(r" in [0-9.]+s", "", s) for s in view["details"]["summaries"]], view["failed_tests"]

        for name, test, want in names:
            head = (data / "runs" / f"{name}.log").read_bytes()[:2]
            wide, narrow = read_of(f"{name}.log"), read_of(f"{name}-utf8.log")
            report(head == b"\xff\xfe" and wide is not None and wide == narrow and bool(wide[0]),
                   f"utf16-{name}: bom={head!r}, read as {wide} (the UTF-8 copy reads {narrow})")
        # --- check 6: a second Spine on the same data folder; SPINE_PORT=0 is not a port ----------------------
        second = subprocess.Popen([exe, "--background", "--quiet"], env=env)
        try:
            second.wait(timeout=15)
            gone = True
        except subprocess.TimeoutExpired:
            gone = False
            second.kill()
        report(gone and second.returncode == 0 and get("/health")["app"] == "spine",
               f"second monitor exits quietly (exit={second.returncode}) and the first still answers")
        zero_data = work / "zero"
        zero_data.mkdir()
        (zero_data / "config.json").write_text(json.dumps({"port": 8797}), "utf-8")
        # SPINE_PORT=0 is no choice: Spine then behaves as an everyday copy, which on a PC that already runs one defers
        # to it. What must hold: it never listens on or writes port 0, and it exits instead of hanging.
        zero_env = dict(env, SPINE_PORT="0", SPINE_DATA=str(zero_data))
        zero = subprocess.Popen([exe, "--background", "--quiet"], env=zero_env)
        try:
            zero.wait(timeout=15)
            exited = True
        except subprocess.TimeoutExpired:
            exited = False
            subprocess.run([exe, "--stop"], env=zero_env, capture_output=True)
            zero.kill()
        saved = (zero_data / "port").read_text("utf-8").strip() if (zero_data / "port").exists() else ""
        report(saved != "0" and (exited or saved == "8797"), f"SPINE_PORT=0 is ignored (exited={exited}, saved port={saved or 'none'})")
        if saved == "8797":
            subprocess.run([exe, "--stop"], env=dict(zero_env, SPINE_PORT="8797"), capture_output=True)
        # --- check 7: a receipt followed by silence, a live process, then its end -------------------------------
        quiet = data / "runs" / "check-20260101-000000-00000000000000aa.log"
        sleeper = subprocess.Popen([PY, "-c", "import time; time.sleep(120)"])
        quiet.write_text(f"[check] run: quiet\n[check] pid {sleeper.pid}\n[check] receipt\nworking\n", "utf-8")
        time.sleep(20)
        found = [r for r in get("/runs") if r["id"].endswith("00000000000000aa")]
        still = bool(found) and found[0]["state"] == "running"
        sleeper.kill()
        after = settled(lambda r: r["id"].endswith("00000000000000aa"), tries=40)
        report(still and after == "ended", f"receipt then silence: running while its process lives ({still}), then {after} (want ended)")
        # --- check 8: two logs with the same name are two runs; two failed runs keep separate error files -------
        for folder in ("a", "b"):
            (work / folder).mkdir()
            (work / folder / "build.log").write_text("[check] run: same\nerror: boom in " + folder + "\n", "utf-8")
        (data / "watch.txt").write_text("\n".join(str(work / f / "build.log") for f in ("a", "b")), "utf-8")
        time.sleep(8)
        logs = sorted({r["log"] for r in get("/runs") if r["log"].endswith("build.log")})
        report(len(logs) == 2, f"two logs called build.log are two runs ({len(logs)})")
        # opening an older log shows that log, not the current one
        pair = [r for r in get("/runs") if r["log"].endswith("build.log")]
        shown = [get("/view?run=" + r["id"]).get("run", {}).get("id") for r in pair]
        report(len(pair) == 2 and shown == [r["id"] for r in pair], f"opening an old log shows that log ({shown})")
        errors = list((data / "errors").glob("*.txt")) if (data / "errors").exists() else []
        bodies = {p.read_text("utf-8", "replace") for p in errors}
        report(len(errors) >= 2 and len(bodies) == len(errors), f"failed runs keep separate error files ({len(errors)} files, {len(bodies)} different)")
    finally:
        subprocess.run([exe, "--stop"], env=env, capture_output=True)
        server.kill()
        time.sleep(1)
        shutil.rmtree(work, ignore_errors=True)
    print(f"{sum(results)}/{len(results)} passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
