// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Every reader is held to real logs of its tool: `fixtures/<reader>/<case>.log` (and `.err`), with the answer
//! it must give in `<case>.json`.  `SPINE_SIDE_BLESS=1 cargo test` writes the answers; read them before keeping.

use serde_json::{json, Value};
use spine_side::{readers, tighten, Log, Reader, Readings};
use std::path::{Path, PathBuf};

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn cases(key: &str) -> Vec<PathBuf> {
    let mut logs: Vec<PathBuf> = std::fs::read_dir(folder().join(key))
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    logs.retain(|p| p.extension().is_some_and(|e| e == "log"));
    logs.sort();
    logs
}

fn answer(reader: &Reader, log: &Log) -> (Value, Readings) {
    let mut readings = Readings::default();
    let finding = (reader.read)(log);
    let shown = finding.as_ref().map(|f| {
        let failed: Vec<Value> = f
            .failed
            .iter()
            .map(|x| json!({"name": x.name, "place": x.place, "reason": x.reason}))
            .collect();
        json!({"failed": failed, "failures": f.failures, "ran": f.ran, "doubt": f.doubt})
    });
    if let Some(f) = finding {
        readings.found.push(("", *reader, f));
    }
    (
        json!({"finding": shown, "prints": readings.lines()}),
        readings,
    )
}

#[test]
fn every_reader_gives_the_answer_its_logs_expect() {
    let bless = std::env::var_os("SPINE_SIDE_BLESS").is_some();
    let mut wrong = vec![];
    for (key, reader) in readers::ALL {
        let logs = cases(key);
        let (mut failing, mut passing) = (false, false);
        for path in &logs {
            let case = path.file_stem().unwrap().to_string_lossy().into_owned();
            let log = Log::open(path).unwrap();
            let (got, readings) = answer(reader, &log);
            let took_back = tighten("passed", &readings).is_some();
            failing |= took_back;
            if case.starts_with("pass") {
                passing = true;
                if took_back {
                    wrong.push(format!(
                        "{key}/{case}: a passing log must not be spoken against"
                    ));
                }
            }
            let expected = path.with_extension("json");
            if bless {
                std::fs::write(&expected, format!("{got:#}\n")).unwrap();
            }
            let want: Option<Value> = std::fs::read_to_string(&expected)
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok());
            match want {
                None => wrong.push(format!(
                    "{key}/{case}: no expected answer; SPINE_SIDE_BLESS=1 cargo test writes it"
                )),
                Some(want) if want != got => {
                    wrong.push(format!("{key}/{case}: expected\n{want:#}\ngot\n{got:#}"))
                }
                _ => {}
            }
        }
        if !failing {
            wrong.push(format!(
                "{key}: needs a real log with a failure it names (fixtures/{key}/fail.log)"
            ));
        }
        if !passing {
            wrong.push(format!(
                "{key}: needs a real passing log it leaves alone (fixtures/{key}/pass.log)"
            ));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn no_reader_claims_another_tools_log() {
    let mut wrong = vec![];
    for (key, _) in readers::ALL {
        for path in cases(key) {
            let log = Log::open(&path).unwrap();
            for (other, reader) in readers::ALL.iter().filter(|(other, _)| other != key) {
                if (reader.read)(&log).is_some() {
                    wrong.push(format!("{other} answers for {}", path.display()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn no_reader_answers_for_nothing_or_for_noise() {
    let noise = "Compiling shop v0.1.0\nFound 3 errors.\nok\nFAIL\nerror: something\nTests: all good\n1 passing\n";
    for text in ["", "\n\n", "hello", noise] {
        for (key, reader) in readers::ALL {
            let said = (reader.read)(&Log::parse(text, ""));
            assert!(
                !said.is_some_and(|f| !f.clean()),
                "{key} found failures in {text:?}"
            );
        }
    }
}

#[test]
fn every_fixture_folder_has_its_reader_and_nothing_private() {
    let private = regex::Regex::new(r"(?i)[a-z]:[\\/]+users[\\/]+([^\\/\s:]+)|/(?:home|users)/([^\\/\s:]+)|\[check\] (?:pid|session) ").unwrap();
    for entry in std::fs::read_dir(folder()).unwrap().filter_map(|e| e.ok()) {
        let key = entry.file_name().to_string_lossy().into_owned();
        assert!(
            readers::ALL.iter().any(|(k, _)| *k == key),
            "fixtures/{key} has no reader"
        );
        for file in std::fs::read_dir(entry.path())
            .unwrap()
            .filter_map(|e| e.ok())
        {
            let text = String::from_utf8_lossy(&std::fs::read(file.path()).unwrap()).into_owned();
            for found in private.captures_iter(&text) {
                let who = found.get(1).or(found.get(2)).map_or("", |m| m.as_str());
                assert!(
                    who == "someone",
                    "{}: {:?} must not be kept",
                    file.path().display(),
                    &found[0]
                );
            }
            assert_eq!(
                text,
                monitor_core::text::hide_secrets(&text),
                "{} holds a secret",
                file.path().display()
            );
        }
    }
}
