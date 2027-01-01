// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Spine's own window: a small native view of the running monitor, so no browser is needed.

use crate::control;
use monitor_core::gdi::{self, Canvas, HANDLE};
use monitor_core::text::{span, url_value};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

const W: i32 = 440;
const H: i32 = 654;
const UPDATE: (f32, f32, f32, f32) = (24.0, 620.0, 392.0, 24.0);
const TABS: [&str; 5] = ["Main", "Errors", "Details", "Slow", "Adapters"];
const ADAPTERS: usize = 4;
const BUTTONS: [(&str, f32, f32); 3] = [
    ("Open log", 24.0, 88.0),
    ("Copy", 120.0, 64.0),
    ("Stop Spine", 288.0, 128.0),
];
/// How many rows of a text page fit.
const ROWS: usize = 21;

struct State {
    data: PathBuf,
    scale: f32,
    view: Value,
    online: bool,
    said: String,
    tab: usize,
    scroll: usize,
    /// A past run being looked at; empty follows the newest.
    chosen: String,
    /// Where the mouse is, while it is over the window.
    mouse: Option<(f32, f32)>,
    /// The Claude session picked in the list; empty shows whichever reported last.
    session: String,
    menu: bool,
    pinned: bool,
    /// What the last update check said, and whether one is under way.
    update: String,
    updating: bool,
    /// The one task this window is for; None is the main window.
    task: Option<(String, i32)>,
    /// Since when its task has had nothing to show, and whether the window should now close itself.
    over: Option<(u64, std::time::Instant)>,
    close: bool,
    /// Where the tab underline slid from, and when; and since when the Stop button has been held.
    ul_from: usize,
    ul_at: Option<std::time::Instant>,
    hold: Option<std::time::Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Where the person last left a task window, kept for the next ones; the main window keeps its own place.  The
/// numbers are on the whole desktop, so a window left on a second monitor comes back to it.
fn spot_file(task: bool) -> &'static str {
    if task {
        "window-spot.json"
    } else {
        "window-main-spot.json"
    }
}

fn remember_spot(data: &std::path::Path, task: bool, (x, y): (i32, i32)) {
    let _ = std::fs::write(
        data.join(spot_file(task)),
        serde_json::json!({"x": x, "y": y}).to_string(),
    );
}

fn saved_spot(data: &std::path::Path, task: bool) -> Option<(i32, i32)> {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(data.join(spot_file(task))).ok()?).ok()?;
    Some((
        i32::try_from(v["x"].as_i64()?).ok()?,
        i32::try_from(v["y"].as_i64()?).ok()?,
    ))
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_mut()
        .map(f)
}

fn port(data: &std::path::Path) -> u16 {
    std::fs::read_to_string(data.join("port"))
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(8765)
}

/// One request to the monitor on this PC; the body of the answer.
fn ask(port: u16, method: &str, path: &str) -> Option<String> {
    ask_with(port, method, path, "")
}

/// The same, with the control token for the routes that start or end things.
fn ask_with(port: u16, method: &str, path: &str, token: &str) -> Option<String> {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&address, Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Monitor: 1\r\nX-Spine-Control: {token}\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    s.take(2_000_000).read_to_string(&mut answer).ok()?;
    answer
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
}

fn view_of(port: u16, chosen: &str) -> Option<Value> {
    let path = format!("/view?run={}", url_value(chosen));
    ask(port, "GET", &path).and_then(|b| serde_json::from_str(&b).ok())
}

/// What one task's window shows.
fn task_of(port: u16, key: &str, place: i32) -> Option<Value> {
    let path = format!("/task?key={}&place={place}", url_value(key));
    ask(port, "GET", &path).and_then(|b| serde_json::from_str(&b).ok())
}

/// What this window shows now: everything, or one task, or one of its earlier runs.
fn fetch(port: u16, task: Option<&(String, i32)>, chosen: &str) -> Option<Value> {
    let Some((key, place)) = task else {
        return view_of(port, chosen);
    };
    // Also asked while an earlier run is shown: it is how the monitor knows the window is here.
    let own = task_of(port, key, *place)?;
    if chosen.is_empty() {
        return Some(own);
    }
    view_of(port, chosen).map(|mut view| {
        for only in ["task", "history", "alerts", "jobs"] {
            view[only] = own[only].clone();
        }
        view
    })
}

/// A finished task's window leaves after three minutes, a quiet or vanished one after fifteen; a failure stays.
fn linger(state: &str) -> Option<u64> {
    match state {
        "active" | "failed" => None,
        "done" => Some(180),
        _ => Some(900),
    }
}

fn poll(data: PathBuf, task: Option<(String, i32)>) {
    // Seconds in a row without an answer, and when a restart was last tried.
    let (mut lost, mut tried) = (0u32, 0u32);
    loop {
        let chosen = with_state(|s| s.chosen.clone()).unwrap_or_default();
        let view = fetch(port(&data), task.as_ref(), &chosen);
        // The monitor went away by itself (a crash): bring it back.  Stop leaves a mark and is left alone.
        lost = if view.is_some() { 0 } else { lost + 1 };
        tried = tried.saturating_sub(1);
        if lost >= 5 && tried == 0 && !data.join("stopped").exists() {
            tried = 60;
            start_spine(&data);
        }
        with_state(|s| {
            s.online = view.is_some();
            if let (Some((key, _)), Some(v)) = (&task, &view) {
                let state = v["task"]["state"].as_str().unwrap_or("");
                match linger(state).filter(|_| s.chosen.is_empty()) {
                    Some(wait) => {
                        // A new kind of rest starts its own wait.
                        let since = match s.over {
                            Some((w, at)) if w == wait => at,
                            _ => std::time::Instant::now(),
                        };
                        s.over = Some((wait, since));
                        if since.elapsed().as_secs() >= wait {
                            let _ = ask(
                                port(&data),
                                "POST",
                                &format!("/task/done?key={}", url_value(key)),
                            );
                            s.close = true;
                        }
                    }
                    None => s.over = None,
                }
            }
            // The look chosen in any window or the web page.
            if let Some(mode) = view.as_ref().and_then(|v| v["theme"].as_str()) {
                gdi::set_theme(mode);
            }
            // The user may have moved on while this was being fetched.
            if let Some(v) = view.filter(|_| s.chosen == chosen) {
                s.view = v;
            }
        });
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// These words, cut with an ellipsis so they are no wider than `max` logical pixels when drawn.
fn fit(c: &Canvas, words: &str, size: f32, face: gdi::Face, max: f32) -> String {
    let chars = words.chars().count();
    // Few enough characters that even the widest would fit: no need to measure.
    // The widest letters of Arial are under an em wide: that many characters can never overflow.
    if chars as f32 * size <= max || c.measure(words, size, face) <= max {
        return words.to_string();
    }
    let (mut low, mut high) = (0, chars);
    while low < high {
        let mid = (low + high).div_ceil(2);
        let cut = format!(
            "{}\u{2026}",
            words.chars().take(mid).collect::<String>().trim_end()
        );
        if c.measure(&cut, size, face) <= max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    format!(
        "{}\u{2026}",
        words.chars().take(low).collect::<String>().trim_end()
    )
}

/// Words broken at spaces into lines no wider than `max` pixels, at most `lines` of them, the last ending in an ellipsis
/// when there is more.  A word wider than a line is cut where it overflows.
fn wrap(
    c: &Canvas,
    words: &str,
    size: f32,
    face: gdi::Face,
    max: f32,
    lines: usize,
) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut line = String::new();
    let mut rest: std::collections::VecDeque<String> =
        words.split_whitespace().map(str::to_string).collect();
    while let Some(word) = rest.pop_front() {
        let tried = if line.is_empty() {
            word.clone()
        } else {
            format!("{line} {word}")
        };
        if c.measure(&tried, size, face) <= max {
            line = tried;
            continue;
        }
        if line.is_empty() {
            // One word wider than the line: as much of it as fits, then the rest goes on the next line.
            let mut n = word.chars().count();
            while n > 1 && c.measure(&word.chars().take(n).collect::<String>(), size, face) > max {
                n -= 1;
            }
            out.push(word.chars().take(n).collect());
            let tail: String = word.chars().skip(n).collect();
            if !tail.is_empty() {
                rest.push_front(tail);
            }
        } else {
            out.push(std::mem::take(&mut line));
            rest.push_front(word);
        }
        if out.len() == lines {
            break;
        }
    }
    if !line.is_empty() && out.len() < lines {
        out.push(line);
    }
    if !rest.is_empty() && !out.is_empty() {
        let last = out.len() - 1;
        let marked = format!("{}\u{2026}", out[last].trim_end_matches('\u{2026}'));
        out[last] = fit(c, &marked, size, face, max);
        if !out[last].ends_with('\u{2026}') {
            out[last].push('\u{2026}');
        }
    }
    out
}

/// A line in pieces that each fit the width of the window, at most `most` of them.
fn pieces(words: &str, most: usize) -> Vec<String> {
    // Letters of Chinese, Japanese and Korean, and pictures, are twice as wide as the others.
    let wide = |c: char| match c as u32 {
        0x1100..=0x115F | 0x2E80..=0xFFDC | 0x1F300.. => 2,
        _ => 1,
    };
    let mut out = vec![String::new()];
    let mut size = 0;
    for c in words.trim_end().chars() {
        if size + wide(c) > 58 {
            if out.len() == most {
                break;
            }
            out.push(String::new());
            size = 0;
        }
        size += wide(c);
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
    }
    out.retain(|p| !p.is_empty());
    out
}

/// A text page being put together: (text, colour, heading).
#[derive(Default)]
struct Page(Vec<(String, u32, bool)>);

impl Page {
    fn head(&mut self, words: &str) {
        self.0.push((words.to_string(), gdi::pal().ink, true));
    }

    /// Long lines wrap rather than vanish.
    fn line(&mut self, words: &str, colour: u32) {
        for part in pieces(words, 4) {
            self.0.push((part, colour, false));
        }
    }

    fn lines(&mut self, list: &Value, colour: u32) {
        for words in list
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.line(words, colour);
        }
    }
}

fn any(list: &Value) -> bool {
    list.as_array().is_some_and(|a| !a.is_empty())
}

fn rows(s: &State) -> Vec<(String, u32, bool)> {
    let run = &s.view["run"];
    let mut page = Page::default();
    match s.tab {
        1 => {
            if any(&run["failed_tests"]) {
                page.head("Failed tests");
                page.lines(&run["failed_tests"], gdi::pal().red);
            }
            if any(&run["errors"]["context"]) {
                page.head("First error, with the lines around it");
                page.lines(&run["errors"]["context"], gdi::pal().mute);
                page.head("All error lines");
                page.lines(&run["errors"]["all"], gdi::pal().mute);
            } else {
                page.head("No errors in this run");
            }
        }
        2 => {
            page.head("Summaries");
            page.lines(&run["details"]["summaries"], gdi::pal().mute);
            page.head(&format!(
                "Warning lines: {}",
                run["details"]["warnings"].as_u64().unwrap_or(0)
            ));
            page.lines(&run["details"]["warning_lines"], gdi::pal().amber);
            page.head("Skipped");
            page.lines(&run["details"]["skipped"], gdi::pal().mute);
            if let (Some(cpu), Some(memory)) = (
                s.view["pc"]["cpu"].as_u64(),
                s.view["pc"]["memory"].as_u64(),
            ) {
                page.head(&format!("This PC: processor {cpu}%, memory {memory}%"));
            }
            if let Some(log) = run["log"].as_str() {
                page.head("Log");
                page.line(log, gdi::pal().mute);
            }
        }
        ADAPTERS => {
            let all = s.view["adapters"].as_array().map_or(&[][..], Vec::as_slice);
            if all.is_empty() {
                page.head("No adapters yet");
                page.line(
                    "A Spine rebuilt for one task or project is kept here.",
                    gdi::pal().mute,
                );
                page.line(
                    "Ask Claude to rebuild Spine for something.",
                    gdi::pal().mute,
                );
            }
            for a in all {
                let word = |k: &str| a[k].as_str().unwrap_or("");
                page.head(word("name"));
                if !word("for").is_empty() {
                    page.line(word("for"), gdi::pal().ink);
                }
                if !word("project").is_empty() {
                    page.line(&format!("project  {}", word("project")), gdi::pal().mute);
                }
                let earlier = match a["earlier"].as_u64().unwrap_or(0) {
                    0 => String::new(),
                    n => format!(", {n} earlier kept"),
                };
                page.line(
                    &format!("saved    {}{earlier}", word("day")),
                    gdi::pal().mute,
                );
            }
        }
        _ => {
            page.head("Slower than usual");
            if any(&run["slow"]["over"]) {
                page.lines(&run["slow"]["over"], gdi::pal().amber);
            } else {
                page.line("Nothing was slower than usual.", gdi::pal().green);
            }
            page.head("Longest steps");
            for x in run["slow"]["longest"].as_array().into_iter().flatten() {
                let took = span(x["seconds"].as_f64().unwrap_or(0.0));
                page.line(
                    &format!("{took}  {}", x["name"].as_str().unwrap_or("")),
                    gdi::pal().mute,
                );
            }
            if let Some(tests) = run["slow"]["tests"].as_array() {
                page.head("Slowest tests");
                for x in tests {
                    let name = x["name"]
                        .as_str()
                        .unwrap_or("")
                        .rsplit("::")
                        .next()
                        .unwrap_or("");
                    page.line(
                        &format!("{}s  {name}", x["seconds"].as_f64().unwrap_or(0.0)),
                        gdi::pal().mute,
                    );
                }
            }
        }
    }
    page.0
}

type Rect = (f32, f32, f32, f32);

/// Everything in a window that can be pressed.  Each is drawn in, hovered in and pressed in the same rectangle, from
/// `controls`: nothing else decides where a click lands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Control {
    OpenPage,
    /// Light or dark, whichever is not showing; and back to following Windows.
    Theme,
    ThemeAuto,
    Older,
    Newer,
    Tab(usize),
    Picker,
    Pin,
    PopOut,
    Update,
    Button(usize),
    Row(usize),
}

const OPEN_PAGE: Rect = (266.0, 24.0, 76.0, 22.0);
const THEME: Rect = (156.0, 24.0, 72.0, 22.0);
const THEME_AUTO: Rect = (232.0, 24.0, 34.0, 22.0);
const OLDER: Rect = (350.0, 24.0, 26.0, 24.0);
const NEWER: Rect = (390.0, 24.0, 26.0, 24.0);

/// The rectangle of one tab: it runs up to where the next begins, so the row of tabs has no dead gaps.
fn tab_rect(i: usize) -> Rect {
    let left = TAB_AT[i].0 - 8.0;
    let right = TABS
        .get(i + 1)
        .map_or(W as f32 - 24.0, |_| TAB_AT[i + 1].0 - 8.0);
    (left, 62.0, right - left, 38.0)
}

fn button_rect(i: usize) -> Rect {
    (BUTTONS[i].1, 582.0, BUTTONS[i].2, 32.0)
}

/// Every control that is on offer now, in the order they win where two meet.
fn controls(s: &State) -> Vec<(Control, Rect)> {
    let mut all = vec![
        (Control::OpenPage, OPEN_PAGE),
        (Control::Older, OLDER),
        (Control::Newer, NEWER),
    ];
    // With Windows' high contrast on, Windows decides the colours: there is nothing to switch.
    if !gdi::high_contrast() {
        all.push((Control::Theme, THEME));
        if gdi::theme_choice() != "auto" {
            all.push((Control::ThemeAuto, THEME_AUTO));
        }
    }
    all.extend((0..TABS.len()).map(|i| (Control::Tab(i), tab_rect(i))));
    if s.task.is_none() {
        all.push((Control::Picker, PICKER));
    }
    all.extend([
        (Control::Pin, pin_rect(s.pinned)),
        (Control::PopOut, popout_rect(s.pinned)),
        (Control::Update, UPDATE),
    ]);
    all.extend((0..BUTTONS.len()).map(|i| (Control::Button(i), button_rect(i))));
    if shows_overview(s) {
        let rows = s.view["tasks"].as_array().map_or(0, Vec::len).min(MAX_ROWS);
        let first = TOP + 51.0 - 27.0;
        all.extend((0..rows).map(|i| {
            (
                Control::Row(i),
                (24.0, first + i as f32 * 54.0, W as f32 - 48.0, 54.0),
            )
        }));
    }
    all
}

fn control_at(s: &State, at: (f32, f32)) -> Option<Control> {
    controls(s)
        .into_iter()
        .find(|(_, r)| within(at, *r))
        .map(|c| c.0)
}

/// For the UI tester only (SPINE_UITEST set): the window's controls, as names and rectangles, in a file next to the
/// window's data, so a test can press each one by name instead of guessing from the picture.
fn dump_controls(s: &State) {
    if std::env::var_os("SPINE_UITEST").is_none() {
        return;
    }
    let list: Vec<Value> = controls(s)
        .into_iter()
        .map(|(c, r)| serde_json::json!({"name": format!("{c:?}"), "rect": [r.0, r.1, r.2, r.3]}))
        .collect();
    let _ = std::fs::write(
        s.data.join(format!("window-controls-{}.json", std::process::id())),
        serde_json::json!({"controls": list, "tab": s.tab, "pinned": s.pinned, "task": s.task.is_some(),
               "state": s.view["run"]["state"]})
        .to_string(),
    );
}

/// The mouse is over this control.
fn hovered(s: &State, control: Control) -> bool {
    s.mouse.is_some_and(|m| control_at(s, m) == Some(control))
}

const PICKER: (f32, f32, f32, f32) = (24.0, 108.0, 176.0, 24.0);
const PIN: (f32, f32, f32, f32) = (214.0, 108.0, 56.0, 24.0);
/// The gap between two links on the same line: the one the top links (Dark mode, Auto, Open page) have.
const LINK_GAP: f32 = 12.0;

/// How wide a link's words are at 12.5px, measured once (the same Arial the window draws with).
fn link_width(words: &str) -> f32 {
    static WIDTHS: std::sync::Mutex<Vec<(String, f32)>> = std::sync::Mutex::new(Vec::new());
    let mut known = WIDTHS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, w)) = known.iter().find(|(k, _)| k == words) {
        return *w;
    }
    let w = Canvas::recording(1, 1, 1.0).measure(words, 12.5, gdi::Face::Body);
    known.push((words.to_string(), w));
    w
}

/// Pin takes the room its word needs ("Pin" or "Pinned"), and Pop out follows it at the same gap as the top links.
fn pin_rect(pinned: bool) -> Rect {
    let words = if pinned { "Pinned" } else { "Pin" };
    (PIN.0, PIN.1, link_width(words).ceil() + 4.0, PIN.3)
}

fn popout_rect(pinned: bool) -> Rect {
    let at = PIN.0 + 2.0 + link_width(if pinned { "Pinned" } else { "Pin" }) + LINK_GAP;
    (at - 2.0, PIN.1, link_width("Pop out").ceil() + 4.0, PIN.3)
}

/// The choices in the session list: (session id, label).
fn choices(s: &State) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), "Whichever reported last".to_string())];
    for item in s.view["sessions"].as_array().into_iter().flatten().take(14) {
        let id = item["id"].as_str().unwrap_or("").to_string();
        let title = item["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .unwrap_or("Claude");
        let short_id: String = id.chars().take(4).collect();
        out.push((id, format!("{title} \u{b7} {short_id}")));
    }
    out
}

fn item(i: usize) -> (f32, f32, f32, f32) {
    (24.0, 138.0 + i as f32 * 28.0, W as f32 - 48.0, 28.0)
}

/// The job to show: the picked session's, else the latest.
fn job_of(s: &State) -> &Value {
    let jobs = s.view["jobs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let found = jobs
        .iter()
        .find(|j| s.session.is_empty() || j["session"] == s.session.as_str());
    found.unwrap_or(&Value::Null)
}

fn within(at: (f32, f32), r: (f32, f32, f32, f32)) -> bool {
    at.0 >= r.0 && at.0 <= r.0 + r.2 && at.1 >= r.1 && at.1 <= r.1 + r.3
}

fn clickable(s: &State, m: (f32, f32)) -> bool {
    if s.menu {
        (0..choices(s).len()).any(|i| within(m, item(i)))
    } else {
        control_at(s, m).is_some()
    }
}

/// The banner is gone from the picture, but its words still say what this window follows: they sit in the title row.
fn banner(s: &State) -> (u32, String) {
    let p = gdi::pal();
    if !s.online {
        return (p.mute, "Spine is not running".to_string());
    }
    let named = |v: &Value| {
        v.as_str()
            .filter(|x| !x.is_empty())
            .unwrap_or("Claude")
            .to_string()
    };
    let task = &s.view["task"];
    if task.is_object() && s.task.is_some() {
        let colour = task["colour"].as_u64().map_or(p.ink, |x| x as u32);
        // A to-do list names what is being done now; a build's own step is its command, which is not for the banner.
        let job = task["now"]
            .as_str()
            .filter(|x| !x.is_empty() && task["total"].is_u64());
        let words = match job {
            Some(job) => format!("{} \u{b7} {job}", named(&task["title"])),
            None => named(&task["title"]),
        };
        return (colour, words);
    }
    let job = job_of(s);
    let id = if s.session.is_empty() {
        job["session"].as_str().unwrap_or("")
    } else {
        s.session.as_str()
    };
    let session = s.view["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == id)
        .map(|x| named(&x["title"]));
    let what = if job.is_object() {
        job["title"]
            .as_str()
            .filter(|x| !x.is_empty())
            .unwrap_or("untitled job")
            .to_string()
    } else {
        "no to-do list yet".to_string()
    };
    let words = match session {
        Some(name) => format!("{name} \u{b7} {what}"),
        None if job.is_object() => what,
        None => "Following whichever Claude session reports".to_string(),
    };
    (p.ink, words)
}

/// How long a tab's underline takes to slide, and how long the Stop button must be held.
const GLIDE_MS: u128 = 160;
const HOLD_MS: u128 = 700;
/// Where each tab's word starts and how wide it is: the underline runs under the word.
const TAB_AT: [(f32, f32); 5] = [
    (24.0, 33.0),
    (77.0, 40.0),
    (139.0, 43.0),
    (204.0, 29.0),
    (257.0, 60.0),
];
/// The top of the page under the pickers.
const TOP: f32 = 142.0;
/// How many tasks the main window lists.
const MAX_ROWS: usize = 5;

/// Where the tab underline is now (start, width): sliding from the old tab to the new one, or resting.
fn underline(s: &State) -> (f32, f32) {
    let to = TAB_AT[s.tab];
    match s.ul_at {
        Some(at) if gdi::motion() && at.elapsed().as_millis() < GLIDE_MS => {
            let t = at.elapsed().as_millis() as f32 / GLIDE_MS as f32;
            let ease = 1.0 - (1.0 - t) * (1.0 - t);
            let from = TAB_AT[s.ul_from.min(TABS.len() - 1)];
            (
                from.0 + (to.0 - from.0) * ease,
                from.1 + (to.1 - from.1) * ease,
            )
        }
        _ => to,
    }
}

/// Something is moving and needs a fast redraw: a sliding underline or a held Stop button.
fn animating(s: &State) -> bool {
    s.hold.is_some()
        || s.ul_at
            .is_some_and(|at| gdi::motion() && at.elapsed().as_millis() < GLIDE_MS + 40)
}

/// What a verdict looks like without colour: a mark of its own shape, drawn at the left edge.
fn mark(c: &Canvas, kind: &str, x: f32, cy: f32, colour: u32) {
    match kind {
        "running" => c.play(x + 3.0, cy, 18.0, colour),
        "passed" => {
            c.line((x + 2.0, cy + 1.0), (x + 8.0, cy + 8.0), 4.0, colour);
            c.line((x + 8.0, cy + 8.0), (x + 20.0, cy - 8.0), 4.0, colour);
        }
        "stopped" => {
            c.line((x + 3.0, cy - 9.0), (x + 19.0, cy + 9.0), 4.0, colour);
            c.line((x + 19.0, cy - 9.0), (x + 3.0, cy + 9.0), 4.0, colour);
        }
        "unsure" => c.text_mid((x + 11.0, cy + 3.0), "?", 28.0, colour, gdi::Face::Bold),
        "ended" => c.block(x + 3.0, cy - 8.0, 16.0, 16.0, colour),
        _ => c.frame_t(x + 3.0, cy - 8.0, 16.0, 16.0, 2.0, colour),
    }
}

/// A button: a 2px square frame in ink, bold words.  The ink fills it when the mouse is over.
fn button(c: &Canvas, r: (f32, f32, f32, f32), label: &str, over: bool) {
    let p = gdi::pal();
    if over {
        c.fill(r.0, r.1, r.2, r.3, 3.0, p.ink);
    }
    c.frame_round(r, 3.0, 2.0, p.ink);
    let ink = if over { p.bg } else { p.ink };
    c.text_mid(
        (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0),
        label,
        12.5,
        ink,
        gdi::Face::Bold,
    );
}

/// Words that act as a link: underlined, the underline thicker when the mouse is over.
fn link(c: &Canvas, x: f32, cy: f32, words: &str, over: bool, right: bool) {
    let p = gdi::pal();
    let width = c.measure(words, 12.5, gdi::Face::Body);
    let x = if right { x - width } else { x };
    c.text_in((x, cy), words, 12.5, p.ink, gdi::Face::Body);
    c.block(x, cy + 8.0, width, if over { 2.0 } else { 1.0 }, p.ink);
}

/// A lowercase bold label that heads a section.
fn label(c: &Canvas, y: f32, words: &str, colour: u32) {
    c.text_in((24.0, y), words, 13.0, colour, gdi::Face::Bold);
}

/// A track dotted with a fixed pattern (2px squares, a third of the cells filled): a still way to say "working".
fn dotted(c: &Canvas, x: f32, y: f32, width: f32, thick: f32, colour: u32) {
    const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let (cols, rows) = ((width / 2.0) as usize, (thick / 2.0) as usize);
    for row in 0..rows {
        for col in 0..cols {
            if BAYER[row % 4][col % 4] < 6 {
                c.crisp(x + col as f32 * 2.0, y + row as f32 * 2.0, 2.0, 2.0, colour);
            }
        }
    }
}

/// A thin flat bar: a track and a fill from the left.
fn bar(c: &Canvas, x: f32, cy: f32, width: f32, thick: f32, percent: f32, colour: u32) {
    let p = gdi::pal();
    c.block(x, cy - thick / 2.0, width, thick, p.track);
    if percent > 0.0 {
        c.block(
            x,
            cy - thick / 2.0,
            (width * percent / 100.0).clamp(thick, width),
            thick,
            colour,
        );
    }
}

/// Title, history arrows, tabs and the bottom buttons: the same on every page.
fn frame(c: &Canvas, s: &State) {
    use gdi::Face;
    let p = gdi::pal();
    let w = W as f32;
    c.block(0.0, 0.0, w, H as f32, p.bg);
    let over = |control: Control| hovered(s, control);
    c.text_in((24.0, 35.0), "spine", 21.0, p.ink, Face::Head);
    let by = 24.0 + c.measure("spine", 21.0, Face::Head) + 8.0;
    c.text_in((by, 36.0), "by nazmur", 12.0, p.mute, Face::Body);
    link(
        c,
        w - 104.0,
        35.0,
        "Open page",
        over(Control::OpenPage),
        true,
    );
    if !gdi::high_contrast() {
        // The word is the look it switches to; "Auto" appears once a choice is made, to go back to following Windows.
        let to = if gdi::light_now() {
            "Dark mode"
        } else {
            "Light mode"
        };
        link(c, THEME.0 + 2.0, 35.0, to, over(Control::Theme), false);
        if gdi::theme_choice() != "auto" {
            link(
                c,
                THEME_AUTO.0 + 2.0,
                35.0,
                "Auto",
                over(Control::ThemeAuto),
                false,
            );
        }
    }
    // History arrows: square boxes with the arrow drawn in the exact middle.
    let newer = !s.chosen.is_empty();
    for i in 0..2 {
        let (r, control) = if i == 0 {
            (OLDER, Control::Older)
        } else {
            (NEWER, Control::Newer)
        };
        let dead = i == 1 && !newer;
        let hover = over(control) && !dead;
        let ink = if dead { p.rule } else { p.ink };
        if hover {
            c.block(r.0, r.1, r.2, r.3, p.ink);
        }
        c.frame_t(r.0, r.1, r.2, r.3, 1.0, if dead { p.rule } else { p.ink });
        let (cx, cy) = (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        let dir = if i == 0 { -1.0 } else { 1.0 };
        let arrow = if hover { p.bg } else { ink };
        c.line((cx - dir * 2.5, cy - 5.0), (cx + dir * 2.5, cy), 1.6, arrow);
        c.line((cx + dir * 2.5, cy), (cx - dir * 2.5, cy + 5.0), 1.6, arrow);
    }
    for (i, name) in TABS.iter().enumerate() {
        let on = i == s.tab;
        let ink = if on || hovered(s, Control::Tab(i)) {
            p.ink
        } else {
            p.mute
        };
        c.text_in(
            (TAB_AT[i].0, 77.0),
            &name.to_lowercase(),
            14.0,
            ink,
            Face::Bold,
        );
    }
    c.rule(24.0, 97.0, w - 48.0, p.rule);
    let (ux, uw) = underline(s);
    c.block(ux, 96.0, uw, 2.0, p.ink);
    let picked = choices(s)
        .into_iter()
        .find(|c| c.0 == s.session)
        .map(|c| c.1);
    let session = if s.session.is_empty() {
        "All sessions".to_string()
    } else {
        picked.unwrap_or_else(|| "That session has closed".to_string())
    };
    if s.task.is_some() {
        // A task's window follows its task and has nothing to pick: its name is a plain title in the task's colour,
        // not a box, so nothing looks like a menu that does nothing.
        let (colour, words) = banner(s);
        c.block(PICKER.0, PICKER.1 + 5.0, 4.0, 14.0, colour);
        c.text_in(
            (PICKER.0 + 14.0, PICKER.1 + 12.0),
            &fit(
                c,
                &words,
                12.5,
                Face::Bold,
                PIN.0 - 10.0 - (PICKER.0 + 14.0),
            ),
            12.5,
            p.ink,
            Face::Bold,
        );
    } else {
        // The session box: a 1px frame and a triangle, and it opens a list.
        c.frame_t(PICKER.0, PICKER.1, PICKER.2, PICKER.3, 1.0, p.ink);
        c.text_in(
            (PICKER.0 + 10.0, PICKER.1 + 12.0),
            &fit(c, &session, 12.5, Face::Body, PICKER.2 - 34.0),
            12.5,
            p.ink,
            Face::Body,
        );
        c.tri_down(PICKER.0 + PICKER.2 - 12.0, PICKER.1 + 12.0, 3.0, p.ink);
    }
    // "On top" is a link that stays bold while it is on.
    let pin_over = hovered(s, Control::Pin);
    link(
        c,
        PIN.0 + 2.0,
        120.0,
        if s.pinned { "Pinned" } else { "Pin" },
        pin_over || s.pinned,
        false,
    );
    let pop_over = hovered(s, Control::PopOut);
    link(
        c,
        popout_rect(s.pinned).0 + 2.0,
        120.0,
        "Pop out",
        pop_over,
        false,
    );
    for (index, (label, _, _)) in BUTTONS.iter().enumerate() {
        let label = *label;
        let r = button_rect(index);
        let stop = label == "Stop Spine";
        let label = match (stop, s.online) {
            (true, false) => "Start Spine",
            (true, true) if s.hold.is_some() => "Keep holding\u{2026}",
            (true, true) => "Hold to stop",
            _ if s.tab == ADAPTERS && index == 0 => "Open folder",
            _ => label,
        };
        let hover = hovered(s, Control::Button(index));
        button(c, r, label, hover);
        if let (true, Some(at)) = (stop && s.online, s.hold) {
            // A red line grows along the bottom edge while the button is held.
            let done = (at.elapsed().as_millis() as f32 / HOLD_MS as f32).min(1.0);
            c.block(r.0, r.1 + r.3 - 4.0, r.2 * done, 4.0, p.red);
        }
    }
    // The update line: plain small words.
    let offer = offered(s);
    let words = if let Some(found) = &offer {
        format!("{found} Press to update.")
    } else if s.update.is_empty() {
        concat!("Spine ", env!("CARGO_PKG_VERSION"), " \u{b7} up to date").to_string()
    } else {
        s.update.clone()
    };
    let hover = hovered(s, Control::Update);
    c.text_in(
        (24.0, 631.0),
        &fit(
            c,
            &words,
            11.5,
            if offer.is_some() {
                Face::Bold
            } else {
                Face::Body
            },
            392.0,
        ),
        11.5,
        if offer.is_some() || hover {
            p.ink
        } else {
            p.mute
        },
        if offer.is_some() {
            Face::Bold
        } else {
            Face::Body
        },
    );
    if !s.said.is_empty() {
        c.text_in((24.0, 562.0), &s.said, 12.0, p.amber, Face::Body);
    } else if !s.chosen.is_empty() {
        let note = "An earlier run. \u{203a} goes back to the newest.";
        c.text_in((24.0, 562.0), note, 12.0, p.mute, Face::Body);
    }
}

/// The newer version on offer, as the updater words it, until the user takes it.
fn offered(s: &State) -> Option<String> {
    if s.updating {
        return None;
    }
    // "Up to date" was true when it was pressed; what the monitor has found since is newer.
    let settled = s.update.is_empty() || s.update.starts_with("Up to date");
    let from_monitor = s.view["update"].as_str().filter(|_| settled);
    from_monitor
        .or_else(|| Some(s.update.as_str()).filter(|u| u.ends_with("is available.")))
        .map(str::to_string)
}

/// Which overview row (0 to 2) a click at this height is on, if any.  Rows are 54 high, the first centred 51 below TOP.
#[cfg(test)]
fn overview_row_at(y: f32, rows: usize) -> Option<usize> {
    let first = TOP + 51.0 - 27.0;
    if y < first {
        return None;
    }
    let i = ((y - first) / 54.0) as usize;
    (i < rows.min(MAX_ROWS)).then_some(i)
}

/// Is the main window showing the list of every task?
fn shows_overview(s: &State) -> bool {
    s.task.is_none()
        && s.session.is_empty()
        && s.chosen.is_empty()
        && s.online
        && s.tab == 0
        && !s.menu
        && s.view["tasks"].as_array().map_or(0, Vec::len) >= 2
}

/// The word and mark for a task's state in the overview.
fn task_verdict(state: &str) -> (&'static str, &'static str) {
    match state {
        "failed" => ("stopped", "Failed"),
        "done" => ("passed", "Passed"),
        "active" => ("running", "Building"),
        _ => ("", "Quiet"),
    }
}

fn tone_of(kind: &str) -> u32 {
    let p = gdi::pal();
    match kind {
        "running" => p.blue,
        "passed" => p.green,
        "stopped" => p.red,
        "unsure" | "ended" => p.amber,
        _ => p.mute,
    }
}

/// A small mark in a row (the same shapes as the big ones).
fn small_mark(c: &Canvas, kind: &str, x: f32, cy: f32, colour: u32) {
    match kind {
        "running" => c.play(x + 1.0, cy, 10.0, colour),
        "passed" => c.tick_mark(x, cy, colour),
        "stopped" => {
            c.line((x + 1.0, cy - 5.0), (x + 11.0, cy + 5.0), 1.8, colour);
            c.line((x + 11.0, cy - 5.0), (x + 1.0, cy + 5.0), 1.8, colour);
        }
        "skip" => c.line((x + 1.0, cy), (x + 10.0, cy), 1.8, colour),
        _ => c.ring(x + 5.0, cy, 4.5, colour),
    }
}

/// "3 things going on": every task, one row each, then what was slow and the last run.
fn overview(c: &Canvas, s: &State, tasks: &[Value]) {
    use gdi::Face;
    let p = gdi::pal();
    let w = W as f32;
    let shown: Vec<&Value> = tasks.iter().take(MAX_ROWS).collect();
    label(
        c,
        TOP + 15.0,
        &format!("{} things going on", tasks.len()),
        p.ink,
    );
    c.rule(24.0, TOP + 28.0, w - 48.0, p.rule);
    for (i, t) in shown.iter().enumerate() {
        let y = TOP + 51.0 + i as f32 * 54.0;
        if i > 0 {
            c.rule(24.0, y - 27.0, w - 48.0, p.rule);
        }
        let colour = t["colour"].as_u64().unwrap_or(0) as u32;
        c.block(24.0, y - 13.0, 10.0, 26.0, colour);
        let title = t["title"]
            .as_str()
            .filter(|x| !x.is_empty())
            .unwrap_or("Claude");
        c.text_in(
            (44.0, y - 7.0),
            &fit(c, title, 13.5, Face::Bold, 148.0),
            13.5,
            p.ink,
            Face::Bold,
        );
        // What it is doing; a finished task says how it ended.
        let doing = t["now"]
            .as_str()
            .filter(|x| !x.is_empty() && *x != "finishing up")
            .map(plain_step);
        let sub = match (t["state"].as_str(), doing) {
            (Some("done"), _) => "all steps".to_string(),
            (_, Some(x)) => sentence(&x),
            _ => String::new(),
        };
        c.text_in(
            (44.0, y + 9.0),
            &fit(c, &sub, 11.5, Face::Body, 148.0),
            11.5,
            p.mute,
            Face::Body,
        );
        let (kind, word) = task_verdict(t["state"].as_str().unwrap_or(""));
        let tone = tone_of(kind);
        small_mark(
            c,
            if kind.is_empty() { "todo" } else { kind },
            200.0,
            y,
            tone,
        );
        c.text_in((218.0, y), word, 12.5, tone, Face::Bold);
        let part = t["percent"].as_f64().unwrap_or(0.0) as f32;
        bar(c, 292.0, y, 80.0, 6.0, part, tone);
        let figure = t["seconds"]
            .as_f64()
            .map(|x| {
                if t["state"] == "active" {
                    mmss(x)
                } else {
                    dur(x)
                }
            })
            .or_else(|| match (t["done"].as_u64(), t["total"].as_u64()) {
                (Some(d), Some(n)) => Some(format!("{d}/{n}")),
                _ => None,
            })
            .unwrap_or_else(|| format!("{}%", part.round()));
        c.text_right_in((w - 24.0, y), &figure, 11.5, p.ink, Face::Mono);
    }
    let run = &s.view["run"];
    let mut y = TOP + 51.0 + shown.len() as f32 * 54.0 + 4.0;
    label(c, y, "slow spots", p.ink);
    y += 20.0;
    let mut any_line = false;
    for x in run["slow"]["over"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(2)
    {
        c.text_in(
            (24.0, y),
            &fit(c, x, 12.5, Face::Body, 392.0),
            12.5,
            p.mute,
            Face::Body,
        );
        y += 18.0;
        any_line = true;
    }
    if !any_line {
        c.text_in(
            (24.0, y),
            "Nothing was slower than usual.",
            12.5,
            p.mute,
            Face::Body,
        );
        y += 18.0;
    }
    y += 10.0;
    label(c, y, "last run", p.ink);
    // The newest run that has ended, by name when a task carries it.
    let finished = s.view["history"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|h| h["state"].as_str().is_some_and(|x| x != "running"));
    let last = match finished {
        Some(h) => {
            let name = tasks
                .iter()
                .find(|t| t["run"] == h["id"])
                .and_then(|t| t["title"].as_str())
                .unwrap_or("The last run");
            let took = h["elapsed"].as_f64().unwrap_or(0.0);
            let at = h["started"]
                .as_f64()
                .map(|t| format!(" at {}", clock(t + took)))
                .unwrap_or_default();
            let how = match h["state"].as_str().unwrap_or("") {
                "passed" => "passed",
                "stopped" => "failed",
                "unsure" => "was not proven",
                _ => "ended",
            };
            format!("{name} {how}{at}, took {}.", dur(took))
        }
        None => "Nothing has finished yet.".to_string(),
    };
    c.text_in(
        (24.0, y + 20.0),
        &fit(c, &last, 12.5, Face::Body, 392.0),
        12.5,
        p.mute,
        Face::Body,
    );
}

/// Claude's own job, from its to-do list: a heading, one bar, and what it is doing now.
fn job_card(c: &Canvas, job: &Value) {
    use gdi::Face;
    let p = gdi::pal();
    let w = W as f32;
    let (done, total) = (
        job["done"].as_u64().unwrap_or(0),
        job["total"].as_u64().unwrap_or(0),
    );
    let title = format!("Claude \u{b7} {}", job["title"].as_str().unwrap_or(""));
    let left = job["left"]
        .as_f64()
        .map(|l| format!(" \u{b7} about {} left", span(l)))
        .unwrap_or_default();
    let count = format!("{done} of {total}{left}");
    let room = w - 48.0 - c.measure(&count, 12.0, Face::Body) - 16.0;
    label(
        c,
        TOP + 15.0,
        &fit(c, &title, 13.0, Face::Bold, room),
        p.ink,
    );
    c.text_right((w - 24.0, TOP + 15.0), &count, 12.0, p.mute);
    let percent = job["percent"].as_f64().unwrap_or(0.0) as f32;
    bar(
        c,
        24.0,
        TOP + 36.0,
        w - 48.0,
        8.0,
        percent,
        if done == total { p.green } else { p.blue },
    );
    let now = job["current"]
        .as_str()
        .unwrap_or(if done == total { "All done" } else { "" });
    c.text_in(
        (24.0, TOP + 58.0),
        &fit(c, now, 12.5, Face::Body, 392.0),
        12.5,
        p.mute,
        Face::Body,
    );
}

/// The headings over the steps table.
fn steps_head(c: &Canvas, y: f32) {
    let p = gdi::pal();
    let w = W as f32;
    label(c, y, "steps", p.ink);
    c.text_in((48.0, y + 21.0), "Step", 11.0, p.mute, gdi::Face::Body);
    c.text_right_in((w - 76.0, y + 21.0), "Took", 11.0, p.mute, gdi::Face::Mono);
    c.text_right_in(
        (w - 24.0, y + 21.0),
        "Usually",
        11.0,
        p.mute,
        gdi::Face::Mono,
    );
}

/// One step: its mark, name, bar, and times, with a hairline above it.
fn step_row(c: &Canvas, kind: &str, y: f32, name: &str, fill: f32, took: &str, usual: &str) {
    use gdi::Face;
    let p = gdi::pal();
    let w = W as f32;
    let tone = match kind {
        "done" => p.green,
        "now" => p.blue,
        "failed" => p.red,
        _ => p.mute,
    };
    let mark_kind = match kind {
        "done" => "passed",
        "now" => "running",
        "failed" => "stopped",
        "skip" => "skip",
        _ => "todo",
    };
    c.rule(24.0, y - 13.0, w - 48.0, p.rule);
    small_mark(c, mark_kind, 24.0, y, tone);
    let ink = if kind == "todo" || kind == "skip" {
        p.mute
    } else {
        p.ink
    };
    let face = if kind == "now" || kind == "failed" {
        Face::Bold
    } else {
        Face::Body
    };
    c.text_in((48.0, y), &fit(c, name, 12.5, face, 166.0), 12.5, ink, face);
    bar(c, 222.0, y, 80.0, 6.0, fill, tone);
    c.text_right_in((w - 76.0, y), took, 11.5, ink, Face::Mono);
    c.text_right_in((w - 24.0, y), usual, 11.5, p.mute, Face::Mono);
}

/// A to-do list, step by step (a task window with nothing building).
fn steps_of(c: &Canvas, job: &Value, y0: f32) {
    let steps = job["steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Around the one being worked on, when they do not all fit.
    let now = steps.iter().position(|x| x["state"] == "now").unwrap_or(0);
    let from = now.saturating_sub(4).min(steps.len().saturating_sub(11));
    let mut y = y0;
    for item in steps.iter().skip(from).take(11) {
        let kind = item["state"].as_str().unwrap_or("");
        let fill = match kind {
            "done" => 100.0,
            _ => 0.0,
        };
        step_row(
            c,
            kind,
            y,
            item["name"].as_str().unwrap_or(""),
            fill,
            "\u{2013}",
            "\u{2013}",
        );
        y += 26.0;
    }
}

/// A running build with no time to measure against.
fn unknown(run: &Value) -> bool {
    run["no_estimate"] == true
}

fn main_page(c: &Canvas, s: &State) {
    use gdi::Face;
    let p = gdi::pal();
    let w = W as f32;
    let job = job_of(s);
    // A picked session without a to-do list says so, rather than showing another session's.
    let waiting = !s.session.is_empty() && !job.is_object();
    let shows_job = (job.is_object() || waiting) && s.chosen.is_empty() && s.online;
    let tasks = s.view["tasks"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // The main window with several things going on shows them all.
    let all = s.task.is_none()
        && s.session.is_empty()
        && s.chosen.is_empty()
        && s.online
        && tasks.len() >= 2;
    if all {
        return overview(c, s, tasks);
    }
    let mut top = TOP;
    if shows_job && job.is_object() {
        job_card(c, job);
        top = TOP + 84.0;
    } else if shows_job {
        c.text_in(
            (24.0, TOP + 15.0),
            "No to-do list in this session yet.",
            13.0,
            p.mute,
            Face::Body,
        );
        top = TOP + 40.0;
    }
    let run = &s.view["run"];
    // A task that is not building has no result to show: its to-do list is what is going on.
    if s.online && s.task.is_some() && run.is_null() && job.is_object() {
        steps_head(c, top + 10.0);
        return steps_of(c, job, top + 56.0);
    }
    let state = run["state"].as_str().unwrap_or("");
    let (tone, title) = match state {
        _ if !s.online => (p.mute, "Not running"),
        "running" => (p.blue, "Building"),
        "passed" => (p.green, "Passed"),
        "unsure" => (p.amber, "Not proven"),
        "stopped" => (p.red, "Failed"),
        "ended" => (p.amber, "Ended"),
        _ => (p.mute, "Idle"),
    };
    // The verdict: its mark, the word in its colour, then the step, a bar and the times.  Never colour alone.
    // The verdict word is drawn with its text cell centred on top+23, which puts the middle of its capitals 3px higher:
    // the mark is centred there, on the capitals, so it does not look low beside the word.
    mark(c, if s.online { state } else { "" }, 24.0, top + 20.0, tone);
    c.text_in((61.0, top + 23.0), title, 32.0, tone, Face::Head);
    let steps = run["steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let (headline, sub) = if !s.online {
        (
            "Spine is not running".to_string(),
            "Press Start Spine below.".to_string(),
        )
    } else if state == "running" {
        // A command run through check.py has one step, its command: that belongs to Details, not here.
        let step = if run["kind"] == "task" || steps.len() <= 1 {
            "Running".to_string()
        } else {
            sentence(&plain_step(run["step"].as_str().unwrap_or("")))
        };
        let done = steps.iter().filter(|x| x["state"] == "done").count();
        let sofar = mmss(run["elapsed"].as_f64().unwrap_or(0.0));
        let sub = match run["left"].as_f64().filter(|l| *l >= 1.0 && !unknown(run)) {
            Some(left) => format!(
                "{done} of {} steps \u{b7} {sofar} so far, usually {}",
                steps.len(),
                mmss(run["elapsed"].as_f64().unwrap_or(0.0) + left)
            ),
            None => format!("{done} of {} steps \u{b7} running {sofar}", steps.len()),
        };
        (step, sub)
    } else if state.is_empty() {
        (
            "Nothing running".to_string(),
            "This window updates when a build or test starts.".to_string(),
        )
    } else {
        let done = steps.iter().filter(|x| x["state"] == "done").count();
        let head = match state {
            "passed" => format!("All {} steps passed", steps.len().max(done)),
            "stopped" => run["step"]
                .as_str()
                .filter(|x| !x.is_empty())
                .map_or("Stopped".to_string(), |x| {
                    format!("Stopped at {}", plain_step(x))
                }),
            "unsure" => "Not proven: do not count this as a pass".to_string(),
            _ => "Ended before it finished".to_string(),
        };
        let elapsed = run["elapsed"].as_f64().unwrap_or(0.0);
        let when = run["started"]
            .as_f64()
            .map(|at| format!("Finished {} \u{b7} ", clock(at + elapsed)))
            .unwrap_or_default();
        // The tests' final count belongs to the result: how many passed and how many failed.
        let ran = run["tests"]["done"].as_u64().unwrap_or(0);
        let failed = run["tests"]["failed"].as_u64().unwrap_or(0);
        let counts = if ran > 0 || failed > 0 {
            format!(
                " \u{b7} {} passed, {failed} failed",
                ran.max(failed) - failed
            )
        } else {
            String::new()
        };
        (head, format!("{when}took {}{counts}", dur(elapsed)))
    };
    c.text_in(
        (24.0, top + 56.0),
        &fit(c, &headline, 14.0, Face::Bold, 392.0),
        14.0,
        p.ink,
        Face::Bold,
    );
    let percent = match state {
        "running" => run["percent"].as_f64().unwrap_or(0.0),
        "passed" => 100.0,
        "" => 0.0,
        _ => {
            // How far it got: the steps done, and the part of the one that broke that it had run (a step with no
            // usual time counts as half), so a failed single step is not drawn as nothing.
            let done = steps.iter().filter(|x| x["state"] == "done").count() as f64;
            let broke = steps
                .iter()
                .find(|x| x["state"] == "failed" || x["state"] == "now")
                .map(|x| {
                    match (
                        x["seconds"].as_f64(),
                        x["usual"].as_f64().filter(|u| *u > 0.0),
                    ) {
                        (Some(t), Some(u)) => (t / u).clamp(0.05, 0.95),
                        _ => 0.5,
                    }
                })
                .unwrap_or(0.0);
            100.0 * (done + broke) / steps.len().max(1) as f64
        }
    } as f32;
    // Nothing is drawn as a bar when Spine is not running: a full grey bar looked like a result.
    if s.online {
        if state == "running" && unknown(run) && percent <= 0.0 {
            // Nothing to measure against: a block travels, saying "working" without claiming a figure.  With Windows
            // set to reduce animation nothing may travel, and a block parked at one spot would read as "30% done":
            // the whole track is dotted instead, which has no position and so claims nothing.
            let width = w - 48.0;
            c.block(24.0, top + 69.0, width, 8.0, p.track);
            if gdi::motion() {
                let at = (std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis())
                    % 1600) as f32
                    / 1600.0;
                let from = at * (width + 90.0) - 90.0;
                let (left, right) = (from.max(0.0), (from + 90.0).min(width));
                if right - left > 4.0 {
                    c.block(24.0 + left, top + 69.0, right - left, 8.0, tone);
                }
            } else {
                dotted(c, 24.0, top + 69.0, width, 8.0, tone);
            }
        } else {
            bar(c, 24.0, top + 73.0, w - 48.0, 8.0, percent, tone);
        }
    }
    c.text_in(
        (24.0, top + 96.0),
        &fit(c, &sub, 12.0, Face::Body, 392.0),
        12.0,
        p.mute,
        Face::Body,
    );
    if !s.online {
        return;
    }

    let mut y = top + 125.0;
    // A run with one step or none would look idle: show what it is writing instead.
    if state == "running" && steps.len() <= 1 {
        let counter = run["counter"].as_str().unwrap_or("");
        if !counter.is_empty() {
            c.text_in(
                (24.0, y),
                &fit(c, counter, 16.0, Face::Bold, 392.0),
                16.0,
                p.ink,
                Face::Bold,
            );
            y += 28.0;
        }
        label(c, y, "latest output", p.ink);
        y += 22.0;
        for part in pieces(run["last_line"].as_str().unwrap_or(""), 3) {
            c.text_in((24.0, y), &part, 11.5, p.mute, Face::Mono);
            y += 17.0;
        }
        let quiet = run["quiet_for"].as_f64().unwrap_or(0.0);
        if quiet >= 30.0 {
            c.text_in(
                (24.0, y + 8.0),
                &format!("Nothing new written for {}", span(quiet)),
                12.0,
                p.amber,
                Face::Body,
            );
        }
        return;
    }
    // While it runs, what it last wrote sits above the steps.
    if state == "running" {
        let lines: Vec<&str> = ["prev_line", "last_line"]
            .iter()
            .filter_map(|k| run[*k].as_str())
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if !lines.is_empty() {
            label(c, y, "latest output", p.ink);
            for (i, l) in lines.iter().enumerate() {
                c.text_in(
                    (24.0, y + 21.0 + i as f32 * 17.0),
                    &fit(c, l, 11.5, Face::Mono, 392.0),
                    11.5,
                    p.mute,
                    Face::Mono,
                );
            }
            y += 36.0 + lines.len() as f32 * 17.0;
        }
    }
    // The first error, in a soft panel, with where it is.
    if state == "stopped" || state == "unsure" {
        let why = run["diagnosis"]["why"].as_str().unwrap_or("");
        let context: Vec<&str> = run["errors"]["context"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|l| !l.trim().is_empty())
            .take(3)
            .collect();
        label(c, y, "first error", tone);
        c.block(24.0, y + 14.0, w - 48.0, 72.0, p.code);
        // The real first error where the log has one; else what Spine concluded, if that says something; else the
        // last thing the command wrote.  Never only "the lines below show it" with nothing below.
        let generic = why.is_empty() || why.starts_with("A step stopped with an error");
        let mut lines: Vec<(String, Face)> = vec![];
        if !context.is_empty() {
            for (i, l) in context.iter().enumerate() {
                let face = if i == 0 { Face::MonoBold } else { Face::Mono };
                let room = 3 - lines.len().min(3);
                if room == 0 {
                    break;
                }
                for part in wrap(
                    c,
                    l.trim_end(),
                    11.5,
                    face,
                    368.0,
                    if i == 0 { room.min(2) } else { 1 },
                ) {
                    lines.push((part, face));
                }
            }
        } else if !generic {
            for part in wrap(c, why, 11.5, Face::MonoBold, 368.0, 3) {
                lines.push((part, Face::MonoBold));
            }
        } else {
            let last: Vec<&str> = ["prev_line", "last_line"]
                .iter()
                .filter_map(|k| run[*k].as_str())
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            if last.is_empty() {
                lines.push((
                    "It stopped without printing an error.".to_string(),
                    Face::Mono,
                ));
            } else {
                lines.push(("The last lines it wrote:".to_string(), Face::MonoBold));
                for l in last.iter().rev().take(2).rev() {
                    lines.push((fit(c, l, 11.5, Face::Mono, 368.0), Face::Mono));
                }
            }
        }
        for (i, (line, face)) in lines.iter().take(3).enumerate() {
            c.text_in((36.0, y + 32.0 + i as f32 * 18.0), line, 11.5, p.ink, *face);
        }
        y += 108.0;
    }
    // Instant steps are noise once they are done; the newest rows win.
    let shown: Vec<&Value> = steps
        .iter()
        .filter(|x| x["state"] != "done" || x["seconds"].as_f64().unwrap_or(0.0) >= 1.0)
        .collect();
    let room = if state == "stopped" || state == "unsure" {
        5
    } else {
        7
    };
    steps_head(c, y);
    y += 46.0;
    let stopped = state == "stopped" || state == "unsure";
    for item in shown.iter().skip(shown.len().saturating_sub(room)) {
        let kind = item["state"].as_str().unwrap_or("");
        let kind = if kind == "todo" && stopped {
            "skip"
        } else {
            kind
        };
        let took = item["seconds"].as_f64();
        let usual = item["usual"].as_f64().filter(|u| *u > 0.0);
        // The step being worked on and those still to come read as minutes and seconds, like a clock.
        let stamp = |t: f64| {
            if state == "running" && (kind == "now" || kind == "todo") {
                mmss(t)
            } else {
                dur(t)
            }
        };
        let fill = match (kind, took, usual) {
            ("done", _, _) => 100.0,
            ("now" | "failed", Some(t), Some(u)) => (100.0 * t / u).min(100.0) as f32,
            ("failed", _, _) => 100.0,
            _ => 0.0,
        };
        step_row(
            c,
            kind,
            y,
            &plain_step(item["name"].as_str().unwrap_or("")),
            fill,
            &took.map_or("\u{2013}".to_string(), &stamp),
            &usual.map_or("\u{2013}".to_string(), &stamp),
        );
        y += 26.0;
    }
    if !stopped {
        if let Some(alert) = s.view["alerts"][0]["text"].as_str() {
            if y < 540.0 {
                c.text_in(
                    (24.0, y + 10.0),
                    &fit(c, alert, 12.5, Face::Body, 392.0),
                    12.5,
                    p.amber,
                    Face::Body,
                );
            }
        }
    }
}

/// Minutes and seconds like a clock: 0:42, 1:10.
fn mmss(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A finished time: seconds under a minute (38s), a clock reading after (1:14).
fn dur(seconds: f64) -> String {
    if seconds < 59.5 {
        format!("{}s", seconds.max(0.0).round() as u64)
    } else {
        mmss(seconds)
    }
}

/// The first letter in capitals.
fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    chars
        .next()
        .map(|f| f.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// A time of day as people say it: 6:11 PM.
fn clock(epoch: f64) -> String {
    let (_, _, _, hour, minute, _) = monitor_core::win::local(epoch);
    let (h12, half) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{h12}:{minute:02} {half}")
}

/// A step named by its raw command reads as plain words: the program and what it was asked to do.
fn plain_step(name: &str) -> String {
    let name = name.trim();
    // The first word, or what is in quotes: a program in "Program Files".
    let word = match name.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => name.split_whitespace().next().unwrap_or(name),
    };
    let lower = word.to_lowercase();
    // "Client/server tests" is a name; only something that can be started makes it a command.
    let is_program = [".exe", ".cmd", ".bat", ".ps1", ".sh", ".py", ".js"]
        .iter()
        .any(|end| lower.ends_with(end));
    let raw = is_program
        || name.contains(['\\', '='])
        || name.contains(" --")
        || ["/", "./", "../"].iter().any(|s| word.starts_with(s))
        || ["python ", "bash "].iter().any(|s| name.starts_with(s));
    if !raw {
        return name.to_string();
    }
    let word = word.rsplit(['\\', '/']).next().unwrap_or(word);
    let word = word.trim_end_matches(".exe");
    format!("Running {word}")
}

fn draw(c: &Canvas, s: &State) {
    use gdi::Face;
    let p = gdi::pal();
    frame(c, s);
    if s.menu {
        // The list covers what is under it.
        let n = choices(s).len();
        c.block(24.0, 134.0, W as f32 - 48.0, 4.0 + n as f32 * 28.0, p.bg);
        c.frame_t(
            24.0,
            134.0,
            W as f32 - 48.0,
            4.0 + n as f32 * 28.0,
            1.0,
            p.ink,
        );
        for (i, (id, label)) in choices(s).into_iter().enumerate() {
            let r = item(i);
            let over = s.mouse.is_some_and(|m| within(m, r));
            if over {
                c.block(r.0 + 1.0, r.1, r.2 - 2.0, r.3 - 2.0, p.ink);
            }
            let ink = if over { p.bg } else { p.ink };
            let face = if id == s.session {
                Face::Bold
            } else {
                Face::Body
            };
            c.text_in(
                (r.0 + 12.0, r.1 + 13.0),
                &fit(c, &label, 12.5, face, 366.0),
                12.5,
                ink,
                face,
            );
        }
        return;
    }
    if s.tab == 0 {
        return main_page(c, s);
    }
    let page = rows(s);
    // The page may have become shorter since it was scrolled (a new build has started): never past its end.
    let from = s.scroll.min(page.len().saturating_sub(ROWS));
    for (i, (line, colour, heading)) in page.iter().skip(from).take(ROWS).enumerate() {
        let y = 156.0 + i as f32 * 19.0;
        if *heading {
            let words = fit(c, &line.to_lowercase(), 13.0, Face::Bold, 392.0);
            c.text_in((24.0, y), &words, 13.0, *colour, Face::Bold);
        } else {
            c.text_in((24.0, y), line, 11.5, *colour, Face::Mono);
        }
    }
}

/// Moves to the run before or after the one shown.
fn step_history(s: &mut State, older: bool) {
    let ids: Vec<&str> = s.view["history"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|h| h["id"].as_str())
        .collect();
    let at = ids.iter().position(|i| *i == s.chosen).unwrap_or(0);
    let next = if older {
        (at + 1).min(ids.len().saturating_sub(1))
    } else {
        at.saturating_sub(1)
    };
    let chosen = if next == 0 {
        String::new()
    } else {
        ids.get(next).map_or(String::new(), |i| (*i).to_string())
    };
    s.chosen = chosen;
    s.scroll = 0;
    if let Some(v) = fetch(port(&s.data), s.task.as_ref(), &s.chosen) {
        s.view = v;
    }
}

fn copy(words: &str) -> bool {
    let Ok(mut clip) = Command::new("clip.exe")
        .stdin(Stdio::piped())
        .creation_flags(0x0800_0000)
        .spawn()
    else {
        return false;
    };
    // UTF-16 with its mark, so nothing is garbled.
    let bytes: Vec<u8> = std::iter::once(0xFEFF)
        .chain(words.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    let written = clip
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(&bytes).is_ok());
    written && clip.wait().is_ok_and(|status| status.success())
}

fn browser(port: u16) {
    let _ = Command::new("explorer.exe")
        .arg(format!("http://127.0.0.1:{port}"))
        .spawn();
}

/// Starts the monitor and waits a moment for it to answer.
fn start_spine(data: &std::path::Path) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe)
            .arg("--background")
            .creation_flags(0x0800_0000)
            .spawn();
    }
    (0..20).any(|_| {
        std::thread::sleep(Duration::from_millis(150));
        ask(port(data), "GET", "/health").is_some_and(|b| b.contains("spine"))
    })
}

fn pop_out() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).args(["--window", "--new"]).spawn();
    }
}

fn press(window: HANDLE, s: &mut State, x: f32, y: f32) {
    let port = port(&s.data);
    s.said.clear();
    let at = (x, y);
    if s.menu {
        s.menu = false;
        if let Some((_, (id, _))) = choices(s)
            .into_iter()
            .enumerate()
            .find(|(i, _)| within(at, item(*i)))
        {
            s.session = id;
        }
    } else if let Some(control) = control_at(s, at) {
        match control {
            Control::Newer => step_history(s, false),
            Control::Older => step_history(s, true),
            Control::OpenPage => {
                // A page from a stopped monitor would be dead: start it first.
                if ask(port, "GET", "/health").is_some() || start_spine(&s.data) {
                    browser(self::port(&s.data));
                    s.said = "Opened the full page in your browser".into();
                } else {
                    s.said = "Spine did not start".into();
                }
            }
            Control::Tab(tab) => pick_tab(s, tab),
            Control::Theme => switch_theme(s, if gdi::light_now() { "dark" } else { "light" }),
            Control::ThemeAuto => switch_theme(s, "auto"),
            Control::Row(row) => {
                // A task whose window was closed comes back: the same request Claude's window tool makes.
                let key = url_value(s.view["tasks"][row]["key"].as_str().unwrap_or(""));
                let token =
                    std::fs::read_to_string(control::token_file(&s.data)).unwrap_or_default();
                let done = !key.is_empty()
                    && ask_with(
                        port,
                        "POST",
                        &format!("/window?action=open&target={key}"),
                        token.trim(),
                    )
                    .is_some_and(|b| b.contains("\"ok\":true"));
                s.said = if done {
                    "Opened that task's window".into()
                } else {
                    "Could not open that window".into()
                };
            }
            Control::Picker => s.menu = true,
            Control::Pin => {
                s.pinned = !s.pinned;
                gdi::stay_on_top(window, s.pinned);
            }
            Control::PopOut => pop_out(),
            Control::Update => update_button(s),
            // The folder is opened, never what is in it.
            Control::Button(0) if s.tab == ADAPTERS => {
                let folder = crate::adapters::folder(&s.data);
                let there = std::fs::create_dir_all(&folder).is_ok();
                let opened = there && Command::new("explorer.exe").arg(&folder).spawn().is_ok();
                s.said = if opened {
                    "Opened the folder"
                } else {
                    "Could not open the folder"
                }
                .into();
            }
            Control::Button(index) => match BUTTONS[index].0 {
                "Open log" if s.task.is_some() && s.view["run"].is_null() => {
                    s.said = "This task has no log yet".into();
                }
                "Open log" => {
                    let id = url_value(s.view["run"]["id"].as_str().unwrap_or(""));
                    let opened = ask(port, "POST", &format!("/open/log?run={id}"))
                        .is_some_and(|b| b.contains("true"));
                    s.said = if opened {
                        "Opened in Notepad"
                    } else {
                        "That log is gone"
                    }
                    .into();
                }
                "Copy" => {
                    let words = s.view["run"]["summary"].as_str().unwrap_or("");
                    let done = !words.is_empty() && copy(words);
                    s.said = if done {
                        "Copied a summary, ready to paste"
                    } else {
                        "Nothing to copy yet"
                    }
                    .into();
                }
                // Stopping the monitor takes a hold: the timer ends it once the button has been held long enough.
                _ if s.online => s.hold = Some(std::time::Instant::now()),
                _ => {
                    s.online = start_spine(&s.data);
                    s.said = if s.online {
                        "Spine started"
                    } else {
                        "Spine did not start"
                    }
                    .into();
                }
            },
        }
    }
}

/// Light, dark or follow Windows: saved by the monitor (so every window and the web page change), shown at once here.
fn switch_theme(s: &mut State, mode: &str) {
    gdi::set_theme(mode);
    let _ = ask(port(&s.data), "POST", &format!("/theme?mode={mode}"));
}

/// Shows another tab; the underline slides there from where it is.
fn pick_tab(s: &mut State, tab: usize) {
    if tab != s.tab {
        s.ul_from = s.tab;
        s.ul_at = Some(std::time::Instant::now());
        s.tab = tab;
    }
    s.scroll = 0;
}

/// The held Stop button has been held long enough: end the monitor.
fn finish_hold(s: &mut State) {
    s.hold = None;
    let _ = ask(port(&s.data), "POST", "/quit");
    s.online = false;
    s.said = "Spine stopped".into();
}

/// Is something being built or tested right now?
fn busy(data: &std::path::Path) -> bool {
    let status: Value = ask(port(data), "GET", "/status")
        .and_then(|b| serde_json::from_str(&b).ok())
        .unwrap_or_default();
    status["run"]["state"] == "running" || !status["unlogged"].is_null()
}

/// Runs the installed updater (`only`: -CheckOnly or -DownloadOnly, empty to install) and returns the last thing it said.
fn updater(script: &std::path::Path, only: &str) -> String {
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .args(["-Current", env!("CARGO_PKG_VERSION"), "-Manual"])
        .env_remove("PSModulePath")
        .creation_flags(0x0800_0000);
    if !only.is_empty() {
        command.arg(only);
    }
    command
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Could not check for updates.".into())
}

fn say_update(words: String, done: bool) {
    with_state(|s| {
        s.update = words;
        s.updating = !done;
    });
}

/// The first press looks; a press on an offer installs it, waiting while a build is being watched.  Nothing is
/// ever downloaded or installed without that second press.
fn update_button(s: &mut State) {
    if s.updating {
        return;
    }
    let folder = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_default();
    let script = folder.join("update.ps1");
    if !folder.join("unins000.exe").exists() || !script.exists() {
        s.update = "This copy was not installed, so it does not update itself.".into();
        return;
    }
    let install = offered(s).is_some();
    s.update = "Checking\u{2026}".into();
    s.updating = true;
    let data = s.data.clone();
    std::thread::spawn(move || {
        if !install {
            return say_update(updater(&script, "-CheckOnly"), true);
        }
        // Downloading takes a while, and a build may start meanwhile: fetch first, then wait for it to end.
        say_update("Downloading the update\u{2026}".into(), false);
        let fetched = updater(&script, "-DownloadOnly");
        if !fetched.trim().ends_with("is downloaded and checked.") {
            return say_update(fetched, true);
        }
        if busy(&data) {
            say_update("Installing when the build ends.".into(), false);
            while busy(&data) {
                std::thread::sleep(Duration::from_secs(10));
            }
        }
        say_update("Installing the update\u{2026}".into(), false);
        say_update(updater(&script, ""), true);
    });
}

unsafe extern "system" fn handle(window: HANDLE, message: u32, wp: usize, lp: isize) -> isize {
    let redraw = || {
        // SAFETY: our own live window.
        unsafe { gdi::InvalidateRect(window, std::ptr::null(), 0) };
    };
    match message {
        0x000F => {
            with_state(|s| gdi::paint(window, W, H, s.scale, |c| draw(c, s)));
        }
        0x0014 => return 1,
        0x0113 => {
            // Twice a second is plenty; the faster timer is for the installer's animation.
            // SAFETY: our own live window.
            let moving = with_state(|s| {
                let run = &s.view["run"];
                s.tab == 0
                    && run["state"] == "running"
                    && unknown(run)
                    && run["percent"].as_f64().unwrap_or(0.0) <= 0.0
                    && gdi::motion()
            });
            // The Windows animation setting may have been changed since the window opened.
            gdi::refresh_motion();
            with_state(|s| dump_controls(s));
            let busy = with_state(|s| {
                if s.hold.is_some_and(|at| at.elapsed().as_millis() >= HOLD_MS) {
                    finish_hold(s);
                }
                animating(s)
            });
            unsafe {
                gdi::SetTimer(
                    window,
                    1,
                    if busy == Some(true) {
                        16
                    } else if moving == Some(true) {
                        60
                    } else {
                        500
                    },
                    std::ptr::null(),
                )
            };
            redraw();
            if with_state(|s| s.close) == Some(true) {
                gdi::close(window);
            }
        }
        // The person finished moving the window: the next task windows open there.
        0x0232 => {
            if let (Some(spot), Some((data, task))) = (
                gdi::corner(window),
                with_state(|s| (s.data.clone(), s.task.is_some())),
            ) {
                // A minimised window reports a corner far off the screen: that is no place to come back to.
                if spot.0 > -30_000 && spot.1 > -30_000 {
                    remember_spot(&data, task, spot);
                }
            }
        }
        0x0201 => {
            with_state(|s| {
                let (x, y) = (
                    (lp & 0xFFFF) as i16 as f32 / s.scale,
                    ((lp >> 16) & 0xFFFF) as i16 as f32 / s.scale,
                );
                press(window, s, x, y);
                if animating(s) {
                    // SAFETY: our own live window; the faster timer drives the slide or the hold.
                    unsafe { gdi::SetTimer(window, 1, 16, std::ptr::null()) };
                }
            });
            redraw();
        }
        0x0200 => {
            with_state(|s| {
                let at = (
                    (lp & 0xFFFF) as i16 as f32 / s.scale,
                    ((lp >> 16) & 0xFFFF) as i16 as f32 / s.scale,
                );
                // Redraw only when what is under the mouse changes.
                let changed = s.menu || s.mouse.and_then(|m| control_at(s, m)) != control_at(s, at);
                s.mouse = Some(at);
                if changed {
                    redraw();
                }
            });
            gdi::watch_leave(window);
        }
        // Letting go early cancels a held Stop.
        0x0202 => {
            with_state(|s| s.hold = None);
            redraw();
        }
        0x02A3 => {
            with_state(|s| {
                s.mouse = None;
                s.hold = None;
            });
            redraw();
        }
        // The hand over anything clickable inside the window; the usual arrows and resize cursors elsewhere.
        0x0020 if lp & 0xFFFF == 1 => {
            let over = with_state(|s| s.mouse.is_some_and(|m| clickable(s, m)));
            if over == Some(true) {
                gdi::hand();
                return 1;
            }
            // SAFETY: the default handling of a message for our window.
            return unsafe { gdi::DefWindowProcW(window, message, wp, lp) };
        }
        // Left and right change tab, 1 to 5 pick one: the window can be used without the mouse.
        0x0100 => {
            with_state(|s| {
                let tab = match wp {
                    0x25 => Some(s.tab.saturating_sub(1)),
                    0x27 => Some((s.tab + 1).min(TABS.len() - 1)),
                    0x31..=0x35 => Some(wp - 0x31),
                    _ => None,
                };
                // T switches between light and dark, like the link beside the title.
                if wp == 0x54 && !gdi::high_contrast() {
                    switch_theme(s, if gdi::light_now() { "dark" } else { "light" });
                }
                if let Some(tab) = tab {
                    pick_tab(s, tab);
                }
            });
            redraw();
        }
        // The wheel scrolls the text pages.
        0x020A => {
            let down = ((wp >> 16) as u16 as i16) < 0;
            with_state(|s| {
                let last = rows(s).len().saturating_sub(ROWS);
                let at = s.scroll.min(last);
                s.scroll = if down {
                    (at + 3).min(last)
                } else {
                    at.saturating_sub(3)
                };
            });
            redraw();
        }
        // SAFETY: ends this thread's message loop.
        0x0002 => unsafe { gdi::PostQuitMessage(0) },
        // SAFETY: the default handling of a message for our window.
        _ => return unsafe { gdi::DefWindowProcW(window, message, wp, lp) },
    }
    0
}

/// Shows the window, or brings the open one forward.
pub fn run(data: PathBuf, another: bool, task: Option<(String, i32, Option<String>)>) {
    // A task's window is named for it, so a second monitor start never makes two.
    let title = task.as_ref().map_or("Spine".to_string(), |(key, _, name)| {
        name.clone()
            .unwrap_or_else(|| format!("Spine \u{b7} {key}"))
    });
    let place = task.as_ref().map(|t| t.1);
    let task = task.map(|t| (t.0, t.1));
    let exists = task.is_some() || !another;
    if exists && gdi::focus_quietly("SpineWindow", &title, task.is_none()) {
        return;
    }
    let scale = gdi::start();
    *STATE.lock().unwrap_or_else(|p| p.into_inner()) = Some(State {
        data: data.clone(),
        scale,
        view: Value::Null,
        online: false,
        said: String::new(),
        tab: 0,
        scroll: 0,
        chosen: String::new(),
        mouse: None,
        session: String::new(),
        menu: false,
        pinned: false,
        update: String::new(),
        updating: false,
        task: task.clone(),
        over: None,
        close: false,
        ul_from: 0,
        ul_at: None,
        hold: None,
    });
    let spot = saved_spot(&data, place.is_some());
    std::thread::spawn(move || poll(data, task));
    let shape = gdi::Shape {
        class: "SpineWindow",
        title: &title,
        width: W,
        height: H,
        bare: false,
        beside: if another { 1 } else { 0 },
        tile: place,
        at: spot,
    };
    gdi::run(&shape, scale, handle);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The light or dark look is one setting for the whole process: tests that choose it take turns.
    static LOOK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_click_finds_the_overview_row_under_it() {
        assert_eq!(overview_row_at(TOP + 20.0, 3), None, "above the first row");
        assert_eq!(overview_row_at(TOP + 40.0, 3), Some(0));
        assert_eq!(overview_row_at(TOP + 51.0 + 54.0, 3), Some(1));
        assert_eq!(overview_row_at(TOP + 51.0 + 108.0, 3), Some(2));
        assert_eq!(
            overview_row_at(TOP + 51.0 + 162.0, 3),
            None,
            "there is no fourth row"
        );
        assert_eq!(
            overview_row_at(TOP + 51.0 + 108.0, 2),
            None,
            "only two tasks"
        );
    }

    // ---- the layout check -----------------------------------------------------------------------------------------
    // Every state below is drawn for real (off screen) and measured: no two pieces of text may overlap, none may run
    // out of the window, no two clickable things may overlap, and a label must fit its button or link slot.

    fn state(view: Value, tab: usize, task: bool, pinned: bool, update: &str) -> State {
        State {
            data: PathBuf::new(),
            scale: 1.0,
            view,
            online: true,
            said: String::new(),
            tab,
            scroll: 0,
            chosen: String::new(),
            mouse: None,
            session: String::new(),
            menu: false,
            pinned,
            update: update.to_string(),
            updating: false,
            task: task.then(|| ("4a91206e".to_string(), 0)),
            over: None,
            close: false,
            ul_from: tab,
            ul_at: None,
            hold: None,
        }
    }

    #[test]
    fn a_page_that_became_shorter_is_not_blank() {
        let _ = gdi::start();
        let mut s = state(json!({"run": {"state": "running"}}), 1, false, false, "");
        s.scroll = 40;
        let c = Canvas::recording(W, H, 1.0);
        draw(&c, &s);
        assert!(c.texts().iter().any(|t| t.words == "no errors in this run"));
    }

    #[test]
    fn a_step_is_only_called_a_command_when_it_is_one() {
        for name in [
            "Client/server tests",
            "Lint",
            ".NET tests",
            "Build A/B",
            "python",
        ] {
            assert_eq!(plain_step(name), name);
        }
        for (name, want) in [
            (
                "\"C:\\Program Files\\nodejs\\node.exe\" x.js",
                "Running node",
            ),
            ("C:\\tools\\lint.exe --all", "Running lint"),
            ("./build.sh release", "Running build.sh"),
            ("python -m pytest", "Running python"),
        ] {
            assert_eq!(plain_step(name), want);
        }
    }

    #[test]
    fn an_update_found_later_is_offered_after_up_to_date() {
        let found = json!({"update": "Version 9.9.9 is available."});
        let said = "Up to date. You have 0.9.6, the latest published is 0.9.6.";
        assert!(offered(&state(found.clone(), 0, false, false, said)).is_some());
        let failed = "Could not check for updates.";
        assert!(offered(&state(found, 0, false, false, failed)).is_none());
    }

    fn long_name() -> String {
        "A very long session or task name that will never fit on one line of the window".to_string()
    }

    fn views() -> Vec<(&'static str, Value)> {
        let steps = |kinds: &[&str]| -> Value {
            Value::Array(
                kinds
                    .iter()
                    .enumerate()
                    .map(|(i, k)| {
                        json!({"name": format!("{} step number {i} with a rather long name", long_name()),
                               "state": k, "seconds": 3725.0, "usual": 4000.0})
                    })
                    .collect(),
            )
        };
        let run = |state: &str, step_kinds: &[&str], extra: Value| -> Value {
            let mut r = json!({"state": state, "step": format!("{} step", long_name()), "steps": steps(step_kinds),
                "percent": 42.0, "elapsed": 7325.0, "started": 1_797_000_000.0, "left": 3725.0, "kind": "build",
                "counter": "Compiling 1234 of 5678 crates in the workspace with a long description",
                "last_line": "x".repeat(200), "prev_line": "y".repeat(200),
                "diagnosis": {"why": "A step stopped with an error; the lines below show it."},
                "errors": {"context": [], "all": []}, "failed_tests": [], "details": {}, "slow": {}, "log": "C:\\a\\b.log"});
            for (k, v) in extra.as_object().into_iter().flatten() {
                r[k] = v.clone();
            }
            r
        };
        let sessions: Vec<Value> = (0..14)
            .map(
                |i| json!({"id": format!("{i:04}abcdef"), "title": format!("{} {i}", long_name())}),
            )
            .collect();
        let tasks: Vec<Value> = (0..5)
            .map(|i| {
                let kind = ["active", "failed", "done", "quiet", "active"][i % 5];
                json!({"key": format!("k{i}"), "title": long_name(), "state": kind,
                       "now": long_name(), "total": 9, "done": i, "colour": 0x3366cc, "left": 7325.0, "took": 3725.0})
            })
            .collect();
        let job = json!({"title": long_name(), "session": "0001abcdef", "steps": steps(&["done", "done", "now", "todo", "todo", "todo",
            "todo", "todo", "todo", "todo", "todo", "todo", "todo"])});
        let base = |r: Value| {
            json!({"run": r, "jobs": [], "sessions": sessions, "tasks": [], "history": [{"id": "a"}, {"id": "b"}],
            "adapters": [{"name": long_name(), "for": "\u{754c}".repeat(200), "project": long_name(), "day": "2026-12-31 18:00", "earlier": 12},
                         {"name": "b", "for": "", "project": "", "day": "2026-12-31 18:00", "earlier": 0}],
            "alerts": [{"text": "x".repeat(120)}], "pc": {"cpu": 12, "memory": 55}})
        };
        let mut with_tasks = base(run("running", &["done", "now", "todo"], json!({})));
        with_tasks["tasks"] = json!(tasks);
        let mut with_job = base(run("running", &["done", "now", "todo"], json!({})));
        with_job["jobs"] = json!([job]);
        vec![
            ("idle", base(Value::Null)),
            (
                "running many steps",
                base(run(
                    "running",
                    &["done", "done", "now", "todo", "todo"],
                    json!({}),
                )),
            ),
            (
                "running one step",
                base(run("running", &["now"], json!({}))),
            ),
            (
                "running no estimate",
                base(run(
                    "running",
                    &["now", "todo"],
                    json!({"no_estimate": true, "percent": 0.0}),
                )),
            ),
            ("passed", base(run("passed", &["done", "done"], json!({})))),
            (
                "failed, no context",
                base(run("stopped", &["failed"], json!({}))),
            ),
            (
                "failed, long context",
                base(run(
                    "stopped",
                    &["done", "failed", "todo"],
                    json!({"errors": {"context": [
                    "z".repeat(300), "error[E0308]: mismatched types ".repeat(6), "third line"], "all": ["e"]},
                    "failed_tests": ["tests/test_a.py::test_long_name_".to_string() + &"n".repeat(200)]}),
                )),
            ),
            (
                "not proven",
                base(run(
                    "unsure",
                    &["done"],
                    json!({"diagnosis": {"why": "q".repeat(250)}}),
                )),
            ),
            ("ended", base(run("ended", &["done", "todo"], json!({})))),
            ("many tasks", with_tasks),
            ("a to-do list", with_job),
        ]
    }

    fn overlap(a: &gdi::Drawn, b: &gdi::Drawn) -> bool {
        let across = a.x0.max(b.x0) < a.x1.min(b.x1) - 1.0;
        let down = (a.y - b.y).abs() < 0.45 * (a.size + b.size) / 2.0;
        across && down
    }

    #[test]
    fn nothing_overlaps_or_runs_out_of_the_window_in_any_state() {
        let _ = gdi::start();
        let mut problems: Vec<String> = vec![];
        let updates = [
            "",
            "Version 0.9.1 is available. Press to update.",
            "Installing when the build ends.",
            "Could not reach GitHub. Check the internet connection; Spine will try again later.",
        ];
        for (name, view) in views() {
            for tab in 0..TABS.len() {
                for (task, pinned, update) in [
                    (false, false, updates[0]),
                    (true, true, updates[1]),
                    (false, true, updates[2]),
                    (true, false, updates[3]),
                ] {
                    for online in [true, false] {
                        let mut s = state(view.clone(), tab, task, pinned, update);
                        s.online = online;
                        s.said = "Spine stopped".into();
                        for k in [1.0f32, 1.5] {
                            let c = Canvas::recording(W, H, k);
                            draw(&c, &s);
                            let texts = c.texts();
                            let here = format!("{name} at {k}x, tab {tab}, task window {task}, pinned {pinned}, online {online}");
                            for (i, a) in texts.iter().enumerate() {
                                if a.x0 < 8.0 || a.x1 > W as f32 - 8.0 {
                                    problems.push(format!(
                                        "{here}: {:?} runs out of the window ({:.0}..{:.0})",
                                        a.words, a.x0, a.x1
                                    ));
                                }
                                for b in &texts[i + 1..] {
                                    if overlap(a, b) {
                                        problems.push(format!(
                                            "{here}: {:?} overlaps {:?}",
                                            a.words, b.words
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        // The same fault in many states is one fault: group by what is wrong, and name the first state it shows in.
        let mut kinds: Vec<String> = vec![];
        for p in &problems {
            let what = p.split_once(": ").map_or(p.as_str(), |x| x.1);
            if !kinds.iter().any(|k| k.ends_with(what)) {
                kinds.push(format!(
                    "[{}] {what}",
                    p.split_once(": ").map_or("", |x| x.0)
                ));
            }
        }
        assert!(
            kinds.is_empty(),
            "{} faults ({} in all):\n{}",
            kinds.len(),
            problems.len(),
            kinds.join("\n")
        );
    }

    #[test]
    fn the_widest_letters_still_fit_their_place() {
        let _ = gdi::start();
        let c = Canvas::recording(W, H, 1.0);
        for words in ["W".repeat(40), "MMMM@@@@ WWWW".repeat(4), "m".repeat(60)] {
            let cut = fit(&c, &words, 13.5, gdi::Face::Bold, 148.0);
            assert!(
                c.measure(&cut, 13.5, gdi::Face::Bold) <= 148.0,
                "{cut:?} is wider than its place"
            );
        }
        let lines = wrap(&c, &"W".repeat(90), 11.5, gdi::Face::Mono, 368.0, 3);
        assert!(lines
            .iter()
            .all(|l| c.measure(l, 11.5, gdi::Face::Mono) <= 368.0));
    }

    #[test]
    fn nothing_clickable_overlaps_and_every_label_fits_its_place() {
        let _ = gdi::start();
        let c = Canvas::recording(W, H, 1.0);
        let all: Vec<Rect> = controls(&state(json!({}), 0, false, false, ""))
            .into_iter()
            .map(|c| c.1)
            .collect();
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                let apart =
                    a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1;
                assert!(apart, "{a:?} and {b:?} overlap");
            }
        }
        // The labels, in their longest form, against the places made for them.
        for label in [
            "Open log",
            "Open folder",
            "Copy",
            "Hold to stop",
            "Keep holding\u{2026}",
            "Start Spine",
        ] {
            let fitting = BUTTONS
                .iter()
                .any(|&(_, _, width)| c.measure(label, 12.5, gdi::Face::Bold) + 16.0 <= width);
            assert!(fitting, "{label} fits no button");
        }
        for pinned in [false, true] {
            let (pin, pop) = (pin_rect(pinned), popout_rect(pinned));
            for (label, slot) in [
                (if pinned { "Pinned" } else { "Pin" }, pin),
                ("Pop out", pop),
            ] {
                let width = c.measure(label, 12.5, gdi::Face::Body);
                assert!(
                    width + 2.0 <= slot.2,
                    "{label} ({width:.0}px) does not fit its place ({}px)",
                    slot.2
                );
            }
            assert!(
                pin.0 + pin.2 <= pop.0,
                "Pin runs into Pop out when pinned={pinned}"
            );
        }
    }

    /// The mark beside the verdict word ("Building", "Passed", ...) is centred on the word's capital letters, in every
    /// state, in light and dark.  Measured on the drawn pixels, not from the numbers the drawing code uses.
    #[test]
    fn the_mark_is_centred_on_the_verdict_word() {
        let _look = LOOK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = gdi::start();
        let mut bad = vec![];
        for theme in ["light", "dark"] {
            gdi::set_theme(theme);
            let p = gdi::pal();
            for state_name in ["running", "passed", "stopped", "unsure", "ended", ""] {
                let view = if state_name.is_empty() {
                    json!({})
                } else {
                    json!({"run": {"state": state_name, "steps": [{"name": "a", "state": "done"}], "elapsed": 5.0, "percent": 40.0,
                                   "errors": {"context": [], "all": []}, "failed_tests": [], "details": {}, "slow": {}}})
                };
                let c = Canvas::recording(W, H, 1.0);
                draw(&c, &state(view, 0, false, false, ""));
                let (top, bottom) = (TOP as i32 + 5, TOP as i32 + 50);
                let rows = |x: i32, w: i32| c.ink_per_row((x, top, w, bottom - top), (W, H), p.bg);
                let (mark, word) = (rows(20, 36), rows(61, 200));
                let used: Vec<usize> = mark
                    .iter()
                    .enumerate()
                    .filter(|x| *x.1 > 0)
                    .map(|x| x.0)
                    .collect();
                let mx = *word.iter().max().unwrap_or(&1) as f32;
                let first = word.iter().position(|&v| v > 0);
                let last = word.iter().rposition(|&v| v as f32 >= 0.4 * mx);
                let (Some(first), Some(last), Some(a), Some(z)) =
                    (first, last, used.first(), used.last())
                else {
                    bad.push(format!("{theme} {state_name:?}: no mark or word drawn"));
                    continue;
                };
                let word_mid = (first + last + 1) as f32 / 2.0;
                let mark_mid = (a + z + 1) as f32 / 2.0;
                println!("{theme} {state_name:?}: mark {a}..{z} (middle {mark_mid}), capitals {first}..{last} (middle {word_mid})");
                if (mark_mid - word_mid).abs() > 1.5 {
                    bad.push(format!("{theme} {state_name:?}: the mark is {:+.1}px from the middle of the word's capitals", mark_mid - word_mid));
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// Pin and Pop out sit the same distance apart as the links at the top, whether Pin reads "Pin" or "Pinned".
    #[test]
    fn pin_and_pop_out_are_spaced_like_the_top_links() {
        let _look = LOOK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = gdi::start();
        gdi::set_theme("dark");
        let gaps = |pinned: bool| -> (f32, f32, f32) {
            let c = Canvas::recording(W, H, 1.0);
            draw(&c, &state(json!({}), 0, false, pinned, ""));
            let t = c.texts();
            let at = |words: &str| {
                t.iter()
                    .find(|x| x.words == words)
                    .unwrap_or_else(|| panic!("{words} not drawn"))
            };
            let pin = at(if pinned { "Pinned" } else { "Pin" });
            (
                at("Pop out").x0 - pin.x1,
                at("Auto").x0 - at("Light mode").x1,
                at("Open page").x0 - at("Auto").x1,
            )
        };
        for pinned in [false, true] {
            let (pop, mode_to_auto, auto_to_page) = gaps(pinned);
            println!("pinned={pinned}: Pin to Pop out {pop:.1}px, top links {mode_to_auto:.1}px and {auto_to_page:.1}px");
            for top in [mode_to_auto, auto_to_page] {
                assert!(
                    (pop - top).abs() <= 2.5,
                    "Pin to Pop out is {pop:.1}px, the top links {top:.1}px (pinned={pinned})"
                );
            }
        }
    }

    /// Presses and hovers at the left edge, middle and right edge of every control, at three display scalings: each
    /// must be that control and nothing else, and the words drawn for it must lie inside its rectangle.
    #[test]
    fn every_control_answers_where_it_is_drawn() {
        let _look = LOOK.lock().unwrap_or_else(|e| e.into_inner());
        let _ = gdi::start();
        // A choice has been made, so the "Auto" link is there too.
        gdi::set_theme("dark");
        let tasks: Vec<Value> = (0..3)
            .map(|i| json!({"key": format!("k{i}"), "title": long_name(), "state": "active", "colour": 255}))
            .collect();
        let mut main_overview = state(json!({"tasks": tasks, "sessions": []}), 0, false, false, "");
        main_overview.mouse = None;
        let cases = [
            ("main window with tasks", main_overview),
            (
                "task window",
                state(
                    json!({}),
                    0,
                    true,
                    true,
                    "Version 0.9.1 is available. Press to update.",
                ),
            ),
            ("plain main window", state(json!({}), 2, false, false, "")),
            ("adapters", state(json!({}), ADAPTERS, false, false, "")),
        ];
        for k in [1.0f32, 1.25, 1.5] {
            for (name, base) in &cases {
                let c = Canvas::recording(W, H, k);
                draw(&c, base);
                let texts = c.texts();
                for (control, r) in controls(base) {
                    let mid = r.1 + r.3 / 2.0;
                    // What the window turns a pixel position back into, as it does for a real click.
                    let logical = |x: f32| ((x * k).round()) / k;
                    for x in [r.0 + 1.5, r.0 + r.2 / 2.0, r.0 + r.2 - 1.5] {
                        let at = (logical(x), logical(mid));
                        assert_eq!(
                            control_at(base, at),
                            Some(control),
                            "{name} at {k}x: a press at {at:?} is not {control:?}"
                        );
                        let mut hover = state(
                            base.view.clone(),
                            base.tab,
                            base.task.is_some(),
                            base.pinned,
                            &base.update,
                        );
                        hover.mouse = Some(at);
                        assert!(
                            hovered(&hover, control),
                            "{name} at {k}x: hover at {at:?} is not {control:?}"
                        );
                    }
                    let words: Option<Vec<String>> = match control {
                        Control::OpenPage => Some(vec!["Open page".into()]),
                        Control::Theme => Some(vec!["Dark mode".into(), "Light mode".into()]),
                        Control::ThemeAuto => Some(vec!["Auto".into()]),
                        Control::Tab(i) => Some(vec![TABS[i].to_lowercase()]),
                        Control::Pin => Some(vec!["Pin".into(), "Pinned".into()]),
                        Control::PopOut => Some(vec!["Pop out".into()]),
                        Control::Button(i) => Some(match BUTTONS[i].0 {
                            "Stop Spine" => vec!["Hold to stop".into(), "Start Spine".into()],
                            "Open log" => vec!["Open log".into(), "Open folder".into()],
                            other => vec![other.to_string()],
                        }),
                        _ => None,
                    };
                    if let Some(words) = words {
                        let drawn = texts.iter().find(|t| words.contains(&t.words));
                        let t = drawn.unwrap_or_else(|| {
                            panic!("{name} at {k}x: nothing drawn for {control:?}")
                        });
                        assert!(
                            t.x0 >= r.0 - 1.0 && t.x1 <= r.0 + r.2 + 1.0 && t.y >= r.1 && t.y <= r.1 + r.3,
                            "{name} at {k}x: {:?} is drawn at {:.0}..{:.0},{:.0} but {control:?} answers in {r:?}",
                            t.words, t.x0, t.x1, t.y
                        );
                    }
                }
            }
        }
    }
}
