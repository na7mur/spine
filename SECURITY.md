# Security

To report a security problem, use **Security → Report a vulnerability** on this repository. That is private; please do
not open a public issue for it. Only the latest release is supported, and installed copies update to it by themselves.

## What the Claude connector can do

The built-in connector's reading tools run nothing. Its control tools (0.8.0) can start and stop Spine, start and stop
runs, and open and close Spine's windows, and nothing else. Starting a run works only in a folder the person has
allowed from the command line (`spine.exe --allow`); neither the connector nor the local interface can change that
list. By default only the named commands of a project's trusted `.spine.json` run; raw commands need a second,
per-folder opt-in. A project can also have one approved folder for its git worktrees (`--worktrees`): only a folder git
itself lists as a worktree of that project, with its links pointing back and no link or junction in the way, counts, only
named commands run there, and only while its `.spine.json` is the one you trusted. Spine's own program enforces the
work-folder rules before it starts a run; Spine's check script, which anyone with your shell can also run, only compares
the trusted file's bytes. Every request that starts or stops a run, or names or opens a window, needs a token kept in the user's own data
folder. Every other request (reading, and Spine's own Stop) needs no token but still comes only from this PC, with the
right host name and no web origin (and a browser must not say the request comes from another site). Anything on this PC
can read those answers, including a program running as another Windows user; passwords, keys and tokens a build printed are
hidden from them, paths and names are not.
The reading tool `watch_log` follows any local `.log`, `.err` or `.out` file a connected Claude names, and its error
lines come back (scrubbed). It is not limited to the folders you allowed for starting runs. A program on this PC running as another user cannot read the token. Please report anything that goes
beyond this.

Since 0.9.2 a small process of Spine (`spine.exe --guard`) runs beside the monitor and starts it again after a crash. It
never ends any process, starts only the installed `spine.exe`, and leaves Stop, updates and uninstalls alone.

The limit of this: the list and the trust file are ordinary files of your user, and the command line is yours. A program
that can run any command as you (an AI agent with an unrestricted shell, for example) can run `spine.exe --allow` or
edit those files itself, and does not need Spine for that. The allowlist protects you from a client that only has
Spine's tools, and from mistakes; it is not a barrier against something that already has your shell. Allow only
folders you are happy for such a client to build in, and use `--any-command` sparingly.
