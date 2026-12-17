# Security

To report a security problem, use **Security → Report a vulnerability** on this repository. That is private; please do
not open a public issue for it. Only the latest release is supported, and installed copies update to it by themselves.

## What the Claude connector can do

The built-in connector's reading tools run nothing. Its control tools (0.8.0) can start and stop Spine, start and stop
runs, and open and close Spine's windows, and nothing else. Starting a run works only in a folder the person has
allowed from the command line (`spine.exe --allow`); neither the connector nor the local interface can change that
list. By default only the named commands of a project's trusted `.spine.json` run; raw commands need a second,
per-folder opt-in. Every request that starts or ends something needs a token kept in the user's own data folder, and
the interface answers only 127.0.0.1 with the right host name and no web origin. Please report anything that goes
beyond this.
