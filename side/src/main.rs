// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! `spine-side`: what the side build's readers find in one finished log.  It gives no verdict of its own.
//! It reads files and prints, and keeps one list of its own (`needs.json`).  It starts nothing, listens on
//! nothing and never opens Spine's own data.

#![forbid(unsafe_code)]

use monitor_core::history::History;
use monitor_core::run::{Run, State};
use monitor_core::text::{now, stamp_iso};
use spine_side::{apply, nobody_knew, note_need, read_all, readers, Log};
use std::path::{Path, PathBuf};

const USAGE: &str = "\
spine-side read LOG              what the readers found in a finished check.py log (JSON); never a verdict
spine-side text LOG              only what the readers found, as a few lines
spine-side list                  the readers this build has
spine-side needs                 tools whose failures nobody could read yet: what to write a reader for
spine-side new NAME              start a reader: src/readers/NAME.rs and fixtures/NAME/
spine-side keep LOG NAME CASE    copy a made-up project's log into fixtures/NAME/CASE.log, folders taken out";

/// The folder this program was built from: where readers, fixtures and the list of needs live.
fn home() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn needs_file() -> Option<PathBuf> {
    home().is_dir().then(|| home().join("needs.json"))
}

fn fail(said: &str) -> ! {
    eprintln!("spine-side: {said}");
    std::process::exit(2);
}

fn open(path: &Path) -> Log {
    if !path.is_file() {
        fail("no such log");
    }
    Log::open(path).unwrap_or_else(|_| fail("the log could not be read"))
}

fn word(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && name.len() <= 40
}

fn read(path: &Path) -> i32 {
    let log = open(path);
    // As spine-read does it: no history is opened, and a finished log settles within a few looks.
    let history = History::default();
    let mut run = Run::new(path, None);
    for _ in 0..4 {
        run.read(&history, now());
        if run.state != State::Running {
            break;
        }
    }
    let mut view = run.view(&history, now());
    let readings = read_all(&log);
    if nobody_knew(&view, &readings, &log) {
        if let (Some(file), Some(name)) = (needs_file(), path.file_name()) {
            note_need(
                &file,
                &log,
                &name.to_string_lossy(),
                &stamp_iso(now())[..10],
            );
        }
    }
    // Only the readers' part goes out.  The monitor's own answer was read to see whether anybody knew the
    // failure, and is not passed on: a verdict comes from Spine or spine-read, never from this build.
    apply(&mut view, &readings);
    println!("{}", view["side"]);
    i32::from(run.state == State::Running)
}

fn text(path: &Path) -> i32 {
    let readings = read_all(&open(path));
    for line in readings.lines() {
        println!("{line}");
    }
    for name in &readings.broken {
        println!("(the reader for {name} crashed on this log and was left out)");
    }
    if readings.found.is_empty() {
        println!("No reader knows this output. `spine-side new NAME` starts one.");
    }
    0
}

fn list() -> i32 {
    for (key, reader) in readers::ALL {
        println!("{:<12} {:<12} {}", key, reader.name, reader.reads);
    }
    0
}

fn needs() -> i32 {
    let found: serde_json::Value = needs_file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut tools: Vec<(u64, &String, &serde_json::Value)> = found
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, v)| (v["times"].as_u64().unwrap_or(0), k, v))
        .collect();
    if tools.is_empty() {
        println!("Nothing yet: every failed run so far was read by the monitor or by a reader.");
        return 0;
    }
    tools.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    println!("Failed runs nobody could name a failure in, most often first:");
    for (times, tool, entry) in tools {
        let log = entry["logs"]
            .as_array()
            .and_then(|l| l.last())
            .and_then(|l| l.as_str())
            .unwrap_or("");
        println!(
            "  {times}x  {tool}  (last {}, {log})",
            entry["last"].as_str().unwrap_or("?")
        );
    }
    println!("A reader for one of them: `spine-side new NAME`, then see side/README.md.");
    0
}

const TEMPLATE: &str = r#"// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Reads TOOL.  Fixtures: side/fixtures/NAME/.

use crate::{re, Counts, Failure, Finding, Log, Reader};

pub const READER: Reader = Reader {
    name: "NAME",
    reads: "TOOL: which failures it names and what it counts.",
    counts: Counts::Tests,
    read,
};

fn read(log: &Log) -> Option<Finding> {
    // 1. Is this log the tool's at all?  Look for a line only this tool writes.  If not: None, and say nothing.
    if !log.has(re!(r"^a line only this tool writes")) {
        return None;
    }
    // 2. Name what failed.  Never guess: a line that might be something else is left alone.
    let mut found = Finding::default();
    for line in &log.lines {
        if let Some(c) = re!(r"^FAILED (\S+) at (\S+:\d+): (.*)$").captures(line) {
            found.failed.push(Failure::new(&c[1]).at(&c[2]).because(&c[3]));
        }
    }
    // 3. Counts, when the tool gives them: found.ran, found.failures.  A doubt only when the tool itself says
    //    that nothing ran.
    Some(found)
}
"#;

fn new(name: &str) -> i32 {
    if !word(name) {
        fail("a reader's name is small letters, digits and _ (it becomes a Rust file name)");
    }
    let file = home()
        .join("src")
        .join("readers")
        .join(format!("{name}.rs"));
    let fixtures = home().join("fixtures").join(name);
    if !home().join("src").is_dir() {
        fail("the folder this was built from is gone; build it again from Spine's side/ folder");
    }
    if file.exists() {
        fail("that reader exists already");
    }
    let made = std::fs::write(&file, TEMPLATE.replace("NAME", name))
        .and_then(|()| std::fs::create_dir_all(&fixtures));
    if made.is_err() {
        fail("could not write there");
    }
    println!("{}\n{}", file.display(), fixtures.display());
    println!("Next: put a failing and a passing log in the fixtures folder (`spine-side keep`), write the reader,");
    println!("then `cargo test` in side/ (SPINE_SIDE_BLESS=1 writes the expected answers for you to read).");
    0
}

/// A real log made fit to keep: no home folder, no user name, none of the wrapper's own numbers.
fn scrubbed(text: &str) -> String {
    // A Windows user name may hold spaces; it ends at the next backslash.
    let windows = spine_side::re!(r#"(?i)\b([a-z]:\\+users\\+)[^\\/:"'<>|\r\n]+(\\)"#);
    let homes = spine_side::re!(r"(?i)(\b[a-z]:[\\/]+users[\\/]+|/home/|/users/)[^\\/\s:]+");
    let mut kept = String::new();
    for line in text.lines() {
        if line.starts_with("[check] pid ") || line.starts_with("[check] session ") {
            continue;
        }
        let line = windows.replace_all(line, "${1}someone${2}");
        let line = homes.replace_all(&line, "${1}someone");
        // Then every full path loses its folders, whatever drive or place it is on: only the file's name stays.
        let line =
            spine_side::re!(r#"(?i)\b[a-z]:\\+(?:[^\\/:"'<>|\r\n]+\\+)*"#).replace_all(&line, "");
        let line =
            spine_side::re!(r#"(?i)\b[a-z]:/+(?:[^\\/\s:"'<>|]+/+)*"#).replace_all(&line, "");
        let line =
            spine_side::re!(r#"(^|[\s"'(=\[,])/(?:[^/\s:"'()]+/)*"#).replace_all(&line, "$1");
        kept.push_str(&line);
        kept.push('\n');
    }
    monitor_core::text::hide_secrets(&kept)
}

fn keep(log: &Path, name: &str, case: &str) -> i32 {
    if !word(name) || !word(case) {
        fail("NAME and CASE are small letters, digits and _");
    }
    if !log.is_file() {
        fail("no such log");
    }
    let folder = home().join("fixtures").join(name);
    if !home()
        .join("src")
        .join("readers")
        .join(format!("{name}.rs"))
        .is_file()
    {
        fail("no such reader: `spine-side new NAME` first");
    }
    let mut wrote = std::fs::create_dir_all(&folder);
    for kind in ["log", "err"] {
        let from = log.with_extension(kind);
        let Ok(raw) = std::fs::read(&from) else {
            continue;
        };
        let text = scrubbed(&String::from_utf8_lossy(&raw));
        if kind == "err" && text.trim().is_empty() {
            continue;
        }
        wrote = wrote.and_then(|()| std::fs::write(folder.join(format!("{case}.{kind}")), text));
    }
    if wrote.is_err() {
        fail("could not write there");
    }
    println!("{}", folder.join(format!("{case}.log")).display());
    println!("Only a log of a made-up project belongs here: this repository is public. Folders, user names and");
    println!("secrets were taken out, but file names, test names, quoted source and your hidden words were not.");
    println!("Read every line before it is committed.");
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match words[..] {
        ["read", log] => read(Path::new(log)),
        ["text", log] => text(Path::new(log)),
        ["list"] => list(),
        ["needs"] => needs(),
        ["new", name] => new(name),
        ["keep", log, name, case] => keep(Path::new(log), name, case),
        ["--version"] => {
            println!(
                "spine-side {} ({} readers)",
                env!("CARGO_PKG_VERSION"),
                readers::ALL.len()
            );
            0
        }
        _ => {
            eprintln!("{USAGE}");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_log_names_nobody() {
        let kept = scrubbed(concat!(
            "[check] pid 4\n[check] session abc\n",
            r"C:\Users\Real Name\code\x.go:3: bad",
            "\ncd /home/real && make\n/Users/real/x.js\nAPI_TOKEN=abcdefgh12345678\n",
            "at f (/srv/secret-project/src/a.js:2:4) and D:\\Work\\Secret Project\\b.c(3) but src/rel.js and https://example.com/a/b stay\n"
        ));
        assert_eq!(
            kept,
            "x.go:3: bad\ncd someone && make\nx.js\nAPI_TOKEN=<secret>\nat f (a.js:2:4) and b.c(3) but src/rel.js and https://example.com/a/b stay\n"
        );
    }
}
