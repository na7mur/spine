# Accessibility

We want Spine to be usable by everyone. This says honestly where it stands (version 0.9.0, Windows).

## What helps today

- **A web page with the same information.** Open `http://127.0.0.1:8765` in your browser (the port can differ, see the
  `port` file in `%LOCALAPPDATA%\Spine`). It has ordinary buttons you can reach with Tab, single-key shortcuts
  (M main, D details, E errors, L open log, C copy, R slow report, Q close) and follows your browser's zoom.
- **Text output.** `python check.py` and `check.py wait` print the state and errors in a terminal, and the connector
  lets an assistant such as Claude tell you what happened.
- **Words and symbols, not only colour.** Results are written out (passed, failed or stopped, not proven, ended).
- **Windows display scaling** set when Spine starts is applied to its windows.
- **Light and dark.** The windows and the web page follow your Windows (or browser) light or dark setting. Text and
  the result colours keep strong contrast in both.
- **Reduced motion.** When Windows is set to reduce animation, nothing in the windows moves: the tab underline jumps,
  and the bar for a run with no estimate stays still.

## Known limits

- The small native windows are drawn by Spine itself. They are **not readable by screen readers**. With the window in
  front, the left and right arrow keys and 1 to 4 change tab; the other buttons need the mouse. Use the web page or the
  terminal instead.
- There is no separate high-contrast theme.
- The native windows cannot be resized.

## Report a barrier

Open an issue and start the title with "Accessibility:". Say what you were trying to do, what got in the way, your
Spine and Windows versions and any assistive technology you use.
