# Accessibility

We want Spine to be usable by everyone. This says honestly where it stands (version 0.8.0, Windows).

## What helps today

- **A web page with the same information.** Open `http://127.0.0.1:8765` in your browser (the port can differ, see the
  `port` file in `%LOCALAPPDATA%\Spine`). It has ordinary buttons you can reach with Tab, single-key shortcuts
  (M main, D details, E errors, L open log, C copy, R slow report, Q close) and follows your browser's zoom.
- **Text output.** `python check.py` and `check.py wait` print the state and errors in a terminal, and the connector
  lets an assistant such as Claude tell you what happened.
- **Words and symbols, not only colour.** Results are written out (passed, failed or stopped, not proven, ended).
- **Windows display scaling** set when Spine starts is applied to its windows.

## Known limits

- The small native windows are drawn by Spine itself. They are **mouse only** (no keyboard navigation) and are
  **not readable by screen readers**. Use the web page or the terminal instead.
- The windows and web page have one dark theme. There is no light or high-contrast theme.
- The native windows cannot be resized.

## Report a barrier

Open an issue and start the title with "Accessibility:". Say what you were trying to do, what got in the way, your
Spine and Windows versions and any assistive technology you use.
