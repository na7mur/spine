# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Where and why a run was slow: it is compared only with earlier successful runs of the same command in the same
folder.  Plain arithmetic, no AI.  The report holds numbers, fixed words and opaque ids; names stay on this PC."""
from __future__ import annotations

import hashlib
import json
import os
import time
import re
from pathlib import Path

NEXT = {"wall": "compare_inputs", "stage": "inspect_stage", "test": "profile_test", "cargo": "compare_rebuilds",
        "io": "measure_io"}
LIMIT = 96                                              # measures kept for one run
CHUNK = 8_000_000                                       # bytes read from each stream


# What must never be shown or saved, by the same rules as `hide_secrets` in src/text.rs (test_spine.py compares them).
_WORDS = r"token|key|password|passwd|pwd|secret"
_CLEAR = r"token|password|passwd|secret|api[_-]?key"     # "key:" alone is too common a word
_QUOTED = r"""\\"(?:[^"\\\n]|\\[^"\n])*(?:\\"|\\?$)|"(?:[^"\\\n]|\\[^\n])*(?:"|\\?$)|'[^'\n]*(?:'|$)"""
_HIDE = [(re.compile(pattern, re.I | re.M), shown) for pattern, shown in (
    (r"\b(?:gh[pousr]_\w{20,}|github_pat_\w{20,}|sk-[\w-]{16,}|AKIA[0-9A-Z]{16}|xox[abprs]-[\w-]{10,}|"
     r"eyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]+)", "<secret>"),
    (r"\bbearer\s+[\w.~+/=-]{12,}", "Bearer <secret>"),
    (r"\b(authorization:\s*basic\s+)[\w+/=-]{6,}", r"\1<secret>"),
    (r"""([a-z0-9+.-]://)[^\s"'/@:]*:[^\s"'/]*@""", r"\1<secret>@"),
    (r"""\b(https?://)[^\s"'/@:<]+@""", r"\1<secret>@"),
    (rf"((?:{_WORDS})[\w-]{{0,64}})([ \t]*=[ \t]*)(?:{_QUOTED})", r"\1\2<secret>"),
    (rf"""((?:{_WORDS})[\w-]{{0,64}})=[^\s"',;]+""", r"\1=<secret>"),
    (r"""(^|\s)(--[\w-]*(?:token|password|passwd|secret|api-?key))[ \t]+(?:"[^"\n]*(?:"|$)|'[^'\n]*(?:'|$)|[^\s"'-]\S*)""",
     r"\1\2 <secret>"),
    (rf"""((?:{_CLEAR})[\w-]{{0,64}})(\\?["']?\s*:\s*)(?:{_QUOTED}|[^\s"',;]+)""", r"\1\2<secret>"),
)]


def hide_secrets(text: str) -> str:
    for pattern, shown in _HIDE:
        text = pattern.sub(shown, text)
    return text


def opaque(*parts: str) -> str:
    return hashlib.sha256("\0".join(parts).encode("utf-8", "replace")).hexdigest()[:16]


def read_bounded(path: Path) -> str:
    try:
        with open(path, "rb") as f:
            raw = f.read(CHUNK)
    except OSError:
        return ""
    return raw.decode("utf-16" if raw[:2] in (b"\xff\xfe", b"\xfe\xff") else "utf-8", "replace")


def measures(text: str) -> tuple[dict[str, tuple[str, str, int]], int]:
    """({id: (signal, name, milliseconds)}, crates compiled).  Only times the run itself printed."""
    found: dict[str, tuple[str, str, int]] = {}

    def keep(signal: str, name: str, ms: float):
        key = opaque(signal, name)
        if len(found) < LIMIT or key in found:
            found[key] = (signal, name, max(int(ms), found.get(key, ("", "", 0))[2]))

    for m in re.finditer(r"^\[time\] (.+?): (\d+):(\d+(?:\.\d+)?)\s*$", text, re.M):
        keep("stage", m[1], (int(m[2]) * 60 + float(m[3])) * 1000)
    # pytest --durations=N
    for m in re.finditer(r"^(\d+\.\d+)s (call|setup|teardown)\s+(\S+)", text, re.M):
        keep("test", f"{m[3]} [{m[2]}]", float(m[1]) * 1000)
    # "in 4.20s", and from a minute on "in 1m 05s".
    for m in re.finditer(r"^\s*Finished .* in (?:(\d+)m )?(\d+(?:\.\d+)?)s", text, re.M):
        keep("cargo", "cargo", (int(m[1] or 0) * 60 + float(m[2])) * 1000)
    for m in re.finditer(r"^\[spine-io\] ms=(\d+)", text, re.M):
        keep("io", "io", int(m[1]))
    return found, len(re.findall(r"^\s*Compiling \S+ v", text, re.M))


def median(values: list[int]) -> int:
    s = sorted(values)
    return s[len(s) // 2]


def margin(prior: list[int], share: float = 0.2) -> int:
    """How far from the usual counts as more than noise."""
    mid = median(prior)
    spread = median([abs(v - mid) for v in prior])
    return max(250, 3 * spread, int(share * mid))


def load(path: Path, empty):
    try:
        found = json.loads(path.read_text("utf-8"))
        return found if isinstance(found, type(empty)) else empty
    except (OSError, ValueError):
        return empty


def set_aside(path: Path):
    """A file that cannot be understood is kept whole beside the new one (name.bad-TIME.json); the three newest stay."""
    stamp = time.strftime("%Y%m%d-%H%M%S")
    target, n = path.with_name(f"{path.stem}.bad-{stamp}{path.suffix}"), 1
    while target.exists():
        target, n = path.with_name(f"{path.stem}.bad-{stamp}-{n}{path.suffix}"), n + 1
    replace(path, target)
    old = sorted(path.parent.glob(f"{path.stem}.bad-*{path.suffix}"), key=lambda p: (p.stat().st_mtime, p.name))
    for extra in old[:-3]:
        extra.unlink(missing_ok=True)


def load_for_update(path: Path, empty):
    """For a file that is about to be saved over.  Missing is fine (nothing learned yet).  Damaged is moved aside, not
    destroyed.  Unreadable (another program has it open) raises OSError, so the caller leaves the file alone."""
    try:
        raw = path.read_bytes()
    except FileNotFoundError:
        return empty
    try:
        found = json.loads(raw.decode("utf-8-sig"))
    except ValueError:                              # not JSON, or not even UTF-8 (a UnicodeDecodeError is one)
        found = None
    if isinstance(found, type(empty)):
        return found
    set_aside(path)
    return empty


def save(path: Path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    spare = path.with_name(path.name + f".{os.getpid()}.tmp")
    # Flushed to the disk before it replaces the old file: a power cut must not leave an empty one.
    with open(spare, "w", encoding="utf-8") as f:
        f.write(json.dumps(value, separators=(",", ":")))
        f.flush()
        os.fsync(f.fileno())
    replace(spare, path)


def replace(spare: Path, path: Path):
    """os.replace, tried again: Windows refuses it while another process has the target open."""
    for wait in range(1, 10):
        try:
            return os.replace(spare, path)
        except PermissionError:
            time.sleep(wait / 100)
    os.replace(spare, path)


def report(data: Path, run: str, key: str, log: Path, ms: int, code: int, verify: str = "") -> dict:
    """Records this run, compares it with its likes and returns the report (also saved for the MCP tool)."""
    folder = data / "slowness"
    text = read_bounded(log) + "\n" + read_bounded(log.with_suffix(".err"))
    found, crates = measures(text)
    history = load_for_update(folder / "history.json", {})
    priors = [r for r in history.get(key, []) if r.get("exit") == 0][-10:]
    out = {"v": 1, "run": run, "exit": code, "ms": ms, "n": len(priors), "status": "unknown", "baseline_ms": None,
           "crates": crates, "crates_usual": None, "top": [], "verify": None}
    if len(priors) >= 3:
        walls = [r["ms"] for r in priors]
        out["baseline_ms"] = median(walls)
        out["crates_usual"] = median([r.get("crates", 0) for r in priors])
        signals = []
        for ident, (signal, _, value) in [(opaque("wall", "wall"), ("wall", "wall", ms)), *found.items()]:
            earlier = walls if signal == "wall" else [r["m"][ident] for r in priors if ident in r.get("m", {})]
            if len(earlier) >= 3 and value - median(earlier) > margin(earlier):
                signals.append({"id": ident, "signal": signal, "ms": value, "median_ms": median(earlier),
                                "excess_ms": value - median(earlier), "n": len(earlier), "next": NEXT[signal]})
        # A named part says more than the total, so parts come first.
        signals.sort(key=lambda s: (s["signal"] == "wall", -s["excess_ms"]))
        out["top"] = signals[:3]
        out["status"] = "slow" if signals else "usual"
    if verify:
        out["verify"] = compare(folder, history.get(key, []), verify, ms, code, found)
    # Taken out and put back at the end: what is dropped below is the command that was not used for longest.
    history[key] = (history.pop(key, []) + [{"run": run, "ms": ms, "exit": code, "crates": crates,
                                             "m": {k: v[2] for k, v in found.items()}}])[-12:]
    save(folder / "history.json", dict(list(history.items())[-60:]))
    names = load_for_update(folder / "names.json", {})
    for ident, (_, name, _) in found.items():
        names.pop(ident, None)
        names[ident] = name
    save(folder / "names.json", dict(list(names.items())[-2000:]))
    save(folder / f"{run}.json", out)
    save(folder / "latest.json", out)
    for old in sorted(folder.glob("????????????????.json"), key=lambda p: p.stat().st_mtime)[:-120]:
        old.unlink(missing_ok=True)
    return out


def compare(folder: Path, runs: list, verify: str, ms: int, code: int, found: dict) -> dict:
    """Did a fix work?  `verify` is RUN.N: signal N of an earlier report on the same command."""
    old_id, _, rank = verify.partition(".")
    result = {"of": old_id if re.fullmatch(r"[0-9a-f]{16}", old_id) else "", "result": "unconfirmed",
              "wall_saved_ms": None, "target_saved_ms": None}
    old = load(folder / f"{result['of']}.json", {}) if result["of"] else {}
    same = any(r.get("run") == result["of"] for r in runs)
    if not old or not same or code != 0 or old.get("exit") != 0:
        return result
    try:
        target = old["top"][int(rank or 1) - 1]
    except (IndexError, KeyError, ValueError):
        return result
    value = ms if target["signal"] == "wall" else found.get(target["id"], (None, None, None))[2]
    if value is None:
        return result
    result.update(wall_saved_ms=old["ms"] - ms, target_saved_ms=target["ms"] - value)
    noise = max(250, int(0.05 * old["ms"]))
    if result["wall_saved_ms"] > noise and result["target_saved_ms"] > 0:
        result["result"] = "better"
    elif -result["wall_saved_ms"] > noise and result["target_saved_ms"] < 0:
        result["result"] = "worse"
    else:
        result["result"] = "inconclusive"
    return result


def line(found: dict, names: dict) -> str:
    """One line for the person or agent who ran it: only when there is something to say."""
    parts = []
    if found["status"] == "slow":
        worst = found["top"][0]
        name = names.get(worst["id"], worst["signal"])
        parts.append(f"SLOW run={found['run']}: {worst['signal']} {name} took {worst['ms'] / 1000:.1f}s, "
                     f"usually {worst['median_ms'] / 1000:.1f}s. After a fix, add --verify {found['run']}.1")
    if found["verify"]:
        v = found["verify"]
        saved = "" if v["target_saved_ms"] is None else f" ({v['target_saved_ms'] / 1000:.1f}s on that part)"
        parts.append(f"VERIFY {v['of']}: {v['result']}{saved}")
    return "\n".join(parts)
