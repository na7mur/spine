---
name: spine-side
description: Use when a build, test or lint run through Spine or check.py fails and the answer names no failure ("A step stopped with an error"), when a tool Spine does not know comes up, or when asked to teach Spine a new tool. Adds a small reader to Spine's side build and rebuilds it.
---

<!-- Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved. Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE. -->

# Spine's side build

`side/` in the Spine repository is a second small program, `spine-side`, with one reader per tool. `check.py`
uses it by itself when it is built. You may add readers and rebuild it whenever a tool's failures come back
unnamed. Full guide: `side/README.md`.

**Build or rebuild** (in the Spine clone; about 20 s the first time):
`cargo build --release --manifest-path side/Cargo.toml`

**See what is missing:** `side/target/release/spine-side needs` lists tools whose failed runs nobody could read.
`spine-side text LOG` shows what the readers make of one log; `spine-side list` shows the readers.

**Add a reader**
1. `spine-side new NAME` (small letters, digits, `_`).
2. Make a small made-up project (never the person's own code), run the tool on it once failing and once passing
   with `check.py run -- ...`, then `spine-side keep LOG NAME fail` and `spine-side keep LOG NAME pass`. Only
   made-up projects: the repository is public, and file names, test names and quoted source are not taken out.
   Read both files before committing.
3. Write `side/src/readers/NAME.rs`: return `None` unless a line only this tool writes is there, never guess, and
   raise a doubt only when the tool itself says nothing ran.
4. In `side/`: `SPINE_SIDE_BLESS=1 cargo test`, read the `.json` answers it wrote, then `cargo fmt --check`,
   `cargo clippy --all-targets -- -D warnings` and `cargo test`.
5. Rebuild. Put the reader on a branch and open a pull request; do not merge it yourself.

**Do not** change `side/src/lib.rs`, `side/tests/limits.rs` or the dependencies in `side/Cargo.toml` to make a
reader fit. Those hold the limits: a reader cannot say "passed", start a program, use the network or open Spine's
own data. If a reader seems to need one of those, stop and ask the person.

On a PC, do not build while a game or a timing test is running.
