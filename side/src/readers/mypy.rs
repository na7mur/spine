// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads mypy: each error with its code, place and message.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "mypy",
    reads: "mypy: each type error's code, file:line and message.",
    counts: Counts::Problems,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let total = re!(r"^Found (\d+) errors? in \d+ files? \(");
    let counted = log.lines.iter().find_map(|l| total.captures(l)).and_then(|c| c[1].parse::<u64>().ok());
    if counted.is_none() && !log.has(re!(r"^Success: no issues found in \d+ source files?$")) {
        return None;
    }
    let mut found = Finding { failures: counted, ..Finding::default() };
    for line in &log.lines {
        if let Some(c) = re!(r"^(\S.*?):(\d+)(?::\d+)?: error: (.*?)(?:\s+\[([a-z0-9-]+)\])?$").captures(line) {
            let code = c.get(4).map_or("error", |m| m.as_str());
            found.failed.push(Failure::new(code).at(format!("{}:{}", &c[1], &c[2])).because(&c[3]));
        }
    }
    Some(found)
}
