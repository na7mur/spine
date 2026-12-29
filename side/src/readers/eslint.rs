// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads ESLint's usual report: each error with its rule, place and message.  Warnings are not failures.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "eslint",
    reads: "ESLint (stylish report): each error's rule, file:line and message. Warnings are left out.",
    counts: Counts::Problems,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let total = re!(r"^✖ \d+ problems? \((\d+) errors?, \d+ warnings?\)$");
    let errors: u64 = log.lines.iter().find_map(|l| total.captures(l)).and_then(|c| c[1].parse().ok())?;
    let mut found = Finding { failures: Some(errors), ..Finding::default() };
    let mut file = "";
    for line in &log.lines {
        if let Some(c) = re!(r"^\s+(\d+):\d+\s+error\s+(.*?)\s{2,}(\S+)$").captures(line) {
            found.failed.push(Failure::new(&c[3]).at(format!("{file}:{}", &c[1])).because(&c[2]));
        } else if !line.is_empty() && !line.starts_with(char::is_whitespace) {
            file = line; // a file's own line stands above its problems
        }
    }
    Some(found)
}
