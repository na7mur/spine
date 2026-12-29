// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads CTest (CMake's test runner): failed tests by name and how they ended.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "ctest",
    reads: "CTest: failed tests by name and how each ended (Failed, Timeout, Subprocess aborted), no tests found.",
    counts: Counts::Tests,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let total = re!(r"^\d+% tests passed, (\d+) tests? failed out of (\d+)$");
    let mut found = Finding::default();
    if let Some(c) = log.lines.iter().find_map(|l| total.captures(l)) {
        found.failures = c[1].parse().ok();
        found.ran = c[2].parse().ok();
    } else if log.lines.iter().any(|l| l == "No tests were found!!!") {
        found.doubt = Some("No tests ran: CTest found no tests.".to_string());
        return Some(found);
    } else {
        return None;
    }
    let list = log.lines.iter().position(|l| l == "The following tests FAILED:").unwrap_or(log.lines.len());
    for line in log.lines.iter().skip(list + 1) {
        match re!(r"^\s+\d+ - (\S+) \((.*)\)$").captures(line) {
            Some(c) => found.failed.push(Failure::new(&c[1]).because(&c[2])),
            None => break,
        }
    }
    Some(found)
}
