<!-- Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved. Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE. -->

# The side build

Spine knows a handful of tools well: pytest, unittest, cargo, Node's own runner, Playwright. For anything else it
can only say "a step stopped with an error" and show the end of the output.

The side build is a second, small program, `spine-side`, that sits beside Spine and fills that gap. It holds
**readers**: one small file per tool, each of which names what failed, where and why. When a tool comes up that
nobody can read yet, Claude (or you) adds a reader in a few minutes and builds it again. Spine itself, its
installer and its releases do not change, and do not contain the side build.

```
cargo build --release --manifest-path side/Cargo.toml
```

That is all it takes (about 20 seconds the first time). `check.py` finds `side/target/release/spine-side` by
itself, or the program named in `SPINE_SIDE`. `SPINE_SIDE=off` leaves it out. Where no Spine is running, build
`spine-read` too (`cargo build --release --bin spine-read`): the verdict is its job, not the side build's.

## What it changes

A failing ESLint run through `check.py`, before:

```
exit 1
WHY: A step stopped with an error; the lines below show it.
NEXT: Read the lines shown, or press Copy and paste them to Claude.
(the last lines of the output)
```

and with the side build:

```
exit 1
eslint: 4 problem(s)
  no-unused-vars (src/lint.js:1): 'unused' is assigned a value but never used
  eqeqeq (src/lint.js:2): Expected '===' and instead saw '=='
  ...
```

It also takes a pass back when the output speaks against it: a command that exits 0 while its own report counts
failures, or after running no tests at all, ends "NOT A PASS".

Readers so far (`spine-side list`): CTest, ESLint, `go test`, Jest, Maven (Surefire), Mocha, mypy, Ruff, the
TypeScript compiler and Vitest. Each is held to real output of its tool in `fixtures/`.

## What it can never do

The side build is meant to be changed often and quickly, so its limits do not depend on any one reader being
careful:

- **It cannot turn a failure into a pass.** A reader's answer has no way to say "passed". It can name failures
  or raise a doubt, so the only verdict it can change is a pass, and only to "not proven". The exit code and
  Spine's own judgement always stand.
- **It gives no verdict.** `check.py` takes the verdict from the exit code, the running Spine or `spine-read`,
  and from the side build only the names and a reason against a pass. A side build that is old, or was changed,
  cannot make anything pass.
- **It only reads and prints**, and keeps one list of its own (`needs.json`, below). It starts no program, opens
  no network connection, and never touches Spine's own data: not the list of folders Claude may run in, not
  the key that lets a program start a run, not the history. A reader may not name the standard library at all.
  `tests/limits.rs` checks this on every test run, and no library beyond the two Spine already uses is allowed.
  That test catches slips, not intent: a change to the side build still gets read before it is merged.
- **A broken reader costs only its own answer.** If one crashes on a log, it is left out and named; the verdict
  is given without it.
- **Passwords, keys and tokens are hidden** by Spine's own filter before anything is printed.
- **It is not in the connector.** What Claude gets through Spine's MCP tools is filtered exactly as before.

## Commands

| | |
| --- | --- |
| `spine-side read LOG` | What the readers found in one finished `check.py` log, as JSON. Never a verdict. |
| `spine-side text LOG` | Only what the readers found, as a few lines. |
| `spine-side list` | The readers this build has. |
| `spine-side needs` | Tools whose failures nobody could read yet, most often first. |
| `spine-side new NAME` | Starts a reader: `src/readers/NAME.rs` and `fixtures/NAME/`. |
| `spine-side keep LOG NAME CASE` | Copies a made-up project's log into `fixtures/NAME/CASE.log`, with folders, user names and secrets taken out. |

## How it adapts

Every time `spine-side` reads a failed run that neither Spine nor a reader could name a failure in, it notes the
tool in `side/needs.json` (the tool's name, how often, the day and the log's file name; nothing else, and the
file is never committed). `spine-side needs` is then the list of what to write next.

## Adding a reader

1. `spine-side new gradle` writes `src/readers/gradle.rs` from a template. Nothing else needs to change: every
   file in that folder is a reader.
2. Make a small made-up project, run the tool on it for real, once failing and once passing, through
   `check.py run`, and keep both logs: `spine-side keep <log> gradle fail` and `... gradle pass`. **Only made-up
   projects: this repository is public**, and `keep` cannot know which file names, test names or quoted lines
   are private. Read both files before committing.
3. Write the reader. Three rules:
   - Answer `None` unless a line only this tool writes is there. Another reader may know the log better.
   - Never guess. A line that might be something else is left alone.
   - Raise a doubt only when the tool itself says that nothing ran.
4. `SPINE_SIDE_BLESS=1 cargo test` writes the answer each log must give (`fail.json`, `pass.json`). Read them:
   they are what Claude will be shown. After that, plain `cargo test` holds the reader to them, checks that it
   stays silent on every other tool's logs, and checks the limits above.
5. `cargo build --release`, and `check.py` uses it from the next run on.

Before a change here is done: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, all
in `side/`.
