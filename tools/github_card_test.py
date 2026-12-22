# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""The GitHub card against a fake `gh` (no network, nothing of yours is touched): a late answer for a repo you moved
away from, a run that was run again, a completed run that is followed.

  python tools/github_card_test.py [path to spine.exe]     (needs rustc to build the tiny fake gh.exe)
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PORT = "8798"
work = Path(tempfile.mkdtemp(prefix="spine-gh-"))
data = work / "data"
data.mkdir()
fake = work / "fake"
fake.mkdir()
state = work / "state.json"
calls = work / "calls.log"
results = []

# gh.exe: runs gh_script.py with the same arguments (Rust finds only .exe on PATH, not .cmd).
(fake / "gh.rs").write_text(
    'use std::process::Command;\nfn main(){let s=std::env::var("FAKE_GH_SCRIPT").unwrap();'
    'let o=Command::new("python").arg(s).args(std::env::args().skip(1)).output().unwrap();'
    'use std::io::Write;std::io::stdout().write_all(&o.stdout).unwrap();}\n', "utf-8")
(fake / "gh_script.py").write_text('''import json, os, sys, time
args = sys.argv[1:]
state = json.load(open(os.environ["FAKE_GH_STATE"]))
open(os.environ["FAKE_GH_CALLS"], "a").write(" ".join(args) + "\\n")
repo = args[args.index("--repo") + 1]
if args[:2] == ["run", "list"]:
    print(json.dumps(state.get("list", {}).get(repo, [])))
elif args[:2] == ["run", "view"]:
    number = args[2]
    if "--attempt" in args:
        print(json.dumps({"jobs": [{"steps": [{"name": "Build", "conclusion": "failure"}]}]}))
    else:
        time.sleep(state.get("slow", {}).get(repo, 0))
        print(json.dumps(state.get("view", {}).get(repo, {}).get(number, {"status": "completed", "conclusion": "success", "displayTitle": "x"})))
''', "utf-8")


def say(ok, what):
    results.append(ok)
    print(f"{'ok  ' if ok else 'FAIL'} {what}", flush=True)


def ask(path, post=False):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method="POST" if post else "GET", headers={"X-Monitor": "1"})
    with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=10) as r:
        return json.load(r)


def set_state(**kw):
    state.write_text(json.dumps(kw), "utf-8")


def config(repo):
    (data / "config.json").write_text(json.dumps({"github_repo": repo}), "utf-8")


def card():
    return ask("/view").get("github") or {}


def main():
    exe = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "target" / "release" / "spine.exe")
    built = subprocess.run(["rustc", "-O", "-o", str(fake / "gh.exe"), str(fake / "gh.rs")], capture_output=True, text=True)
    if built.returncode:
        sys.exit("cannot build the fake gh: " + built.stderr[-300:])
    (work / "localappdata").mkdir()
    env = dict(os.environ, SPINE_PORT=PORT, SPINE_DATA=str(data), LOCALAPPDATA=str(work / "localappdata"),
               FAKE_GH_SCRIPT=str(fake / "gh_script.py"), FAKE_GH_STATE=str(state), FAKE_GH_CALLS=str(calls),
               PATH=str(fake) + os.pathsep + os.environ["PATH"])
    env.pop("SPINE_DEMO", None)
    stamp = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    failed = lambda attempt: {"databaseId": 101, "attempt": attempt, "status": "completed", "conclusion": "failure",
                              "displayTitle": "Release", "updatedAt": stamp, "url": "https://example.test/101"}
    config("o/r")
    set_state(list={"o/r": [failed(1)]}, slow={}, view={})
    server = subprocess.Popen([exe, "--background", "--quiet"], env=env)
    try:
        for _ in range(40):
            time.sleep(0.25)
            try:
                if ask("/health")["app"] == "spine":
                    break
            except OSError:
                pass
        # A run that failed is reported once; when it is run again and fails again, that is a second, separate report.
        time.sleep(7)
        incidents = (data / "incidents.jsonl").read_text("utf-8") if (data / "incidents.jsonl").exists() else ""
        say("gh-101" in incidents and "gh-101-2" not in incidents, "a failed GitHub run is reported once")
        set_state(list={"o/r": [failed(2)]}, slow={}, view={})
        # the list is read every two minutes: ask for it again by making the loop think it is time
        deadline = time.time() + 140
        seen = False
        while time.time() < deadline and not seen:
            time.sleep(5)
            incidents = (data / "incidents.jsonl").read_text("utf-8")
            seen = "gh-101-2" in incidents
        say(seen and incidents.count('"gh-101"') >= 1, "run again (attempt 2) and failing again is its own report")
        # A late answer for a repo you moved away from is not shown.
        set_state(list={}, slow={"o/r": 9}, view={"o/r": {"55": {"status": "completed", "conclusion": "success", "displayTitle": "OLD REPO"}}})
        ask("/github?id=55", post=True)
        time.sleep(3)
        config("p/q")
        time.sleep(14)
        shown = json.dumps(card())
        say("OLD REPO" not in shown, f"a late answer for the repo you left is not shown ({shown[:80]})")
        # A completed run you follow is read once, not every few seconds.
        config("p/q")
        set_state(list={}, slow={}, view={"p/q": {"77": {"status": "completed", "conclusion": "success", "displayTitle": "Done one"}}})
        calls.write_text("", "utf-8")
        ask("/github?id=77", post=True)
        time.sleep(20)
        views = [c for c in calls.read_text("utf-8").splitlines() if " view 77 " in f" {c} "]
        say(card().get("displayTitle") == "Done one" and len(views) == 1, f"a completed run is shown and read once ({len(views)} reads)")
    finally:
        subprocess.run([exe, "--stop"], env=env, capture_output=True)
        server.kill()
        time.sleep(1)
        shutil.rmtree(work, ignore_errors=True)
    print(f"{sum(results)}/{len(results)} passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
