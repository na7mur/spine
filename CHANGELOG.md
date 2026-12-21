# Changelog

Every version has its own release on the Releases page. Newest first.

## 0.8.0 (2026-12-17)
- **Claude can run Spine by itself.** Seven new tools in the built-in connector: `service` (status, start, stop, restart), `run_start`, `run_wait`, `run_stop`, `tasks`, `label` and `window`. Claude starts a build or test run, waits for the first error or the result in one call, and gets a short answer instead of a log. Calls are safe to repeat.
- **Off until you allow a folder.** Run `spine.exe --allow "C:\your\project"` once. Claude may then start only the named commands from that project's trusted `.spine.json` (`full`, or the keys under `commands`); `--any-command` also allows raw commands there. Only you can change the list (`--disallow`, `--allowed`); the connector cannot.
- Claude names each window in plain words (the thread and the job), and can rename it later, so windows never show a raw command. A run's window opens by itself when the run starts.
- After you press Stop, Spine stays stopped until Claude deliberately starts it. Reading tools say "stopped" instead of quietly restarting it.
- Safety: only this PC, a token only your user can read for anything that starts or ends something, at most three runs at once, and Spine ends only processes it started itself.
- Stopping a run ends the command and everything it started.
- Fixed: after a failure notification, a request that was open at that moment was held for about 12 seconds.
- Fixed: Stop could fail to end Spine if the program asking had already hung up. Connector calls now always come back in time, even when Spine does not answer.
- Fixed before release: connecting never writes over a Claude Desktop settings file it cannot read, and disconnecting keeps a "spine" connector you pointed somewhere else; "connected" is no longer reported when the Claude Desktop part failed; a watch request says so when its list cannot be written.
- Fixed before release: the checks that stop a failing run from reading as Passed now also catch `FAIL  name` lines, a second `unittest` or `pytest` step that gives no result, and a later test session that hides an earlier one's missing results. A locked history file no longer turns a pass into a failure.
- Fixed before release: Stop ends only processes that really began under the run (a reused process number can no longer point at an unrelated program); a repeated request id gives a new run once the first has ended; the first error wakes a wait once, not on every call; a slow start is not reported as lost; Spine answers its health check even when busy; Python from the Microsoft Store is found; very long commands get a clear "too long" answer. The resume list shows an unfinished several-command run even when the command that ran passed.
- Updating keeps working both ways: the 0.7.0 and 0.7.1 connectors work with 0.8.0, and the 0.8.0 connector tells an older Spine apart and says it needs updating.

## 0.7.1 (2026-12-17)
- A banner at the top of every Spine window says which Claude session or task it is watching and what the job is, in plain words ("Spine · Build"), not the raw command. The command stays in the Details tab.
- The window title and header no longer repeat the name.
- The checks that guard against false passes now say "pytest is not installed" when it is missing, instead of failing confusingly.
- Small fixes: banner text stays readable on any task colour, and the history arrows are clickable over their whole area.
- Updating from 0.7.0 keeps the Claude connector working (tested again with the release installer).

## 0.7.0 (2026-12-17)
- A small window opens for each task Claude is working on, each in its own colour, with one bar for everything and a bar per task. To turn the windows off, put `{"auto_windows": false}` in `%LOCALAPPDATA%\Spine\config.json`.
- Updates now ask before installing. (0.6.1 and older install by themselves, as before.)
- Updating no longer breaks the Claude connector.
- A log marked "Ended" is followed again when it grows.
- Spine comes back after a crash while one of its windows is open, and keeps its to-do lists.
- The Free RAM button is gone.

## 0.6.1 (2026-12-17)
- The version number shows at the top of the window; a Start button appears when Spine is stopped, and Web starts Spine first.
- A list of Claude sessions to pick from, Pop out, and On top.
- Resume a build that was cut off.

## 0.5.1 (2026-12-16)
- One Install button: Spine starts with Windows, keeps itself up to date and connects itself to Claude.
- Ordinary chats in the Claude desktop app can ask Spine about your builds. The connector is built in: no Python needed for it.
- One plain installer, with publisher details, to cut down antivirus false alarms.
- Fixes: no ghost edge on the window, hand cursor and hover highlight, never two monitors at once, installs over a running copy.

## 0.5.0 (2026-12-16)
- Spine has its own small window instead of a browser tab, with tabs for errors, details and slow spots, past runs and copy.
- New installer: the logo's five bars are the progress bar. It closes a running Spine by itself.
- Overall progress: one bar for Claude's to-do list, with time left.

## 0.4.1 (2026-12-16)
- Same features as 0.4.0, with the installer and release notes fixed.

## 0.4.0 (2026-12-16)
First public version: live window with the current step, time left, first error and slow or stuck steps; Claude Code connector, skill and status line; wake on error or finish; `/spine-export`; self-updating installed copies.
