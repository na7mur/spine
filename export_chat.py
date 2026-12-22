# Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
# Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
"""Saves a Claude Code chat as plain text, and optionally the files it touched as a separate zip.  Local only.

  python export_chat.py [--session ID] [--files] [--redact] [--out FOLDER]
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
import zipfile
from pathlib import Path

# Never bundled, whatever the chat did with them.
SECRET_FILE = re.compile(r"(?i)(^\.env|\.pem$|\.key$|\.pfx$|\.p12$|secret|credential|webhook|token|password|id_rsa|id_ed25519|\.claude\.json$)")
NOISE = re.compile(r"<(system-reminder|local-command-\w+|command-\w+)>.*?</\1>", re.S)
MAX_FILE = 5_000_000


SECRETS = re.compile(r"(?i)(gh[pousr]_\w{20,}|github_pat_\w{20,}|sk-[\w-]{16,}|AKIA[0-9A-Z]{16}|"
                     r"xox[abprs]-[\w-]{10,}|eyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]+|"
                     r"(?<=token=)\S+|(?<=key=)\S+|(?<=password=)\S+)")
URLS = re.compile(r"(?i)\b(?:https?|wss?|ftp|file)://\S+")
EMAILS = re.compile(r"[\w.+-]+@[\w-]+\.[\w.]+")
# Windows, UNC and unix paths, also with doubled backslashes; spaces inside folder names are swallowed too.
PATHS = re.compile(r"(?:%\w+%|[A-Za-z]:|\\\\)[\\/]+[^\"'<>|\r\n]*|(?<![\w.])/(?:home|Users)/\S+|"
                   r"(?:[\w.-]+[\\/]+){1,}[\w.-]+")
FILES = re.compile(r"\b[\w.-]+\.(?:py|rs|ps1|pyd|dll|exe|toml|json|iss|spec|md|log|txt|zip|ico)\b(?::\d+)*", re.I)
TESTS = re.compile(r"\btest_\w+(?:\[[^\]]*\])?|\btests\.\w+")


def hidden_words() -> list[str]:
    """Your own project or company names, from "hide_words" in config.json: never sent to the AI tool."""
    data = os.environ.get("SPINE_DATA") or os.path.join(os.environ.get("LOCALAPPDATA", ""), "Spine")
    try:
        with open(os.path.join(data, "config.json"), encoding="utf-8-sig") as f:
            return [w for w in json.load(f).get("hide_words", []) if isinstance(w, str) and len(w) > 2]
    except (OSError, ValueError, AttributeError):
        return []


def scrub(text: str) -> str:
    text = SECRETS.sub("<secret>", text)
    text = URLS.sub("<url>", text)
    text = EMAILS.sub("<email>", text)
    text = PATHS.sub("<path>", text)
    text = FILES.sub("<file>", text)
    text = TESTS.sub("<test>", text)
    for word in hidden_words():
        text = re.sub(rf"\b\w*{re.escape(word)}\w*", "<name>", text, flags=re.I)
    for name in {os.environ.get("USERNAME", ""), os.path.basename(os.environ.get("USERPROFILE", ""))}:
        if len(name) > 2:
            text = re.sub(re.escape(name), "<user>", text, flags=re.I)
    return text


def find_chat(session: str) -> Path:
    projects = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude") / "projects"
    found = list(projects.glob(f"*/{session}.jsonl" if session else "*/*.jsonl"))
    if not found:
        raise SystemExit("No chat found.")
    return max(found, key=lambda p: p.stat().st_mtime)


def read_chat(path: Path) -> tuple[list[str], list[str]]:
    """(the conversation as markdown blocks, every file path it named)."""
    blocks, files, last = [], [], ""
    for raw in path.read_text("utf-8", "replace").splitlines():
        try:
            entry = json.loads(raw)
        except ValueError:
            continue
        if entry.get("type") not in ("user", "assistant") or entry.get("isMeta") or entry.get("isSidechain"):
            continue
        content = (entry.get("message") or {}).get("content")
        parts = [{"type": "text", "text": content}] if isinstance(content, str) else content or []
        said = "User" if entry["type"] == "user" else "Assistant"
        for part in parts:
            if part.get("type") == "text":
                text = NOISE.sub("", part.get("text", "")).strip()
                if not text:
                    continue
                if said == "User":
                    files += re.findall(r'@?"([A-Za-z]:\\[^"\n]+)"', text) + re.findall(r"@([A-Za-z]:\\\S+)", text)
                blocks.append(text if said == last else f"## {said}\n\n{text}")
                last = said
            elif part.get("type") == "tool_use":
                given = part.get("input") or {}
                target = given.get("file_path") or given.get("notebook_path")
                if target:
                    files.append(target)
                note = given.get("description") or (Path(target).name if target else "")
                blocks.append(f"> used {part.get('name')}" + (f": {note}" if note else ""))
    return blocks, list(dict.fromkeys(files))


def main(argv: list[str] | None = None) -> int:
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("--session", default=os.environ.get("CLAUDE_CODE_SESSION_ID", ""))
    args.add_argument("--files", action="store_true")
    args.add_argument("--redact", action="store_true")
    args.add_argument("--out", default=str(Path.home() / "Documents" / "Spine"))
    given = args.parse_args(argv)

    clean = lambda text: text
    if given.redact:
        clean = scrub  # the same rules the connector uses

    blocks, files = read_chat(find_chat(given.session))
    out = Path(given.out)
    out.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%d-%H%M%S")
    # Reserved, never replaced: two exports in the same second get their own names (and their own bundle).
    for n in range(1000):
        stamp = f"{stamp.split('+')[0]}+{n}" if n else stamp
        chat = out / f"chat-{stamp}.md"
        try:
            with open(chat, "x", encoding="utf-8") as f:
                f.write("# Chat export\n\n" + "\n\n".join(clean(b) for b in blocks) + "\n")
            break
        except FileExistsError:
            continue
    else:
        raise SystemExit("Could not find a free name for the export.")
    print(f"chat: {chat}")
    if not given.files:
        return 0
    bundle, taken, left = out / f"chat-{stamp}-files.zip", set(), []
    with zipfile.ZipFile(bundle, "x", zipfile.ZIP_DEFLATED) as z:
        for name in files:
            f = Path(name)
            try:
                if not f.is_file():
                    continue
                if SECRET_FILE.search(f.name) or f.stat().st_size > MAX_FILE:
                    left.append(f.name)
                    continue
                data = f.read_bytes()
                if given.redact:
                    if b"\0" in data[:4000]:       # cannot be cleaned, so it stays out
                        left.append(f.name)
                        continue
                    data = clean(data.decode("utf-8", "replace")).encode()
            except OSError:
                left.append(f.name)
                continue
            inside, n = f.name, 1
            while inside.lower() in taken:
                n += 1
                inside = f"{f.stem}-{n}{f.suffix}"
            taken.add(inside.lower())
            z.writestr(inside, data)
    print(f"files: {bundle} ({len(taken)} included)")
    if left:
        print("left out (secret-looking, too big or unreadable): " + ", ".join(left[:30]))
    return 0


if __name__ == "__main__":
    sys.exit(main())
