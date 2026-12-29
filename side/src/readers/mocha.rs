// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads Mocha's usual report: failed tests by name, where and why, and its own count.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "mocha",
    reads: "Mocha (spec and dot reports): failed tests with file:line and the reason.",
    counts: Counts::Tests,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let passing = re!(r"^\s+(\d+) passing \(\d");
    let failing = re!(r"^\s+(\d+) failing$");
    let count = |pattern: &regex::Regex| {
        log.lines.iter().find_map(|l| pattern.captures(l)).and_then(|c| c[1].parse::<u64>().ok())
    };
    let (passed, failed) = (count(passing), count(failing));
    if passed.is_none() && failed.is_none() {
        return None;
    }
    let mut found = Finding { failures: failed, ran: Some(passed.unwrap_or(0) + failed.unwrap_or(0)), ..Finding::default() };
    // The numbered list after "N failing" has each one whole: "1) suite", "test name:", the error, the stack.
    let start = log.lines.iter().position(|l| failing.is_match(l)).unwrap_or(log.lines.len());
    let mut title: Option<Vec<String>> = None;
    for line in &log.lines[start..] {
        if let Some(c) = re!(r"^\s+\d+\) (.+)$").captures(line) {
            title = Some(vec![]);
            let part = c[1].trim();
            if let Some(whole) = part.strip_suffix(':') {
                found.failed.push(Failure::new(whole));
                title = None;
            } else if let Some(parts) = title.as_mut() {
                parts.push(part.to_string());
            }
        } else if let Some(parts) = title.as_mut() {
            let part = line.trim();
            if let Some(end) = part.strip_suffix(':') {
                parts.push(end.to_string());
                found.failed.push(Failure::new(parts.join(" > ")));
                title = None;
            } else if !part.is_empty() {
                parts.push(part.to_string());
            }
        } else if let Some(last) = found.failed.last_mut() {
            if let Some(c) = re!(r"^\s+at .*?\(?([^()\s]+:\d+):\d+\)?$").captures(line) {
                if last.place.is_none() && !c[1].starts_with("node:") && !c[1].contains("node_modules") {
                    last.place = Some(c[1].to_string());
                }
            } else if !line.trim().is_empty() {
                match &mut last.reason {
                    None => last.reason = Some(line.trim().to_string()),
                    // "Expected values to be strictly equal:" says nothing without the line after it.
                    Some(reason) if reason.ends_with(':') => *reason = format!("{reason} {}", line.trim()),
                    Some(_) => {}
                }
            }
        }
    }
    Some(found)
}
