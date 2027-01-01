# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""For Claude sessions (or you): ask the monitor, or wait for it, instead of reading logs.

  python check.py                     where the run is, and its latest error
  python check.py wait [minutes]      return the moment an error, a stall or the end of a run shows up (default 9)
  python check.py run [--in DIR] [--name LABEL] [--title WORDS] -- COMMAND...
                                      run a test or check so the monitor watches it, then print only what matters
  python check.py affected [--in DIR]  run only what the changed files need (.spine.json rules, or pytest by name)
  python check.py resume [--in DIR]    continue the last failed or cut-off run: only what is unfinished
  python check.py trust [--in DIR]     allow the commands in this project's .spine.json (again after it changes)
  python check.py resolve RUNID        names behind a slowness report's ids
  python check.py fixed "NOTE"         remember what fixed the last failure; shown when it comes back
Exit code: 0 fine, 1 an error or a stopped run, 2 nothing new before the time ran out.
"""
from __future__ import annotations

import fnmatch
import hashlib
import json
import os
import re
import secrets
import shutil
import signal
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

import slowness

HERE = Path(__file__).resolve().parent
# Nothing Spine starts may open a console window of its own.
NO_WINDOW = 0x08000000 if os.name == "nt" else 0
DATA = Path(os.environ.get("SPINE_DATA") or Path(os.environ.get("LOCALAPPDATA", str(Path.home()))) / "Spine")


def port() -> int:
    """Where the running monitor is: it writes this when the usual port was taken."""
    try:
        chosen = int(os.environ.get("SPINE_PORT") or 0)
        return chosen if chosen > 0 else int((DATA / "port").read_text().strip())
    except (OSError, ValueError):
        return 8765


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


# The monitor is on this PC: never through a proxy, never following somewhere else.
LOCAL = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())


def ask(path: str):
    with LOCAL.open(f"http://127.0.0.1:{port()}{path}", timeout=10) as reply:
        return json.loads(reply.read(4_000_000))


def running() -> bool:
    """True only for this program: another service on the port does not count."""
    try:
        return ask("/health").get("app") == "spine"
    except (OSError, ValueError, AttributeError):
        return False


def ensure_running(needed: bool = True):
    """`needed`: the question is for the monitor itself.  A command to run does not need one: it runs and is judged
    without the window when there is no Spine to start (another system, or a PC where only this script was copied), or
    when the one that is there does not start."""
    if running():
        return
    if os.environ.get("SPINE_NO_START"):             # started by Spine itself: never bring a stopped Spine back
        return
    places = [os.environ.get("SPINE_EXE"), HERE / "spine.exe", HERE / "target" / "release" / "spine.exe"]
    exe = next((Path(p) for p in places if p and Path(p).exists()), None)
    if not exe and not needed:
        return
    if not exe:
        raise SystemExit("Put spine.exe beside check.py, or set SPINE_EXE, or start it yourself.")
    try:
        began = subprocess.Popen([str(exe), "--background"], creationflags=0x00000008 | 0x08000000 if os.name == "nt" else 0,
                                 close_fds=True)
        for _ in range(40):
            time.sleep(0.5)
            if running():
                return
            if began.poll() is not None:             # it has ended already: there is nothing to wait for
                break
    except OSError:                                  # blocked, damaged, or a Windows program on another system
        pass
    if needed:
        raise SystemExit("The build monitor did not start.")
    print("Spine did not start, so this runs without it: judged by its exit code and its output.", flush=True)


def short(view: dict) -> str:
    """A few lines a model can act on."""
    run = view.get("run")
    out = []
    if not run:
        out.append("No run seen.")
    else:
        line = f"{run['state'].upper()} {run['kind']} step={run['step']} elapsed={run['elapsed']}s"
        if run["state"] == "running":
            line += f" {run.get('percent')}% left~{run.get('left')}s"
        tests = run.get("tests") or {}
        if tests.get("done"):
            line += f" tests={tests['done']} failed={tests['failed']}"
        out.append(line)
        if run.get("diagnosis"):
            d = run["diagnosis"]
            out += [f"WHY: {d['why']}", f"NEXT: {d['next']}"] + d["lines"]
        else:
            for item in view.get("incidents", []):
                if item["severity"] == "error":
                    out += [f"ERROR in {item.get('step')}: {item['reason']}"] + item.get("lines", [])
        out += [f"FAILING (from position): {t}" for t in run.get("guessed", [])]
        out.append(f"log: {run['log']}")
    out += [f"ALERT: {a['text']} ({a['cause']})" for a in view.get("alerts", [])]
    if view.get("unlogged"):
        out.append(f"Also running without a log: {view['unlogged']['what']} for {view['unlogged']['age']}s")
    return "\n".join(out)


def marks() -> tuple:
    """Everything that should wake a waiting session, across all runs."""
    error = ask("/errors/latest").get("error") or {}
    stalls = {a["run"] + a["kind"] for a in ask("/view").get("alerts", []) if a["kind"] in ("hung", "slow", "ram")}
    ended = {r["id"]: r["state"] for r in ask("/runs") if r["state"] != "running"}
    return (error.get("id"), error.get("time", "")), stalls, ended


AWAY = 60                                           # seconds Spine may be gone before a wait gives up


def wait(minutes: float) -> int:
    gone = "Spine stopped answering, so nothing is known about the build."
    first = marks()
    view = ask("/view")
    if (view.get("run") or {}).get("state") == "running" and any(i["severity"] == "error" for i in view.get("incidents", [])):
        print(short(view))                          # it already failed
        return 1
    end = time.time() + minutes * 60
    away = 0.0
    while time.time() < end:
        time.sleep(1)
        try:
            error, stalls, ended = marks()
            done = {k: v for k, v in ended.items() if k not in first[2]}
            # A withdrawn report leaves an older error (or none) as the latest: that is not news.
            if error[0] and error != first[0] and error[1] >= first[0][1]:
                found = ask("/errors/latest")["error"]
                print("\n".join([f"ERROR in {found.get('step')}: {found['reason']}", f"NEXT: {found.get('next')}"]
                                + found.get("lines", []) + [f"log: {found['log']}"]))
                return 1
            if stalls - first[1] or done:
                # One that did not pass is the one to show, so what is shown and what is returned agree.
                shown = next((k for k, v in done.items() if v != "passed"), next(iter(done), ""))
                print(short(ask("/view?run=" + shown)))
                return 1 if {"stopped", "unsure", "ended"} & set(done.values()) else 0
            away = 0.0
        except (OSError, ValueError):               # an update restarts Spine: that is not news about the build
            away = away or time.monotonic()
            if time.monotonic() - away > AWAY:
                print(gone)
                return 2
    try:
        print("Nothing new.\n" + short(ask("/view")))
    except (OSError, ValueError):                   # still away when the time was up
        print(gone)
    return 2


def digest(lines: list[str], limit: int = 1500) -> list[str]:
    """The lines around the first error: repeats removed (even if only numbers differ) and size capped."""
    out, seen, size = [], set(), 0
    for line in lines:
        key = re.sub(r"\d+|0x[0-9a-fA-F]+", "#", line.strip())
        if not key or key in seen:
            continue
        size += len(line[:200])
        if size > limit:
            break
        seen.add(key)
        out.append(line[:200])
    return out


def signature(reason: str) -> str:
    """The same failure on another day or folder gives the same text: paths and numbers are dropped."""
    text = re.sub(r"(?:[A-Za-z]:)?(?:[\w.-]*[\\/])+", "", reason.lower())
    return re.sub(r"\s+", " ", re.sub(r"0x[0-9a-f]+|\d+", "#", text)).strip()[:200]


def fixes() -> dict:
    try:
        found = json.loads((DATA / "fixes.json").read_text("utf-8"))
        return found if isinstance(found, dict) else {}
    except (OSError, ValueError):
        return {}


def save_fixes(known: dict, newest: str = ""):
    """At most 300.  A failure nobody noted a fix for is forgotten before one that has a note, and the oldest first: by
    when it was last seen, since the connector saves the file sorted by name.  `newest` always stays: it has no fix yet
    because it has only just happened."""
    def worth(item):
        entry = item[1] if isinstance(item[1], dict) else {}
        at = entry.get("at")
        return item[0] == newest, bool(entry.get("fix")), at if isinstance(at, (int, float)) else 0
    if len(known) > 300:
        known = dict(sorted(known.items(), key=worth)[-300:])
    slowness.save(DATA / "fixes.json", known)


# Spine's own words for "it failed and I cannot say why": a fix noted under them would be offered for every such failure.
GENERIC_REASONS = ("a step stopped with an error", "the run stopped without saying")
# Failure words that say nothing about what failed.  The connector (src/mcp.rs, `generic`) goes by the same list.
BARE = {"error", "errors", "failed", "failure", "fail", "exit", "code", "status", "build", "test", "tests", "command",
        "process", "returned", "non", "zero", "did", "not", "successfully", "with", "the", "was", "has", "had"}


def generic(key: str) -> bool:
    """Too bare to tie a fix to: fewer than two words that say what went wrong."""
    return key.startswith(GENERIC_REASONS) or sum(len(w) > 2 and w not in BARE for w in re.split(r"[\W\d_]+", key)) < 2


def seen_failure(reason: str) -> str:
    """Remembers the last failure, and returns the fix noted for it before, if any."""
    key = signature(reason)
    try:
        if generic(key):
            (DATA / "last-failure.txt").unlink(missing_ok=True)   # nothing to tie a note to either
            return ""
        # First, so that a note never lands on the failure before this one.
        DATA.mkdir(parents=True, exist_ok=True)
        (DATA / "last-failure.txt").write_text(key, "utf-8")
        # A damaged file is kept aside, and one that cannot be read is left alone: these are the person's own notes.
        known = slowness.load_for_update(DATA / "fixes.json", {})
        entry = known.pop(key, None)
        if not isinstance(entry, dict):
            entry = {"reason": reason[:300]}
        entry["times"] = entry.get("times", 0) + 1
        entry["at"] = int(time.time())
        known[key] = entry
        save_fixes(known, key)
        return entry.get("fix", "")
    except OSError:
        return ""                                   # a note that cannot be kept must not hide the failure itself


def remember_fix(note: str) -> bool:
    """Ties a short note on what fixed it to the last failure."""
    try:
        key = (DATA / "last-failure.txt").read_text("utf-8")
        known = slowness.load_for_update(DATA / "fixes.json", {})
        if not note.strip() or key not in known:
            return False
        known[key]["fix"] = note.strip()[:500]
        known[key]["at"] = int(time.time())
        save_fixes(known, key)
    except OSError:
        return False
    return True


def changed_files(folder: Path) -> list[str]:
    def git(*args):
        # -z: without it git writes a name with an accent in quotes and codes, which no rule matches.
        done = subprocess.run(["git", "-C", str(folder), *args], capture_output=True, encoding="utf-8", errors="replace",
                              creationflags=NO_WINDOW)
        if done.returncode:
            raise SystemExit("affected needs a git repository: " + done.stderr.strip()[:200])
        return [name for name in done.stdout.split("\0") if name]
    return sorted(set(git("diff", "--name-only", "--relative", "-z", "HEAD")
                      + git("ls-files", "--others", "--exclude-standard", "-z")))


def plan(folder: str, rules: "bytes | None | bool" = False) -> dict:
    """Which commands cover what changed: rules from .spine.json, else pytest files named after the changed ones.
    `rules`: the bytes of .spine.json as already read (None: there is none), so a caller that also checks trust uses
    the very same bytes; left out, the file is read here."""
    root = Path(folder).resolve()
    data = read_rules(root) if rules is False else rules
    try:
        config = {} if data is None else json.loads(data.decode("utf-8-sig"))
    except ValueError:
        raise SystemExit(".spine.json is not valid JSON.")
    odd = rules_trouble(config)
    if odd:
        raise SystemExit(f".spine.json cannot be used: {odd}.")
    commands, uncovered, tests = [], [], []
    for name in changed_files(root):
        matched = [r["run"] for r in config.get("rules") or [] if fnmatch.fnmatch(name, r["changed"])]
        commands += matched
        if matched:
            continue
        path = Path(name)
        found = []
        if path.suffix == ".py" and not config.get("rules"):
            found = [path] if path.name.startswith("test_") else sorted(root.glob(f"**/test_{path.stem}.py"))
            found = [str(f.relative_to(root) if f.is_absolute() else f).replace("\\", "/") for f in found if (root / f).exists()]
        if len(found) > 100:                        # too many to put on one command line: say so, never drop quietly
            found = []
        tests += found
        if not found:
            uncovered.append(name)
    if tests:
        commands.append("python -m pytest --verbosity=0 " + " ".join(f'"{t}"' for t in dict.fromkeys(tests)))
    if uncovered and config.get("full"):
        commands, uncovered = [config["full"]], []
    return {"commands": list(dict.fromkeys(commands)), "not_covered": uncovered[:20]}


def rules_trouble(config) -> str:
    """What is wrong with the shape of a rule file that is good JSON; empty when nothing is."""
    if not isinstance(config, dict):
        return 'it must be an object, like {"full": "npm test"}'
    if not isinstance(config.get("full", ""), str):
        return '"full" must be one command line in quotes'
    rules = config.get("rules") or []
    if not isinstance(rules, list) or not all(
            isinstance(r, dict) and isinstance(r.get("changed"), str) and isinstance(r.get("run"), str) for r in rules):
        return '"rules" must be a list of {"changed": "src/*", "run": "npm test"}'
    return ""


def read_rules(folder) -> "bytes | None":
    """The bytes of the project's .spine.json, read once; None when there is no such file.  Whatever is checked
    (trusted, same as at start) and whatever is run must come from these bytes, never from a second read."""
    try:
        return (Path(folder).resolve() / ".spine.json").read_bytes()
    except OSError:
        return None


def digest_of(data: "bytes | None") -> str:
    return "" if data is None else hashlib.sha256(data).hexdigest()


def lf_digest_of(data: "bytes | None") -> str:
    """The digest with line ends made alike: git on Windows may give a worktree the same file with CRLF."""
    return "" if data is None else hashlib.sha256(data.replace(b"\r\n", b"\n")).hexdigest()


def rules_digest(folder: str) -> str:
    return digest_of(read_rules(folder))


def plain(path: "str | Path") -> str:
    """A folder's place as trust is kept: resolved, and without the \\\\?\\ prefix Spine's own canonical form carries,
    so the folder the person trusted and the project Spine names for a worktree are the same key."""
    text = str(Path(path).resolve())
    if text.startswith("\\\\?\\") and not text.upper().startswith("\\\\?\\UNC\\"):
        text = text[4:]
    return text


def trusted(folder: str, digest: "str | None" = None, project: str = "", lf_digest: str = "") -> bool:
    """A project's .spine.json holds shell commands: they run only after someone here has said yes to this version.
    `digest`: that of bytes the caller has already read (left out, the file is read now).  `project`: the project this
    folder was approved as a work folder of; its rules count when they are byte for byte the ones trusted there."""
    digest_now = rules_digest(folder) if digest is None else digest
    if not digest_now:
        return True                                 # no rules file: only Spine's own pytest commands
    saved = slowness.load(DATA / "trusted.json", {})
    if saved.get(plain(folder)) == digest_now:
        return True
    if not project:
        return False
    there = plain(project)
    return saved.get(there) == digest_now or bool(lf_digest) and saved.get(there + "|lf") == lf_digest


def trust(folder: str) -> int:
    data = read_rules(folder)                       # once: what is shown to be trusted is what these bytes are
    key = plain(folder)
    if data is None:
        print("There is no .spine.json in that folder, so there is nothing to trust.")
        return 1
    try:
        saved = slowness.load_for_update(DATA / "trusted.json", {})      # the other projects' answers are kept
        saved[key] = digest_of(data)
        saved[key + "|lf"] = lf_digest_of(data)
        slowness.save(DATA / "trusted.json", saved)
    except OSError as problem:
        print(f"Not trusted: the list could not be saved ({problem.strerror or problem}). Try again.")
        return 1
    print("Trusted this .spine.json. A change to it needs trusting again.")
    return 0


def run_affected(folder: str) -> int:
    rules = read_rules(folder)                      # once: the plan and the trust check use the same bytes
    todo = plan(folder, rules)
    if todo["not_covered"] and not todo["commands"]:
        print("No rule covers: " + ", ".join(todo["not_covered"]) + "\nRun the full check, or add rules to .spine.json.")
        return 2
    if not todo["commands"]:
        print("Nothing changed.")
        return 0
    if not trusted(folder, digest_of(rules)):
        print("These commands come from .spine.json, which has not been trusted here:")
        print("\n".join("  " + command for command in todo["commands"]))
        print("If they are what you expect: check.py trust --in <folder>")
        return 2
    if todo["not_covered"]:
        print("Not covered by these runs: " + ", ".join(todo["not_covered"]))
    for number, command in enumerate(todo["commands"], 1):
        print(f"affected: {command}", flush=True)
        note = ("Some changed files are not covered: run the full check." if todo["not_covered"]
                else "One of several affected commands: run the full check." if len(todo["commands"]) > 1 else "")
        # A run of everything that is needed is a pass when each command is; an uncovered file never is.
        partial = note if todo["not_covered"] else ""
        # The commands are the project owner's own, from .spine.json, so they run through the shell.
        # `sticky` is saved before the command starts, so a killed one cannot resume into a full pass.
        code = run_watched(folder, command, "affected", key=f"{Path(folder).resolve()}|affected", partial=partial, more=True,
                           sticky=note, pending=number < len(todo["commands"]))
        if code:
            return code
    if todo["not_covered"]:
        print("Incomplete: run the full check, some changed files are not covered.")
        return 2                                    # passing part of it is not passing
    return 0


def from_monitor(log_name: str) -> dict | None:
    """What the running monitor made of the finished run."""
    end = time.time() + 12
    while time.time() < end:
        try:
            for run in ask("/runs"):
                if run["log"].replace("\\", "/").endswith("/" + log_name) and run["state"] != "running":
                    return ask(f"/view?run={run['id'].replace(' ', '%20')}")["run"]
        except (OSError, ValueError, KeyError, TypeError):
            return None
        time.sleep(1)
    return None


def reader() -> "Path | None":
    """`spine-read`, the monitor's own judgement as a program that reads one log and ends.  It builds on any system."""
    names = ("spine-read.exe", "spine-read")
    places = [os.environ.get("SPINE_READ"), *(HERE / n for n in names), *(HERE / "target" / "release" / n for n in names)]
    return next((Path(p) for p in places if p and Path(p).is_file()), None)


def from_reader(log: Path) -> dict | None:
    """With no monitor running: the same answer from `spine-read`, when it is there.  Its trouble is never the run's."""
    exe = reader()
    if not exe:
        return None
    try:
        said = subprocess.run([str(exe), str(log)], capture_output=True, timeout=30, creationflags=NO_WINDOW).stdout
        view = json.loads(said.decode("utf-8", "replace"))
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None
    return view if isinstance(view, dict) and view.get("state") in ("passed", "stopped", "unsure", "ended") else None


def side_build() -> "Path | None":
    """`spine-side`, the side build (the `side` folder): readers for tools the monitor does not know yet.  It is not
    part of an install; it is there only when somebody built it, or named it in SPINE_SIDE (`off` leaves it out)."""
    if os.environ.get("SPINE_SIDE", "").strip().lower() == "off":
        return None
    names = ("spine-side.exe", "spine-side")
    places = [os.environ.get("SPINE_SIDE"), *(HERE / n for n in names),
              *(HERE / "side" / "target" / "release" / n for n in names)]
    return next((Path(p) for p in places if p and Path(p).is_file()), None)


def from_side(log: Path) -> dict | None:
    """What the side build's readers found in the finished log: failures by name, and any reason a pass is not
    proven.  Never a verdict: that comes from the exit code, the monitor or `spine-read` alone, so a side build that
    is old or was changed cannot turn anything into a pass.  Its trouble is never the run's."""
    exe = side_build()
    if not exe:
        return None
    try:
        said = subprocess.run([str(exe), "read", str(log)], capture_output=True, timeout=30, creationflags=NO_WINDOW).stdout
        found = json.loads(said.decode("utf-8", "replace"))
    except (OSError, ValueError, subprocess.TimeoutExpired):
        return None
    return found if isinstance(found, dict) and isinstance(found.get("lines"), list) else None


def tree_state(folder: str) -> str:
    """A fingerprint of the code as it is now; empty outside git.  Finished steps only count while it is the same."""
    out = b""
    for args in (["rev-parse", "HEAD"], ["status", "--porcelain"], ["diff", "HEAD"], ["ls-files", "--others", "--exclude-standard", "-z"]):
        try:
            done = subprocess.run(["git", "-C", folder, *args], capture_output=True, creationflags=NO_WINDOW)
        except OSError:
            return ""                               # no git on this PC
        if done.returncode:
            return ""
        out += done.stdout
    # An edited file git has never seen does not show in any of that: what is in it counts too.
    new = [n for n in done.stdout.split(b"\0") if n]
    if len(new) > 2000:
        return ""                                   # too many to tell: reuse nothing
    for name in new:
        try:
            path = Path(folder, name.decode("utf-8", "replace"))
            size = path.stat().st_size
            out += hashlib.sha256(path.read_bytes() if size <= 2_000_000 else f"{size}:{path.stat().st_mtime_ns}".encode()).digest()
        except OSError:
            return ""
    return hashlib.sha256(out).hexdigest()


def checkpoints() -> dict:
    try:
        found = json.loads((DATA / "checkpoints.json").read_text("utf-8"))
        return found if isinstance(found, dict) else {}
    except (OSError, ValueError):
        return {}


class FileLock:
    """One writer at a time for a short read-merge-write; never held while a command runs.  A lock that cannot be had
    is skipped: losing a checkpoint is better than stopping a run."""

    def __init__(self, path: Path):
        self.path, self.file = path, None

    def __enter__(self):
        try:
            self.path.parent.mkdir(parents=True, exist_ok=True)
            self.file = open(self.path, "a+b")
            if os.name == "nt":
                import msvcrt
                self.file.seek(0)
                msvcrt.locking(self.file.fileno(), msvcrt.LK_LOCK, 1)
            else:
                import fcntl
                fcntl.flock(self.file, fcntl.LOCK_EX)
        except (OSError, ImportError):
            self.__exit__()
        return self

    def __exit__(self, *_):
        if self.file:
            try:
                if os.name == "nt":
                    import msvcrt
                    self.file.seek(0)
                    msvcrt.locking(self.file.fileno(), msvcrt.LK_UNLCK, 1)
            except OSError:
                pass
            self.file.close()
            self.file = None


def save_checkpoint(key: str, entry: dict):
    try:
        DATA.mkdir(parents=True, exist_ok=True)
    except OSError:
        return                                      # losing resume data must not change the run's outcome
    spare = DATA / f"checkpoints.{os.getpid()}.tmp"
    with FileLock(DATA / "checkpoints.lock"):
        try:
            # A damaged file is kept aside; one that cannot be read is left alone, never written over.
            saved = slowness.load_for_update(DATA / "checkpoints.json", {})
            saved.pop(key, None)
            saved[key] = entry
            spare.write_text(json.dumps(dict(list(saved.items())[-40:]), indent=1), "utf-8")
            slowness.replace(spare, DATA / "checkpoints.json")
        except OSError:
            spare.unlink(missing_ok=True)           # losing resume data must not change the run's outcome


def reached(log: Path) -> tuple[list[str], list[str]]:
    """(steps the log says finished, tests it says failed).  A build prints a step's time line once it succeeded.
    Read a line at a time: a log of a gigabyte must not need gigabytes here."""
    steps: list[str] = []
    failed: list[str] = []
    for path in (log, log.with_suffix(".err")):
        try:
            with open(path, "r", encoding="utf-8", errors="replace") as f:
                more = False                        # the rest of a line longer than the limit is not a new line
                while True:
                    line = f.readline(1_000_000)
                    if not line:
                        break
                    was_more, more = more, not line.endswith("\n")
                    if was_more:
                        continue
                    line = line.rstrip("\n")
                    found = re.match(r"\[time\] (.+?): \d+:\d+[ \t]*$", line)
                    if found:
                        steps.append(found[1])
                        continue
                    # A test's name, up to pytest's " - reason"; "FAILED (failures=1)" is unittest's total, not a test.
                    # Cargo's documentation tests have spaces in their names: "src/lib.rs - add (line 2)".
                    found = re.match(r"FAILED (?!\()(.+?)(?: - .*)?\s*$", line) \
                        or re.match(r"test (\S+)(?: - should panic)? \.\.\. FAILED", line) \
                        or re.match(r"test (\S+ - .+?) \.\.\. FAILED", line)
                    if found:
                        failed.append(found[1][:300])
        except OSError:
            pass
    return list(dict.fromkeys(steps)), list(dict.fromkeys(failed))


def narrowed(command: list[str] | str, failed: list[str]) -> list[str] | str:
    """The same command, running only what failed, where the test tool can do that."""
    words = command if isinstance(command, str) else subprocess.list2cmdline(command)
    if not failed:
        return command
    # Only a command that is one known runner and nothing else: an option added to anything more could reach the wrong program.
    steps = words_of(words)
    if len(steps) != 1 or len(steps[0]) != 1:
        return command
    tools, listing, _ = tools_of(steps[0][0])
    if tools == ["pytest"] and "--last-failed" not in words:
        return f"{command} --last-failed" if isinstance(command, str) else [*command, "--last-failed"]
    # Every one of them, or the whole command: a name cargo cannot be given (a documentation test) must not be left out.
    names = failed if len(failed) <= 30 and all(re.fullmatch(r"[\w:]+", f) for f in failed) else []
    if tools == ["cargo"] and "--" not in steps[0][0] and names:
        return f"{command} -- {' '.join(names)}" if isinstance(command, str) else [*command, "--", *names]
    return command


def resume(folder: str, name: str = "", dry: bool = False) -> int:
    """Picks the last unfinished or failed run of this folder back up."""
    here = str(Path(folder).resolve())
    found = [(k, e) for k, e in checkpoints().items() if e.get("folder") == here and (e.get("exit") != 0 or e.get("pending"))
             and (not name or e.get("name") == name)]
    if not found:
        print("Nothing to resume here: the last run passed, or none was watched.")
        return 0
    key, entry = found[-1]
    same = bool(entry.get("state")) and entry["state"] == tree_state(here)
    done = entry.get("done", []) if same else []
    command = narrowed(entry["command"], entry.get("failed", []))
    shown = command if isinstance(command, str) else subprocess.list2cmdline(command)
    print(f"resume: {shown}")
    if done:
        print("already done, skipped by scripts that read SPINE_DONE: " + ", ".join(done))
    elif entry.get("done"):
        print("The code changed since that run, so every step runs again.")
    if entry.get("failed"):
        print(f"{len(entry['failed'])} failed test(s) first. Run the whole check once before calling it done.")
    if dry:
        return 0
    partial = "Only the unfinished part ran. Run the whole check once." if done or command != entry["command"] else ""
    sticky = entry.get("sticky", "")
    return run_watched(here, command, entry.get("name", ""), done, key, partial=partial or sticky, sticky=sticky)


def tail(path: Path, lines: int = 12) -> list[str]:
    """The end of a log, however big it is."""
    try:
        with open(path, "rb") as f:
            f.seek(max(0, f.seek(0, os.SEEK_END) - 65536))
            text = ANSI.sub("", f.read().decode("utf-8", "replace"))
        # The wrapper's own lines are not the command's output.
        return [x for x in text.splitlines() if x.strip() and not x.startswith("[check] ")][-lines:]
    except OSError:
        return []


# rustc's own error line.  Cargo's closing lines ("could not compile", "test failed") only say that something broke.
RUST_ERROR = re.compile(r"^error(?:\[E\d+\])?: (?!could not compile|test failed|aborting|\d+ targets? failed)")


def why_lines(path: Path) -> list[str]:
    """With no monitor to ask: what the log says went wrong, with the same things hidden as the monitor hides."""
    return [slowness.hide_secrets(line) for line in raw_why_lines(path)]


def raw_why_lines(path: Path) -> list[str]:
    """The first Rust compile error in a log, or its end.  Cargo writes warnings after the error, so the end alone can
    leave the error out."""
    try:
        with open(path, "rb") as f:
            for raw in f:
                if RUST_ERROR.match(raw.decode("utf-8", "replace")):
                    block = [raw, *(f.readline() for _ in range(11))]
                    return digest([x.decode("utf-8", "replace").rstrip() for x in block]) + tail(path, 1)
    except OSError:
        pass
    return tail(path)


PYTEST_END = re.compile(r"^(?:=+ )?((?:\d+ [a-z ]+?(?:, )?)+|no tests ran) in [\d.]+s(?: \([^)]*\))?(?: =+)?$")
# The last line of a run that was only asked to list its tests.
PYTEST_LISTED = re.compile(r"^(?:=+ )?(?:(?:\d+/)?\d+ tests? collected|no tests collected)\b.* in [\d.]+s")
# pytest -q has no header: its progress line, with the percentage it always prints, is all that says a session began.
PROGRESS = re.compile(r"^[.FsxXE]+\s+\[\s*\d+%\]$")
# A bare line of dots comes from unittest, or from the tests of a cargo run.
DOTS = re.compile(r"^(?=[.FE]|[sxX]+[.FE])[.FsxXE]+$")
# Another tool's own words for "this failed", for when a script drops its exit code.  The monitor (src/run.rs) keeps
# the very same list: test_spine.py fails if the two differ.
FAILURE = re.compile(r"^error\[E\d+\]:|^error: (?:could not compile|test failed|aborting)|^npm (?:ERR!|error)(?:\s|$)|^error TS\d+|: (?:fatal )?error (?:TS|CS|C|LNK|MSB)\d+|^--- FAIL:"
                     r"|^Tests:\s+[1-9]\d* failed|^Build FAILED|^FAILURE: Build failed|^BUILD FAILED"
                     r"|^FAIL \[|^FAIL  |^FAILED |^test result: FAILED|^Summary \[.*\b[1-9]\d* failed"
                     r"|^make(?:\[\d+\])?: \*\*\* |^CMake Error|^panic: |^Unhandled exception|^\S+:\d+:\d+: (?:fatal )?error: |^error: (?:failed to|linking|linker|subprocess)"
                     r"|^\s*Tests\s+[1-9]\d* failed|^Failed!\s+- Failed:\s*[1-9]|^\[ERROR\] Tests run:.*(?:Failures|Errors): [1-9]|^FAIL\t")
# A PowerShell error record.  The same words in documentation, or in the NativeCommandError wrapper, are not one.
POWERSHELL_ERROR = re.compile(r"^\s*\+?\s*FullyQualifiedErrorId\s*:\s*\S")
# A runner's own way of saying it found nothing to run (often with a flag that makes that exit 0).
NOTHING = re.compile(r"^No tests found\b|^No test files found\b|^0 passing\b|^No tests were found|^No test matches the given|^No test is available|\b0 tests run:")
ANSI = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
EXECUTED = ("passed", "failed", "error", "errors", "xfailed", "xpassed")
LISTING_FLAGS = {"--collect-only", "--co", "--no-run", "--list", "--help", "--version", "-h"}
SHELLS = {"bash": ("-c",), "sh": ("-c",), "zsh": ("-c",), "cmd": ("/c", "/k"), "powershell": ("-command", "-c"),
          "pwsh": ("-command", "-c")}
RUN_FIRST = {"uv", "poetry", "pipenv", "pdm", "hatch"}
SKIPPED_WORDS = {"env", "time", "nice", "nohup", "sudo", "call"}
CARGO_VALUES = {"--manifest-path", "-C", "--config", "-Z", "--color", "--target-dir"}


def words_of(command: str) -> list[list[list[str]]]:
    """The command split the way a shell would, quotes respected: steps (joined by && ; or a new line), each with the
    parts that are alternatives or a pipe (|| | &), each part as its words."""
    steps: list[list[list[str]]] = [[[]]]
    word, quote, started, i = "", "", False, 0

    def end_word():
        nonlocal word, started
        if started:
            steps[-1][-1].append(word)
        word, started = "", False

    while i < len(command):
        c, two = command[i], command[i:i + 2]
        if quote:
            if c == quote:
                quote = ""
            else:
                word += c
        elif c in "\"'" and not (c == "'" and word and "'" not in command[i + 1:]):
            quote, started = c, True                # an apostrophe inside a name (O'Brien) is not a quote
        elif two in ("&&", "||") or c in ";\n|" or (c == "&" and command[i - 1:i] not in ("<", ">")):
            end_word()
            if two == "&&" or c in ";\n":
                steps.append([[]])
            else:
                steps[-1].append([])
            i += 1 if two in ("&&", "||") else 0
        elif c.isspace():
            end_word()
        else:
            word, started = word + c, True
        i += 1
    end_word()
    return steps


def program(word: str) -> str:
    """What a program is called, whatever its folder, case or suffix."""
    name = re.split(r"[\\/]", word)[-1].casefold()
    return re.sub(r"\.(?:exe|cmd|bat|com)$", "", name)


def tools_of(words: list[str], depth: int = 0) -> tuple[list[str], bool, list[str]]:
    """(the test tools this one command runs, whether it is only listing or asking for a version, the tools of a
    command line it hands to a shell)."""
    i = 0
    while i < len(words) and (program(words[i]) in SKIPPED_WORDS or re.fullmatch(r"\w+=.*", words[i])):
        i += 1
    if i >= len(words) or depth > 4:
        return [], False, []
    name, rest = program(words[i]), words[i + 1:]
    listing = any(w in LISTING_FLAGS for w in rest)
    if name in ("pytest", "py.test"):
        return ["pytest"], listing, []
    if re.fullmatch(r"pythonw?[\d.]*|py", name):
        skip = False
        for j, w in enumerate(rest):
            if skip:
                skip = False                        # the value of -X or -W is not a script
                continue
            if w == "-m":
                module = rest[j + 1] if j + 1 < len(rest) else ""
                return ([module] if module in ("pytest", "unittest") else []), listing, []
            if not w.startswith("-"):
                break                               # a script: its arguments are its own business
            if w == "-c":
                break
            skip = w in ("-X", "-W")
        return [], False, []
    if name == "cargo":
        skip = False
        for w in rest:
            if skip:
                skip = False
            elif w in CARGO_VALUES:
                skip = True
            elif not w.startswith(("-", "+")):
                return (["cargo"] if w in ("test", "t") else []), listing, []
        return [], False, []
    if name in RUN_FIRST and "run" in rest:
        return tools_of(rest[rest.index("run") + 1:], depth + 1)
    if name in SHELLS:
        flags = SHELLS[name]
        for j, w in enumerate(rest):
            if w.casefold() in flags:
                return [], False, unlisted_tools(" ".join(rest[j + 1:]), depth + 1)
    return [], False, []


def unlisted_tools(command: str, depth: int = 0) -> list[str]:
    """The test tools the command asks to run tests, not merely to list, build or name their version.  A tool named in
    two steps joined by && or ; is listed twice: each of those steps must give its own result."""
    found = []
    for step in words_of(command):
        names, nested = set(), []
        for part in step:
            tools, listing, inside = tools_of(part, depth)
            if not listing:
                names |= set(tools)
            nested += inside
        found += sorted(names) + nested
    return found


def open_log(path: Path, header: bool):
    """The child's own text: after the wrapper's header, in the encoding the child wrote (a mark says UTF-16)."""
    import io
    f = open(path, "rb")
    try:
        while header:
            at, line = f.tell(), f.readline()
            if line.startswith(b"[check] ") and line.rstrip() != b"[check] receipt":
                continue
            if line.rstrip() != b"[check] receipt":
                f.seek(at)                          # no header on this log
            break
        at, mark = f.tell(), f.read(3)
        f.seek(at)
        encoding = "utf-16" if mark[:2] in (b"\xff\xfe", b"\xfe\xff") else "utf-8-sig"
        return io.TextIOWrapper(f, encoding=encoding, errors="replace", newline=None)   # a bare CR is a line end too
    except BaseException:
        f.close()
        raise


class Evidence:
    """What a command's output says about whether its tests really ran, kept per runner and per result."""

    def __init__(self):
        self.failed = self.nothing = self.gap = self.orphaned = self.cargo_short = self.unit_cut = False
        self.gap_said = ""
        self.collected = self.results = self.executed = self.deselected = self.last = 0
        self.s_collected = self.s_results = self.s_deselected = 0
        self.s_from = self.from_collect = False
        self.sessions = 0                           # pytest sessions with a header and no result line yet
        self.pytest_open = self.dots_open = False   # progress lines nothing has answered yet
        self.pytest_runs: list[int] = []            # tests each pytest result line says ran
        self.cargo_started = self.cargo_ended = 0
        self.cargo_block = None                     # tests the open libtest block announced
        self.unit_pending = None                    # a `Ran N tests` line still waiting for its OK or FAILED
        self.unit_runs: list[int] = []
        self.playwright = self.playwright_result = False
        self.tap = False                            # TAP output: its blocks end with a line of three dots

    def end_stream(self):
        if self.unit_pending is not None:
            self.unit_cut, self.unit_pending = True, None

    def feed(self, line: str):
        self.failed |= bool(FAILURE.search(line)) or (bool(POWERSHELL_ERROR.search(line)) and "NativeCommandError" not in line)
        self.nothing |= bool(NOTHING.search(line))
        if found := re.match(r"(?:collecting[ .]*)?collected (\d+) items?", line):
            self.last = int(found[1])
            self.collected += self.last
            self.s_collected += self.last
            self.from_collect = self.s_from = True
        elif found := re.match(r"\d+ workers? \[(\d+) items?\]", line):
            self.collected += int(found[1])
            self.s_collected += int(found[1])
        elif re.match(r"=+ test session starts =+$", line):
            self.orphaned |= self.pytest_open or self.dots_open     # a quiet run before this one never finished
            self.sessions += 1
            self.pytest_open = self.dots_open = False
            self.last = 0
            self.s_collected = self.s_results = self.s_deselected = 0
            self.s_from = False
        elif PYTEST_LISTED.match(line):
            self.sessions = max(self.sessions - line.startswith("="), 0)
            self.pytest_open = self.dots_open = False
            self.collected -= self.last
            self.s_collected -= self.last
            self.last = 0
        elif found := PYTEST_END.match(line):
            # pytest -q has no header and prints its result bare: it closes no other session.
            self.sessions = max(self.sessions - line.startswith("="), 0)
            self.pytest_open = self.dots_open = False
            ran = 0
            for number, word in re.findall(r"(\d+) ([a-z ]+)", found[1]):
                word, number = word.strip(), int(number)
                if word in EXECUTED or word == "skipped":
                    self.results += number
                    self.s_results += number
                    ran += number if word != "skipped" else 0
                    self.failed |= word in ("failed", "error", "errors") and number > 0
                elif word == "deselected":
                    self.deselected += number
                    self.s_deselected += number
            self.executed += ran
            self.pytest_runs.append(ran)
            # Each session must account for its own tests: a later one cannot make up for an earlier gap.
            short = bool(self.s_collected) and self.s_results + (self.s_deselected if self.s_from else 0) < self.s_collected
            if short and not self.gap:
                self.gap_said = f"{self.s_collected} tests were collected but only {self.s_results} reported a result."
            self.gap |= short
            self.s_collected = self.s_results = self.s_deselected = 0
            self.s_from = False
        elif found := re.match(r"running (\d+) tests?$", line):
            self.cargo_started += 1
            self.cargo_block = int(found[1])
        elif line.startswith("test result: "):
            self.cargo_ended += 1
            self.dots_open = False
            if counts := re.search(r"(\d+) passed; (\d+) failed(?:; (\d+) ignored)?(?:; (\d+) measured)?", line):
                passed, failed, ignored, measured = (int(n or 0) for n in counts.groups())
                self.executed += passed + failed
                self.failed |= failed > 0                   # a footer that says ok and counts failures contradicts itself
                if self.cargo_block is not None and passed + failed + ignored + measured != self.cargo_block:
                    self.cargo_short = True
            self.cargo_block = None
        elif found := re.match(r"Ran (\d+) tests? in ", line):
            self.unit_cut |= self.unit_pending is not None
            self.unit_pending = int(found[1])
            self.dots_open = False
        elif self.unit_pending is not None and (line == "OK" or line.startswith(("OK (", "FAILED ("))):
            skipped = re.search(r"skipped=(\d+)", line)
            ran = max(self.unit_pending - int(skipped[1] if skipped else 0), 0)   # more skips than tests: nothing is proven
            self.unit_runs.append(ran)
            self.executed += ran
            self.unit_pending = None
        elif found := re.match(r"Running (\d+) tests? using \d+ workers?", line):
            self.playwright = True
        elif found := re.match(r"(\d+) (?:passed|failed|flaky)\b", line):
            self.playwright_result |= int(found[1]) > 0
            self.executed += int(found[1]) if self.playwright else 0
        elif PROGRESS.match(line):
            self.pytest_open = True
            self.failed |= bool(re.search("[FE]", line.split()[0]))
        elif re.match(r"TAP version \d+$", line):
            self.tap = True
        elif DOTS.match(line) and self.cargo_started == self.cargo_ended and not (self.tap and line == "..."):
            self.dots_open = True


def doubt(log: Path, command: str) -> str:
    """Why an exit code of 0 does not prove the tests passed; empty when nothing speaks against it."""
    seen = Evidence()
    for path in (log, log.with_suffix(".err")):
        try:
            with open_log(path, path == log) as f:
                for raw in f:
                    seen.feed(ANSI.sub("", raw).strip())
        except OSError as problem:
            if path != log and isinstance(problem, FileNotFoundError):
                continue                            # a log with no separate error stream
            return "The log could not be read back, so the result is not proven."
        seen.end_stream()
    if seen.failed:
        return "The output shows a failure, but the command still reported success."
    if seen.gap:
        return seen.gap_said
    if seen.collected and seen.results + (seen.deselected if seen.from_collect else 0) < seen.collected:
        return f"{seen.collected} tests were collected but only {seen.results} reported a result."
    if seen.cargo_started > seen.cargo_ended:
        return "A Rust test program stopped before giving its result."
    if seen.cargo_short:
        return "A Rust test program gave a result for fewer tests than it started."
    if seen.orphaned or seen.sessions or seen.pytest_open or seen.dots_open:
        return "A pytest run started and never gave its result line (-qq hides it: use one -q at most)."
    if seen.unit_cut or seen.unit_pending is not None:
        return "A unittest run ended without its result line."
    ended = {"pytest": len(seen.pytest_runs), "cargo": seen.cargo_ended, "unittest": len(seen.unit_runs)}
    wanted = unlisted_tools(command)
    missing = [name for name in dict.fromkeys(wanted) if name in ended and ended[name] < wanted.count(name)]
    if missing:
        return f"A {missing[0]} run ended without its result line."
    # Each result of a tool the command names must itself have run something: a second suite of only skips is no pass.
    for name, ran in (("pytest", seen.pytest_runs), ("unittest", seen.unit_runs)):
        if name in wanted and 0 in ran:
            return "No tests ran."
    if seen.playwright and not seen.playwright_result:
        return "No tests ran."
    if not seen.executed and (seen.pytest_runs or seen.cargo_started or seen.cargo_ended or seen.unit_runs or seen.nothing):
        return "No tests ran."
    return ""


def plain_title(folder: str, command, explicit: str = "") -> str:
    """What the window calls a run: the project and what is being done, never the raw command."""
    if explicit:
        return explicit
    project = Path(folder).name
    for manifest, pattern in (("Cargo.toml", r'^name\s*=\s*"([^"]+)"'), ("package.json", r'"name"\s*:\s*"([^"]+)"')):
        try:
            found = re.search(pattern, (Path(folder) / manifest).read_text("utf-8", "replace"), re.M)
        except OSError:
            continue
        if found:
            project = found[1].split("/")[-1]
            break
    words = command if isinstance(command, str) else " ".join(command)
    low = words.lower()
    kind = ("Tests" if re.search(r"\b(pytest|unittest|tests?|jest|vitest)\b", low)
            else "Lint" if re.search(r"\b(lint|clippy|ruff|flake8|eslint)\b", low)
            else "Build" if re.search(r"\b(build|compile|installer|make|msbuild|cmake|pyinstaller)\b", low)
            else "Run")
    return f"{project[:1].upper()}{project[1:]} \u00b7 {kind}"


class Job:
    """Windows only: the job object a managed run's command lives in.  It is made before the command, the command is
    started suspended and put in it, and only then does it run, so nothing it starts, however fast, can be outside.
    When the run ends, everything still in it is ended; closing it (this wrapper going away) does the same."""

    def __init__(self):
        import ctypes
        from ctypes import wintypes

        class Basic(ctypes.Structure):
            _fields_ = [("PerProcessUserTimeLimit", ctypes.c_int64), ("PerJobUserTimeLimit", ctypes.c_int64),
                        ("LimitFlags", wintypes.DWORD), ("MinimumWorkingSetSize", ctypes.c_size_t),
                        ("MaximumWorkingSetSize", ctypes.c_size_t), ("ActiveProcessLimit", wintypes.DWORD),
                        ("Affinity", ctypes.c_size_t), ("PriorityClass", wintypes.DWORD), ("SchedulingClass", wintypes.DWORD)]

        class Counts(ctypes.Structure):
            _fields_ = [(n, ctypes.c_uint64) for n in ("r", "w", "o", "rb", "wb", "ob")]

        class Extended(ctypes.Structure):
            _fields_ = [("Basic", Basic), ("Io", Counts), ("ProcessMemoryLimit", ctypes.c_size_t),
                        ("JobMemoryLimit", ctypes.c_size_t), ("PeakProcessMemoryUsed", ctypes.c_size_t),
                        ("PeakJobMemoryUsed", ctypes.c_size_t)]

        self.k = k = ctypes.WinDLL("kernel32", use_last_error=True)
        self.ctypes, self.wintypes = ctypes, wintypes
        k.CreateJobObjectW.restype = ctypes.c_void_p
        k.CreateJobObjectW.argtypes = [ctypes.c_void_p, wintypes.LPCWSTR]
        k.SetInformationJobObject.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
        k.AssignProcessToJobObject.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        k.IsProcessInJob.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.POINTER(wintypes.BOOL)]
        k.TerminateJobObject.argtypes = [ctypes.c_void_p, wintypes.UINT]
        k.CloseHandle.argtypes = [ctypes.c_void_p]
        self.handle = k.CreateJobObjectW(None, None)
        info = Extended()
        info.Basic.LimitFlags = 0x2000                  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not self.handle or not k.SetInformationJobObject(self.handle, 9, ctypes.byref(info), ctypes.sizeof(info)):
            raise OSError(f"the job object could not be made (error {ctypes.get_last_error()})")

    def hold(self, child: subprocess.Popen):
        """Puts the (suspended) command in the job and checks that it is there.  Raises OSError when it cannot."""
        k, ctypes = self.k, self.ctypes
        if not k.AssignProcessToJobObject(self.handle, int(child._handle)):
            raise OSError(f"the command could not be put in the job (error {ctypes.get_last_error()})")
        inside = self.wintypes.BOOL()
        if not k.IsProcessInJob(int(child._handle), self.handle, ctypes.byref(inside)) or not inside.value:
            raise OSError("the command is not in the job after all")

    def release(self, child: subprocess.Popen):
        """Lets the command run (it was started suspended)."""
        nt = self.ctypes.WinDLL("ntdll")
        nt.NtResumeProcess.argtypes = [self.ctypes.c_void_p]
        if nt.NtResumeProcess(int(child._handle)) != 0:
            raise OSError("the command could not be let go after it was put in the job")

    def end(self):
        """Ends whatever is still in the job (the command's own helpers) and lets go of it.  Only members of this one
        job: no process is looked up by name or number."""
        if self.handle:
            self.k.TerminateJobObject(self.handle, 1)
            self.k.CloseHandle(self.handle)
            self.handle = None


def contain() -> "Job | None":
    """The job a managed run's command goes in, or None when it cannot be made (the caller refuses to run then)."""
    if os.name != "nt":
        return None
    try:
        return Job()
    except (OSError, AttributeError, ValueError):
        return None


def child_env(done: list[str] | None) -> dict:
    return {**{k: v for k, v in os.environ.items() if k not in ("SPINE_RUN_ID", "SPINE_NO_START")},
            "PYTHONUNBUFFERED": "1", "SPINE_DONE": ";".join(done or [])}


# How long a command that was asked to stop (Ctrl+Break) gets to finish by itself before it is ended.
try:
    STOP_GRACE = float(os.environ.get("SPINE_STOP_GRACE") or 3)
except ValueError:
    STOP_GRACE = 3.0
asked_to_stop = False


def on_break(*_):
    global asked_to_stop
    asked_to_stop = True


def wait_for_command(child: subprocess.Popen) -> tuple[int, bool]:
    """(exit code, was it asked to stop).  Spine's Stop sends this wrapper Ctrl+Break: the command gets the same, a few
    seconds to clean up, and is then ended with everything it started."""
    asked_at = None
    while True:
        try:
            return child.wait(timeout=0.2), asked_at is not None
        except subprocess.TimeoutExpired:
            pass
        if asked_to_stop and asked_at is None:
            asked_at = time.monotonic()
            try:
                os.kill(child.pid, signal.CTRL_BREAK_EVENT)         # it was started in a group of its own
            except (OSError, AttributeError, ValueError):
                pass
        if asked_at is not None and time.monotonic() - asked_at > STOP_GRACE:
            subprocess.run(["taskkill", "/PID", str(child.pid), "/T", "/F"], capture_output=True, creationflags=NO_WINDOW)
            child.kill()


def run_unwatched(folder: str, command: list[str] | str, done: list[str] | None) -> int:
    """Spine cannot keep a log (disk full, folder locked, antivirus): the user's command still runs, and its own exit
    code is what counts.  Its output goes to this console instead."""
    print("Spine could not write its log; running without it.", flush=True)
    shell = isinstance(command, str)
    args = command if shell else [shutil.which(command[0]) or command[0], *command[1:]]
    try:
        code = subprocess.Popen(args, shell=shell, cwd=folder, env=child_env(done)).wait()
    except OSError as problem:
        print(f"Could not start: {could_not_start(command, problem)}")
        return 1
    print(f"exit {code}")
    return 1 if code else 0


def could_not_start(command: list[str] | str, problem: OSError) -> str:
    """One plain line for a command that never began, instead of a Python traceback."""
    first = (command.split() or [""])[0] if isinstance(command, str) else command[0]
    program = Path(first.strip('"')).name or first
    if isinstance(problem, FileNotFoundError) or getattr(problem, "winerror", 0) == 2:
        return f"{program}: program not found"
    if isinstance(problem, NotADirectoryError) or getattr(problem, "winerror", 0) in (267, 206):
        return f"{program}: the folder to run in is not a folder, or its path is too long"
    if isinstance(problem, PermissionError):
        return f"{program}: not allowed to start it"
    return f"{program}: {problem.strerror or problem}"


def run_watched(folder: str, command: list[str] | str, name: str = "", done: list[str] | None = None,
                key: str = "", profile: str = "", verify: str = "",
                partial: str = "", more: bool = False, sticky: str = "",
                pending: bool = False, title: str = "") -> int:
    """The command's output goes to a log the monitor follows; the caller only gets the outcome."""
    stopped = False
    # A run Spine started must be contained and logged, or it does not run: nothing it starts may outlive it unseen.
    managed = bool(re.fullmatch(r"[0-9a-f]{16}", os.environ.get("SPINE_RUN_ID", "")))

    def cannot_log():
        if managed:
            print("Could not start: Spine could not keep a log for this run, and a run Spine started is not run without one.", flush=True)
            return 127
        return run_unwatched(folder, command, done)

    try:
        (DATA / "runs").mkdir(parents=True, exist_ok=True)
    except OSError:
        return cannot_log()
    # Spine, starting a run for Claude, names it first so the number is known before anything has been written.
    wanted = os.environ.get("SPINE_RUN_ID", "")
    by_spine = bool(wanted)                          # Spine can end this run from outside: nothing may outlive it
    run_id = wanted if re.fullmatch(r"[0-9a-f]{16}", wanted) and not list((DATA / "runs").glob(f"*-{wanted}.log")) \
        else secrets.token_hex(8)
    log = DATA / "runs" / f"check-{time.strftime('%Y%m%d-%H%M%S')}-{run_id}.log"
    # The name ties this run to earlier ones like it, so the window can say how long is left.
    explicit_name = name
    name = name or " ".join([Path(command[0]).stem] + [a for a in command[1:] if a != "-m"])
    here = str(Path(folder).resolve())
    # Two different commands under one label are two checkpoints: a pass of one must not hide the failure of the other.
    key = key or f"{here}|{name}|{hashlib.sha256(str(command).encode()).hexdigest()[:8]}"
    # Written before the run starts, so a run that is killed can still be resumed.
    entry = {"folder": here, "name": name, "command": command, "state": tree_state(here), "done": done or [],
             "failed": [], "exit": None, "when": time.strftime("%Y-%m-%d %H:%M"), "sticky": sticky, "pending": pending}
    original = checkpoints().get(key, {}).get("command") if done is not None else None
    if original:                                    # keep the full command, not the narrowed one
        entry["command"] = original
    save_checkpoint(key, entry)
    try:
        out = open(log, "xb")
        try:
            err = open(log.with_suffix(".err"), "wb")
        except OSError:
            out.close()
            raise
    except OSError:
        return cannot_log()
    with out, err:
        # With a receipt promised, nothing the command prints can end the run early: only its real exit does.
        session = re.sub(r"[^\w-]", "", os.environ.get("CLAUDE_CODE_SESSION_ID", ""))[:80]
        mine = f"[check] session {session}\n" if session else ""
        shown = f"[check] title {title or plain_title(here, command, explicit_name)}\n"
        one_line = " ".join(f"[check] run: {name[:60]}".split())
        shown = " ".join(shown.split()) + "\n"
        out.write(f"{one_line}\n[check] pid {os.getpid()}\n{mine}{shown}[check] receipt\n".encode())
        out.flush()
        started = time.monotonic()
        # shutil.which finds npm.cmd and friends, which Windows will not start by their bare name.
        shell = isinstance(command, str)            # a command line from the project's own rules
        args = command if shell else [shutil.which(command[0]) or command[0], *command[1:]]
        print(f"watching: {log}", flush=True)
        job = None
        if by_spine and os.name == "nt":
            job = contain()
        try:
            if by_spine and os.name == "nt" and job is None:
                raise OSError("Spine could not set up the container that holds the command and what it starts")
            # By Spine: in a group of its own, on this wrapper's hidden console, so Spine's Stop can ask it politely.
            # Started suspended, put in its job, checked, and only then let go.
            child = subprocess.Popen(args, shell=shell, cwd=folder, stdout=out, stderr=err,
                                     creationflags=(0x00000200 if by_spine and os.name == "nt" else 0) | (0x4 if job else 0),
                                     env=child_env(done))
            if job:
                try:
                    job.hold(child)
                    job.release(child)
                except OSError:
                    child.kill()
                    child.wait()
                    raise
        except OSError as problem:                  # a typo, a missing program, a folder path Windows will not accept
            said = f"Could not start: {could_not_start(command, problem)}"
            if job:
                job.end()
            out.write(f"{said}\n".encode())
            print(said, flush=True)
            code = 127
        else:
            if by_spine and hasattr(signal, "SIGBREAK"):
                signal.signal(signal.SIGBREAK, on_break)
            try:
                code, stopped = wait_for_command(child)
            finally:
                if job:
                    job.end()                       # the run's own helpers end with it, whatever they were
            if stopped:
                code = code or 130                  # a run somebody stopped is never a pass, however politely it ended
    took = int((time.monotonic() - started) * 1000)
    # Written whole or not at all, after the child has ended, with how much each stream holds.
    shown = command if isinstance(command, str) else subprocess.list2cmdline(command)
    wrong = "" if code else doubt(log, shown)
    unproven = "" if code else (wrong or partial)
    try:
        slowness.save(log.with_suffix(".done"), {"exit": code, "out": log.stat().st_size,
                                                  "err": log.with_suffix(".err").stat().st_size, "ms": took,
                                                  "doubt": unproven})
        with open(log, "ab") as out:
            out.write(f"\n[check] exit {code}\n".encode())
    except OSError:
        pass                                        # Spine's own trouble never changes how the command ended
    steps, failures = reached(log)
    # Asked before anything is recorded: the monitor reads more than this script does.
    seen = {} if stopped else from_monitor(log.name) or from_reader(log) or {}
    # The side build adds names and can take a pass back.  The verdict above is never taken from it.
    side = {} if stopped else from_side(log) or {}
    named = [line[:400] for line in side.get("lines", []) if isinstance(line, str)][:12]
    if not code and not unproven and seen.get("state") in ("unsure", "stopped", "ended"):
        wrong = unproven = str(seen.get("diagnosis", {}).get("why") or side.get("against_a_pass")
                               or "The monitor saw a failure in the output.")
    if not code and not unproven and side.get("against_a_pass"):
        wrong = unproven = str(side["against_a_pass"])      # a reader can only ever take a pass back
    # The state is taken again: a build may write files, and what was built is what counts.
    # An unproven run is not a passed one, and none of its steps count as done.
    entry.update(done=[] if unproven else list(dict.fromkeys((done or []) + steps)), failed=failures,
                 exit=code or (2 if unproven else 0), state=tree_state(here))
    save_checkpoint(key, entry)
    if code and (entry["done"] or failures):
        print("saved: `check.py resume` continues from here")
    try:
        slow = slowness.report(DATA, run_id, slowness.opaque(here, str(entry["command"]), profile), log, took, code or (2 if unproven else 0), verify)
    except OSError:
        slow = None                                # a locked history file is not the command's failure
    failed = seen.get("tests", {}).get("failed", 0)
    print(f"exit {code}" + (f", {failed} test(s) failed" if failed else ""))
    if unproven:
        print(f"NOT A PASS: {unproven}")
    for line in seen.get("details", {}).get("summaries", [])[-3:]:
        print(line)
    told = seen.get("diagnosis")
    if (code or unproven) and named:
        # A reader of the side build named what failed, where and why: that is shorter than the end of the output.
        if code and told and not told["why"].startswith("A step stopped with an error"):
            print(f"WHY: {told['why']}\nNEXT: {told['next']}")
        # A doubt already given as the reason is not said twice.
        rest = [line for line in named if not (unproven and line.endswith(unproven))]
        if rest:
            print("\n".join(rest))
        fix = seen_failure(told["why"]) if code and told else ""
        if fix:
            print(f"SEEN BEFORE. What fixed it: {fix}")
    elif code and told:
        # A reason with no lines to show for it is not enough to act on: the end of each stream goes with it.
        shown = digest(told["lines"]) or [x for path in (log, log.with_suffix(".err")) for x in why_lines(path)]
        print("\n".join([f"WHY: {told['why']}", f"NEXT: {told['next']}"] + shown))
        fix = seen_failure(told["why"])
        if fix:
            print(f"SEEN BEFORE. What fixed it: {fix}")
    elif code:                                     # the monitor could not say: the end of each stream
        for path in (log, log.with_suffix(".err")):
            print("\n".join(why_lines(path)))
    try:
        said = slowness.line(slow, slowness.load(DATA / "slowness" / "names.json", {})) if slow else ""
    except OSError:
        said = ""
    if said:
        print(said)
    # `more`: the caller has further commands, and being one part of them is not this command's failure.
    return 1 if code else 2 if (wrong if more else unproven) else 0


def refuse_logged(folder: str, name: str, why: str) -> int:
    """A run Spine started that cannot go ahead (the project's rules changed since the start): the reason is written as
    the run's own log, so the person and Claude read it instead of finding a run that simply never appeared."""
    run_id = os.environ.get("SPINE_RUN_ID", "")
    said = f"Could not start: {why}"
    print(said, flush=True)
    if not re.fullmatch(r"[0-9a-f]{16}", run_id):
        return 2
    try:
        (DATA / "runs").mkdir(parents=True, exist_ok=True)
        log = DATA / "runs" / f"check-{time.strftime('%Y%m%d-%H%M%S')}-{run_id}.log"
        log.write_bytes(f"[check] run: {name[:60]}\n[check] pid {os.getpid()}\n[check] title {name[:60]}\n[check] receipt\n{said}\n\n[check] exit 126\n".encode())
        log.with_suffix(".err").write_bytes(b"")
        slowness.save(log.with_suffix(".done"), {"exit": 126, "out": log.stat().st_size, "err": 0, "ms": 0, "doubt": ""})
    except OSError:
        pass
    return 2


def profile_checked(folder: str, name: str, expect: str = "", project: str = "") -> tuple[str, str, str]:
    """(command line, "", digest) for a named command of the project's own .spine.json, or ("", the reason it cannot
    run, "").  "full" is the rule file's `full` command; any other name is under `commands`.  The file is read once:
    trust is checked on those bytes and the command comes out of them.  `expect`: the digest the starter saw, so a file
    changed between the starter and the run is refused.  Trust is checked here, in the one place that knows how, every
    time a run starts."""
    data = read_rules(folder)
    if data is None:
        return "", "no_such_profile", ""
    digest = digest_of(data)
    try:
        rules = json.loads(data.decode("utf-8-sig"))
    except ValueError:
        return "", "bad_rules_file", ""
    if not isinstance(rules, dict):
        return "", "bad_rules_file", ""
    command = rules.get("full") if name == "full" else (rules.get("commands") or {}).get(name)
    if not isinstance(command, str) or not command.strip():
        return "", "no_such_profile", ""
    if not trusted(folder, digest, project, lf_digest_of(data)) or (expect and digest != expect):
        return "", "untrusted_profile", ""
    return command, "", digest


def profile_command(folder: str, name: str, project: str = "") -> tuple[str, str]:
    command, why, _ = profile_checked(folder, name, "", project)
    return command, why


def start(argv: list[str]) -> int:
    """For Spine, not people: check everything, start the real run apart from this process, say so in one JSON line."""
    def answer(**fields) -> int:
        print(json.dumps(fields), flush=True)
        return 0 if fields.get("ok") else 1

    # Read in order, so a title that happens to look like a flag is still just a title.
    values: dict[str, str] = {}
    cut, i = len(argv), 0
    while i < len(argv):
        if argv[i] == "--":
            cut = i
            break
        if argv[i] in ("--in", "--id", "--title", "--profile", "--project") and i + 1 < len(argv):
            values[argv[i]] = argv[i + 1]
            i += 2
        else:
            i += 1
    folder, run_id, title = values.get("--in", ""), values.get("--id", ""), values.get("--title", "")
    if not Path(folder).is_dir() or not re.fullmatch(r"[0-9a-f]{16}", run_id):
        return answer(ok=False, error="bad_request")
    name = values.get("--profile", "")
    if name:
        project = values.get("--project", "")
        command, why, digest = profile_checked(folder, name, "", project)
        if why:
            return answer(ok=False, error=why)
        # The run reads the file once more and refuses it if it is no longer these very bytes.
        runner = [sys.executable, str(Path(__file__).resolve()), "profile", "--in", folder, "--digest", digest,
                  "--project", project, name]
    elif cut < len(argv) - 1:
        runner = [sys.executable, str(Path(__file__).resolve()), "run", "--in", folder, "--"] + argv[cut + 1:]
    else:
        return answer(ok=False, error="bad_request")
    if title:
        runner[3:3] = ["--title", title]
    env = dict(os.environ, SPINE_RUN_ID=run_id, SPINE_NO_START="1")
    # Own group and no window.  Not DETACHED_PROCESS: with no console at all, every command it runs would open its own.
    flags = 0x00000200 | 0x08000000 if os.name == "nt" else 0
    for extra in (0x01000000, 0):                    # try to leave a job that would end it with Spine, else stay
        try:
            child = subprocess.Popen(runner, env=env, cwd=folder, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.DEVNULL, close_fds=True, creationflags=flags | (extra if os.name == "nt" else 0))
            return answer(ok=True, pid=child.pid, run=run_id)
        except OSError:
            continue
    return answer(ok=False, error="start_failed")


def options(argv: list[str], names: tuple[str, ...]) -> tuple[dict[str, str], list[str], "list[str] | None"]:
    """(the named options, the other words, what follows "--").  Read in order, so a value that looks like an option,
    such as a title of "--", is still only a value."""
    values: dict[str, str] = {}
    words: list[str] = []
    i = 0
    while i < len(argv):
        if argv[i] == "--":
            return values, words, argv[i + 1:]
        if argv[i] in names and i + 1 < len(argv):
            values.setdefault(argv[i], argv[i + 1])
            i += 1
        else:
            words.append(argv[i])
        i += 1
    return values, words, None


def main(argv: list[str]) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="replace")
    if argv[:1] == ["fixed"] and len(argv) > 1:
        print("Noted." if remember_fix(" ".join(argv[1:])) else "No recent failure to attach that to.")
        return 0
    if argv[:1] == ["start"]:
        return start(argv[1:])
    if argv[:1] in (["trust"], ["affected"], ["resume"]) and argv[-1] in ("--in", "--name"):
        print(__doc__)
        return 2
    if argv[:1] == ["trust"]:
        return trust(argv[argv.index("--in") + 1] if "--in" in argv else os.getcwd())
    if argv[:1] == ["resolve"] and len(argv) > 1 and re.fullmatch(r"[0-9a-f]{16}", argv[1]):
        found = slowness.load(DATA / "slowness" / f"{argv[1]}.json", {})
        names = slowness.load(DATA / "slowness" / "names.json", {})
        for n, s in enumerate(found.get("top", []), 1):
            print(f"{n}. {s['signal']} {names.get(s['id'], '')}: {s['ms'] / 1000:.1f}s, usually {s['median_ms'] / 1000:.1f}s")
        print("" if found.get("top") else "Nothing was slower than usual.")
        return 0
    ensure_running(needed=argv[:1] not in (["run"], ["profile"], ["resume"], ["affected"]))
    if argv[:1] == ["profile"] and len(argv) > 1:
        given, words, _ = options(argv[1:], ("--in", "--title", "--digest", "--project"))
        if not words:
            print(__doc__)
            return 2
        folder, title, name = given.get("--in") or os.getcwd(), given.get("--title", ""), words[0]
        command, why, _ = profile_checked(folder, name, given.get("--digest", ""), given.get("--project", ""))
        if why:
            print(f"Cannot run profile {name}: {why}")
            return refuse_logged(folder, name, f"{why} (the project's rule file is not the one that was checked when the run was asked for)" if why == "untrusted_profile" else why)
        return run_watched(folder, command, name, title=title)
    if argv[:1] == ["resume"]:
        folder = argv[argv.index("--in") + 1] if "--in" in argv else os.getcwd()
        name = argv[argv.index("--name") + 1] if "--name" in argv else ""
        return resume(folder, name, "--dry" in argv)
    if argv[:1] == ["affected"]:
        return run_affected(argv[argv.index("--in") + 1] if "--in" in argv else os.getcwd())
    if argv[:1] == ["wait"]:
        if len(argv) > 1 and not re.fullmatch(r"\d+(?:\.\d+)?", argv[1]):
            print(__doc__)
            return 2
        return wait(float(argv[1]) if len(argv) > 1 else 9)
    if argv[:1] == ["run"]:
        given, _, command = options(argv[1:], ("--in", "--name", "--profile", "--verify", "--title"))
        if command:
            return run_watched(given.get("--in") or os.getcwd(), command, given.get("--name", ""),
                               profile=given.get("--profile", ""), verify=given.get("--verify", ""), title=given.get("--title", ""))
    if argv:
        print(__doc__)
        return 2
    view = ask("/view")
    print(short(view))
    return 1 if (view.get("run") or {}).get("state") in ("stopped", "unsure", "ended") else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
