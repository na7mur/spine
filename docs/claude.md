# Spine and Claude

Everything about how Claude Code, the Claude desktop app and other MCP clients use Spine. Back to the [README](../README.md).

## What you see in Claude Code

- **A line above the chat box** with a coloured dot and the live state, such as `Spine · Building 62% · tests · 3m left`,
  and whether this session's build is being watched.
- **A panel** (click the line, or type `/spine-panel`): status card and progress bar, the steps, the first error, known
  fixes, and buttons to run affected checks, open the full window or export the chat. None of this calls an AI model.
- **The MCP server `spine` and a skill** that teaches Claude to use it, so Claude can wait for the first error instead of
  reading logs or polling.

## Tools, privacy and other clients

| Tool | Gives |
| --- | --- |
| `build_status` | step, percent, ETA, step times, stalls |
| `wait_for_first_error` | returns as soon as there is an error, a stall or a finished run |
| `latest_failure` | the last failure, why, what to do, the lines around it |
| `run_errors` | every error and warning of the run |
| `slow_spots` | what is slow now, usual step times, the last slow report |
| `runs_history` | the last ten runs |
| `watch_status` / `watch_log` | whether your build is being followed, and follow its log |
| `resume_plan` | what to pick up after a failed or cut-off run |
| `slowness_log` | the log of slow spots Spine has noted |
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

**Tools Spine does not know yet.** The side build (`side/`, see [its guide](../side/README.md)) adds one small reader per tool, so a failing Jest, Go, ESLint or Maven run comes back as the failed tests by name instead of the end of the output. Claude can add a reader and rebuild it when a new tool comes up; it is separate from the installed Spine and can only ever make a verdict stricter.

For another MCP client, add `spine.exe --mcp` as a stdio server and give it `skill/spine/SKILL.md` as instructions.

The twelve reading tools (the table above) run no commands and write only Spine's own watch list and fix notes.

## Claude can run Spine for you

**New in 0.8.0:** seven more tools let Claude start and stop Spine itself, start a build or test
run and wait for its result in one call, stop it, rename its window and open, raise or close windows. All of it is
off until *you* allow a folder, once, from a command line:

```powershell
& "$env:LOCALAPPDATA\Programs\Spine\spine.exe" --allow "C:\code\my-project"
```

Claude can then start only the named commands in that project's trusted `.spine.json` (`full`, or the keys under
`commands`). To let it run any command in a folder, add `--any-command`. `--disallow` removes a folder and `--allowed`
lists them. `spine --trust "C:\code\my-project"` says yes to the current `.spine.json` (again after any change).
Claude cannot change this list: only you can, here. At most three runs go at once. Spine itself never
deletes your files; it only trims its own old logs and error files in its own data folder (a command you allow runs as you, so allow only what you trust). Starting or stopping a run needs a key
kept in your Spine data folder, so only programs on this PC that can read it can do that. When a run Claude started
ends, anything the command left running ends with it (a compiler server or other helper a build leaves behind goes
too). After you press Stop, Spine stays stopped until Claude calls the service tool's `start`.

**A refusal gives you the command (0.9.3).** When a run is refused because its folder or worktree is not allowed yet, the answer holds `command_for_the_user`: the exact `spine --allow ...` line, with the project and the worktree folder filled in, to paste into PowerShell once. Claude is told not to run it.

**A program that will not start (0.9.3 and older).** Installers up to 0.9.3 started Spine with a Windows protection (Redirection Guard) that refuses linked programs such as rustup's `cargo`; runs of them end at once with "The system cannot execute the specified program". The 0.9.4 installer no longer passes it on. If you still see it right after updating from an older version, restart Spine once (the `service` tool's `restart`, or Quit and open it again) and it is gone.

**Test counts (0.9.3).** `build_status`, `run_wait` and `wait_for_first_error` answer with `tests: {passed, failed, ran}` when the run counted tests.

**Git worktrees, approved once per project (0.9.2).** If you keep a project's worktrees in one folder, approve that folder
once, instead of every new worktree:

```powershell
& "$env:LOCALAPPDATA\Programs\Spine\spine.exe" --allow "C:\code\my-project" --worktrees "C:\code\my-project-trees"
```

A folder inside it runs only if git lists it as a worktree of that project, its links point back, and nothing in the way
is a link or junction. Only named commands run there (never raw ones, even if the project has `--any-command`), and only
while the worktree's `.spine.json` is the one you trusted for the project. Spine's refusals say which of these it was.

**Retrying.** `run_start` is not safe to repeat blindly. Give each deliberate start a new `request_id`; after a lost answer,
send the same `request_id` with the same request and Spine returns the original run for an hour, with `age_seconds`
(so a stable id such as `tests` can give back an old result: use a new id for each new attempt). The same thing still
running is one run whatever the id.

**If Spine stops by itself (0.9.2).** A small watcher process (`spine.exe --guard`) runs beside Spine and starts it again
after a crash, even with nothing open. Stop, an update and an uninstall leave it alone; three restarts in ten minutes
make it give up and say so in the service log. Ending Spine from Task Manager counts as a crash: press Stop instead.

Because the client may be someone else's service, every answer has paths, file and test names, tokens, e-mail
addresses, your user name, your `hide_words` and quoted source lines taken out. This is pattern
matching, so treat it as a safety net, not a guarantee.

Plain HTTP works too: `GET http://127.0.0.1:8765/help` (or the port in the `port` file). HTTP answers hide passwords, keys and tokens
the build printed and your user name, but not paths or test names, and only programs on your own PC can reach them
(on a PC with several Windows accounts, that includes programs of the other accounts). A connected Claude can also follow
any local `.log`, `.err` or `.out` file with `watch_log`, and read its error lines (scrubbed as above).
