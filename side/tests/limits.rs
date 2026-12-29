// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! The side build may be changed often and quickly, so its limits are checked on every test run: it reads
//! and prints, and nothing more.  This is a tripwire for honest mistakes, read together with the review of a
//! change; the real wall is that Spine itself, its installer and its releases do not contain the side build.

use std::path::{Path, PathBuf};

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap().filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// Starting programs, the network, unchecked code, and Spine's own data: its folder, its settings (where the
/// allowed folders are), its history, its port and the key that lets a program start a run.
const NEVER: &[&str] = &[
    "process::Command",
    "Command::new",
    "std::net",
    "TcpStream",
    "TcpListener",
    "UdpSocket",
    "unsafe ",
    "extern \"",
    "#[link",
    "#[no_mangle",
    "include_bytes!",
    "LOCALAPPDATA",
    "APPDATA",
    "SPINE_DATA",
    "config.json",
    "history.json",
    "\"port\"",
    "monitor.lock",
    "monitor_core::win",
    "monitor_core::gdi",
];

/// A reader gets text and gives a finding.  It has no business with files, the environment, time or threads,
/// so it may not name the standard library at all, bring in anything but this crate's own types, or spell a
/// word in a way that hides it.
const NEVER_IN_A_READER: &str = r"\b(?:std|core|alloc|extern|include\w*|macro_rules|unsafe|monitor_core|env|fs|static\s+mut|mod|concat\w*|stringify)\b|\\u\{|\\x[0-9a-fA-F]|#!?\[";

#[test]
fn the_side_build_only_reads_and_prints() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![here.join("build.rs")];
    sources(&here.join("src"), &mut files);
    let mut wrong = vec![];
    let never = regex::Regex::new(NEVER_IN_A_READER).unwrap();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let name = file.strip_prefix(here).unwrap().display().to_string();
        for word in NEVER.iter().filter(|word| text.contains(**word)) {
            wrong.push(format!("{name} has {word:?}"));
        }
        if file.parent().is_some_and(|p| p.ends_with("readers")) {
            // Comments may use plain words; code may not.
            for (number, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if let Some(found) = never.find(code) {
                    wrong.push(format!("{name}:{} has {:?}", number + 1, found.as_str()));
                }
                let starts = code.trim_start();
                if starts.starts_with("use ") && !starts.starts_with("use crate::{") {
                    wrong.push(format!(
                        "{name}:{} brings in something that is not this crate's",
                        number + 1
                    ));
                }
            }
        }
        if !text.starts_with(
            "// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.\n",
        ) {
            wrong.push(format!("{} lacks the notice at its top", file.display()));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn the_side_build_brings_in_nothing_new() {
    let text =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let mut section = "";
    let mut wanted = vec![];
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section.contains("dependencies") && line.contains('=') {
            wanted.push(line.split('=').next().unwrap().trim());
        }
    }
    // Spine's own parser, and the two libraries Spine already uses.  A reader needs no more than patterns.
    assert_eq!(wanted, ["spine", "regex", "serde_json"]);
    assert!(!text.contains("[features]") && !text.contains("[patch") && !text.contains("[replace"));
}
