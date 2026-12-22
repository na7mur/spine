<div align="center">

<img src="docs/banner.png" alt="Spine by nazmur: catch the first error the moment it happens" width="100%">

<br>

[![Download for Windows](https://img.shields.io/badge/Download_for_Windows-5B8CFF?style=for-the-badge)](https://github.com/na7mur/spine/releases/latest/download/Spine-Setup.exe)

[![Latest release](https://img.shields.io/github/v/release/na7mur/spine?style=flat-square&color=43C27A)](https://github.com/na7mur/spine/releases/latest)
![Windows](https://img.shields.io/badge/platform-Windows-5B8CFF?style=flat-square)
![All rights reserved](https://img.shields.io/badge/licence-all_rights_reserved-8A90A0?style=flat-square)

</div>

**Spine** is a small Windows program that watches your builds and tests and shows, live, the step it is on, roughly how
long is left, the first error with the lines around it, and what is slow or stuck. It also gives AI coding tools such
as Claude a cheap way to know what happened, without reading whole logs.

<img src="docs/windows.png" alt="Spine's main window beside two task windows, each in its own colour with its own progress bar" width="100%">

<sup>Spine 0.7.0 with demo data.</sup>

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

## Quick start

1. **[Download `Spine-Setup.exe`](https://github.com/na7mur/spine/releases/latest)** and run it. It installs for your user only, with no administrator
   rights. It is not code-signed, so Windows SmartScreen may ask you to confirm.
2. Press **Install**. Spine opens, starts with Windows, and connects itself to Claude if Claude is on this PC. In the Claude desktop app,
   ordinary chats (any plan) can ask about your builds once you restart the app.
3. Watch a build (`check.py` needs Python 3.10+):

```powershell
python "$env:LOCALAPPDATA\Programs\Spine\check.py" run --in C:\code\my-project --name tests -- npm test
```

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/how-it-works-dark.svg">
  <img alt="Builds, Claude Code to-do lists and optionally GitHub Actions feed spine.exe on your PC, which shows windows and answers Claude through a connector" src="docs/how-it-works-light.svg" width="100%">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/build-flow-dark.svg">
  <img alt="A build is started, followed, flagged on error or stall, and given a verdict from its exit code: Passed, Not proven, Failed or Ended" src="docs/build-flow-light.svg" width="100%">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/updates-dark.svg">
  <img alt="Spine asks GitHub for the latest release, tells you, and installs only when you press" src="docs/updates-light.svg" width="100%">
</picture>

## Claude

The installer connects Spine to Claude by itself when Claude is on this PC. Start a new Claude Code session and you get:

- **A line above the chat box** with a coloured dot and the live state, such as `Spine · Building 62% · tests · 3m left`,
  and whether this session's build is being watched.
- **A panel** (click the line, or type `/spine-panel`): status card and progress bar, the steps, the first error, known
  fixes, and buttons to run affected checks, open the full window or export the chat. None of this calls an AI model.
- **The MCP server `spine` and a skill** that teaches Claude to use it, so Claude can wait for the first error instead of
  reading logs or polling.

<details>
<summary><b>The connector's tools, privacy and other MCP clients</b></summary>
<br>

| Tool | Gives |
| --- | --- |
| `build_status` | step, percent, ETA, step times, stalls |
| `wait_for_first_error` | returns as soon as there is an error, a stall or a finished run |
| `latest_failure` | the last failure, why, what to do, the lines around it |
| `run_errors` | every error and warning of the run |
| `slow_spots` | what is slow now, usual step times, the last slow report |
| `runs_history` | the last ten runs |
| `watch_status` / `watch_log` | whether your build is being followed, and follow its log |
| `affected_plan` | which checks the changed files need |
| `remember_fix` | note what fixed the last failure |

**Uses less of your AI plan:** Claude is woken when a run fails or ends instead of watching it; errors arrive as a short
digest; Spine remembers what fixed an error and says so when it returns; and `python check.py affected` reruns only what
your changes need (rules in `.spine.json`).

**Resume instead of restarting:** `python check.py resume` picks up the last failed or cut-off run: failed tests first,
and build scripts skip finished steps (see `examples/build.ps1`).

**The window** shows its version, lists the Claude sessions running now, can stay on top, and "Pop out" opens a second
one beside it to watch another build.

**Export a chat:** type `/spine-export` in Claude Code to save the conversation as a text file for another reviewer. Ask
for the files too and they are saved as a separate zip. Nothing is uploaded.

For another MCP client, add `spine.exe --mcp` as a stdio server and give it `skill/spine/SKILL.md` as instructions.

The twelve reading tools run no commands and write only Spine's own watch list and fix notes.

**Claude can run Spine for you (0.8.0):** seven more tools let Claude start and stop Spine itself, start a build or test
run and wait for its result in one call, stop it, rename its window and open, raise or close windows. All of it is
off until *you* allow a folder, once, from a command line:

```powershell
& "$env:LOCALAPPDATA\Programs\Spine\spine.exe" --allow "C:\code\my-project"
```

Claude can then start only the named commands in that project's trusted `.spine.json` (`full`, or the keys under
`commands`). To let it run any command in a folder, add `--any-command`. `--disallow` removes a folder and `--allowed`
lists them. Claude cannot change this list: only you can, here. At most three runs go at once, Spine itself never
deletes a file (a command you allow runs as you, so allow only what you trust). Starting or stopping a run needs a key
kept in your Spine data folder, so only programs on this PC that can read it can do that. When a run Claude started
ends, anything the command left running ends with it. After you press Stop, Spine stays stopped until Claude calls the
service tool's `start`.

Because the client may be someone else's service, every answer has paths, file and test names, tokens, e-mail
addresses, your user name, your `hide_words` and quoted source lines taken out. This is pattern
matching, so treat it as a safety net, not a guarantee.

Plain HTTP works too: `GET http://127.0.0.1:8765/help` (or the port in the `port` file). HTTP answers are not scrubbed
beyond your user name, and only your own PC can reach them.

</details>

## What Spine cannot know

Spine reads what a command printed and how it ended. It can say "Not proven" when the output does not back an exit 0,
but it cannot see inside every program. Plainly:

- **Test runners it does not know.** It counts results for pytest, unittest, cargo test and Playwright, and it
  catches the "found no tests" message of jest, vitest, mocha, dotnet, ctest and nextest. For any other runner it
  trusts the exit code; it cannot tell whether such a runner ran zero tests.
- **Pipelines and background workers.** If a command ends in `| tail`, `|| true` or starts a detached worker, the exit
  code belongs to the last piece, and the real test run may never reach the log. Spine notes what it can see and does not
  guess the rest.
- **A log it did not start.** For a plain log file, Spine cannot tell which program is writing it. A log whose end
  is a clean result summary counts as Passed; a quiet log without one ends as "Ended", never as "Passed".
- **Lines that look like errors.** `fatal:` lines (for example from git) count as warnings. A lone `.` in a pytest line
  stays suspicious. A step named `make (ignored)` is skipped on purpose; cleanup steps are expected to end with `-`.
- **A changed per-folder profile** applies from the next line a run prints.

## More

<details>
<summary><b>Install, uninstall and commands</b></summary>
<br>

Spine opens in its own small window (about 15 MB of memory): tabs for the current step, errors, details and slow
spots, arrows to look at past runs, and buttons to open the log, copy a summary or stop it. "Web" opens the same
information as a page in your browser. The connector is built into `spine.exe`, so nothing else needs installing.

Uninstall it from Windows **Installed apps**. It removes everything it added and keeps your run history unless you say
otherwise. `spine-windows.zip` on the release page is the program without an installer.

| Command | Does |
| --- | --- |
| `spine.exe` | start it and open the window |
| `spine.exe --background` | start it with no window |
| `spine.exe --stop` | stop it |

</details>

<details>
<summary><b>Task windows and overall progress</b></summary>
<br>

When Claude works on something (a to-do list or a watched build), Spine opens a small window for it, in its own colour,
up to four at once, without taking your keyboard. Close one and that task gets no more. A finished one leaves after a
few minutes; a failed one stays for two hours. `{"auto_windows": false}` in the same file turns them off.

When Claude Code works from a to-do list, Spine shows one bar for the whole job: steps done, what it is on now, and the
time left judged from earlier steps. It needs **Connect Claude**, and no AI calls of its own.

</details>

<details>
<summary><b>Use it with any project: logs, verdicts, build scripts</b></summary>
<br>

The easiest way is to run a command through `check.py` (needs Python 3.10+):

```powershell
python "$env:LOCALAPPDATA\Programs\Spine\check.py" run --in C:\code\my-project --name tests -- npm test
```

It prints only the outcome, and the window shows the run live. The same `--name` gets a time estimate next time.
**What "Passed" means.** For a run started through `check.py`, the command's own exit code decides, never words in the
log. Exit code 0 is still shown as **Not proven** when no tests ran, fewer reported than were collected, a test failed
but the script hid it, a Rust test program quit early, or `resume` ran only the unfinished part. A killed run is
**Ended**, never Passed. The first time a project's `.spine.json` is used (and after it changes), allow its commands with
`check.py trust --in <folder>`. The same file names the commands Claude may start for you
(`{"full": "npm test", "commands": {"lint": "npm run lint"}}`: `full` is the main one, the keys under `commands` are the
rest), so they are trusted the same way.

`python check.py` shows where things stand; `python check.py wait` returns the moment an error or a stall shows up.

You can also just write a log file. The monitor follows:

- files listed one per line in `%LOCALAPPDATA%\Spine\watch.txt`;
- `*.log` files in the folders named in your `profiles.json`;
- build-like logs in Claude Code's temporary session folders.

Errors go to the same name ending in `.err`, if you split them.

It understands pytest, Cargo, TypeScript, npm, MSBuild, Gradle, CMake, Go, Docker, PyInstaller and more. For its own
steps, a build script prints lines like these (see `examples/build.ps1`):

```
=== Building ===
[time] compile: 0:12
[time] tests: 1:03
Done: build finished
```

</details>

<details>
<summary><b>Updates</b></summary>
<br>

The window has a **Check for updates** button. An installed Spine also looks by itself: a minute after it starts,
then every few hours, it asks GitHub for the latest release. When there is a newer one it says so and installs it only
when you press. Nothing about your PC is sent. In `%LOCALAPPDATA%\Spine\config.json`, `{"auto_update": false}` stops
the checks and `{"update_without_asking": true}` installs without asking. The zip version does not update itself.

</details>

<details>
<summary><b>Settings</b></summary>
<br>

Put these in `%LOCALAPPDATA%\Spine` (all optional, see `examples/`):

- `profiles.json`: per project: `name`, `folder` (part of its log path), `logs`, `errors` (extra patterns that mean
  failure), `steps` (in order) and `junit` (a test report it writes).
- `config.json`: `github_repo` (follow its GitHub Actions runs, needs a signed-in `gh`), and `hide_words`.

It uses port 8765. If another program holds that, it takes the next free one and `check.py` and the connector find it
by themselves. `port` in `config.json` or `SPINE_PORT` picks another, and `SPINE_DATA` moves the data folder.

</details>

<details>
<summary><b>Build it yourself</b></summary>
<br>

```powershell
cargo build --release
```

</details>

<details>
<summary><b>Good to know</b></summary>
<br>

- Windows only.
- Logs and history stay in `%LOCALAPPDATA%\Spine`. Your Windows user name is hidden in what is shown and saved.
- Reaching it from another machine is not supported: it only listens on your own PC.

</details>

## Licence

Copyright (c) 2026 Red CodeK and na7mur. **All rights reserved.** The source is public to read, not open source. You may use the
official release for yourself. Copying, changing, redistributing or rebuilding it needs written permission, and using
this code or its documentation to train AI models, or to have an AI reproduce it, is not permitted. See
[LICENSE](LICENSE). To ask for permission, open an issue. Security problems: see
[SECURITY.md](SECURITY.md).
