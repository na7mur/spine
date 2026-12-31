// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! `spine-read LOG` prints what the monitor makes of one finished `check.py` log, as the same JSON the monitor
//! answers with, and ends.  No window, no port, nothing kept running: for a PC or a cloud machine where Spine
//! itself is not there.  It builds on any system, because it uses only the parser, and it writes nothing.

use monitor_core::history::History;
use monitor_core::run::{Run, State};
use monitor_core::text::{hide_secrets_in, now};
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
    // No history is opened: loading one can set a damaged file aside, and a monitor may be using it.  A finished
    // run's verdict does not need the usual times.
    let history = History::default();
    let mut run = Run::new(&log, None);
    // A look reads a few megabytes, so a big log needs many; a finished one settles on the look after its last lines.
    // One that brings nothing new (a log that may not be opened) counts too, so this always ends.
    let mut spare = 4;
    while run.state == State::Running && spare > 0 {
        let was = run.position();
        run.read(&history, now());
        spare -= i32::from(run.position() <= was);
    }
    // check.py prints from this when no monitor is up: the same rule as every other answer.
    println!("{}", hide_secrets_in(run.view(&history, now())));
    std::process::exit(i32::from(run.state == State::Running));
}
