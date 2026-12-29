![Spine: catch the first error the moment it happens](docs/banner.png)

**Spine** is a small Windows program that watches your builds and tests. It shows, live, which step they are on, roughly how long is left, the first error with the lines around it, and what is slow or stuck. It also lets AI coding tools such as Claude find out what happened without reading whole logs.

**[Download for Windows](https://github.com/na7mur/spine/releases/latest/download/Spine-Setup.exe)** · [Website](https://nazmur.pages.dev/spine/) · [Release notes](https://github.com/na7mur/spine/releases/latest)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/windows-dark.png">
  <img alt="Spine: the main window listing three tasks, a window for a running build with its steps, and a window for a failed run showing the first error" src="docs/windows-white.png">
</picture>

Spine with demo data. Light or dark follows your Windows setting.

## What you get

- **First error, at once.** With the lines around it, as soon as it is written.
- **Progress and time left.** Step by step, judged from your earlier runs.
- **A window per task.** Each to-do list or build in its own colour.
- **Honest verdicts.** Exit 0 with no tests run is *Not proven*, not Passed.
- **Less AI usage.** Claude is woken on failure or finish instead of watching.
- **Light or dark.** Follows Windows, or press the link beside the title to pick one yourself (`Auto` goes back).
- **Stays on your PC.** `127.0.0.1` only. No account, nothing uploaded.

## Install

1. [Download `Spine-Setup.exe`](https://github.com/na7mur/spine/releases/latest) and run it. It installs for your user only, with no administrator rights. It is not code-signed, so Windows SmartScreen may ask you to confirm.
2. Press **Install**. Spine opens, starts with Windows, and connects itself to Claude if Claude is on this PC (restart the Claude desktop app once so it notices).
3. Watch a build. `check.py` needs Python 3.10+ (on a fresh Windows PC `python` may only open the Microsoft Store: install Python from python.org, or type `py -3` instead). The window and the Claude connector work without Python:

```powershell
python "$env:LOCALAPPDATA\Programs\Spine\check.py" run --in C:\code\my-project --name tests -- npm test
```

It prints only the outcome, and the window shows the run live. Uninstall from Windows **Installed apps**.

Coming from 0.9.3 or older and building Rust projects? If a run ends at once with "The system cannot execute the specified program", quit Spine and open it once. Installers up to 0.9.3 started Spine with a Windows protection that stops `cargo` from running; 0.9.4 no longer does.

## How it works

Everything happens on your PC. Spine watches, you look, Claude asks.

- **Goes in:** your builds and tests (`check.py run -- npm test`, or any log file you point it at); Claude Code to-do lists, reported by the Spine mod with one bar for the whole job; and optionally GitHub Actions (set `github_repo`, needs a signed-in `gh`).
- **Spine:** `spine.exe`, on `127.0.0.1` only. It tracks the current step, time left, first error, what is slow or stuck, and run history.
- **Comes out:** the main window (live progress, errors, details, slow spots, web page); a window per task (own colour, up to four, never takes your keyboard); and the `spine --mcp` connector, where Claude asks what happened and paths and secrets are hidden (best effort).

No account. Nothing uploaded. History and logs stay in `%LOCALAPPDATA%\Spine`.

**From start to verdict.** With `check.py`, the exit code decides, never words in the log.

1. **Start.** `check.py run --name tests -- npm test`
2. **Follow.** Step, percent and ETA, judged from past runs.
3. **Flag.** The first error with context, stalls and slow steps.
4. **Exit.** The command ends.

On an error, a stall or when it is done, Claude is woken with a short digest, so it never has to watch or read whole logs.

- **Passed:** exit 0 and the tests are all there.
- **Not proven:** exit 0, but tests missing or hidden.
- **Failed:** the command exits with an error.
- **Ended:** the run was killed. Never a pass.

## With Claude

Start a new Claude Code session after installing and you get a live status line above the chat box (for example `Spine · Building 62% · tests · 3m left`), a panel (`/spine-panel`), and an MCP server so Claude can wait for the first error instead of polling. Since 0.8.0, Claude can also start and stop runs for you, but only in folders you allow yourself, once.

Details, the full tool list and what is scrubbed from answers: **[docs/claude.md](docs/claude.md)**.

## What Spine cannot know

Spine reads what a command printed and how it ended. It can say "Not proven" when the output does not back an exit 0, but it cannot see inside every program.

- **Unknown test runners.** It counts results for pytest, unittest, cargo test and Playwright, and catches the "found no tests" message of jest, vitest, mocha, dotnet, ctest and nextest. For any other runner it trusts the exit code.
- **Pipelines and background workers.** After `| tail`, `|| true` or a detached worker, the exit code belongs to the last piece and the real test run may never reach the log. Spine notes what it sees and does not guess the rest.
- **A log it did not start.** A log ending in a clean result summary counts as Passed; a quiet one ends as "Ended", never "Passed". Spine only judges such a log once no other build is running on the PC (any pytest, cargo or npm, yours or not), so while something else builds, a finished log can keep saying "Running" for up to half an hour. It never turns into a false "Passed" in the meantime.
- **Look-alike lines.** `fatal:` lines (for example from git) count as warnings, and a step named `make (ignored)` is skipped on purpose.

## More

- [Guide](docs/guide.md): the window, task windows, logs and build scripts, settings, updates.
- [Claude](docs/claude.md): status line, panel, tools, letting Claude run Spine, privacy.
- [Changelog](CHANGELOG.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Accessibility](ACCESSIBILITY.md)

By [nazmur](https://nazmur.pages.dev/). Also: [Realm](https://nazmur.pages.dev/realm/).

## Licence

Copyright (c) 2026 Red CodeK and na7mur. **All rights reserved.** The source is public to read, not open source. You may use the official release for yourself. Copying, changing, redistributing or rebuilding it needs written permission, and using this code or its documentation to train AI models, or to have an AI reproduce it, is not permitted. See [LICENSE](LICENSE). To ask for permission, open an issue. Security problems: see [SECURITY.md](SECURITY.md).
