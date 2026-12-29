// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads `ruff check`, full or concise: each finding with its rule, place and message.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "ruff",
    reads: "ruff check (full and concise reports): each finding's rule, file:line and message.",
    counts: Counts::Problems,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let total = re!(r"^Found (\d+) errors?(?: \((?:\d+ fixed, )?(\d+) remaining\))?\.$");
    let counted = log
        .lines
        .iter()
        .find_map(|l| total.captures(l))
        .and_then(|c| c.get(2).or(c.get(1)).and_then(|m| m.as_str().parse::<u64>().ok()));
    if counted.is_none() && !log.lines.iter().any(|l| l == "All checks passed!") {
        return None;
    }
    let mut found = Finding { failures: counted, ..Finding::default() };
    let mut waiting: Option<(String, String)> = None;
    for line in &log.lines {
        if let Some(c) = re!(r"^(\S.*?):(\d+):\d+: ([A-Z]+\d+) (?:\[\*\] )?(.*)$").captures(line) {
            found.failed.push(Failure::new(&c[3]).at(format!("{}:{}", &c[1], &c[2])).because(&c[4]));
        } else if let Some(c) = re!(r"^([A-Z]+\d+) (?:\[\*\] )?(.*)$").captures(line) {
            waiting = Some((c[1].to_string(), c[2].to_string()));
        } else if let Some(c) = re!(r"^\s*--> (.+?):(\d+):\d+$").captures(line) {
            if let Some((rule, said)) = waiting.take() {
                found.failed.push(Failure::new(rule).at(format!("{}:{}", &c[1], &c[2])).because(said));
            }
        }
    }
    // "Found 3 errors." alone could be anybody's line: without a finding of ruff's own shape, say nothing.
    (counted.is_none() || !found.failed.is_empty()).then_some(found)
}
