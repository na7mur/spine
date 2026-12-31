// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! A script's own error, picked up while its output goes by: the exception, message or missing command, and the file
//! and line.  A long trace is read to its end, however little of it is kept elsewhere.  It only ever names a failure;
//! whether a run passed is decided without it.
use crate::re;
use crate::text::cut;
use std::collections::VecDeque;

/// More output than this after an error means it was probably dealt with: something else ended the run.
const NEAR: usize = 40;
const FIX: &str = "Fix the line named and run it again.";
const FIND: &str =
    "Install it, or check its name and that its folder is on PATH, then run it again.";

#[derive(Clone)]
pub struct Crash {
    pub why: String,
    pub next: &'static str,
    /// What to show for it, with the error itself among them.
    pub lines: Vec<String>,
    /// Only a shell's remark, such as a program that was looked for and not found: scripts go on after those, so an
    /// error with a place of its own says more.
    pub weak: bool,
}

/// A JavaScript error whose "at" lines are being read.
struct Js {
    said: String,
    lines: Vec<String>,
    /// The nearest place that is the person's own, and whether it is (a package's is only better than none).
    at: Option<(String, bool)>,
    frames: usize,
    waited: usize,
}

/// Follows one stream of a log.
#[derive(Default)]
pub struct Tracker {
    found: Option<Crash>,
    /// Lines since `found`.
    since: usize,
    recent: VecDeque<String>,
    /// Inside a Python traceback: the last place in it, and whether that is the person's own file.
    python: Option<Option<(String, bool)>>,
    /// A Python `File "x.py", line 3` with no traceback above it: a file that could not even be read.
    unread: Option<String>,
    js: Option<Js>,
    /// Node prints the file and line above the error it stopped on; and how many lines ago that was.
    js_file: Option<(String, usize)>,
    /// PowerShell 7 names the place first; the message is a few lines down.
    shell7: Option<(String, usize)>,
}

fn name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// A frame in the language's own library or an installed package says less than one in the person's code.
fn own_python(path: &str) -> bool {
    // Where Python itself lives: python.org, GitHub's runners, Conda, uv, the Microsoft Store, Linux.
    !re!(r"(?i)^<|[\\/](?:site|dist)-packages[\\/]|[\\/]python[\d.]*[\\/](?:[\d.]+[\\/](?:x64|x86|arm64)[\\/])?lib[\\/]|[\\/][^\\/]*(?:conda|miniforge)[^\\/]*[\\/](?:envs[\\/][^\\/]+[\\/])?lib[\\/]|[\\/](?:cpython-|PythonSoftwareFoundation)[^\\/]*[\\/]lib[\\/]|[\\/]lib[\\/]python[\d.]+[\\/]")
        .is_match(path)
}

impl Tracker {
    fn set(&mut self, why: String, next: &'static str, lines: Vec<String>) {
        let lines = lines.iter().map(|l| cut(l, 300).to_string()).collect();
        self.found = Some(Crash {
            why,
            next,
            lines,
            weak: false,
        });
        self.since = 0;
    }

    fn set_weak(&mut self, why: String, next: &'static str, line: &str) {
        self.set(why, next, vec![line.to_string()]);
        if let Some(found) = self.found.as_mut() {
            found.weak = true;
        }
    }

    /// The last error, when little was printed after it.
    pub fn near(&self) -> Option<&Crash> {
        self.found.as_ref().filter(|_| self.since <= NEAR)
    }

    /// The last error, wherever it is.
    pub fn any(&self) -> Option<&Crash> {
        self.found.as_ref()
    }

    pub fn feed(&mut self, line: &str) {
        self.since += 1;
        self.python_line(line);
        self.js_line(line);
        self.shell_line(line);
        self.recent.push_back(cut(line, 300).to_string());
        if self.recent.len() > 6 {
            self.recent.pop_front();
        }
    }

    fn python_line(&mut self, line: &str) {
        if line.starts_with("Traceback (most recent call last):") {
            self.python = Some(None);
            return;
        }
        let frame = re!(r#"^\s+File "([^"]+)", line (\d+)"#).captures(line);
        if let Some(last) = self.python.as_mut() {
            if let Some(c) = frame {
                let own = own_python(&c[1]);
                // A package's frame never hides the person's own line above it.
                if own || !last.as_ref().is_some_and(|(_, own)| *own) {
                    *last = Some((format!("{}:{}", name(&c[1]), &c[2]), own));
                }
            } else if !line.trim().is_empty() && !line.starts_with([' ', '\t']) {
                let at = self.python.take().flatten().map(|(at, _)| at);
                self.python_error(line, at);
            }
        } else if let Some(c) = frame {
            self.unread = Some(format!("{}:{}", name(&c[1]), &c[2]));
        } else if self.unread.is_some() && !line.starts_with([' ', '\t']) {
            let at = self.unread.take();
            if re!(r"^(?:Syntax|Indentation|Tab)Error: ").is_match(line) {
                self.python_error(line, at);
            }
        }
    }

    fn python_error(&mut self, line: &str, at: Option<String>) {
        let at = at.map_or(String::new(), |at| format!(" ({at})"));
        let said = cut(line.trim(), 160);
        // The last two places of the trace, without the marks under them, and the error.
        let place = |l: &String| l.trim_start().starts_with("File \"");
        let kept: Vec<String> = self.recent.iter().cloned().collect();
        let from = kept.iter().rposition(place).unwrap_or(0);
        let from = kept[..from].iter().rposition(place).unwrap_or(from);
        let mut lines = kept[from..].to_vec();
        lines.retain(|l| !re!(r"^[\s~^]*$").is_match(l));
        lines.push(line.to_string());
        self.set(
            format!("Python stopped with an error: {said}{at}"),
            FIX,
            lines,
        );
    }

    fn js_line(&mut self, line: &str) {
        if let Some((_, ago)) = self.js_file.as_mut() {
            *ago += 1;
            // Nothing to do with an error further down.
            if *ago > 10 && self.js.is_none() {
                self.js_file = None;
            }
        }
        if let Some(c) =
            re!(r"^(?:Uncaught )?((?:\w*Error|DOMException)(?: \[[\w.-]+\])?(?:: .*)?)$")
                .captures(line)
        {
            self.js = Some(Js {
                said: cut(c[1].trim(), 160).to_string(),
                lines: vec![line.to_string()],
                at: None,
                frames: 0,
                waited: 0,
            });
            return;
        }
        if let Some(c) = re!(r"^(\S.*\.[cm]?[jt]sx?):(\d+)$").captures(line) {
            self.js_file = Some((format!("{}:{}", name(&c[1]), &c[2]), 0));
        }
        let Some(js) = self.js.as_mut() else { return };
        // The column tells JavaScript's own "at file:line:column" from the traces of other languages.
        let Some(c) = re!(r"^\s+at (?:.*?\()?(.+?):(\d+):\d+\)?(?: \{)?$").captures(line) else {
            // "at new Promise (<anonymous>)" is a frame with no place.
            if !re!(r"^\s+at ").is_match(line) {
                js.waited += 1;
                if js.frames > 0 || js.waited > 30 {
                    self.js = None;
                    self.js_file = None;
                }
            }
            return;
        };
        js.frames += 1;
        if js.frames <= 3 {
            js.lines.push(line.to_string());
        }
        if !c[1].contains("node:") {
            let own = !c[1].contains("node_modules");
            if js.at.as_ref().is_none_or(|(_, had)| own && !had) {
                js.at = Some((format!("{}:{}", name(&c[1]), &c[2]), own));
            }
        }
        let above = self.js_file.as_ref().map(|(at, _)| at);
        let at = js.at.as_ref().map(|(at, _)| at).or(above);
        let at = at.map_or(String::new(), |at| format!(" ({at})"));
        let why = format!("Node stopped with an error: {}{at}", js.said);
        let lines = js.lines.clone();
        self.set(why, FIX, lines);
    }

    fn shell_line(&mut self, line: &str) {
        // PowerShell 7: "Get-Item: C:\x\run.ps1:25", a "Line |" excerpt, and the message after the "~~~" marks.
        if let Some(c) = re!(r"^[\w-]+: (.+\.psm?1):(\d+)\s*$").captures(line) {
            self.shell7 = Some((format!("{}:{}", name(&c[1]), &c[2]), 0));
            return;
        }
        if let Some((at, waited)) = self.shell7.as_mut() {
            *waited += 1;
            if let Some(c) = re!(r"^\s+\| ([^~\s].*)$").captures(line) {
                let said = cut(c[1].trim(), 160).to_string();
                let why = format!("PowerShell stopped with an error: {said} ({at})");
                self.shell7 = None;
                self.set(why, FIX, vec![said]);
            } else if *waited > 12 {
                self.shell7 = None;
            }
            return;
        }
        // Windows PowerShell 5: the message, then "At C:\x\run.ps1:25 char:5".  It breaks a long message over several
        // lines, and every broken one ends with the space it was broken at.
        if let Some(c) = re!(r"^\s*At (.+\.psm?1):(\d+) char:\d+").captures(line) {
            let mut said: Vec<String> = vec![];
            for l in self.recent.iter().rev() {
                if l.trim().is_empty() || (!said.is_empty() && !l.ends_with(' ')) {
                    break;
                }
                said.insert(0, l.clone());
            }
            if said.first().is_some_and(|l| !l.starts_with(' ')) {
                let message = said.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
                let message = cut(&message, 160);
                let why = format!(
                    "PowerShell stopped with an error: {message} ({}:{})",
                    name(&c[1]),
                    &c[2]
                );
                said.push(line.to_string());
                self.set(why, FIX, said);
            }
            return;
        }
        if let Some(c) =
            re!(r"^'([^']+)' is not recognized as an internal or external command,").captures(line)
        {
            let why = format!("A program was not found: {}", cut(name(&c[1]), 100));
            self.set_weak(why, FIND, line);
            return;
        }
        if let Some(c) = re!(r"^(?:.*[\\/])?([^\\/]+\.(?:sh|bash)|bash|sh): line (\d+): ([^`].*)$")
            .captures(line)
        {
            let said = cut(c[3].trim(), 160);
            if said.starts_with("warning: ") {
                return;
            }
            // "bash: line 1" is a command given on the command line: there is no file to name.
            let why = if c[1].contains('.') {
                format!("A shell script stopped: {said} ({}:{})", &c[1], &c[2])
            } else {
                format!("A shell command stopped: {said}")
            };
            let missing = said.ends_with(": command not found");
            self.set_weak(why, if missing { FIND } else { FIX }, line);
        }
    }
}
