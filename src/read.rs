// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! `spine-read LOG` prints what the monitor makes of one finished `check.py` log, as the same JSON the monitor
//! answers with, and ends.  No window, no port, nothing kept running: for a PC or a cloud machine where Spine
//! itself is not there.  It builds on any system, because it uses only the parser.

use monitor_core::history::History;
use monitor_core::run::{Run, State};
use monitor_core::text::now;
use std::path::PathBuf;

fn main() {
    let Some(log) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: spine-read LOG");
        std::process::exit(2);
    };
    if !log.is_file() {
        eprintln!("spine-read: no such log");
        std::process::exit(2);
    }
    // Earlier runs are only read, for the usual times: this never writes history.
    let history = History::load(&log.with_file_name("..").join("history.json"), false);
    let mut run = Run::new(&log, None);
    // A finished log settles on the look after the one that read its last lines.
    for _ in 0..4 {
        run.read(&history, now());
        if run.state != State::Running {
            break;
        }
    }
    println!("{}", run.view(&history, now()));
    std::process::exit(i32::from(run.state == State::Running));
}
