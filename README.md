<div align="center">

<img src="docs/banner.png" alt="Spine by nazmur: catch the first error the moment it happens" width="100%">

<br>

[![Download for Windows](https://img.shields.io/badge/Download_for_Windows-5B8CFF?style=for-the-badge)](https://github.com/na7mur/spine/releases/latest/download/Spine-Setup.exe)

[![Website](https://img.shields.io/badge/website-spine--monitor.pages.dev-5B8CFF?style=flat-square)](https://spine-monitor.pages.dev/)
[![Latest release](https://img.shields.io/github/v/release/na7mur/spine?style=flat-square&color=43C27A)](https://github.com/na7mur/spine/releases/latest)
![Windows](https://img.shields.io/badge/platform-Windows-5B8CFF?style=flat-square)
![All rights reserved](https://img.shields.io/badge/licence-all_rights_reserved-8A90A0?style=flat-square)

</div>

**Spine** is a small Windows program that watches your builds and tests. It shows, live, which step they are on, roughly
how long is left, the first error with the lines around it, and what is slow or stuck. It also lets AI coding tools such
as Claude find out what happened without reading whole logs.

<img src="docs/windows.png" alt="Spine's main window beside two task windows, each in its own colour with its own progress bar" width="100%">

<sup>Spine 0.8.1 with demo data.</sup>

## What you get

<table>
<tr>
<td width="50%" valign="top"><b>First error, at once</b><br>With the lines around it, as soon as it is written.</td>
<td width="50%" valign="top"><b>Progress and time left</b><br>Step by step, judged from your earlier runs.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>A window per task</b><br>Each to-do list or build in its own colour.</td>
<td width="50%" valign="top"><b>Honest verdicts</b><br>Exit 0 with no tests run is <i>Not proven</i>, not Passed.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Less AI usage</b><br>Claude is woken on failure or finish instead of watching.</td>
<td width="50%" valign="top"><b>Stays on your PC</b><br><code>127.0.0.1</code> only. No account, nothing uploaded.</td>
</tr>
</table>

## Install

1. **[Download `Spine-Setup.exe`](https://github.com/na7mur/spine/releases/latest)** and run it. It installs for your user only,
   with no administrator rights. It is not code-signed, so Windows SmartScreen may ask you to confirm.
2. Press **Install**. Spine opens, starts with Windows, and connects itself to Claude if Claude is on this PC (restart the
   Claude desktop app once so it notices).
3. Watch a build. `check.py` needs Python 3.10+:

```powershell
python "$env:LOCALAPPDATA\Programs\Spine\check.py" run --in C:\code\my-project --name tests -- npm test
```

It prints only the outcome, and the window shows the run live. Uninstall from Windows **Installed apps**.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/how-it-works-dark.svg">
  <img alt="Builds, Claude Code to-do lists and optionally GitHub Actions feed spine.exe on your PC, which shows windows and answers Claude through a connector" src="docs/how-it-works-light.svg" width="100%">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/build-flow-dark.svg">
  <img alt="A build is started, followed, flagged on error or stall, and given a verdict from its exit code: Passed, Not proven, Failed or Ended" src="docs/build-flow-light.svg" width="100%">
</picture>

## With Claude

Start a new Claude Code session after installing and you get a live status line above the chat box (for example
`Spine · Building 62% · tests · 3m left`), a panel (`/spine-panel`), and an MCP server so Claude can wait for the first error
instead of polling. Since 0.8.0, Claude can also start and stop runs for you, but only in folders you allow yourself, once.

Details, the full tool list and what is scrubbed from answers: **[docs/claude.md](docs/claude.md)**.

## What Spine cannot know

Spine reads what a command printed and how it ended. It can say "Not proven" when the output does not back an exit 0, but it
cannot see inside every program.

- **Unknown test runners.** It counts results for pytest, unittest, cargo test and Playwright, and catches the "found no
  tests" message of jest, vitest, mocha, dotnet, ctest and nextest. For any other runner it trusts the exit code.
- **Pipelines and background workers.** After `| tail`, `|| true` or a detached worker, the exit code belongs to the last
  piece and the real test run may never reach the log. Spine notes what it sees and does not guess the rest.
- **A log it did not start.** A log ending in a clean result summary counts as Passed; a quiet one ends as "Ended",
  never "Passed".
- **Look-alike lines.** `fatal:` lines (for example from git) count as warnings, and a step named `make (ignored)` is
  skipped on purpose.

## More

- **[Guide](docs/guide.md):** the window, task windows, logs and build scripts, settings, updates.
- **[Claude](docs/claude.md):** status line, panel, tools, letting Claude run Spine, privacy.
- [Changelog](CHANGELOG.md) · [Security](SECURITY.md) · [Contributing](CONTRIBUTING.md) · [Accessibility](ACCESSIBILITY.md)

## Licence

Copyright (c) 2026 Red CodeK and na7mur. **All rights reserved.** The source is public to read, not open source. You may use the
official release for yourself. Copying, changing, redistributing or rebuilding it needs written permission, and using
this code or its documentation to train AI models, or to have an AI reproduce it, is not permitted. See
[LICENSE](LICENSE). To ask for permission, open an issue. Security problems: see [SECURITY.md](SECURITY.md).
