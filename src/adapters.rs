// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Adapters: Spines that were rebuilt for one task or project, kept so they can be found again.
//!
//! Each has a folder of its own in `adapters`, in Spine's data folder on this PC, with the program and `adapter.json`
//! (its name, what it is for, the project and the day).  Spine only keeps and shows them: it never starts one, never
//! sends one anywhere, and never deletes one.  Saving under a name that is taken puts the earlier one in `earlier`.

use monitor_core::history::read_text;
use monitor_core::text::{hide_secrets, now, stamp_minute};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const ABOUT: &str = "adapter.json";
const EARLIER: &str = "earlier";

pub fn folder(data: &Path) -> PathBuf {
    data.join("adapters")
}

/// A folder name from what somebody typed: letters and digits of any language, the rest as one dash.
fn folder_name(name: &str) -> Option<String> {
    let dashed: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let words: Vec<&str> = dashed.split('-').filter(|w| !w.is_empty()).collect();
    let made: String = words.join("-").chars().take(60).collect();
    let made = made.trim_end_matches('-').to_string();
    // Names Windows keeps for devices cannot be folders.
    let device = ["con", "prn", "aux", "nul"].contains(&made.as_str())
        || (made.chars().count() == 4 && (made.starts_with("com") || made.starts_with("lpt")));
    match made.as_str() {
        "" => None,
        _ if device => Some(format!("{made}-adapter")),
        _ => Some(made),
    }
}

/// A Windows program begins with these two letters.
fn is_program(file: &Path) -> bool {
    use std::io::Read;
    let mut start = [0u8; 2];
    std::fs::File::open(file)
        .and_then(|mut f| f.read_exact(&mut start))
        .is_ok()
        && start == *b"MZ"
}

fn short(words: &str, most: usize) -> String {
    let one_line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    hide_secrets(&one_line).chars().take(most).collect()
}

/// Keeps a copy of `program` under `name`.  Everything is made in a folder beside it first, so an adapter is there whole
/// or not at all.
pub fn save(
    data: &Path,
    name: &str,
    program: &str,
    about: &str,
    project: &str,
) -> Result<String, String> {
    let name = short(name, 60);
    let Some(own) = folder_name(&name) else {
        return Err("Give the adapter a name with letters or digits.".into());
    };
    let program = Path::new(program);
    if !is_program(program) {
        return Err(
            "That is not a Windows program. Give the .exe that was built: --program \"<file>\"."
                .into(),
        );
    }
    let all = folder(data);
    let (home, fresh) = (all.join(&own), all.join(format!(".new-{own}")));
    let failed = |what: &str, e: std::io::Error| format!("Spine could not {what}: {e}");
    if fresh.exists() {
        std::fs::remove_dir_all(&fresh).map_err(|e| failed("clear an unfinished copy", e))?;
    }
    std::fs::create_dir_all(&fresh).map_err(|e| failed("make its folder", e))?;
    std::fs::copy(program, fresh.join("spine.exe")).map_err(|e| failed("copy the program", e))?;
    let at = now();
    let words = json!({"name": name, "for": short(about, 300), "project": short(project, 200),
                       "saved": at, "made_with": env!("CARGO_PKG_VERSION")});
    std::fs::write(fresh.join(ABOUT), format!("{words:#}\n"))
        .map_err(|e| failed("write what it is", e))?;
    if home.exists() {
        // The earlier ones move along, and the one that was there joins them.
        let kept = fresh.join(EARLIER);
        if home.join(EARLIER).is_dir() {
            std::fs::rename(home.join(EARLIER), &kept)
                .map_err(|e| failed("keep the earlier ones", e))?;
        }
        std::fs::create_dir_all(&kept).map_err(|e| failed("keep the earlier one", e))?;
        let number = (1..)
            .find(|n| !kept.join(n.to_string()).exists())
            .unwrap_or(1);
        std::fs::rename(&home, kept.join(number.to_string()))
            .map_err(|e| failed("keep the earlier one (is it running?)", e))?;
    }
    std::fs::rename(&fresh, &home).map_err(|e| failed("put it in its place", e))?;
    Ok(format!(
        "Saved the adapter \"{name}\" in {}",
        home.display()
    ))
}

/// Every adapter that is whole, newest first.
pub fn list(data: &Path) -> Vec<Value> {
    let mut found: Vec<Value> = std::fs::read_dir(folder(data))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| {
            let home = e.path();
            let mut one: Value = serde_json::from_str(&read_text(&home.join(ABOUT))?).ok()?;
            if !one["name"].is_string() || !home.join("spine.exe").is_file() {
                return None;
            }
            let at = one["saved"].as_f64().unwrap_or(0.0);
            one["day"] = json!(stamp_minute(at));
            one["earlier"] =
                json!(std::fs::read_dir(home.join(EARLIER)).map_or(0, Iterator::count));
            Some(one)
        })
        .collect();
    found.sort_by(|a, b| {
        let at = |v: &Value| v["saved"].as_f64().unwrap_or(0.0);
        at(b).total_cmp(&at(a))
    });
    found
}

/// The list as `spine --adapters` prints it.
pub fn printed(data: &Path) -> String {
    let all = list(data);
    if all.is_empty() {
        return "No adapters yet. Save one with: spine --save-adapter \"<name>\" --program \"<built .exe>\" --for \"<what it is for>\" --project \"<project>\"".into();
    }
    let mut out = format!("Kept in {}\n", folder(data).display());
    for a in all {
        let word = |k: &str| a[k].as_str().unwrap_or("").to_string();
        out += &format!("\n{}  ({})\n", word("name"), word("day"));
        for (label, key) in [("for", "for"), ("project", "project")] {
            if !word(key).is_empty() {
                out += &format!("  {label}: {}\n", word(key));
            }
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh(name: &str) -> (PathBuf, String) {
        let data = std::env::temp_dir().join(format!("spine-ad-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        assert!(std::fs::create_dir_all(&data).is_ok());
        let exe = data.join("built.exe");
        assert!(std::fs::write(&exe, b"MZ one").is_ok());
        (data.clone(), exe.to_string_lossy().into_owned())
    }

    #[test]
    fn an_adapter_is_kept_found_again_and_an_earlier_one_is_never_lost() {
        let (data, exe) = fresh("keep");
        assert!(list(&data).is_empty());
        assert!(save(
            &data,
            "Shop: caf\u{e9} tests",
            &exe,
            "reads  the\nshop's log",
            "shop"
        )
        .is_ok());
        let home = folder(&data).join("shop-caf\u{e9}-tests");
        for (n, bytes) in [(1, b"MZ two"), (2, b"MZ six")] {
            assert!(std::fs::write(&exe, bytes).is_ok());
            assert!(save(&data, "shop caf\u{e9} tests", &exe, "", "").is_ok());
            assert_eq!(
                std::fs::read(home.join("spine.exe")).ok().as_deref(),
                Some(&bytes[..])
            );
            assert_eq!(list(&data).first().map(|a| a["earlier"] == n), Some(true));
        }
        let first = home.join("earlier").join("1");
        assert_eq!(
            std::fs::read(first.join("spine.exe")).ok().as_deref(),
            Some(&b"MZ one"[..])
        );
        assert!(read_text(&first.join(ABOUT)).is_some_and(|t| t.contains("reads the shop's log")));
        assert_eq!(list(&data).len(), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_name_cannot_lead_out_of_the_folder() {
        assert_eq!(folder_name("..\\..\\Windows").as_deref(), Some("windows"));
        assert_eq!(folder_name("C:/x").as_deref(), Some("c-x"));
        assert_eq!(folder_name("nul").as_deref(), Some("nul-adapter"));
        assert_eq!(folder_name("COM1").as_deref(), Some("com1-adapter"));
        for bad in ["", " .. ", "///"] {
            assert_eq!(folder_name(bad), None);
        }
        assert!(folder_name(&"a ".repeat(200)).is_some_and(|n| n.len() <= 60 && !n.ends_with('-')));
    }

    #[test]
    fn what_is_not_a_program_or_not_whole_is_not_an_adapter() {
        let (data, exe) = fresh("odd");
        let text = data.join("notes.exe");
        assert!(std::fs::write(&text, "hello").is_ok());
        assert!(save(&data, "x", &text.to_string_lossy(), "", "").is_err());
        assert!(save(&data, "x", "C:\\nowhere\\a.exe", "", "").is_err());
        assert!(save(&data, "good", &exe, "", "").is_ok());
        let half = folder(&data).join("half");
        assert!(std::fs::create_dir_all(&half).is_ok());
        assert!(std::fs::write(half.join(ABOUT), "{\"name\": \"half\"}").is_ok());
        assert!(std::fs::create_dir_all(folder(&data).join(".new-cut")).is_ok());
        assert_eq!(list(&data).len(), 1);
        assert!(printed(&data).contains("good"));
        let _ = std::fs::remove_dir_all(&data);
    }
}
