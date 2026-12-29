// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads Maven's test report (Surefire and Failsafe): failed tests by name, the line and the reason.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "maven",
    reads: "Maven's Surefire and Failsafe: failed and errored tests with Class:line and the reason.",
    counts: Counts::Tests,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    // The closing count of a module has no time on it; the per-class ones do.
    let total = re!(r"^\[(?:INFO|ERROR|WARNING)\] Tests run: (\d+), Failures: (\d+), Errors: (\d+), Skipped: (\d+)$");
    if !log.has(total) {
        return None;
    }
    let mut found = Finding::default();
    let (mut ran, mut failures, mut listing) = (0u64, 0u64, false);
    for line in &log.lines {
        if let Some(c) = total.captures(line) {
            let n = |i: usize| c[i].parse::<u64>().unwrap_or(0);
            ran += n(1).saturating_sub(n(4));
            failures += n(2) + n(3);
            listing = false;
        } else if re!(r"^\[ERROR\] (?:Failures|Errors): ?$").is_match(line) {
            listing = true;
        } else if listing {
            if let Some(c) = re!(r"^\[ERROR\]   ([\w$.]+?)\.([\w$]+)(?::(\d+))?(?: (?:» )?(.*))?$").captures(line) {
                let mut failure = Failure::new(format!("{}.{}", &c[1], &c[2]));
                if let Some(at) = c.get(3) {
                    failure = failure.at(format!("{}:{}", &c[1], at.as_str()));
                }
                found.failed.push(failure.because(c.get(4).map_or("", |m| m.as_str())));
            }
        }
    }
    found.ran = Some(ran);
    found.failures = Some(failures);
    Some(found)
}
