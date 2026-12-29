// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads `go test`: failed tests by name with the line that failed them, a panic, a package that did not build.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "go test",
    reads: "Go's test runner: failed tests and subtests, panics, packages that did not build, no test files.",
    counts: Counts::Tests,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let package = re!(r"^(ok  |FAIL|\?   )\t(\S+)(?:[\t ](.*))?$");
    if !log.has(package) && !log.has(re!(r"^\s*--- (?:FAIL|PASS|SKIP): \S+ \(\d")) {
        return None;
    }
    let mut found = Finding::default();
    // With -v a test's own lines come before its verdict, under "=== RUN name"; without it they follow.
    let mut running = String::new();
    let mut said: Vec<(String, String, String)> = vec![];
    let (mut ok, mut empty, mut building, mut panicked) = (0, 0, false, false);
    for line in &log.lines {
        if let Some(c) = re!(r"^=== (?:RUN|CONT|NAME)\s+(\S+)").captures(line) {
            running = c[1].to_string();
        } else if let Some(c) = re!(r"^\s*--- FAIL: (\S+) \(").captures(line) {
            let mut failure = Failure::new(&c[1]);
            if let Some((_, place, reason)) = said.iter().find(|(name, _, _)| *name == c[1]) {
                failure = failure.at(place).because(reason);
            }
            found.failed.push(failure);
            running.clear();
        } else if let Some(c) = re!(r"^\s+(\S+\.go:\d+): (.*)$").captures(line) {
            if !running.is_empty() {
                if !said.iter().any(|(name, _, _)| *name == running) {
                    said.push((running.clone(), c[1].to_string(), c[2].to_string()));
                }
            } else if let Some(last) = found.failed.last_mut().filter(|f| f.reason.is_none()) {
                *last = last.clone().at(&c[1]).because(&c[2]);
            }
        } else if line.starts_with("panic: ") || line.starts_with("fatal error: ") {
            if let Some(last) = found.failed.last_mut().filter(|f| f.reason.is_none()) {
                last.reason = Some(line.to_string());
                panicked = true;
            }
        } else if let Some(c) = re!(r"^\t(?:\S*[/\\])?([^/\\\s]+_test\.go:\d+)").captures(line).filter(|_| panicked) {
            // The first line of the test's own file in the panic's stack is where it happened.
            if let Some(last) = found.failed.last_mut().filter(|f| f.place.is_none()) {
                last.place = Some(c[1].to_string());
            }
            panicked = false;
        } else if let Some(c) = package.captures(line) {
            let rest = c.get(3).map_or("", |m| m.as_str());
            match &c[1] {
                "ok  " if rest.contains("[no tests to run]") => empty += 1,
                "ok  " => ok += 1,
                "?   " => empty += 1,
                _ if rest.contains("[build failed]") || rest.contains("[setup failed]") => {
                    building = true;
                    found.failed.push(Failure::new(format!("{} did not build", &c[2])));
                }
                _ => {}
            }
        }
    }
    // A test that failed only because one inside it did is not a second failure.
    let names: Vec<String> = found.failed.iter().map(|f| f.name.clone()).collect();
    found.failed.retain(|f| !names.iter().any(|n| n.starts_with(&format!("{}/", f.name))));
    if building {
        // The compiler's own line says where: "./cart.go:8:2: undefined: x".
        let first = log.lines.iter().find_map(|l| re!(r"^(\S+\.go:\d+)(?::\d+)?: (.*)$").captures(l));
        if let (Some(c), Some(f)) = (first, found.failed.iter_mut().find(|f| f.name.ends_with("did not build"))) {
            *f = f.clone().at(&c[1]).because(&c[2]);
        }
    }
    if found.failed.is_empty() && ok == 0 && empty > 0 {
        found.doubt = Some("No tests ran: Go found no tests in the packages it was given.".to_string());
    }
    Some(found)
}
