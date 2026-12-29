// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads the TypeScript compiler: each error with its code, place and message.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "tsc",
    reads: "TypeScript's compiler, plain or --pretty: each error's code, file:line and message.",
    counts: Counts::Problems,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    let mut found = Finding::default();
    for line in &log.lines {
        let plain = re!(r"^(\S.*?)\((\d+),\d+\): error (TS\d+): (.*)$").captures(line);
        let pretty = || re!(r"^(\S.*?):(\d+):\d+ - error (TS\d+): (.*)$").captures(line);
        if let Some(c) = plain.or_else(pretty) {
            found.failed.push(Failure::new(&c[3]).at(format!("{}:{}", &c[1], &c[2])).because(&c[4]));
        } else if let Some(c) = re!(r"^error (TS\d+): (.*)$").captures(line) {
            found.failed.push(Failure::new(&c[1]).because(&c[2]));
        }
    }
    (!found.failed.is_empty()).then_some(found)
}
