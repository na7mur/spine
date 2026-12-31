// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Spine: a tiny local service (127.0.0.1 only) that watches builds and tests.
//!
//! `spine` opens the window; `--background` runs without one (with `--unless-stopped`: not after a Stop); `--stop` ends it.
//! GET /status  /runs  /errors/latest  /slow  /view  /events (SSE)  /health  /  (the page)
#![windows_subsystem = "windows"]

mod adapters;
mod claude;
mod control;
mod guard;
mod jobs;
mod mcp;
mod procs;
mod service;
mod tasks;
mod window;
mod worktrees;

use monitor_core::text::{self, now};
use monitor_core::{re, win};
use serde_json::json;
use service::{Monitor, Paths, Shared};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PAGE: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/ui.html"));
static OPEN: AtomicUsize = AtomicUsize::new(0);
/// Connections that stay open on purpose (the live stream and waits), counted apart from the rest.
static HELD: AtomicUsize = AtomicUsize::new(0);
/// Connections the program serves in all; the last few are kept for /health and /quit only.
const MAX_OPEN: usize = 48;
const NORMAL_OPEN: usize = 32;
/// Streams and waits at once: more than any person or tool needs, and never enough to fill the places for the rest.
const MAX_HELD: usize = 16;
/// The whole request has to arrive within this, however slowly it is sent.
const READ_SECONDS: u64 = 5;
const PRIORITY_READ_MS: u64 = 300;

/// Reads with one deadline for the whole request: a client that sends a byte every few seconds, which would keep an
/// ordinary read timeout restarting for ever, is cut off when the time is up.
struct Deadline<R> {
    inner: R,
    until: Instant,
}

impl Deadline<std::io::Take<TcpStream>> {
    fn new(inner: std::io::Take<TcpStream>, within: Duration) -> Self {
        Deadline {
            inner,
            until: Instant::now() + within,
        }
    }
}

impl Read for Deadline<std::io::Take<TcpStream>> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.inner.get_ref().set_read_timeout(Some(left))?;
        self.inner.read(buf)
    }
}

/// A place among the few long-lived connections; None when they are all taken.
struct Held;

impl Held {
    fn take() -> Option<Held> {
        if HELD.fetch_add(1, Ordering::SeqCst) >= MAX_HELD {
            HELD.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Held)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What answers on a port, if it is another copy of this program.
fn ours(port: u16) -> bool {
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = TcpStream::connect_timeout(&address, Duration::from_millis(500)) else {
        return false;
    };
    // A monitor busy for a moment is still the monitor.
    let _ = s.set_read_timeout(Some(Duration::from_secs(6)));
    if write!(s, "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = s.take(2000).read_to_string(&mut answer);
    answer.contains(r#""app":"spine""#)
}

/// An update moves the program it replaces aside as spine.exe.TIME.old, because a copy that is running cannot be deleted.
/// Once nothing runs from one, it is of no use: remove what can be removed (one still in use simply stays).
fn remove_old_copies(folder: &std::path::Path) {
    let Ok(list) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in list.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("spine.exe.") && name.ends_with(".old") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Takes the data folder for this monitor, and keeps it until the process ends.  False when another monitor has it.
fn own_data_folder(data: &std::path::Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .share_mode(0)
        .open(data.join("monitor.lock"))
    {
        Ok(file) => {
            std::mem::forget(file);
            true
        }
        // 32: another process has it open.  Any other failure must not stop the monitor.
        Err(e) => e.raw_os_error() != Some(32),
    }
}

/// "port" in config.json, else 8765.
fn configured_port(data: &std::path::Path) -> u16 {
    monitor_core::history::read_text(&data.join("config.json"))
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["port"].as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p > 0)
        .unwrap_or(8765)
}

/// Where history, logs and settings live: SPINE_DATA, else %LOCALAPPDATA%\Spine.
fn data_folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("SPINE_DATA") {
        return PathBuf::from(dir);
    }
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Spine")
}

/// Spine's own window, in a process of its own so that closing it frees what it used.
fn open_window() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = Command::new(exe).arg("--window").spawn();
    }
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Another website must not show Spine's page in a frame (to trick a click on Stop) or put it in a form or base tag.
const NO_FRAMING: &str = "X-Frame-Options: DENY\r\nContent-Security-Policy: frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\nX-Content-Type-Options: nosniff\r\n";

fn reply(stream: &mut TcpStream, code: &str, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{NO_FRAMING}Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)
}

fn events(stream: &mut TcpStream, shared: &Shared) -> std::io::Result<()> {
    let Some(_place) = Held::take() else {
        return reply(stream, "503 Service Unavailable", "text/plain", b"busy");
    };
    stream.write_all(
        format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\n{NO_FRAMING}Connection: close\r\n\r\n")
            .as_bytes(),
    )?;
    let mut seen = u64::MAX;
    loop {
        let version = shared.wait(seen);
        let text = if version != seen {
            let status = text::hide_secrets_in(shared.lock().status());
            format!("data: {status}\n\n")
        } else {
            ": alive\n\n".to_string()
        };
        seen = version;
        stream.write_all(text.as_bytes())?;
        stream.flush()?;
    }
}

/// "a=1&b=two%20words" as pairs, decoded.  The routes that take several values use this one.
fn params(query: &str) -> std::collections::HashMap<String, String> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (decode(k), decode(&v.replace('+', " "))))
        .collect()
}

/// The routes that start or end something.  They need the control token as well as the usual checks.
fn needs_token(method: &str, path: &str) -> bool {
    method == "POST" && matches!(path, "/run/start" | "/run/stop" | "/label" | "/window")
}

fn serve(
    mut stream: TcpStream,
    shared: &Shared,
    port: u16,
    started: f64,
    token: &str,
    data: &std::path::Path,
    priority: bool,
) -> std::io::Result<()> {
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    let copy = stream.try_clone()?;
    not_inherited(&copy);
    let within = if priority {
        Duration::from_millis(PRIORITY_READ_MS)
    } else {
        Duration::from_secs(READ_SECONDS)
    };
    let mut reader = BufReader::new(Deadline::new(copy.take(16_384), within));
    let mut request = String::new();
    reader.read_line(&mut request)?;
    let (mut host, mut marked, mut given) = (String::new(), false, String::new());
    let (mut hosts, mut complete, mut foreign, mut elsewhere) = (0, false, false, false);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.trim().is_empty() {
            complete = true;
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "host" => {
                    hosts += 1;
                    host = value.trim().to_string();
                }
                // A browser names the page asking; only our own page may.
                "origin" => {
                    let origin = value.trim();
                    foreign |= origin != format!("http://127.0.0.1:{port}")
                        && origin != format!("http://localhost:{port}");
                }
                // A browser says where a request comes from: only Spine's own page, or a person typing the address.
                "sec-fetch-site" => {
                    elsewhere = !matches!(value.trim(), "same-origin" | "none");
                }
                "x-monitor" => marked = !value.trim().is_empty(),
                "x-spine-control" => given = value.trim().to_string(),
                _ => {}
            }
        }
    }
    if reader.get_ref().inner.limit() == 0 {
        // The request ran into the size cap: say so, rather than a "no" that looks like a missing token.
        return reply(
            &mut stream,
            "413 Payload Too Large",
            "text/plain",
            b"too long",
        );
    }
    let mut words = request.split_whitespace();
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    // Only this PC, by this name: stops another website from reading the API through DNS tricks.
    let ours = host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}");
    // Following a link to the page is fine (it cannot be framed); anything else from another site is not.
    foreign |= elsewhere && !(method == "GET" && target == "/");
    if !complete
        || hosts != 1
        || foreign
        || !ours
        || ((method == "POST" || target.starts_with("/task")) && !marked)
    {
        return reply(&mut stream, "403 Forbidden", "text/plain", b"no");
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    // The last places are for asking whether Spine is up, and for stopping it, when everything else is crowded.
    if priority && !matches!(path, "/health" | "/quit") {
        return reply(
            &mut stream,
            "503 Service Unavailable",
            "text/plain",
            b"busy",
        );
    }
    if needs_token(method, path) && (token.is_empty() || !control::same(&given, token)) {
        return reply(&mut stream, "403 Forbidden", "text/plain", b"no");
    }
    let value = decode(query.split_once('=').map_or("", |q| q.1));
    let body = match (method, path) {
        ("GET", "/") => {
            return reply(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                PAGE.as_bytes(),
            )
        }
        ("GET", "/events") => return events(&mut stream, shared),
        ("GET", "/status") => shared.lock().status(),
        ("GET", "/runs") => shared.lock().runs_list(),
        ("GET", "/errors/latest") => shared.lock().latest_error(),
        ("GET", "/slow") => shared.lock().slow(),
        ("GET", "/view") => with_theme(shared.lock().view(&value), data),
        ("GET", "/task") => with_theme(shared.lock().task_view(&value), data),
        ("POST", "/theme") => {
            let mode = params(query).remove("mode").unwrap_or_default();
            json!({"ok": save_theme(data, &mode), "theme": saved_theme(data)})
        }
        ("POST", "/task/done") => {
            shared.lock().windows.ended(&value);
            json!({"ok": true})
        }
        ("GET", "/health") => {
            json!({"ok": true, "app": "spine", "version": env!("CARGO_PKG_VERSION"), "uptime": text::round(now() - started),
                   "control": control::LEVEL, "control_min": control::MIN_LEVEL, "caps": control::CAPS, "runs": shared.try_lock().map(|m| m.control.live(now()).len())})
        }
        ("GET", "/help") => json!({
            "GET /status": "state, step, percent, seconds left, alerts, this run's problems",
            "GET /errors/latest": "last failure: reason, next step, key lines, log path",
            "GET /runs": "recent runs", "GET /slow": "what is slow now and usual step times",
            "GET /view?run=ID": "everything the window shows", "GET /events": "live stream of /status",
            "GET /health": "is it up",
            "wrap any command": "python check.py run --in FOLDER -- COMMAND",
        }),
        ("POST", "/quit") => {
            // Stopped on purpose: open windows must not start it again.
            // Without the monitor's lock: a stop must never wait for a busy look at the disk.
            let _ = std::fs::write(data.join("stopped"), "");
            // Whether or not the caller is still listening, the stop happens.
            let _ = reply(&mut stream, "200 OK", "application/json", b"{\"ok\":true}");
            std::process::exit(0);
        }
        ("GET", "/run") => {
            let hex = params(query).remove("run").unwrap_or_default();
            shared.lock().run_brief(&hex)
        }
        ("GET", "/tasks") => shared.lock().control_tasks(),
        ("GET", "/wait") => {
            let Some(_place) = Held::take() else {
                return reply(
                    &mut stream,
                    "503 Service Unavailable",
                    "text/plain",
                    b"busy",
                );
            };
            wait_for_run(shared, &params(query))
        }
        ("POST", "/run/start") => control::start_run(shared, port, &params(query)),
        ("POST", "/run/stop") => {
            let hex = params(query).remove("run").unwrap_or_default();
            // Deciding and noting happen under the lock; ending the processes, which takes a moment, does not.
            let step = shared.lock().control.begin_stop(&hex, now());
            let said = match step {
                control::Stop::Said(said) => said,
                control::Stop::End(entry) => {
                    let gone = control::end_and_check(&entry, now());
                    let mut monitor = shared.lock();
                    let said = monitor.control.finish_stop(&hex, gone);
                    monitor.settle_cancelled();
                    said
                }
            };
            shared.push();
            json!({"ok": said != "unknown", "run": hex, "result": said})
        }
        ("POST", "/label") => {
            let p = params(query);
            let (hex, name) = (
                p.get("run").cloned().unwrap_or_default(),
                control::plain_title(
                    p.get("title").map_or("", String::as_str),
                    p.get("job").map_or("", String::as_str),
                ),
            );
            let fine = control::valid_id(&hex)
                && !name.is_empty()
                && shared.lock().control.entry(&hex).is_some();
            if fine {
                shared.lock().control.labels.insert(hex.clone(), name);
                shared.push();
            }
            json!({"ok": fine, "run": hex})
        }
        ("POST", "/window") => {
            let p = params(query);
            let (action, target) = (
                p.get("action").map_or("", String::as_str),
                p.get("target").map_or("", String::as_str),
            );
            if target == "main" {
                main_window(action)
            } else {
                shared.lock().window_action(action, target)
            }
        }
        ("POST", "/open") => {
            open_window();
            json!({"ok": true})
        }
        ("POST", "/session") => {
            let ok = shared.lock().jobs.seen(&value, now());
            json!({"ok": ok})
        }
        ("POST", "/job") => {
            let ok = shared.lock().jobs.report(&value, now());
            shared.push();
            json!({"ok": ok})
        }
        ("POST", "/open/log") => json!({"ok": shared.lock().open_file("log", &value)}),
        ("POST", "/open/slow") => json!({"ok": shared.lock().open_file("slow", &value)}),
        ("POST", "/github") if re!(r"^\d*$").is_match(&value) => {
            shared.lock().follow(&value);
            shared.push();
            json!({"ok": true})
        }
        ("POST", _) => json!({"ok": false}),
        _ => return reply(&mut stream, "404 Not Found", "text/plain", b"not found"),
    };
    reply(
        &mut stream,
        "200 OK",
        "application/json",
        text::hide_secrets_in(body).to_string().as_bytes(),
    )
}

/// The look the person chose for every Spine window and the web page: "light", "dark", or "auto" (follow Windows).
fn saved_theme(data: &std::path::Path) -> &'static str {
    let v: serde_json::Value = std::fs::read_to_string(data.join("window-theme.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    match v["theme"].as_str() {
        Some("light") => "light",
        Some("dark") => "dark",
        _ => "auto",
    }
}

fn save_theme(data: &std::path::Path, mode: &str) -> bool {
    match mode {
        "light" | "dark" => std::fs::write(
            data.join("window-theme.json"),
            json!({"theme": mode}).to_string(),
        )
        .is_ok(),
        // Back to following Windows: no file at all, as before anyone chose.
        "auto" => {
            let _ = std::fs::remove_file(data.join("window-theme.json"));
            true
        }
        _ => false,
    }
}

fn with_theme(mut view: serde_json::Value, data: &std::path::Path) -> serde_json::Value {
    view["theme"] = json!(saved_theme(data));
    view
}

/// A program started while a request is open (a notification, a window, a run) must not keep that connection open
/// after the answer is sent: the caller would wait for it to end, and be cut off when it does.
fn not_inherited(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "kernel32")]
    extern "system" {
        fn SetHandleInformation(handle: isize, mask: u32, flags: u32) -> i32;
    }
    // SAFETY: the handle is this stream's own socket; only its "inherit" flag (1) is cleared.
    unsafe { SetHandleInformation(stream.as_raw_socket() as isize, 1, 0) };
}

/// The window of Spine itself: opened if it is not up, brought forward or closed.
fn main_window(action: &str) -> serde_json::Value {
    use monitor_core::gdi;
    match action {
        "open" if gdi::raise_quietly("SpineWindow", &gdi::Title::Exact("Spine")) => {
            json!({"ok": true, "window": "already"})
        }
        "open" => {
            open_window();
            json!({"ok": true, "window": "opened"})
        }
        "focus" => {
            let up = gdi::raise_quietly("SpineWindow", &gdi::Title::Exact("Spine"));
            json!({"ok": up, "window": if up { "raised" } else { "none" }})
        }
        "close" => {
            let up = gdi::close_titled("SpineWindow", &gdi::Title::Exact("Spine"));
            json!({"ok": true, "window": if up { "closed" } else { "none" }})
        }
        _ => json!({"ok": false, "why": "bad_action"}),
    }
}

/// Runs whose first error a wait has already woken for: that happens once, so a second wait goes on to the end.
static TOLD_ERROR: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Notes that the first error of `run` has been reported; true when it had not been before.
fn tell_error_once(run: &str) -> bool {
    let mut told = TOLD_ERROR.lock().unwrap_or_else(|e| e.into_inner());
    if told.iter().any(|r| r == run) {
        return false;
    }
    if told.len() >= 200 {
        told.remove(0);
    }
    told.push(run.to_string());
    true
}

/// Holds the request until the run ends, shows its first error or stalls, or the time is up: one call, no polling.
/// `until=end` ignores errors and stalls.  The first error wakes a wait once; asking again waits for what is new.
fn wait_for_run(
    shared: &Shared,
    p: &std::collections::HashMap<String, String>,
) -> serde_json::Value {
    let hex = p.get("run").cloned().unwrap_or_default();
    let seconds = p
        .get("seconds")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| s.is_finite())
        .unwrap_or(30.0)
        .clamp(1.0, 540.0);
    let only_end = p.get("until").is_some_and(|u| u == "end");
    let end = now() + seconds;
    let (mut seen, mut before) = (shared.version(), None);
    loop {
        let mut brief = shared.lock().run_brief(&hex);
        let state = brief["state"].as_str().unwrap_or("").to_string();
        let stalls: Vec<String> = brief["stalls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s.as_str().map(str::to_string))
            .filter(|k| ["hung", "slow", "ram"].contains(&k.as_str()))
            .collect();
        let before_stalls = before.get_or_insert_with(|| stalls.clone()).clone();
        let waiting = state == "running" || state == "starting";
        let why = if !waiting {
            Some("end")
        } else if !only_end && !brief["first_error"].is_null() && tell_error_once(&hex) {
            Some("error")
        } else if !only_end && stalls.iter().any(|s| !before_stalls.contains(s)) {
            Some("stall")
        } else if now() >= end {
            Some("timeout")
        } else {
            None
        };
        if let Some(why) = why {
            brief["woke"] = json!(why);
            return brief;
        }
        let left = (end - now()).clamp(0.05, 5.0);
        seen = shared.wait_for(seen, Duration::from_secs_f64(left));
    }
}

/// Where the output of a command-line action goes: a program with no console has to attach to the one that started it.
fn say(text: &str) {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(pid: u32) -> i32;
        fn GetStdHandle(which: u32) -> isize;
    }
    // SAFETY: plain calls with no pointers; ATTACH_PARENT_PROCESS and STD_OUTPUT_HANDLE.
    let redirected = unsafe { GetStdHandle(0xFFFF_FFF5) };
    if redirected > 0 {
        println!("{text}");
        return;
    }
    // SAFETY: as above.
    unsafe { AttachConsole(0xFFFF_FFFF) };
    if let Ok(mut console) = std::fs::OpenOptions::new().write(true).open("CONOUT$") {
        let _ = writeln!(console, "{text}");
    }
}

/// Once a minute after starting and then daily, lets update.ps1 look for a newer version.  Only an installed copy
/// does this (the installer's uninstaller sits beside it), and never while a build is being watched.
fn update_loop(shared: &Shared) {
    let Some(folder) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    else {
        return;
    };
    let script = folder.join("update.ps1");
    if !folder.join("unins000.exe").exists() || !script.exists() {
        return;
    }
    let mut wait = 60;
    loop {
        std::thread::sleep(Duration::from_secs(wait));
        if shared.lock().busy() {
            wait = 600;
            continue;
        }
        let silent = shared.lock().config.silent_updates;
        let mut command = Command::new("powershell");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .args(["-Current", env!("CARGO_PKG_VERSION")])
            // A PowerShell 7 parent's module list breaks Windows PowerShell: let it use its own.
            .env_remove("PSModulePath")
            .creation_flags(0x0800_0000);
        if !silent {
            command.arg("-CheckOnly");
        } else {
            // Downloading takes minutes: a build may have started by then.  Fetch first, look again, then install.
            command.arg("-DownloadOnly");
        }
        if silent {
            let fetched = command.output().ok().is_some_and(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| l.trim().ends_with("is downloaded and checked."))
            });
            if fetched {
                if shared.lock().busy() {
                    wait = 600; // the installer stays where it is; the next look finds it ready
                    continue;
                }
                let mut install = Command::new("powershell");
                install
                    .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                    .arg(&script)
                    .args(["-Current", env!("CARGO_PKG_VERSION")])
                    .env_remove("PSModulePath")
                    .creation_flags(0x0800_0000);
                let _ = install.output();
            }
            wait = 4 * 3600;
            continue;
        }
        if let Ok(done) = command.output() {
            let said = String::from_utf8_lossy(&done.stdout);
            let found = said
                .lines()
                .map(str::trim)
                .find(|l| l.ends_with("is available."));
            if let Some(found) = found.filter(|_| !silent) {
                let found = found.to_string();
                let new = shared.lock().update.replace(found.clone()) != Some(found.clone());
                if new {
                    service::toast(
                        "Spine update",
                        &format!("{found} Open Spine to install it."),
                    );
                    shared.push();
                }
            }
        }
        wait = 4 * 3600;
    }
}

/// Reads a made-up failing log and checks the answer: a quick "is this build of the monitor sane".
fn self_test() -> bool {
    let history = monitor_core::history::History::default();
    let mut run = monitor_core::run::Run::new(std::path::Path::new("self-test.log"), Some(now()));
    for line in [
        "[check] run: demo",
        "src/a.ts(1,1): error TS2322: wrong type",
        "[check] exit 1",
    ] {
        run.feed(&history, line, false, now());
    }
    run.state == monitor_core::run::State::Stopped
        && run.failed_step() == "demo"
        && run.diagnose().0.contains("TS2322")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wanted = |flag: &str| args.iter().any(|a| a == flag);
    if wanted("--self-test") {
        std::process::exit(if self_test() { 0 } else { 1 });
    }
    // Spine's own Stop of a run starts this, to ask the run's wrapper to end (see control::end_and_check).
    if let Some(pid) = args
        .iter()
        .position(|a| a == "--break")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok())
    {
        std::process::exit(if control::send_break(pid) { 0 } else { 1 });
    }
    if wanted("--version") {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return;
    }
    // The list of folders Claude may start runs in is changed here, by a person, and nowhere else.
    let after = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    if wanted("--allowed") {
        say(&control::list_allowed(&data_folder()));
        return;
    }
    if wanted("--trust") {
        let result = match after("--trust") {
            Some(folder) => control::trust(&data_folder(), folder),
            None => Err("Usage: spine --trust \"C:\\your\\project\"".to_string()),
        };
        say(&result.unwrap_or_else(|e| e));
        return;
    }
    for (flag, adding) in [("--allow", true), ("--disallow", false)] {
        if wanted(flag) {
            let given = after("--worktrees");
            let result = match after(flag) {
                Some(_)
                    if adding
                        && wanted("--worktrees")
                        && given.is_none_or(|g| g.starts_with("--")) =>
                {
                    Err(
                        "--worktrees needs the folder that holds the project's git worktrees."
                            .to_string(),
                    )
                }
                Some(folder) if adding => control::allow(
                    &data_folder(),
                    folder,
                    wanted("--any-command"),
                    given.map(String::as_str),
                ),
                Some(folder) => control::disallow(&data_folder(), folder),
                None => Err(format!("Usage: spine {flag} \"C:\\your\\project\"")),
            };
            say(&result.unwrap_or_else(|e| e));
            return;
        }
    }
    if wanted("--adapters") {
        say(&adapters::printed(&data_folder()));
        return;
    }
    if wanted("--save-adapter") {
        // A flag with nothing after it must not take the next flag for its words.
        let word = |flag: &str| {
            after(flag)
                .filter(|w| !w.starts_with("--"))
                .map_or("", String::as_str)
        };
        let result = adapters::save(
            &data_folder(),
            word("--save-adapter"),
            word("--program"),
            word("--for"),
            word("--project"),
        );
        let failed = result.is_err();
        say(&result.unwrap_or_else(|e| e));
        std::process::exit(i32::from(failed));
    }
    if wanted("--connect-claude") || wanted("--disconnect-claude") {
        let here = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_default();
        std::process::exit(i32::from(!claude::connect(
            &here,
            wanted("--disconnect-claude"),
        )));
    }
    if wanted("--forget-access") {
        let ok = control::forget_access(&data_folder());
        if let Err(why) = &ok {
            eprintln!("{why}");
        }
        std::process::exit(i32::from(ok.is_err()));
    }
    if wanted("--mcp") {
        mcp::serve(data_folder());
        return;
    }
    // The guard beside a monitor: starts Spine again if that monitor ends by itself (see guard.rs).
    if wanted("--guard") {
        if let Some(pid) = after("--guard").and_then(|p| p.parse::<u32>().ok()) {
            guard::watch(pid, &data_folder());
        }
        return;
    }
    if wanted("--window") {
        let task = args
            .iter()
            .position(|a| a == "--task")
            .and_then(|i| args.get(i + 1))
            .cloned();
        let place = after("--place").and_then(|p| p.parse().ok()).unwrap_or(0);
        let name = after("--name").cloned();
        window::run(
            data_folder(),
            wanted("--new"),
            task.map(|t| (t, place, name)),
        );
        return;
    }
    win::lower_priority();
    let data = data_folder();
    // Port 0 would mean "any" to the system and publish a number nothing listens on: not a choice.
    let fixed: Option<u16> = std::env::var("SPINE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .filter(|p| *p > 0);
    let first = fixed.unwrap_or_else(|| configured_port(&data));
    // The "port" file says where the running copy is, for check.py, mcp_server.py and the next start.
    let saved = std::fs::read_to_string(data.join("port"))
        .ok()
        .and_then(|p| p.trim().parse::<u16>().ok());
    let find = || match fixed {
        Some(port) => ours(port).then_some(port),
        None => saved.into_iter().chain([first]).find(|&p| ours(p)),
    };
    let mut running = find();
    if wanted("--stop") {
        // One look that finds nothing may only have caught it busy.
        for _ in 0..2 {
            if running.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(700));
            running = find();
        }
        if let Some(port) = running {
            if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
                let _ = write!(
                    s,
                    "POST /quit HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Monitor: 1\r\n\r\n"
                );
                let _ = s.read(&mut [0; 64]);
            }
        }
        // The windows go after the monitor: one closing while it still runs would count as closed by the user.
        // A side copy on a chosen port must not close the everyday windows.
        if fixed.is_none() {
            monitor_core::gdi::shut("SpineWindow");
        }
        return;
    }
    if running.is_some() {
        if !wanted("--background") {
            open_window();
        }
        return;
    }
    // Started because something found no Spine, not because anybody asked for it: a Stop that came first counts.
    let unwanted = || wanted("--unless-stopped") && data.join("stopped").exists();
    if unwanted() {
        return;
    }
    // Two started at the same moment must not become two monitors: the second waits for the first and uses it.
    if fixed.is_none() && !monitor_core::gdi::first("Local\\SpineMonitor") {
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(100));
            let saved = std::fs::read_to_string(data.join("port"))
                .ok()
                .and_then(|p| p.trim().parse().ok());
            if saved.is_some_and(ours) {
                if !wanted("--background") {
                    open_window();
                }
                break;
            }
        }
        return;
    }
    // Something else may hold the port: take the next free one, unless the user chose it.
    let last = if fixed.is_some() {
        first
    } else {
        first.saturating_add(10)
    };
    let found =
        (first..=last).find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (l, p)));
    let Some((listener, port)) = found else {
        std::process::exit(1)
    };
    let _ = std::fs::create_dir_all(&data);
    // One monitor to a data folder, whatever port or session it is in: two would write the same files.
    if !own_data_folder(&data) {
        std::process::exit(0);
    }
    // Asked again now that the last monitor is surely gone: it wrote its mark before it ended.
    if unwanted() {
        return;
    }
    let _ = std::fs::write(data.join("port"), port.to_string());
    let _ = std::fs::remove_file(data.join("stopped"));
    let log = data.join("service.log");
    let _ = std::fs::create_dir_all(&data);
    // Never die silently, and never put a crash box on the screen.
    std::panic::set_hook(Box::new(move |info| {
        if std::fs::metadata(&log).is_ok_and(|m| m.len() > 200_000) {
            let _ = std::fs::remove_file(&log);
        }
        monitor_core::incidents::append(&log, &format!("{} {info}\n", text::stamp_minute(now())));
    }));
    let demo = std::env::var("SPINE_DEMO").is_ok_and(|v| !v.is_empty());
    let mut monitor = Monitor::new(Paths { data }, !wanted("--quiet"), demo);
    // Never from a test or a side copy on a chosen port: those must not put windows on the screen.
    monitor.auto_windows = !demo && !wanted("--quiet") && fixed.is_none();
    let shared = Shared::new(monitor);
    let worker = Arc::clone(&shared);
    std::thread::spawn(move || service::run_loop(worker));
    if !demo {
        let follower = Arc::clone(&shared);
        std::thread::spawn(move || service::github_loop(follower));
    }
    if !wanted("--background") {
        open_window();
    }
    let updates = Arc::clone(&shared);
    if !demo {
        std::thread::spawn(move || update_loop(&updates));
    }
    if let Some(folder) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        std::thread::spawn(move || remove_old_copies(&folder));
    }
    // Never from a test or a side copy on a chosen port, unless asked to (SPINE_GUARD=1, for the guard's own test).
    let guard_wanted = !demo
        && (fixed.is_none() || std::env::var("SPINE_GUARD").is_ok_and(|v| v == "1"))
        && std::env::var("SPINE_NO_GUARD").is_err();
    if guard_wanted {
        guard::start(std::process::id());
    }
    let started = now();
    let data_folder_shared = Arc::new(shared.lock().paths.data.clone());
    let token = Arc::new(control::write_token(&data_folder_shared));
    for stream in listener.incoming().flatten() {
        not_inherited(&stream);
        let open = OPEN.fetch_add(1, Ordering::SeqCst);
        if open >= MAX_OPEN {
            OPEN.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let priority = open >= NORMAL_OPEN;
        let shared = Arc::clone(&shared);
        let token = Arc::clone(&token);
        let data = Arc::clone(&data_folder_shared);
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                serve(stream, &shared, port, started, &token, &data, priority)
            }));
            OPEN.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_that_sends_a_byte_now_and_then_is_cut_off_at_the_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(address).unwrap();
            for _ in 0..40 {
                if s.write_all(b"x").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let (conn, _) = listener.accept().unwrap();
        let began = Instant::now();
        let mut reader =
            BufReader::new(Deadline::new(conn.take(16_384), Duration::from_millis(500)));
        let mut line = String::new();
        assert!(
            reader.read_line(&mut line).is_err(),
            "no newline ever comes"
        );
        assert!(
            began.elapsed() < Duration::from_millis(1500),
            "took {:?}",
            began.elapsed()
        );
        drop(reader);
        let _ = client.join();
    }

    #[test]
    fn only_a_few_long_connections_are_allowed() {
        let places: Vec<_> = (0..MAX_HELD).map(|_| Held::take().expect("room")).collect();
        assert!(Held::take().is_none(), "the next one is turned away");
        drop(places);
        assert!(Held::take().is_some(), "places come back");
    }

    #[test]
    fn old_copies_left_by_an_update_are_removed_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("spine-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(std::fs::create_dir_all(&dir).is_ok());
        for name in [
            "spine.exe.20261222022229.old",
            "spine.exe.20261222022230-1.old",
            "spine.exe",
            "notes.old",
            "update.ps1",
        ] {
            assert!(std::fs::write(dir.join(name), "x").is_ok());
        }
        remove_old_copies(&dir);
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["notes.old", "spine.exe", "update.ps1"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_data_folder_has_one_monitor() {
        let data = std::env::temp_dir().join(format!("spine-own-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&data).is_ok());
        assert!(own_data_folder(&data));
        assert!(!own_data_folder(&data), "a second one is turned away");
    }
}
