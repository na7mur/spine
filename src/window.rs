// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Spine's own window: a small native view of the running monitor, so no browser is needed.

use monitor_core::gdi::{self, Canvas, HANDLE};
use monitor_core::text::span;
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
const UPDATE: (f32, f32, f32, f32) = (24.0, 610.0, 392.0, 30.0);
const TABS: [&str; 4] = ["Main", "Errors", "Details", "Slow"];
const BUTTONS: [(&str, f32, f32); 3] = [
    ("Open log", 24.0, 124.0),
    ("Copy", 158.0, 124.0),
    ("Stop Spine", 292.0, 124.0),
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
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Where the person last left a task window, kept for the next ones.
fn remember_spot(data: &std::path::Path, (x, y): (i32, i32)) {
    let _ = std::fs::write(
        data.join("window-spot.json"),
        serde_json::json!({"x": x, "y": y}).to_string(),
    );
}

fn saved_spot(data: &std::path::Path) -> Option<(i32, i32)> {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(data.join("window-spot.json")).ok()?).ok()?;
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
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = TcpStream::connect_timeout(&address, Duration::from_millis(400)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Monitor: 1\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    s.take(2_000_000).read_to_string(&mut answer).ok()?;
    answer
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
}

fn view_of(port: u16, chosen: &str) -> Option<Value> {
    let path = format!("/view?run={}", chosen.replace(' ', "%20"));
    ask(port, "GET", &path).and_then(|b| serde_json::from_str(&b).ok())
}

/// What one task's window shows.
fn task_of(port: u16, key: &str, place: i32) -> Option<Value> {
    let path = format!("/task?key={}&place={place}", key.replace(' ', "%20"));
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
                                &format!("/task/done?key={}", key.replace(' ', "%20")),
                            );
                            s.close = true;
                        }
                    }
                    None => s.over = None,
                }
            }
            // The user may have moved on while this was being fetched.
            if let Some(v) = view.filter(|_| s.chosen == chosen) {
                s.view = v;
            }
        });
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn short(words: &str, n: usize) -> String {
    if words.chars().count() <= n {
        words.to_string()
    } else {
        format!("{}\u{2026}", words.chars().take(n - 1).collect::<String>())
    }
}

/// A text page being put together: (text, colour, heading).
#[derive(Default)]
struct Page(Vec<(String, u32, bool)>);

impl Page {
    fn head(&mut self, words: &str) {
        self.0.push((words.to_string(), gdi::TEXT, true));
    }

    /// Long lines wrap rather than vanish.
    fn line(&mut self, words: &str, colour: u32) {
        let chars: Vec<char> = words.trim_end().chars().collect();
        for part in chars.chunks(62).take(4) {
            self.0.push((part.iter().collect(), colour, false));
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
                page.lines(&run["failed_tests"], gdi::RED);
            }
            if any(&run["errors"]["context"]) {
                page.head("First error, with the lines around it");
                page.lines(&run["errors"]["context"], gdi::DIM);
                page.head("All error lines");
                page.lines(&run["errors"]["all"], gdi::DIM);
            } else {
                page.head("No errors in this run");
            }
        }
        2 => {
            page.head("Summaries");
            page.lines(&run["details"]["summaries"], gdi::DIM);
            page.head(&format!(
                "Warning lines: {}",
                run["details"]["warnings"].as_u64().unwrap_or(0)
            ));
            page.lines(&run["details"]["warning_lines"], gdi::AMBER);
            page.head("Skipped");
            page.lines(&run["details"]["skipped"], gdi::DIM);
            if let (Some(cpu), Some(memory)) = (
                s.view["pc"]["cpu"].as_u64(),
                s.view["pc"]["memory"].as_u64(),
            ) {
                page.head(&format!("This PC: processor {cpu}%, memory {memory}%"));
            }
            if let Some(log) = run["log"].as_str() {
                page.head("Log");
                page.line(log, gdi::DIM);
            }
        }
        _ => {
            page.head("Slower than usual");
            if any(&run["slow"]["over"]) {
                page.lines(&run["slow"]["over"], gdi::AMBER);
            } else {
                page.line("Nothing was slower than usual.", gdi::GREEN);
            }
            page.head("Longest steps");
            for x in run["slow"]["longest"].as_array().into_iter().flatten() {
                let took = span(x["seconds"].as_f64().unwrap_or(0.0));
                page.line(
                    &format!("{took}  {}", x["name"].as_str().unwrap_or("")),
                    gdi::DIM,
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
                        gdi::DIM,
                    );
                }
            }
        }
    }
    page.0
}

/// Everything that can be clicked, as (x, y, width, height).  Drawing, the cursor and the hover use the same list.
/// The first three are Web and the history arrows; then the tabs, the row under them, and the bottom buttons.
fn targets() -> Vec<(f32, f32, f32, f32)> {
    let w = W as f32;
    let mut all = vec![
        (w - 160.0, 24.0, 58.0, 24.0),
        (w - 86.0, 22.0, 32.0, 26.0),
        (w - 50.0, 22.0, 32.0, 26.0),
    ];
    all.extend((0..TABS.len()).map(|i| (24.0 + i as f32 * 99.0, 50.0, 95.0, 28.0)));
    all.extend([PICKER, PIN, POPOUT, UPDATE]);
    all.extend(BUTTONS.iter().map(|&(_, x, width)| (x, 566.0, width, 34.0)));
    all
}

const PICKER: (f32, f32, f32, f32) = (24.0, 84.0, 232.0, 26.0);
const PIN: (f32, f32, f32, f32) = (264.0, 84.0, 72.0, 26.0);
const POPOUT: (f32, f32, f32, f32) = (344.0, 84.0, 72.0, 26.0);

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
    (24.0, 114.0 + i as f32 * 28.0, W as f32 - 48.0, 28.0)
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
        targets().into_iter().any(|r| within(m, r))
    }
}

fn hot(s: &State, x: f32, y: f32) -> bool {
    s.mouse.is_some_and(|m| {
        targets()
            .into_iter()
            .any(|r| within((x, y), r) && within(m, r))
    })
}

/// The banner at the top: which session or task this window watches, and which job.
fn banner(s: &State) -> (u32, String) {
    if !s.online {
        return (gdi::LINE, "Spine is not running".to_string());
    }
    let named = |v: &Value| {
        v.as_str()
            .filter(|x| !x.is_empty())
            .unwrap_or("Claude")
            .to_string()
    };
    let task = &s.view["task"];
    if task.is_object() && s.task.is_some() {
        let colour = task["colour"].as_u64().map_or(gdi::BLUE, |x| x as u32);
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
    (gdi::BLUE, words)
}

/// Title, history arrows, tabs and the bottom buttons: the same on every page.
fn frame(c: &Canvas, s: &State) {
    let w = W as f32;
    c.fill(0.0, 0.0, w, H as f32, 0.0, gdi::BG);
    let (band, words) = banner(s);
    c.fill(0.0, 0.0, w, 22.0, 0.0, band);
    // Dark words on a light band, light words on a dark one.
    let (r, g, b) = ((band >> 16) & 255, (band >> 8) & 255, band & 255);
    let ink = if (r * 299 + g * 587 + b * 114) / 1000 > 140 {
        gdi::BG
    } else {
        gdi::TEXT
    };
    c.text((24.0, 11.0), &short(&words, 52), 13.0, ink, true, true);
    c.text((24.0, 36.0), "Spine", 24.0, gdi::TEXT, true, true);
    c.text(
        (90.0, 39.0),
        concat!("v", env!("CARGO_PKG_VERSION"), " \u{b7} by nazmur"),
        13.0,
        gdi::DIM,
        false,
        true,
    );
    for r in targets().into_iter().take(3) {
        if s.mouse.is_some_and(|m| within(m, r)) {
            c.fill(r.0, r.1, r.2, r.3, 8.0, gdi::LINE);
        }
    }
    c.text_right((w - 104.0, 38.0), "Web \u{2197}", 13.0, gdi::DIM);
    c.text((w - 70.0, 36.0), "\u{2039}", 26.0, gdi::TEXT, false, false);
    let newer = if s.chosen.is_empty() {
        gdi::LINE
    } else {
        gdi::TEXT
    };
    c.text((w - 34.0, 36.0), "\u{203a}", 26.0, newer, false, false);
    for (i, name) in TABS.iter().enumerate() {
        let x = 24.0 + i as f32 * 99.0;
        let on = i == s.tab;
        let back = if on {
            gdi::BLUE
        } else if hot(s, x + 1.0, 51.0) {
            gdi::LINE
        } else {
            gdi::CARD
        };
        c.fill(x, 50.0, 95.0, 28.0, 9.0, back);
        c.text(
            (x + 47.5, 64.0),
            name,
            13.0,
            if on { 0x00FF_FFFF } else { gdi::DIM },
            on,
            false,
        );
    }
    let picked = choices(s)
        .into_iter()
        .find(|c| c.0 == s.session)
        .map(|c| c.1);
    let session = if s.task.is_some() {
        "This window follows one task".to_string()
    } else if s.session.is_empty() {
        "Claude session: latest".to_string()
    } else {
        picked.unwrap_or_else(|| "That session has closed".to_string())
    };
    for (r, words, on) in [
        (
            PICKER,
            // A task's window has nothing to pick.
            if s.task.is_some() {
                session.clone()
            } else {
                format!("{} \u{25be}", short(&session, 30))
            },
            s.menu,
        ),
        (PIN, "On top".into(), s.pinned),
        (POPOUT, "Pop out".into(), false),
    ] {
        let over = hot(s, r.0 + 1.0, r.1 + 1.0);
        c.fill(
            r.0,
            r.1,
            r.2,
            r.3,
            8.0,
            if on {
                gdi::BLUE
            } else if over {
                gdi::LINE
            } else {
                gdi::CARD
            },
        );
        c.text(
            (r.0 + r.2 / 2.0, r.1 + 13.0),
            &words,
            12.0,
            if on { 0x00FF_FFFF } else { gdi::TEXT },
            false,
            false,
        );
    }
    let over = hot(s, UPDATE.0 + 1.0, UPDATE.1 + 1.0);
    c.fill(
        UPDATE.0,
        UPDATE.1,
        UPDATE.2,
        UPDATE.3,
        10.0,
        if over { gdi::LINE } else { gdi::CARD },
    );
    let words = if let Some(found) = offered(s) {
        format!("{found} Press to update.")
    } else if s.update.is_empty() {
        concat!(
            "Check for updates \u{b7} you have ",
            env!("CARGO_PKG_VERSION")
        )
        .to_string()
    } else {
        s.update.clone()
    };
    c.text(
        (w / 2.0, 625.0),
        &short(&words, 62),
        13.0,
        gdi::TEXT,
        false,
        false,
    );
    for (label, x, width) in BUTTONS {
        let label = if label == "Stop Spine" && !s.online {
            "Start Spine"
        } else {
            label
        };
        let over = hot(s, x + 1.0, 567.0);
        c.fill(
            x,
            566.0,
            width,
            34.0,
            10.0,
            if over { gdi::LINE } else { gdi::CARD },
        );
        c.outline(
            x,
            566.0,
            width,
            34.0,
            10.0,
            if over { gdi::BLUE } else { gdi::LINE },
        );
        c.text(
            (x + width / 2.0, 583.0),
            label,
            14.0,
            gdi::TEXT,
            false,
            false,
        );
    }
    if !s.said.is_empty() {
        c.text((w / 2.0, 550.0), &s.said, 12.0, gdi::AMBER, false, false);
    } else if !s.chosen.is_empty() {
        let note = "An earlier run. \u{203a} goes back to the newest.";
        c.text((w / 2.0, 550.0), note, 12.0, gdi::DIM, false, false);
    }
}

/// The newer version on offer, as the updater words it, until the user takes it.
fn offered(s: &State) -> Option<String> {
    if s.updating {
        return None;
    }
    let from_monitor = s.view["update"].as_str().filter(|_| s.update.is_empty());
    from_monitor
        .or_else(|| Some(s.update.as_str()).filter(|u| u.ends_with("is available.")))
        .map(str::to_string)
}

/// Everything Claude is doing: one bar for all of it, and a small one for each task.
fn overview(c: &Canvas, tasks: &[Value]) {
    let w = W as f32;
    let shown: Vec<&Value> = tasks.iter().take(3).collect();
    c.fill(
        24.0,
        118.0,
        w - 48.0,
        58.0 + shown.len() as f32 * 20.0,
        14.0,
        gdi::CARD,
    );
    // What is being worked on counts, builds and to-do lists alike; with nothing going, everything does.
    // The bar and the words above it are over the same tasks.
    let active = tasks.iter().filter(|t| t["state"] == "active").count();
    let counted: Vec<&Value> = tasks
        .iter()
        .filter(|t| active == 0 || t["state"] == "active")
        .collect();
    let (mut done, mut total, mut sum) = (0u64, 0u64, 0.0);
    for t in &counted {
        done += t["done"].as_u64().unwrap_or(0);
        total += t["total"].as_u64().unwrap_or(0);
        sum += t["percent"].as_f64().unwrap_or(0.0);
    }
    let percent = (sum / counted.len().max(1) as f64) as f32;
    c.text((42.0, 136.0), "All tasks", 14.0, gdi::TEXT, true, true);
    let words = if total > 0 {
        format!("{active} working \u{b7} {done} of {total} steps")
    } else {
        format!("{active} working")
    };
    c.text_right((w - 42.0, 136.0), &words, 13.0, gdi::DIM);
    bar(c, 150.0, percent, gdi::BLUE);
    for (i, t) in shown.iter().enumerate() {
        let y = 178.0 + i as f32 * 20.0;
        let colour = t["colour"].as_u64().unwrap_or(0) as u32;
        c.fill(42.0, y - 4.0, 8.0, 8.0, 4.0, colour);
        let title = t["title"]
            .as_str()
            .filter(|x| !x.is_empty())
            .unwrap_or("Claude");
        c.text((58.0, y), &short(title, 26), 13.0, gdi::TEXT, false, true);
        let part = t["percent"].as_f64().unwrap_or(0.0) as f32;
        c.fill(250.0, y - 3.0, 100.0, 6.0, 3.0, gdi::TRACK);
        if part > 0.0 {
            let ink = if t["state"] == "failed" {
                gdi::RED
            } else {
                colour
            };
            c.fill(250.0, y - 3.0, part.clamp(6.0, 100.0), 6.0, 3.0, ink);
        }
        let figure = match (t["done"].as_u64(), t["total"].as_u64()) {
            (Some(d), Some(n)) => format!("{d}/{n}"),
            _ => format!("{}%", part.round()),
        };
        c.text_right((w - 42.0, y), &figure, 12.0, gdi::DIM);
    }
}

/// A progress bar with its figure at the end.
fn bar(c: &Canvas, y: f32, percent: f32, colour: u32) {
    let width = W as f32 - 130.0;
    c.fill(42.0, y, width, 10.0, 5.0, gdi::TRACK);
    if percent > 0.0 {
        c.fill(
            42.0,
            y,
            (width * percent / 100.0).max(10.0),
            10.0,
            5.0,
            colour,
        );
    }
    c.text_right(
        (W as f32 - 42.0, y + 5.0),
        &format!("{}%", percent.round()),
        13.0,
        gdi::TEXT,
    );
}

/// Claude's own job, from its to-do list.
fn job_card(c: &Canvas, job: &Value) {
    let w = W as f32;
    let (done, total) = (
        job["done"].as_u64().unwrap_or(0),
        job["total"].as_u64().unwrap_or(0),
    );
    c.fill(24.0, 118.0, w - 48.0, 96.0, 14.0, gdi::CARD);
    let title = format!("Claude \u{b7} {}", job["title"].as_str().unwrap_or(""));
    c.text(
        (42.0, 138.0),
        &short(&title, 30),
        14.0,
        gdi::TEXT,
        true,
        true,
    );
    let left = job["left"]
        .as_f64()
        .map(|l| format!(" \u{b7} about {} left", span(l)))
        .unwrap_or_default();
    c.text_right(
        (w - 42.0, 138.0),
        &format!("{done} of {total}{left}"),
        13.0,
        gdi::DIM,
    );
    let percent = job["percent"].as_f64().unwrap_or(0.0) as f32;
    bar(
        c,
        160.0,
        percent,
        if done == total { gdi::GREEN } else { gdi::BLUE },
    );
    let now = job["current"]
        .as_str()
        .unwrap_or(if done == total { "All done" } else { "" });
    c.text((42.0, 194.0), &short(now, 54), 13.0, gdi::DIM, false, true);
}

/// A to-do list, step by step.
fn steps_of(c: &Canvas, job: &Value, mut y: f32) {
    let steps = job["steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Around the one being worked on, when they do not all fit.
    let now = steps.iter().position(|x| x["state"] == "now").unwrap_or(0);
    let from = now.saturating_sub(4).min(steps.len().saturating_sub(11));
    for item in steps.iter().skip(from).take(11) {
        let kind = item["state"].as_str().unwrap_or("");
        match kind {
            "done" => c.tick_mark(26.0, y, gdi::GREEN),
            "now" => c.fill(28.0, y - 4.0, 8.0, 8.0, 4.0, gdi::BLUE),
            _ => c.fill(28.0, y - 4.0, 8.0, 8.0, 4.0, gdi::LINE),
        }
        let ink = if kind == "todo" { gdi::DIM } else { gdi::TEXT };
        c.text(
            (48.0, y),
            &short(item["name"].as_str().unwrap_or(""), 44),
            14.0,
            ink,
            false,
            true,
        );
        y += 24.0;
    }
}

/// A running build with no time to measure against.
fn unknown(run: &Value) -> bool {
    run["no_estimate"] == true
}

fn main_page(c: &Canvas, s: &State) {
    let w = W as f32;
    let job = job_of(s);
    // A picked session without a to-do list says so, rather than showing another session's.
    let waiting = !s.session.is_empty() && !job.is_object();
    let shows_job = (job.is_object() || waiting) && s.chosen.is_empty() && s.online;
    let tasks = s.view["tasks"].as_array().map_or(0, Vec::len);
    let several =
        s.task.is_none() && s.session.is_empty() && s.chosen.is_empty() && s.online && tasks >= 2;
    if several {
        overview(
            c,
            s.view["tasks"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default(),
        );
    } else if shows_job && job.is_object() {
        job_card(c, job);
    } else if shows_job {
        c.fill(24.0, 118.0, w - 48.0, 96.0, 14.0, gdi::CARD);
        c.text(
            (w / 2.0, 166.0),
            "No to-do list in this session yet.",
            14.0,
            gdi::DIM,
            false,
            false,
        );
    }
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
    let shows_job = shows_job && !all;
    let top = if all {
        186.0 + tasks.len().min(3) as f32 * 20.0
    } else if shows_job {
        224.0
    } else {
        118.0
    };
    let run = &s.view["run"];
    // A task that is not building has no result to show: its to-do list is what is going on.
    if s.online && s.task.is_some() && run.is_null() && job.is_object() {
        return steps_of(c, job, top + 6.0);
    }
    let state = run["state"].as_str().unwrap_or("");
    let (tone, title) = match state {
        _ if !s.online => (gdi::DIM, "Not running"),
        "running" => (gdi::BLUE, "Building"),
        "passed" => (gdi::GREEN, "Passed"),
        "unsure" => (gdi::AMBER, "Not proven"),
        "stopped" => (gdi::RED, "Failed"),
        "ended" => (gdi::AMBER, "Ended"),
        _ => (gdi::DIM, "Idle"),
    };
    c.fill(24.0, top, w - 48.0, 128.0, 14.0, gdi::CARD);
    c.outline(24.0, top, w - 48.0, 128.0, 14.0, tone);
    c.fill(42.0, top + 24.0, 12.0, 12.0, 6.0, tone);
    c.text((64.0, top + 30.0), title, 26.0, gdi::TEXT, true, true);
    let steps = run["steps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let detail = if !s.online {
        "Press Start Spine below.".to_string()
    } else if state == "running" {
        // A command run through check.py has one step, its command: that belongs to Details, not here.
        let step = if run["kind"] == "task" {
            "Running"
        } else {
            run["step"].as_str().unwrap_or("")
        };
        match run["left"].as_f64().filter(|l| *l >= 1.0 && !unknown(run)) {
            Some(left) => format!("{step} \u{b7} {} left", span(left)),
            None => format!(
                "{step} \u{b7} running {}",
                span(run["elapsed"].as_f64().unwrap_or(0.0))
            ),
        }
    } else if state.is_empty() {
        "This window updates when a build or test starts.".to_string()
    } else {
        let project = run["project"]
            .as_str()
            .map(|p| format!("{p} \u{b7} "))
            .unwrap_or_default();
        format!(
            "{project}took {}",
            span(run["elapsed"].as_f64().unwrap_or(0.0))
        )
    };
    c.text(
        (42.0, top + 64.0),
        &short(&detail, 52),
        14.0,
        gdi::DIM,
        false,
        true,
    );
    let percent = match state {
        "running" => run["percent"].as_f64().unwrap_or(0.0),
        "passed" => 100.0,
        "" => 0.0,
        _ => {
            100.0 * steps.iter().filter(|x| x["state"] == "done").count() as f64
                / steps.len().max(1) as f64
        }
    } as f32;
    if !s.online {
        return;
    }
    if state == "running" && unknown(run) && percent <= 0.0 {
        // Nothing to measure against: a block that travels says "working" without claiming a figure.
        let width = w - 84.0;
        let at = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
            % 1600) as f32
            / 1600.0;
        let from = at * (width + 90.0) - 90.0;
        c.fill(42.0, top + 92.0, width, 10.0, 5.0, gdi::TRACK);
        let (left, right) = (from.max(0.0), (from + 90.0).min(width));
        if right - left > 10.0 {
            c.fill(42.0 + left, top + 92.0, right - left, 10.0, 5.0, tone);
        }
    } else {
        bar(c, top + 92.0, percent, tone);
    }

    let mut y = top + 156.0;
    // A run with one step or none would look idle: show what it is writing instead.
    if state == "running" && steps.len() <= 1 {
        let counter = run["counter"].as_str().unwrap_or("");
        if !counter.is_empty() {
            c.text((24.0, y), &short(counter, 52), 16.0, gdi::TEXT, true, true);
            y += 28.0;
        }
        c.text((24.0, y), "Latest output", 12.0, gdi::DIM, false, true);
        y += 20.0;
        let line: Vec<char> = run["last_line"].as_str().unwrap_or("").chars().collect();
        for part in line.chunks(60).take(3) {
            c.text(
                (24.0, y),
                &part.iter().collect::<String>(),
                12.0,
                gdi::TEXT,
                false,
                true,
            );
            y += 18.0;
        }
        let quiet = run["quiet_for"].as_f64().unwrap_or(0.0);
        if quiet >= 30.0 {
            c.text(
                (24.0, y + 8.0),
                &format!("Nothing new written for {}", span(quiet)),
                12.0,
                gdi::AMBER,
                false,
                true,
            );
        }
        return;
    }
    // Instant steps are noise once they are done; the newest rows win.
    let shown: Vec<&Value> = steps
        .iter()
        .filter(|x| x["state"] != "done" || x["seconds"].as_f64().unwrap_or(0.0) >= 1.0)
        .collect();
    let room = if all || shows_job { 4 } else { 9 };
    for item in shown.iter().skip(shown.len().saturating_sub(room)) {
        let kind = item["state"].as_str().unwrap_or("");
        let colour = match kind {
            "done" => gdi::GREEN,
            "now" => gdi::BLUE,
            "failed" => gdi::RED,
            _ => gdi::LINE,
        };
        if kind == "done" {
            c.tick_mark(26.0, y, colour);
        } else {
            c.fill(28.0, y - 4.0, 8.0, 8.0, 4.0, colour);
        }
        let ink = if kind == "todo" { gdi::DIM } else { gdi::TEXT };
        c.text(
            (48.0, y),
            &short(item["name"].as_str().unwrap_or(""), 34),
            14.0,
            ink,
            false,
            true,
        );
        if let Some(seconds) = item["seconds"].as_f64() {
            c.text_right((w - 24.0, y), &span(seconds), 13.0, gdi::DIM);
        }
        y += 24.0;
    }
    if state == "stopped" || state == "unsure" {
        y += 8.0;
        let why = run["diagnosis"]["why"].as_str().unwrap_or("");
        let tone = if state == "unsure" {
            gdi::AMBER
        } else {
            gdi::RED
        };
        if y < 530.0 {
            c.text((24.0, y), &short(why, 58), 14.0, tone, true, true);
        }
    } else if let Some(alert) = s.view["alerts"][0]["text"].as_str() {
        if y < 525.0 {
            c.text(
                (24.0, y + 8.0),
                &short(alert, 58),
                13.0,
                gdi::AMBER,
                false,
                true,
            );
        }
    }
}

fn draw(c: &Canvas, s: &State) {
    frame(c, s);
    if s.menu {
        for (i, (id, label)) in choices(s).into_iter().enumerate() {
            let r = item(i);
            let over = s.mouse.is_some_and(|m| within(m, r));
            c.fill(
                r.0,
                r.1,
                r.2,
                r.3 - 2.0,
                6.0,
                if over { gdi::LINE } else { gdi::CARD },
            );
            if id == s.session {
                c.tick_mark(r.0 + 10.0, r.1 + 13.0, gdi::BLUE);
            }
            c.text(
                (r.0 + 30.0, r.1 + 13.0),
                &short(&label, 48),
                13.0,
                gdi::TEXT,
                false,
                true,
            );
        }
        return;
    }
    if s.tab == 0 {
        return main_page(c, s);
    }
    for (i, (line, colour, heading)) in rows(s).iter().skip(s.scroll).take(ROWS).enumerate() {
        let size = if *heading { 13.0 } else { 12.0 };
        c.text(
            (24.0, 124.0 + i as f32 * 19.0),
            line,
            size,
            *colour,
            *heading,
            true,
        );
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
    let w = W as f32;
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
    } else if (22.0..48.0).contains(&y) {
        if x > w - 52.0 {
            step_history(s, false);
        } else if x > w - 90.0 {
            step_history(s, true);
        } else if x > w - 160.0 {
            // A page from a stopped monitor would be dead: start it first.
            if ask(port, "GET", "/health").is_some() || start_spine(&s.data) {
                browser(self::port(&s.data));
                s.said = "Opened the full page in your browser".into();
            } else {
                s.said = "Spine did not start".into();
            }
        }
    } else if (50.0..78.0).contains(&y) {
        s.tab = (((x - 24.0) / 99.0).max(0.0) as usize).min(TABS.len() - 1);
        s.scroll = 0;
    } else if within(at, PICKER) {
        s.menu = s.task.is_none();
    } else if within(at, PIN) {
        s.pinned = !s.pinned;
        gdi::stay_on_top(window, s.pinned);
    } else if within(at, POPOUT) {
        pop_out();
    } else if within(at, UPDATE) {
        update_button(s);
    } else if (566.0..600.0).contains(&y) {
        match BUTTONS
            .iter()
            .find(|b| x >= b.1 && x <= b.1 + b.2)
            .map(|b| b.0)
        {
            Some("Open log") if s.task.is_some() && s.view["run"].is_null() => {
                s.said = "This task has no log yet".into();
            }
            Some("Open log") => {
                let id = s.view["run"]["id"]
                    .as_str()
                    .unwrap_or("")
                    .replace(' ', "%20");
                let opened = ask(port, "POST", &format!("/open/log?run={id}"))
                    .is_some_and(|b| b.contains("true"));
                s.said = if opened {
                    "Opened in Notepad"
                } else {
                    "That log is gone"
                }
                .into();
            }
            Some("Copy") => {
                let words = s.view["run"]["summary"].as_str().unwrap_or("");
                let done = !words.is_empty() && copy(words);
                s.said = if done {
                    "Copied a summary, ready to paste"
                } else {
                    "Nothing to copy yet"
                }
                .into();
            }
            Some("Stop Spine") if s.online => {
                let _ = ask(port, "POST", "/quit");
                s.online = false;
                s.said = "Spine stopped".into();
            }
            Some("Stop Spine") => {
                s.online = start_spine(&s.data);
                s.said = if s.online {
                    "Spine started"
                } else {
                    "Spine did not start"
                }
                .into();
            }
            _ => {}
        }
    }
}

/// Is something being built or tested right now?
fn busy(data: &std::path::Path) -> bool {
    let status: Value = ask(port(data), "GET", "/status")
        .and_then(|b| serde_json::from_str(&b).ok())
        .unwrap_or_default();
    status["run"]["state"] == "running" || !status["unlogged"].is_null()
}

/// Runs the installed updater and returns the last thing it said.
fn updater(script: &std::path::Path, check_only: bool) -> String {
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .args(["-Current", env!("CARGO_PKG_VERSION"), "-Manual"])
        .env_remove("PSModulePath")
        .creation_flags(0x0800_0000);
    if check_only {
        command.arg("-CheckOnly");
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
            return say_update(updater(&script, true), true);
        }
        if busy(&data) {
            say_update("Installing when the build ends.".into(), false);
            while busy(&data) {
                std::thread::sleep(Duration::from_secs(10));
            }
        }
        say_update("Installing the update\u{2026}".into(), false);
        say_update(updater(&script, false), true);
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
            });
            unsafe {
                gdi::SetTimer(
                    window,
                    1,
                    if moving == Some(true) { 60 } else { 500 },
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
            if let (Some(spot), Some(data)) = (gdi::corner(window), with_state(|s| s.data.clone()))
            {
                remember_spot(&data, spot);
            }
        }
        0x0201 => {
            with_state(|s| {
                let (x, y) = (
                    (lp & 0xFFFF) as i16 as f32 / s.scale,
                    ((lp >> 16) & 0xFFFF) as i16 as f32 / s.scale,
                );
                press(window, s, x, y);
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
                let under = |m: Option<(f32, f32)>| {
                    m.and_then(|m| targets().into_iter().position(|r| within(m, r)))
                };
                let changed = s.menu || under(s.mouse) != under(Some(at));
                s.mouse = Some(at);
                if changed {
                    redraw();
                }
            });
            gdi::watch_leave(window);
        }
        0x02A3 => {
            with_state(|s| s.mouse = None);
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
        // The wheel scrolls the text pages.
        0x020A => {
            let down = ((wp >> 16) as u16 as i16) < 0;
            with_state(|s| {
                let last = rows(s).len().saturating_sub(ROWS);
                s.scroll = if down {
                    (s.scroll + 3).min(last)
                } else {
                    s.scroll.saturating_sub(3)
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
    });
    let spot = place.and_then(|_| saved_spot(&data));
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
