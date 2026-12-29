// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Every file in `src/readers` is a reader.  Adding one needs no other line changed anywhere.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let folder = here.join("src").join("readers");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .expect("src/readers is there")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".rs").map(str::to_string))
        // A name is a Rust word, so nothing in a file name can end up as code.
        .filter(|n| {
            n.starts_with(|c: char| c.is_ascii_lowercase())
                && n.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .collect();
    names.sort();
    let mut code = String::new();
    for n in &names {
        let path = folder.join(format!("{n}.rs"));
        println!("cargo:rerun-if-changed={}", path.display());
        writeln!(
            code,
            "#[path = {:?}]\npub mod {n};",
            path.display().to_string()
        )
        .unwrap();
    }
    writeln!(code, "pub const ALL: &[(&str, crate::Reader)] = &[").unwrap();
    for n in &names {
        writeln!(code, "    ({n:?}, {n}::READER),").unwrap();
    }
    writeln!(code, "];").unwrap();
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    std::fs::write(out.join("readers.rs"), code).expect("the build folder can be written");
}
