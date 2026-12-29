// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads Jest: failed tests by name, where and why, and its own count.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "jest",
    reads: "Jest: failed tests with file:line and the expected and received values, suites that did not load.",
    counts: Counts::Tests,
    read,
};

fn number(text: &str, word: &str) -> u64 {
    regex::Regex::new(&format!(r"(\d+) {word}\b"))
        .ok()
        .and_then(|r| r.captures(text).and_then(|c| c[1].parse().ok()))
        .unwrap_or(0)
}

fn read(log: &Log) -> Option<Finding> {
    let totals = re!(r"^Tests:\s+(.*\b\d+ total)$");
    if !log.has(totals) || !log.has(re!(r"^Test Suites:\s+.*\b\d+ total$")) {
        return None;
    }
    let mut found = Finding::default();
    let mut file = String::new();
    let mut open = false;
    let (mut expected, mut received) = (None::<String>, None::<String>);
    for line in &log.lines {
        if let Some(c) = re!(r"^\s*(?:FAIL|PASS)\s+(\S+)").captures(line) {
            file = c[1].to_string();
            open = false;
        } else if let Some(c) = re!(r"^\s+● (.+)$").captures(line) {
            let name = if &c[1] == "Test suite failed to run" { format!("{file} did not load") } else { c[1].to_string() };
            // A long run lists its failures a second time at the end.
            open = name != "Console" && !found.failed.iter().any(|f| f.name == name);
            if open {
                found.failed.push(Failure::new(name));
                (expected, received) = (None, None);
            }
        } else if open {
            let last = found.failed.last_mut()?;
            let text = line.trim();
            if let Some(value) = text.strip_prefix("Expected: ") {
                expected = Some(value.to_string());
            } else if let Some(value) = text.strip_prefix("Received: ") {
                received = Some(value.to_string());
            }
            if let (Some(e), Some(r)) = (&expected, &received) {
                last.reason = Some(format!("expected {e}, received {r}"));
            } else if last.reason.is_none() && !text.is_empty() {
                last.reason = Some(text.to_string());
            }
            if let Some(c) = re!(r"^\s+at .*?\(?([^()\s]+:\d+):\d+\)?$").captures(line) {
                // The test's own file says more than the line deep inside the code it called.
                let own = !file.is_empty() && c[1].starts_with(&file);
                if last.place.is_none() || (own && !last.place.as_deref().is_some_and(|p| p.starts_with(&file))) {
                    last.place = Some(c[1].to_string());
                }
            }
        }
    }
    let said = log.lines.iter().rev().find_map(|l| totals.captures(l)).map(|c| c[1].to_string())?;
    found.failures = Some(number(&said, "failed"));
    found.ran = Some(number(&said, "failed") + number(&said, "passed"));
    Some(found)
}
