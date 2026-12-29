// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! The side build: readers for tools Spine itself does not know yet.
//!
//! A reader is one file in `src/readers`.  It gets the text a command printed and says what failed, by name,
//! with the place and the reason.  That is all it can say.  The limits are in the types and in `apply`, not in
//! the readers:
//!
//! * A `Finding` has no way to say "passed".  A reader can name failures or raise a doubt, so it can only turn
//!   a pass into "not proven", never a failure into a pass.
//! * Nothing here starts a program, opens a network connection or touches Spine's own data (its key, the
//!   list of allowed folders, its history).  `tests/limits.rs` fails the build's tests if a file tries.
//! * A reader that crashes is left out and named under `broken`; the verdict stands without it.
//! * What goes out passes through Spine's own filter for passwords, keys and tokens.

#![forbid(unsafe_code)]

use serde_json::{json, Value};
use std::path::Path;

pub use monitor_core::re;

/// The readers, one per file in `src/readers`, listed by the build script.
pub mod readers {
    include!(concat!(env!("OUT_DIR"), "/readers.rs"));
}

/// The most of a log that is read: its end, where the results are.
const MOST: u64 = 16 * 1024 * 1024;
/// The most failures one reader's answer shows; the count still says how many there were.
const SHOWN: usize = 8;
const REASON: usize = 200;

/// What one command printed, ready to read: colour codes gone, the wrapper's own lines taken out.
#[derive(Default, Debug)]
pub struct Log {
    /// What `check.py` called the run: the command, or the name it was given.
    pub command: String,
    /// How the command ended, when the log says.
    pub exit: Option<i32>,
    /// Standard output, then standard error.  Leading spaces are kept: many tools mean something by them.
    pub lines: Vec<String>,
}

fn decode(raw: &[u8]) -> String {
    let wide = |big: bool| {
        let units: Vec<u16> = (2..raw.len().saturating_sub(1))
            .step_by(2)
            .map(|i| [raw[i], raw[i + 1]])
            .map(|pair| {
                if big {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match raw {
        [0xff, 0xfe, ..] => wide(false),
        [0xfe, 0xff, ..] => wide(true),
        _ => String::from_utf8_lossy(raw)
            .trim_start_matches('\u{feff}')
            .to_string(),
    }
}

fn end_of(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > MOST {
        // An even offset, so a two-byte log stays aligned.
        file.seek(SeekFrom::Start((size - MOST) & !1))?;
    }
    let mut raw = Vec::new();
    file.take(MOST).read_to_end(&mut raw)?;
    Ok(raw)
}

impl Log {
    /// From the two streams as text.
    pub fn parse(out: &str, err: &str) -> Log {
        let mut log = Log::default();
        for (stream, text) in [out, err].into_iter().enumerate() {
            for raw in text.lines() {
                let plain = re!(r"\x1b\[[0-9;?]*[ -/]*[@-~]").replace_all(raw, "");
                // A progress bar redraws its line: the last drawing is the line.
                let line = plain
                    .split('\r')
                    .rfind(|f| !f.trim().is_empty())
                    .unwrap_or("")
                    .trim_end();
                if stream == 0 {
                    if let Some(said) = line.strip_prefix("[check] ") {
                        if let Some(name) = said.strip_prefix("run: ") {
                            log.command = name.to_string();
                        } else if let Some(code) = said.strip_prefix("exit ") {
                            log.exit = code.trim().parse().ok();
                        }
                        continue;
                    }
                    if line == "[check] receipt" {
                        continue;
                    }
                }
                log.lines.push(line.to_string());
            }
        }
        log
    }

    /// From a `check.py` log and the `.err` beside it.
    pub fn open(path: &Path) -> std::io::Result<Log> {
        let out = decode(&end_of(path)?);
        let err = end_of(&path.with_extension("err"))
            .map(|raw| decode(&raw))
            .unwrap_or_default();
        Ok(Log::parse(&out, &err))
    }

    /// Whether any line matches.
    pub fn has(&self, pattern: &regex::Regex) -> bool {
        self.lines.iter().any(|l| pattern.is_match(l))
    }
}

/// One thing that failed.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Failure {
    /// The test's name, or for a checker the rule or error code.
    pub name: String,
    /// Where: `file:line`.
    pub place: Option<String>,
    /// Why, in the tool's own words, one line.
    pub reason: Option<String>,
}

impl Failure {
    pub fn new(name: impl Into<String>) -> Failure {
        Failure {
            name: name.into().trim().to_string(),
            place: None,
            reason: None,
        }
    }
    pub fn at(mut self, place: impl Into<String>) -> Failure {
        let place = place.into();
        self.place = (!place.trim().is_empty()).then(|| place.trim().to_string());
        self
    }
    pub fn because(mut self, reason: impl Into<String>) -> Failure {
        let reason = reason.into();
        self.reason = (!reason.trim().is_empty()).then(|| reason.trim().to_string());
        self
    }
}

/// What a reader found in a log of its tool.  There is no field for "passed", on purpose.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Finding {
    pub failed: Vec<Failure>,
    /// How many failures the tool itself counted, when it says (the list above may be shorter).
    pub failures: Option<u64>,
    /// How many tests ran, when the tool says.
    pub ran: Option<u64>,
    /// Why an exit code of 0 would not prove a pass, such as "No tests ran."
    pub doubt: Option<String>,
}

impl Finding {
    pub fn count(&self) -> u64 {
        self.failures.unwrap_or(0).max(self.failed.len() as u64)
    }
    /// Nothing failed and nothing is in doubt.
    pub fn clean(&self) -> bool {
        self.count() == 0 && self.doubt.is_none()
    }
}

/// What a reader's failures are called.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Counts {
    /// A test runner: "2 failed of 14".
    Tests,
    /// A compiler, type checker or linter: "4 problems".
    Problems,
}

/// A reader: what it is called, what it reads, and the function that reads.
#[derive(Clone, Copy)]
pub struct Reader {
    /// As the tool is called: "go test".
    pub name: &'static str,
    /// One plain sentence for `spine-side list`.
    pub reads: &'static str,
    pub counts: Counts,
    /// `None` when the log is not this tool's.  It must not guess: another reader may know the log better.
    pub read: fn(&Log) -> Option<Finding>,
}

/// What the readers made of one log.
#[derive(Default)]
pub struct Readings {
    pub found: Vec<(&'static str, Reader, Finding)>,
    /// Readers that crashed on this log.  They are left out.
    pub broken: Vec<&'static str>,
}

/// Every reader gets the log.  One that crashes costs only its own answer.
pub fn read_all(log: &Log) -> Readings {
    read_with(readers::ALL, log)
}

pub fn read_with(all: &[(&'static str, Reader)], log: &Log) -> Readings {
    let mut readings = Readings::default();
    for (key, reader) in all {
        match std::panic::catch_unwind(|| (reader.read)(log)) {
            Ok(Some(finding)) => readings.found.push((key, *reader, finding)),
            Ok(None) => {}
            Err(_) => readings.broken.push(reader.name),
        }
    }
    readings
}

fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let kept: String = text.chars().take(most).collect();
    format!("{kept}...")
}

impl Readings {
    /// The first reason a pass is not proven: a named failure, or a reader's doubt.
    pub fn against_a_pass(&self) -> Option<String> {
        for (_, reader, finding) in &self.found {
            if finding.count() > 0 {
                let what = if reader.counts == Counts::Tests {
                    "failed test(s)"
                } else {
                    "problem(s)"
                };
                return Some(format!(
                    "The output of {} shows {} {what}, but the command still reported success.",
                    reader.name,
                    finding.count()
                ));
            }
        }
        self.found.iter().find_map(|(_, _, f)| f.doubt.clone())
    }

    /// A few lines to print: only what failed.  A clean run prints nothing.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![];
        for (_, reader, finding) in &self.found {
            if finding.count() > 0 {
                lines.push(match (reader.counts, finding.ran) {
                    (Counts::Tests, Some(ran)) => {
                        format!("{}: {} failed of {ran}", reader.name, finding.count())
                    }
                    (Counts::Tests, None) => format!("{}: {} failed", reader.name, finding.count()),
                    (Counts::Problems, _) => {
                        format!("{}: {} problem(s)", reader.name, finding.count())
                    }
                });
                for f in finding.failed.iter().take(SHOWN) {
                    let place = f
                        .place
                        .as_deref()
                        .map(|p| format!(" ({p})"))
                        .unwrap_or_default();
                    let reason = f
                        .reason
                        .as_deref()
                        .map(|r| format!(": {}", cut(r, REASON)))
                        .unwrap_or_default();
                    lines.push(format!("  {}{place}{reason}", cut(&f.name, REASON)));
                }
                let shown = finding.failed.len().min(SHOWN) as u64;
                if finding.count() > shown {
                    lines.push(format!("  and {} more", finding.count() - shown));
                }
            }
            if let Some(doubt) = &finding.doubt {
                lines.push(format!("{}: {doubt}", reader.name));
            }
        }
        lines
    }

    /// The `side` part of the answer.
    pub fn json(&self) -> Value {
        let failed: Vec<Value> = self
            .found
            .iter()
            .flat_map(|(_, reader, finding)| {
                finding.failed.iter().take(SHOWN).map(|f| {
                    json!({"by": reader.name, "name": cut(&f.name, REASON), "place": f.place,
                           "reason": f.reason.as_deref().map(|r| cut(r, REASON))})
                })
            })
            .collect();
        let total: u64 = self.found.iter().map(|(_, _, f)| f.count()).sum();
        let ran: Option<u64> = self
            .found
            .iter()
            .filter_map(|(_, _, f)| f.ran)
            .reduce(|a, b| a + b);
        json!({
            "readers": self.found.iter().map(|(_, r, _)| r.name).collect::<Vec<_>>(),
            "failed": failed,
            "failures": total,
            "ran": ran,
            "doubt": self.found.iter().find_map(|(_, _, f)| f.doubt.clone()),
            "lines": self.lines(),
            "broken": self.broken,
        })
    }
}

/// The one place a reader's word meets the verdict.  `state` is the monitor's: "passed", "unsure", "stopped",
/// "ended" or "running".  Only a pass can change, and only to "unsure".
pub fn tighten(state: &str, readings: &Readings) -> Option<(&'static str, String)> {
    if state != "passed" {
        return None;
    }
    readings.against_a_pass().map(|why| ("unsure", why))
}

/// Adds the readers' part to the monitor's answer, and takes a pass back when a reader speaks against it.
pub fn apply(view: &mut Value, readings: &Readings) {
    let mut side = readings.json();
    // Said whatever the state is: a caller that got its verdict elsewhere (the running monitor) can still heed it.
    side["against_a_pass"] = json!(readings.against_a_pass());
    let state = view["state"].as_str().unwrap_or("").to_string();
    if let Some((stricter, _)) = tighten(&state, readings) {
        view["state"] = json!(stricter);
    }
    view["side"] = monitor_core::text::hide_secrets_in(side);
}

/// What to remember a tool by: its program and the word after it, without folders or options.
pub fn tool_of(command: &str) -> String {
    // Settings before the program (NAME=value) are skipped; an option after it ends the name.
    let mut words = command
        .split_whitespace()
        .skip_while(|w| w.contains('='))
        .take_while(|w| !w.starts_with('-'));
    let mut name = |w: &str| {
        let last = w.rsplit(['/', '\\']).next().unwrap_or(w).to_lowercase();
        re!(r"\.(?:exe|cmd|bat|ps1|sh|py)$")
            .replace(&last, "")
            .to_string()
    };
    let first = words.next().map(&mut name).unwrap_or_default();
    // Only a plain word after the program is kept: "go test", "npm run".  A file or a folder is nobody's business.
    let second = words
        .next()
        .filter(|w| re!(r"^[A-Za-z][A-Za-z0-9:_-]*$").is_match(w))
        .map(str::to_lowercase);
    cut(
        &[Some(first), second]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" "),
        40,
    )
}

/// Whether nobody could say what failed: the command did, the monitor named nothing, and no reader knew the log.
pub fn nobody_knew(view: &Value, readings: &Readings, log: &Log) -> bool {
    let empty = |v: &Value| !v.as_array().is_some_and(|a| !a.is_empty());
    log.exit.is_some_and(|code| code != 0)
        && readings.found.is_empty()
        && empty(&view["failed_tests"])
        && empty(&view["errors"]["all"])
        && view["tests"]["failed"].as_u64().unwrap_or(0) == 0
}

/// Notes, in the side build's own `needs.json`, a tool whose failure nobody could read.  Only the tool's name,
/// how often, the day and the log's file name are kept.
pub fn note_need(file: &Path, log: &Log, log_name: &str, day: &str) {
    let tool = tool_of(&log.command);
    if tool.is_empty() {
        return;
    }
    let mut needs: Value = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    let seen = needs[&tool]["logs"].as_array().cloned().unwrap_or_default();
    if seen.iter().any(|l| l == log_name) {
        return; // the same log read twice is one failure
    }
    let mut logs: Vec<Value> = seen.into_iter().rev().take(4).rev().collect();
    logs.push(json!(log_name));
    let times = needs[&tool]["times"].as_u64().unwrap_or(0) + 1;
    needs[&tool] = json!({"times": times, "last": day, "logs": logs});
    let draft = file.with_extension("json.new");
    if std::fs::write(&draft, format!("{needs:#}\n")).is_ok() {
        let _ = std::fs::rename(&draft, file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(finding: Finding) -> Readings {
        let reader = Reader {
            name: "tool",
            reads: "",
            counts: Counts::Tests,
            read: |_| None,
        };
        Readings {
            found: vec![("tool", reader, finding)],
            broken: vec![],
        }
    }

    #[test]
    fn a_reader_can_only_take_a_pass_back() {
        let named = Finding {
            failed: vec![Failure::new("t")],
            ..Finding::default()
        };
        let counted = Finding {
            failures: Some(2),
            ..Finding::default()
        };
        let doubted = Finding {
            doubt: Some("No tests ran.".into()),
            ..Finding::default()
        };
        let clean = Finding {
            ran: Some(9),
            ..Finding::default()
        };
        for finding in [named, counted, doubted, clean.clone()] {
            for state in [
                "passed", "unsure", "stopped", "ended", "running", "", "PASSED",
            ] {
                let after = tighten(state, &one(finding.clone()))
                    .map(|(s, _)| s)
                    .unwrap_or(state);
                assert!(
                    after == state || (state == "passed" && after == "unsure"),
                    "{state} became {after}"
                );
                assert!(after != "passed" || (state == "passed" && finding.clean()));
            }
        }
        assert!(tighten("passed", &one(clean)).is_none());
    }

    #[test]
    fn a_failed_run_stays_failed_whatever_a_reader_says() {
        let mut view = json!({"state": "stopped"});
        apply(
            &mut view,
            &one(Finding {
                ran: Some(5),
                ..Finding::default()
            }),
        );
        assert_eq!(view["state"], "stopped");
        let mut view = json!({"state": "passed"});
        apply(
            &mut view,
            &one(Finding {
                failed: vec![Failure::new("t")],
                ..Finding::default()
            }),
        );
        assert_eq!(view["state"], "unsure");
        assert!(view["side"]["against_a_pass"]
            .as_str()
            .unwrap()
            .contains("1 failed test"));
    }

    #[test]
    fn a_reader_that_crashes_is_left_out() {
        let bad = Reader {
            name: "bad",
            reads: "",
            counts: Counts::Tests,
            read: |_| panic!("no"),
        };
        let good = Reader {
            name: "good",
            reads: "",
            counts: Counts::Tests,
            read: |_| {
                Some(Finding {
                    failed: vec![Failure::new("t")],
                    ..Finding::default()
                })
            },
        };
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let readings = read_with(&[("bad", bad), ("good", good)], &Log::default());
        std::panic::set_hook(hook);
        assert_eq!(readings.broken, ["bad"]);
        assert_eq!(readings.found.len(), 1);
    }

    #[test]
    fn the_wrappers_lines_are_not_the_commands() {
        let log = Log::parse(
            "[check] run: go test ./...\n[check] pid 4\n[check] receipt\n\x1b[31mFAIL\x1b[0m\tx\n10%\r50%\r100%\n\n[check] exit 1\n",
            "[check] exit 9\n",
        );
        assert_eq!(log.command, "go test ./...");
        assert_eq!(log.exit, Some(1));
        assert_eq!(log.lines, ["FAIL\tx", "100%", "", "[check] exit 9"]);
    }

    #[test]
    fn a_tool_is_remembered_without_its_folders() {
        assert_eq!(
            tool_of(r"C:\Users\someone\bin\Gradle.BAT build --info"),
            "gradle build"
        );
        assert_eq!(tool_of("python3 -c import sys"), "python3");
        assert_eq!(tool_of("npx eslint src/lint.js"), "npx eslint");
        assert_eq!(tool_of("TOKEN=abc ./run.sh /home/someone/x"), "run");
        assert_eq!(tool_of("tests"), "tests");
    }

    #[test]
    fn long_lists_and_secrets_are_cut() {
        let failed = (0..30)
            .map(|i| Failure::new(format!("t{i}")).because("password=hunter2hunter2"))
            .collect();
        let mut view = json!({"state": "stopped"});
        let readings = one(Finding {
            failed,
            ..Finding::default()
        });
        apply(&mut view, &readings);
        assert_eq!(view["side"]["failed"].as_array().unwrap().len(), SHOWN);
        assert_eq!(view["side"]["failures"], 30);
        assert_eq!(readings.lines().last().unwrap(), "  and 22 more");
        assert!(!view["side"].to_string().contains("hunter2"));
    }

    #[test]
    fn a_need_is_counted_once_per_log() {
        let file =
            std::env::temp_dir().join(format!("spine-side-needs-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let log = Log {
            command: "gradle build".into(),
            exit: Some(1),
            lines: vec![],
        };
        note_need(&file, &log, "a.log", "2026-01-01");
        note_need(&file, &log, "a.log", "2026-01-01");
        note_need(&file, &log, "b.log", "2026-01-02");
        let needs: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let _ = std::fs::remove_file(&file);
        assert_eq!(needs["gradle build"]["times"], 2);
        assert_eq!(needs["gradle build"]["last"], "2026-01-02");
    }
}
