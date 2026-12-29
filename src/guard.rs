// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! The restart-after-crash guard.  Each everyday monitor starts one `spine --guard PID` beside itself.  It does nothing
//! but wait for that one process to end; when it did not end on purpose (nobody pressed Stop, no update or uninstall
//! asked it to quit: those all write the `stopped` mark first), it starts the installed Spine again.
//!
//! It keeps out of the way of everything else:
//! * Stop, an update and an uninstall all end the monitor through `--stop`, which writes the mark before the monitor
//!   exits.  The guard sees the mark and goes away, so it never brings back a program that is being replaced or removed.
//! * It starts `spine.exe` beside itself, never a copy moved aside by an update (`*.old`), and not at all when that file
//!   is gone (uninstalled).
//! * If a monitor is already answering by the time it looks (a window or the connector was quicker), it does nothing.
//! * Three restarts in ten minutes is a crash loop: it writes a line to the service log and gives up.
//! * It never ends any process, and it never touches a run.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const NO_WINDOW: u32 = 0x0800_0000;
const MOST_RESTARTS: usize = 3;
const WITHIN_SECONDS: f64 = 600.0;

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn WaitForSingleObject(handle: isize, milliseconds: u32) -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

/// Waits until the process ends.  False when it could not even be opened (it was already gone, or it is not ours).
fn wait_for_end(pid: u32) -> bool {
    // SYNCHRONIZE
    // SAFETY: plain calls with a number and a handle that is closed again.
    unsafe {
        let handle = OpenProcess(0x0010_0000, 0, pid);
        if handle == 0 {
            return false;
        }
        WaitForSingleObject(handle, u32::MAX);
        CloseHandle(handle);
    }
    true
}

fn seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The Spine to start: `spine.exe` in the folder this one runs from, even when this one has been moved aside as `.old`.
fn installed() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    let there = me.with_file_name("spine.exe");
    there.is_file().then_some(there)
}

/// When the guard last started Spine again, newest last; kept in the data folder so a crash loop is noticed across guards.
fn restarts(data: &Path) -> Vec<f64> {
    std::fs::read_to_string(data.join("guard.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<f64>>(&t).ok())
        .unwrap_or_default()
}

fn note_restart(data: &Path, at: f64) {
    let mut list: Vec<f64> = restarts(data)
        .into_iter()
        .filter(|t| at - t < WITHIN_SECONDS)
        .collect();
    list.push(at);
    let _ = std::fs::write(data.join("guard.json"), serde_json::json!(list).to_string());
}

/// Whether a restart is allowed now: fewer than `MOST_RESTARTS` in the last ten minutes.
pub fn may_restart(data: &Path, at: f64) -> bool {
    restarts(data)
        .iter()
        .filter(|t| at - **t < WITHIN_SECONDS)
        .count()
        < MOST_RESTARTS
}

fn log(data: &Path, text: &str) {
    monitor_core::incidents::append(
        &data.join("service.log"),
        &format!(
            "{} {text}\n",
            monitor_core::text::stamp_minute(monitor_core::text::now())
        ),
    );
}

/// Whether the monitor of this data folder answers.
fn answering(data: &Path) -> bool {
    use std::io::{Read, Write};
    let Some(port) = std::fs::read_to_string(data.join("port"))
        .ok()
        .and_then(|p| p.trim().parse::<u16>().ok())
    else {
        return false;
    };
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&address, Duration::from_millis(500))
    else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    if write!(s, "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").is_err() {
        return false;
    }
    let mut answer = String::new();
    let _ = s.take(2000).read_to_string(&mut answer);
    answer.contains(r#""app":"spine""#)
}

/// `spine --guard PID`: watches the monitor `pid`, and starts Spine again if it ended without being told to.
pub fn watch(pid: u32, data: &Path) {
    use std::os::windows::process::CommandExt;
    if !wait_for_end(pid) {
        return;
    }
    // The mark is written before a deliberate end, so it is there if there was one; a restart or an update may clear it
    // again, and then the new monitor is what answers.  Look for either for a few seconds before taking it for a crash.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(500));
        if data.join("stopped").exists() || answering(data) {
            return;
        }
    }
    let Some(exe) = installed() else {
        return;
    };
    let at = seconds();
    if !may_restart(data, at) {
        log(
            data,
            "Spine stopped by itself three times in ten minutes; the guard gave up. Open Spine to start it again.",
        );
        return;
    }
    note_restart(data, at);
    log(data, "Spine stopped by itself; the guard started it again.");
    let _ = std::process::Command::new(exe)
        .args(["--background", "--unless-stopped"])
        .creation_flags(NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    // The new monitor starts a guard of its own, so this one is done.  A start that fails right away is not tried again
    // by a guard that is left: whatever uses Spine next starts it, and nothing here can turn into a loop.
}

/// Starts the guard for this monitor.  Not for a test or a side copy on a chosen port (unless SPINE_GUARD says so).
pub fn start(pid: u32) {
    use std::os::windows::process::CommandExt;
    let Ok(me) = std::env::current_exe() else {
        return;
    };
    // CREATE_BREAKAWAY_FROM_JOB first (the monitor may itself sit in a job), then without it.
    for extra in [0x0100_0000_u32, 0] {
        if std::process::Command::new(&me)
            .arg("--guard")
            .arg(pid.to_string())
            .creation_flags(NO_WINDOW | extra)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_restarts_in_ten_minutes_is_a_crash_loop() {
        let data = std::env::temp_dir().join(format!("spine-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        assert!(may_restart(&data, 1000.0));
        for at in [1000.0, 1100.0, 1200.0] {
            assert!(may_restart(&data, at));
            note_restart(&data, at);
        }
        assert!(!may_restart(&data, 1300.0), "the fourth in ten minutes");
        assert!(
            may_restart(&data, 1000.0 + WITHIN_SECONDS + 1.0),
            "ten minutes on, the first has aged out"
        );
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_process_that_is_not_there_is_not_waited_for() {
        assert!(!wait_for_end(4_000_000));
    }
}
