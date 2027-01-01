---
name: spine
description: Use for any build, test run, lint or other check that takes more than a few seconds, and when asked how a build is going, why it failed, when it will finish or why it is slow. Watches the run with Spine so you get the first error at once instead of reading logs.
---

<!-- Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved. Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE. -->

# Spine

Spine watches builds on this PC. Its MCP tools cost a few hundred tokens a call, far less than reading a log.
The twelve reading tools only read. Seven control tools (below) can start Spine and runs, but only where the user
has allowed it.

## Run it for the user, with no clicks (Spine 0.8.0 and later)

Prefer this to typing `check.py run` by hand: Spine starts the run itself, watched, with its window on screen, and you
get one short answer instead of a log.

1. `run_start` with `folder`, `profile` (a name from the project's `.spine.json`: `full`, or a key under `commands`),
   `title` (the thread or task in plain words) and `job` (what is running, in plain words). **Never put a raw command
   in `title` or `job`:** they are what the user reads on screen. It returns a `run` id at once.
2. `run_wait` with that `run`. It blocks until the first error, a stall or the end, then answers in a few lines
   (`state`, `exit`, `error.why`, `error.lines`). `woke: "timeout"` means nothing new: call it again. Never loop on
   `tasks`.
3. React to the first error. `run_stop` ends a run you started (safe to repeat). `label` renames the window as the work
   changes. `window` with `open`, `focus` or `close` and a run id (or `main`) manages windows; `focus` never takes the
   keyboard.
4. `service` with `status`, `start`, `stop`, `restart`. Start works when Spine is not running. After `stop` Spine stays
   stopped until you call `start` yourself, and every other tool answers `error: stopped`. `stop` and `restart`
   refuse (`busy`) while runs are going unless `force` is true: do not force it without the user's say-so.
5. `run_start` is not safe to repeat blindly. Give each deliberate start a new `request_id`. If a reply is lost, send the same `request_id` with the same request: that returns the original run (`already: true`) for an hour, even after it ended. The same id with a different request is refused (`request_id_reused`). Without a `request_id`, a repeat after the run ended starts it again, so look at `tasks` first.

If `run_start` answers `folder_not_allowed`, `worktree_not_approved`, `worktree_not_verified`, `raw_command_not_allowed` or
`untrusted_profile`, stop and tell the user what the `hint` says: only they can allow a folder (`spine --allow "<folder>"`,
add `--any-command` for raw commands, or `--worktrees "<folder of its git worktrees>"` once per project so new worktrees
need no further approval; a worktree never runs raw commands) or trust the rule file (`spine --trust "<folder>"`).
You cannot and must not work around it. `update_needed` means Spine itself needs updating; `connector_old` means Claude
must be restarted to load the new connector (reading and stopping keep working meanwhile).

## Start a run so it is watched

Wrap the command with `check.py` (installed in `%LOCALAPPDATA%\Programs\Spine`):

```powershell
python "$env:LOCALAPPDATA\Programs\Spine\check.py" run --in <project folder> --name <label> -- <command>
```

- It prints only the outcome: the exit code, the test summary and, on failure, why and the lines around it.
- **Only the command's real exit code can make a run pass.** `NOT A PASS:` (exit 2, state `unsure`) means the code
  was 0 but something says the tests did not all pass or run: none ran, fewer than collected, a failure the script
  swallowed, or only part of them ran (`resume`). Never report such a run as passed.
- Keep the same `--name` for the same kind of run: the next one then has a time estimate.
- For a long run, start it in the background, then call `wait_for_first_error`.

## Make sure your build is watched

The line above the prompt says `watching this build` or `not watching this build`. You can fix the second yourself,
without asking the user:

- best: run the command through `check.py` as above;
- for a build already running, or one you cannot wrap, call `watch_log` with the log file it writes;
- `watch_status` tells you whether Spine is following it.

## Save usage by default

1. **Wake, do not watch.** Start long runs in the background (`check.py run ...` as a background command) and do nothing
   until you are woken. To be woken at the first error rather than at the end, also run `check.py wait 60` in the
   background. Never poll, and never sit reading output.
2. **Read the digest, not the log.** A failure already comes as why, what to do and a few lines.
3. **Use known fixes.** If the answer says `known_fix` or `SEEN BEFORE`, try that first. After you fix a new failure,
   note it in one line: `check.py fixed "what fixed it"` (or `remember_fix`). Do not put secrets or names in the note.
4. **Resume, do not restart.** After a failed or cut-off run, `check.py resume --in <folder>` runs only what is
   unfinished: failed tests first, and build scripts skip the steps named in `SPINE_DONE` while the code is unchanged
   (`resume_plan` shows what is saved). Run the full check once before calling work done.
5. **Rerun only what changed.** After a fix run `check.py affected --in <folder>` instead of the whole build;
   `affected_plan` shows what it would run. It uses the rules in the project's `.spine.json`
   (`{"rules": [{"changed": "src/cart/*", "run": "npm test -- cart"}], "full": "npm test"}`), or for Python without
   rules, the `test_<name>.py` files. Run the full check once before calling work done.

## When the user asks for a Spine rebuilt for a task or project

Build it from a copy of the source, test it, then let it store itself:
`spine --save-adapter "<name>" --program "<built .exe>" --for "<what it does, one plain line>" --project "<project name>"`.
It then shows in Spine's **adapters** tab, and `spine --adapters` lists them all: look there before building one again. The
same name replaces it and keeps the one before. They are kept on this PC only: never commit or upload one, and do not
start one or put it in place of the installed Spine without asking.

## Which tool, when

| You want to know | Call |
| --- | --- |
| Has anything gone wrong yet? (while it runs) | `wait_for_first_error` |
| How far along, and when it finishes | `build_status` |
| Why it failed | `latest_failure` |
| Everything that went wrong, warnings too | `run_errors` |
| Why it is slow or looks stuck | `slow_spots` |
| Did this pass before, and how long does it take | `runs_history` |
| Start a run, wait for its result, stop it | `run_start`, `run_wait`, `run_stop` |
| What is running, which windows are up | `tasks` |

## Use it well

- **Wait, do not poll.** `wait_for_first_error` blocks until an error, a stall or the end of the run. Call it again if
  it answers `"woke": "nothing new"`. Never loop on `build_status`.
- **React to the first error.** Start fixing while the rest of the run goes on, or stop your own run if the result can
  no longer matter.
- **Summary before logs.** Read `why`, `next` and `around` first. Open the full log only if they do not explain it, and
  then only the part around the first error. Plain `check.py` prints the log's path.
- **Paths and names are hidden** in tool answers (`<path>`, `<test>`, `<name>`). For exact names, use the output of your
  own `check.py run`, or `python check.py`.
- **A stall is not a failure.** Check `slow_spots` for the likely cause before stopping anything, and stop only runs
  you started yourself.
- **One failed test on a busy PC** may be a flake: run that test alone before changing code.
