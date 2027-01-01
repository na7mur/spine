# Changelog

Every version has its own release on the Releases page. Newest first. The short version of each is in its first lines; the rest is detail.

## 0.9.7
**In short:** a new Adapters tab keeps the Spines that Claude rebuilds for one task or project, pressing No on "uninstall?" no longer stops Spine, and an update that fails puts the old Spine back.

What changed:
- **Adapters.** A Spine rebuilt for one task or project can be saved in Spine, with what it is for, and found again in the new Adapters tab. Saving one again keeps the one before it. They stay on your PC. Spine only keeps and shows them: it never starts, sends or removes one. See the guide.
- **Pressing No on "uninstall?" leaves Spine running.** Spine and Claude's connector were already closed by the time Windows asked.
- **An update that fails puts the old Spine back.** With a full disk, for example, no Spine was left.
- **An update started from the window waits for a build that begins while it downloads.** It used to look only before the download.
- **Claude Code always gets its connector back.** When something else went wrong while connecting, such as a locked settings file of the Claude app, the old entry was taken out and the new one was not put in.
- **A page you scrolled down is not empty when the next build starts.**
- **A newer version is offered in a window that said "up to date" before.**
- **The to-do bar survives resuming a Claude session** until its list changes, and a picture letter in a long step name no longer stops it.
- **`check.py` says what is wrong** with a rule file that is not in the right form, an option with nothing after it, and a folder with nothing to trust, instead of showing a Python error or saying "Trusted".
- **Small things.** A step called "Client/server tests" is shown under its own name. Lines in Chinese, Japanese and Korean no longer run out of the window. A very long line of one repeated word is checked for private values quickly.

## 0.9.6
**In short:** private values that a build prints are hidden in more forms and in more places, a run you stop yourself is no longer reported as a failure, and a log list made with Windows PowerShell is read. This download also brings everything under 0.9.5, which had no download of its own.

What changed:
- **Private values are hidden in more forms.** Sign-in details that a build printed in quotes, as part of a web address or after an option of a command could be shown as they were.
- **They are hidden in every place, not only in the answers.** Notifications, saved error summaries, saved runs, the slow report and the slow log skipped that step. The same rules now also hold for `check.py` when no monitor is running, and for `export_chat.py --redact`. The build's own log file is never changed: what it holds is still in it.
- **A run you stop is not a failure.** When Claude stopped a run, its last words came in while the stop was still going on, so Spine could notify you of a problem and paint the run red. It now ends as stopped. A command that had already failed before the stop is still a failure, and no longer reads as stopped.
- **Stopping a run waits long enough for the answer.** A stop first asks the command to end and gives it a few seconds. With many programs to end, the connector gave up before that was done.
- **A `watch.txt` made with Windows PowerShell works.** PowerShell's `>` writes UTF-16, and Spine then ignored the whole list without a word. `config.json` and `profiles.json` are read in that form too. One odd line in `watch.txt` no longer loses the others, and a list that holds two encodings is repaired when a file is added.
- **"Open log" works for earlier runs.** For a run Spine only remembered from its saved copy, it said "That log is gone" even when the log was there.
- **The oldest notes are forgotten first.** With more than 300 notes on what fixed a failure, some were dropped by name instead of by age. A failure without a note now goes before one with a note, and the newest failure always stays.
- **Small things.** Two to-do steps of the same name keep their own times. Warnings of two runs that began in the same second are kept apart. Run names with `%` or `&` open in the window. Step times are saved again when the history file was locked at the start and then removed. Claude's settings file is replaced whole, with its permissions, when Spine connects to it.
- **A drawing test that failed about one time in 25 is fixed.** Windows can give a wrong width for a word when several threads measure a new font at the same moment. Spine itself draws from one thread, so its windows were not affected.

## 0.9.5
**In short:** more crashes say what happened and where (deep Python errors, every kind of Node error, PowerShell 7), the final test counts are right for unittest, Node, Jest and Vitest, waiting for a run survives a restart of Spine, and a damaged notes file is no longer thrown away.

What changed:
- **More crashes say what happened and where.** A long Python traceback, a Python file with a syntax error, most Node errors, a PowerShell 7 error, an unknown command in cmd and a script line in Git Bash used to end as "A step stopped with an error". They now give the error itself with its file and line. For Python that is the last line in your own code, not one inside a library. A Windows PowerShell message that is wrapped over several lines is put back together.
- **A pytest file that cannot be loaded is named**, with its reason (a missing module, a syntax error), instead of only being counted.
- **Final test counts come from the test runner's own last lines.** Python's unittest, Node, Jest and Vitest could be counted wrong, and so could a run with skipped tests: two tests of the same name in different classes counted as one failure. Spine's log of finished runs has the same counts.
- **A very large log is read to its end** by `spine-read`. Over 16 MB it used to stop early, so the failure at the end was missed.
- **Thousands of error lines no longer slow Spine down.** The time to read such a log grew with the square of their number: 20,000 of them took half a minute.
- **Waiting survives a restart of Spine.** `check.py wait` ended with an error when Spine was updated or restarted meanwhile. It now waits up to a minute for Spine to come back, and says so plainly when it does not.
- **A damaged notes file is kept.** When `fixes.json` or the list of trusted projects could not be read, the next note replaced it with a new, empty one. The damaged file is now put aside under another name, and files are written whole or not at all.
- **Changed files with accents or spaces are matched by their rules**, in `affected` and in the connector. A rule may use `[abc]` and `[!abc]`, and the connector no longer stops at five test files without saying so.
- **A command used every day keeps its history.** The slowness log dropped the commands it learned first, even the ones used most.
- **"SEEN BEFORE" is not offered for words that only say that something failed**, such as "exit code 1", which fitted any failure.
- **Small things.** A title that looks like an option is only a title; `check.py run --` with no command shows the help; the end of a log no longer shows Spine's own lines, blank lines or colour codes; the Claude Code plugin has the same version number as Spine.

## 0.9.4
**In short:** a normal install leaves Spine open (it used to be stopped again at once), `cargo` runs right after an update, Stop is never undone by a session that happened to be asking, Rust failures say what happened and where, passing and failing Node tests are read right, a command runs even where Spine does not, and a small side build can learn new tools.

What changed:
- **A normal install leaves Spine open.** Setup opened the new Spine and then ran its last "stop the old one" step, which stopped the Spine it had just opened and closed its window, so after pressing Install nothing was running until the next sign-in. The old Spine is now stopped before the new one is opened. Quiet updates were not affected. A new test presses the real Install button on a clean Windows PC, installs over a running Spine, updates from the last release and removes it, and looks at what is left running each time.
- **`cargo` runs right after an install or update.** Setup switched on Windows' Redirection Guard for itself, and every program it started inherited it, Spine and Spine's runs included. Setup needs no administrator rights and writes only to your own folder, which is not what that protection is for, so it no longer switches it on. Coming from 0.9.3 or older, one restart of Spine may still be needed, because the old Spine can hand the protection on one last time.
- **Rust failures say what happened and where.** Clippy, and a warning that counts as an error, are no longer called "Rust did not compile". A panic gives its message with file and line. A build script that failed gives its own reason, and a link error the missing symbol. A test program that crashed says how, and which test it was when the output tells. A failed documentation test is named. When cargo cannot replace a program that is still running, it says to close it.
- **A crash is put in words.** An exit code such as 3221225477 or -11 now reads "The command crashed: it used memory that is not its own (0xC0000005)"; a missing DLL, no stack left, a kill from outside and others have their own words.
- **A command no longer fails because Spine does not start.** When the installed Spine is there but will not start, `check.py run`, `affected` and `resume` say so and run the command without it, instead of stopping after 20 seconds.
- **Stop is always Stop.** A session that asked Spine something at the very moment you pressed Stop found no Spine and started it again, which also wiped the note that you had stopped it. A start that nobody asked for now ends by itself when there was a Stop before it.
- **Slow builds of more than a minute are measured.** Cargo writes "1m 05s" from a minute on, which was not read, so the time of a long build was never compared with earlier ones.
- **`resume` keeps a failed documentation test.** It narrows a cargo run to the failed tests only when cargo can be given every one of their names.
- **A side build that learns new tools.** `side/` is a second small program, `spine-side`, with one small "reader" per tool Spine does not know: it names what failed, where and why, for CTest, ESLint, `go test`, Jest, Maven, Mocha, mypy, Ruff, the TypeScript compiler and Vitest, each held to real output of the tool. `check.py` uses it when it has been built (`cargo build --release --manifest-path side/Cargo.toml`) and prints those few lines in place of the end of the output; a run that exits 0 while its own report counts failures, or after running no tests, is "Not a pass". A new reader is one file and two real logs (`spine-side new`, `spine-side keep`), and `spine-side needs` lists the tools whose failures nobody could read yet. It is not in the installer or a release, and it cannot loosen anything: a reader has no way to say "passed", and the program starts nothing, uses no network and never opens Spine's own data. See `side/README.md`.
- **The status line loads in the newest Claude Code.** Claude Code 2.1.358 refused Spine's indicator at start ("spine-indicator: hooks module did not load ... `$` is passed to `send`, which is not a function declared at the top of this file"), so there was no Spine line above the chat box and no panel. The function now sits at the top of the file, and a test keeps it that way.
- **The full verdict without the window.** On a PC or a cloud machine where Spine is not running, `check.py run` used to print only the last lines of the output. A small new program, `spine-read`, reads one finished log with the monitor's own rules and ends: the failed tests are named, with the first error and the lines around it, and an exit 0 that proves nothing is still "Not a pass". It builds on Windows, Linux and macOS (`cargo build --release --bin spine-read`); `check.py` uses it when it sits beside it or in `target/release`, or where `SPINE_READ` points. Without it nothing changes.
- **A command runs where there is no Spine to start.** `check.py run`, `affected` and `resume` no longer refuse with "Put spine.exe beside check.py": the command runs and is judged by its exit code and its output.
- **A failing Node test is named when its output is not a console.** Node's runner then writes TAP (`not ok 2 - name`), which was not read, so the run said only "A step stopped with an error". A test inside a group is named, not the group, with its file and line and the reason. Such a line in the output of a command that exits 0 makes the run "Not a pass".
- **A passing Node test run is a pass.** The three dots that close each block of its TAP output were taken for pytest progress dots with no result line, so every passing `node --test` under `check.py` ended "Not a pass".
- **A reason always comes with something to read.** When the verdict has no lines of its own to show, the end of the output is printed with it.
- **The command to allow a folder arrives whole.** When a run is refused, the answer holds the `spine --allow ...` line for the user to paste (0.9.3). The privacy filter replaced its folder with `<path>`, so the line could not be run. That one line is now passed on as it is; it names only the folder that was asked for, with the user's profile written as `$env:USERPROFILE`. A folder whose name holds one of your hidden words is still not shown: the answer then says to run `spine --allow` with that folder yourself. Everything else in every answer is filtered as before.
- **`affected_plan` lists a command once.** The same command or test file could be listed twice when the changed files that led to it were not next to each other.
- **A Rust compile error is shown when the Spine window is not there.** `check.py` printed only the last lines, and cargo can write its warnings after the error, so the error itself was left out.

## 0.9.3
**In short:** the "Running" bar says plainly that it is working when Windows is set to cut animation down, the arrow beside the big word and the Pin and Pop out links line up, a failed test is named as a failed test, a crashed script shows its own error, and the final test counts and the one-time approval command are given.

What changed:
- **The Running bar.** With Windows' "Animation effects" off (Settings, Accessibility, Visual effects) nothing in Spine moves, and the block in the bar for a run with no usual time used to stop at one spot, which read as "30% done" and as stuck. It is now a dotted track with no position, which claims no figure; the block still travels along the bar when animation is on. The elapsed time beside it keeps counting either way.
- **The arrow beside the state word** (and the check, cross, question mark and square for the other states) is centred on the capital letters of the word. It sat 3 pixels low. A test measures the drawn pixels in every state, light and dark.
- **Pin and Pop out** sit 12 pixels apart, the same as the links at the top, and Pop out follows "Pinned" when Pin changes to it. They cannot overlap.
- **"Rust did not compile" is for compile errors only.** When the code compiled and tests failed, the run says how many tests failed and names the first.
- **More failures are named, checked against real runs.** A failing Node test or Python unittest is named (with its file and line for Node), a `cargo fmt --check` failure says "Formatting is not tidy" with the first file and line, a crashed PowerShell script shows its message with file and line, and a too-old Rust compiler says so and what the project needs.
- **A crashed script shows its own error.** A Python traceback (the exception, with the file and line it came from), a Node error with its file and line, or a shell script's line, instead of "A step stopped with an error".
- **Final test counts.** The window shows how many tests passed and failed when a run is over, and `build_status`, `run_wait` and `wait_for_first_error` answer with `tests: {passed, failed, ran}`.
- **A worktree kept inside its project runs the project's trusted rules.** When a project keeps its git worktrees in a folder inside itself (such as `.claude\worktrees`), Spine took them for plain subfolders and asked for each one to be trusted on its own. They now count as worktrees, so trusting the project once covers them. Raw commands are still never allowed there.
- **A program that will not start after an update says why.** A Spine that the installer itself started inherits Windows' Redirection Guard, which refuses links such as rustup's `cargo` and `rustc`; every run of them ended at once with "The system cannot execute the specified program". The run now says that, and that one restart of Spine clears it. (Spine does not try to get round the Windows setting.)
- **A refused folder gives the exact command.** When a run is refused because its folder or git worktree is not allowed yet, the answer holds the command the user runs once, in PowerShell, with the project and the worktree folder filled in (`command_for_the_user`). Claude is told not to run it.
- For testing: `SPINE_MOTION=on|off` stands in for the Windows animation setting, and `SPINE_UITEST=1` makes a window write its controls to its data folder.

## 0.9.2
**In short:** Claude can no longer start a command twice by retrying after a lost answer, a run's helpers cannot escape it, a stop is answered while Claude is waiting, git worktrees need one approval per project instead of one each, and Spine comes back by itself after a crash. It also holds the fixes for a connector and a Spine of different versions.

What changed:
- **A retry no longer runs the command twice.** `run_start` is no longer called safe to repeat. Send the same `request_id` with the same request and you get the original run back, for an hour, even after it ended and after Spine restarted (`already: true`, with its `age_seconds`: a stable id such as `tests` can give back an old result, so use a new id for each new attempt). The same `request_id` with a different request is refused (`request_id_reused`); a new one starts a new run on purpose; a start that never became a run does not keep its id; the same thing still running is one run whatever the id. The answer says `retry_safe`. The list of runs is saved whole, before anything starts.
- **A run's helpers cannot escape it.** The command is started suspended, put in its job object, checked, and only then let go, so even a helper started in the first millisecond is inside. If that fails, the command does not run and the run says why. When a run ends, the helpers it started end with it. Spine never ends a process it did not start, and never ends anything because a session went quiet. A compiler server or other helper a build leaves behind ends with the run too (as it did when the wrapper exited). Runs you start yourself in a terminal are left alone, and a run Spine started that cannot keep a log is not run at all.
- **Stop and status are answered while a wait is pending.** The connector now answers several calls at once, so a `run_stop`, `tasks` or `service` call no longer waits behind a 30-second `run_wait`.
- **`.spine.json` is read once.** What is checked for trust is the file that is used, and a run refuses a file that changed between its start and the check. Trust also remembers the file with plain line ends, because git on Windows may give a worktree the same file with CRLF.
- **Work folders: one approval per project.** `spine --allow "C:\code\project" --worktrees "C:\code\trees"` approves a dedicated folder for the project's git worktrees, once. A new worktree inside it runs the project's named commands with no further question, but only if git itself lists it as a worktree of that project, its links point back, and no link or junction is in the way. Raw commands never run there, even where the project allows them, and a changed `.spine.json` needs `spine --trust "<folder>"` again. A refusal says which of these it was and which approval would fix it.
- **The connector and Spine agree on a version.** Spine's health answer lists the versions it speaks; the connector uses the highest both speak. When there is none, reading, waiting and stopping keep working and starting is refused with the one fix (restart Claude, or update Spine). An update with an older connector still running is tested with a pending wait, a stop during a wait, and a skipped release.
- **Spine restarts itself after a crash.** A small watcher beside the monitor starts it again, even with nothing open. Pressing Stop, an update and an uninstall all leave it alone, it starts only the installed `spine.exe`, and three restarts in ten minutes make it give up and say so in the service log. Ending Spine from Task Manager counts as a crash: use Stop.
- **A finished log no longer shows as running because another build is open.** A build tool that began long after the log went quiet no longer keeps it running; one that was going when the log was made, or began within two minutes of its last line (the next step of a chained build), still does.
- **Not changed:** a log Spine did not start, and that has no end marker, still waits while a build tool that was already running when it began is still going. Retries survive a restart, but the full durable store, per-waiter alerts and the job card are 0.10.0. A change to `.spine.json` between a run's start and its check now leaves the reason as the run's log.

## 0.9.1
**In short:** clicking works everywhere it looks like it should, there is a light/dark switch, and fixes from a harsh check of 0.8.1: your build always runs, other programs cannot lock Spine out, damaged history is kept, and passwords a build printed are hidden on Spine's local page.

What changed:
- **Every button and link answers where it is drawn.** "Open page" only worked near the left arrow because the picture and the click area were two separate sets of numbers. One list now decides where each control is, for drawing, hover and presses, and a test presses the left edge, middle and right edge of every control at 100, 125 and 150 percent display scaling.
- **No more fake dropdown.** A task's window shows its task's name as a plain title; only the main window has the session box, and that one opens its list. Pin and Pop out can no longer run into each other, and no label can overlap another or leave the window (a test draws every page in many states and fails if one does).
- **The first error says something.** It shows the real error lines, wrapped, or what Spine concluded, or the last lines the command wrote, instead of "the lines below show it". The big bar on a failed run is partly filled, up to where it broke.
- **One Slow page.** The "Slow report" button did what the Slow tab does, so it is gone, in the windows and on the web page (the tab is now on the web page too, with "Open as a file").
- **Light or dark, your choice.** A link beside the title switches (T on the keyboard does too); "Auto" goes back to following Windows. It changes every window and the web page at once and is remembered across restarts and updates. With nothing chosen, Windows decides, as before. Windows high contrast always wins, and then the switch is hidden.
- **Your build runs even if Spine cannot write its log** (full disk, locked folder, antivirus), and keeps its own exit code. A typo or missing program now says "Could not start: name: program not found" at once, instead of a Python error and a false "crashed" report.
- **Slow connections cannot lock Spine out.** A request has one overall deadline, streams and waits are limited, and the last places are kept for the health check and Stop.
- **A damaged or briefly locked history file is kept, not wiped.** Step times, slowness history and resume data that cannot be read are moved to a `.bad-TIME` copy (three kept) or left alone until they can be read. Files are flushed before they replace the old one.
- **Passwords, keys and tokens a build printed are hidden** on the local web page, in every answer, in the live stream and in the incident files. Other websites cannot show Spine's page in a frame or call its routes from a browser.
- **Stop asks first.** When Claude stops a run Spine started, the run's wrapper gets Ctrl+Break and passes it on; a command that cleans up on it gets a few seconds to, and is then ended as before. A stopped run is never a pass.
- **Windows come back where you left them**, on any monitor (the main window too), inside that monitor's usable area, and task windows on a small screen step aside instead of piling up.
- **Updates:** a tag such as `v1.0.0-rc1` no longer stops updating, used installers are removed, a failed check says why in plain words (rate limit, no internet), and a build that starts during the download is respected. Old program copies left by an update are removed.
- **Uninstall** leaves the settings file alone unless it lists allowed folders, and its question says that Claude's allowed folders are always forgotten.
- **Smaller fixes:** a plain `error:` line is no longer called a Rust error; a 150 MB log no longer needs hundreds of MB after the run; hundreds of runs in a row no longer pile up files, memory and CPU; vitest, dotnet, maven and go failure lines count when a command exits 0; a hand-edited watch list without a last line break still works.
- **Not changed, on purpose:** a connected Claude can still follow any local `.log`, `.err` or `.out` file (now written down in SECURITY.md). Reading routes still need no token, because asking for one would break an older window, connector or `check.py` during an update. A guard that restarts Spine after a crash with nothing open was left for a later version (it is in 0.9.2).

## 0.9.0
**In short:** Spine has a new, plainer look in its windows and web page, plus small fixes.

What changed:
- **New look.** Light or dark by your Windows setting, one plain typeface, thin flat progress bars, slightly rounded buttons, and a mark beside every result (play, check, cross, question) so it never depends on colour alone. Each task keeps its own colour. The web page matches the windows.
- **Plain step names in the web page.** A step that was only a raw command now reads "Running python" instead of the whole command line; the spacing between name, bar and times is wider.
- **Nothing full when Spine is stopped.** A stopped Spine no longer shows a full grey bar that looked like a result.
- **Hold to stop.** The Stop button in the window needs a short hold (the red line shows it filling), so a stray click cannot end the monitor. The tab underline slides between tabs, and the arrow keys and 1 to 4 change tab. With Windows set to reduce animation, none of this moves.
- **Click a task to bring its window back.** In the main window's list of tasks, click a row to open that task's window if you had closed it.
- **"Seen before" is more careful.** A fix is no longer remembered or offered for failure text that is only generic words such as "error" or "exit code 1".
- **Uninstall forgets access.** Removing Spine now also removes the saved control token and the list of folders Claude was allowed to start runs in. An update keeps both.

## 0.8.1
**In short:** Claude can now run Spine for you (0.8.0, see below), and Spine is much harder to fool into showing Passed when it should not. Fixes from three outside reviews of 0.7.0.

Everything in 0.8.0 is included, because 0.8.0 was not released on its own.

What changed:
- **A pass can be taken back.** If a log said Passed and a failure line shows up later (or was never read), the run is no longer Passed. Spine does not judge a run while part of its log is unread, was rewritten, or was cut off.
- **Counted per command.** With several test commands in one run, each is counted on its own: a second pytest or unittest step that printed nothing no longer hides behind the first one's result; cargo test blocks are counted against what they said would run.
- **One failure list** is shared by the Python wrapper and the service, and a test keeps the two identical. More forms are caught: `npm ERR!`/`npm error`, `Tests: N failed`, `FAIL  name`, `FAILED name`, `test result: FAILED`, PowerShell errors, `Done: FAILED`.
- "Found no tests" phrases from jest, vitest, mocha, ctest, dotnet and nextest are caught, and wrapped commands (`bash -c`, `cmd /c`, `powershell -Command`, `uv run`, `poetry run`, `python -m pytest`) are looked into.
- Logs: UTF-16 logs (PowerShell redirects), colour codes, progress lines that overwrite themselves, very long lines, a stale `.err` file and a log that is replaced by a shorter or same-size one are read correctly.
- **Resume and retry tell the truth.** Failed test names come from the real ids, only finished steps count as done, the program that failed is the one retried, new (untracked) files count as edited, every matching test file is listed, and checkpoints are kept per command and saved under a lock.
- Chat exports never overwrite an earlier export.
- When two profiles match, the most specific folder wins and applies to runs already open. Only one Spine monitor runs per data folder; `SPINE_PORT=0` is ignored. Runs with the same id no longer collide, and an unknown run id no longer opens the run on screen.
- The installer closes only the Spine it installed, not every program called `spine.exe`.
- The GitHub card ignores a late answer for a run you moved away from, re-checks a followed run every five minutes, and tells reruns (attempts) apart.
- The indicator mod sends only the session's own run, a size-capped job, and resends it until it is accepted.
- Known limits are written down in the README under "What Spine cannot know".

## 0.8.0 (2026-12-17, not released on its own)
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
