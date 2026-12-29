// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads Vitest: failed tests by name, where and why, and its own count.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "vitest",
    reads: "Vitest: failed tests with file:line and the reason, files that did not load.",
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
    let files = re!(r"^\s*Test Files\s+.*\(\d+\)$");
    let tests = re!(r"^\s*Tests\s+(.*)\(\d+\)$");
    if !log.has(files) {
        return None;
    }
    let mut found = Finding::default();
    let (mut file, mut open) = (String::new(), false);
    for line in &log.lines {
        if let Some(c) = re!(r"^\s*FAIL\s+(\S+)(?: > (.+))?$").captures(line) {
            file = c[1].to_string();
            let name = c.get(2).map_or_else(|| format!("{file} did not load"), |m| m.as_str().to_string());
            open = !found.failed.iter().any(|f| f.name == name);
            if open {
                found.failed.push(Failure::new(name));
            }
        } else if line.starts_with('⎯') {
            open = false;
        } else if open {
            let last = found.failed.last_mut()?;
            if let Some(c) = re!(r"^\s*❯ (?:.* )?(\S+:\d+):\d+$").captures(line) {
                if last.place.is_none() || c[1].starts_with(&file) {
                    last.place = Some(c[1].to_string());
                }
            } else if last.reason.is_none() && !line.trim().is_empty() {
                last.reason = Some(line.trim().to_string());
            }
        }
    }
    if found.failed.is_empty() {
        // Without the error stream, the short list still names them: "× cart > adds items 11ms".
        for (i, line) in log.lines.iter().enumerate() {
            if let Some(c) = re!(r"^\s+[×✗] (.+?)(?: \d+ ?ms)?$").captures(line) {
                let reason = log.lines.get(i + 1).and_then(|l| l.trim().strip_prefix("→ ")).unwrap_or("");
                found.failed.push(Failure::new(&c[1]).because(reason));
            }
        }
    }
    if let Some(c) = log.lines.iter().rev().find_map(|l| tests.captures(l)) {
        found.failures = Some(number(&c[1], "failed"));
        found.ran = Some(number(&c[1], "failed") + number(&c[1], "passed"));
    }
    Some(found)
}
