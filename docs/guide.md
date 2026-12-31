# Spine guide

Day-to-day use, settings and updates. Back to the [README](../README.md).

## Window, install and uninstall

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
| `spine.exe --adapters` | list the Spines rebuilt for one task or project |

## Adapters

A Spine that Claude rebuilt for one task or project can be kept, so you find it again. The **adapters** tab lists each
one with what it is for, its project and the day, and **Open folder** shows where they are. They stay on this PC, in
`%LOCALAPPDATA%\Spine\adapters`. Spine keeps and shows them; it does not start, update, send or delete them. A new one
under the same name puts the one before it in a folder called `earlier`.

```powershell
& "$env:LOCALAPPDATA\Programs\Spine\spine.exe" --save-adapter "Shop tests" --program C:\work\spine\target\release\spine.exe --for "Names the failures of the shop's own test runner" --project shop
```

## Task windows and overall progress

When Claude works on something (a to-do list or a watched build), Spine opens a small window for it, in its own colour,
up to four at once, without taking your keyboard. Close one and that task gets no more. A finished one leaves after a
few minutes; a failed one stays for two hours. `{"auto_windows": false}` in the same file turns them off.

When Claude Code works from a to-do list, Spine shows one bar for the whole job: steps done, what it is on now, and the
time left judged from earlier steps. It needs **Connect Claude**, and no AI calls of its own.

## Use it with any project: logs, verdicts, build scripts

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

## Updates

The window has a **Check for updates** button. An installed Spine also looks by itself: a minute after it starts,
then every few hours, it asks GitHub for the latest release. When there is a newer one it says so and installs it only
when you press. Nothing about your PC is sent. In `%LOCALAPPDATA%\Spine\config.json`, `{"auto_update": false}` stops
the checks and `{"update_without_asking": true}` installs without asking. The zip version does not update itself.

## Settings

Put these in `%LOCALAPPDATA%\Spine` (all optional, see `examples/`):

- `profiles.json`: per project: `name`, `folder` (part of its log path), `logs`, `errors` (extra patterns that mean
  failure), `steps` (in order) and `junit` (a test report it writes).
- `config.json`: `github_repo` (follow its GitHub Actions runs, needs a signed-in `gh`), and `hide_words`.

It uses port 8765. If another program holds that, it takes the next free one and `check.py` and the connector find it
by themselves. `port` in `config.json` or `SPINE_PORT` picks another, and `SPINE_DATA` moves the data folder.

## Good to know

- Windows only.
- Logs and history stay in `%LOCALAPPDATA%\Spine`. Your Windows user name is hidden in what is shown and saved.
- Reaching it from another machine is not supported: it only listens on your own PC.
