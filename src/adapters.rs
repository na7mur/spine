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
    // "C# tests" and "C++ tests" make the same folder name: the second gets a folder of its own.
    let aside = |own: &str| all.join(format!(".old-{own}"));
    let free_for_this = |own: &String| {
        let there = name_in(&all.join(own)).or_else(|| name_in(&aside(own)));
        match there {
            Some(other) => same_name(&other, &name),
            None => !all.join(own).exists(),
        }
    };
    let own = std::iter::once(own.clone())
        .chain((2..).map(|n| format!("{own}-{n}")))
        .find(free_for_this)
        .unwrap_or(own);
    let home = all.join(&own);
    let failed = |what: &str, e: std::io::Error| format!("Spine could not {what}: {e}");
    let stamp = format!("{}-{:.0}", std::process::id(), now() * 1000.0);
    let fresh = all.join(format!(".new-{own}-{stamp}"));
    let old = aside(&own);
    std::fs::create_dir_all(&fresh).map_err(|e| failed("make its folder", e))?;
    let words = json!({"name": name, "for": short(about, 220), "project": short(project, 200),
                       "saved": now(), "made_with": env!("CARGO_PKG_VERSION")});
    let made = std::fs::copy(program, fresh.join("spine.exe"))
        .and_then(|_| std::fs::write(fresh.join(ABOUT), format!("{words:#}\n")))
        .map_err(|e| failed("copy the program", e))
        .and_then(|()| {
            tuck_away(&old, &home).map_err(|e| failed("keep the earlier one", e))?;
            if home.exists() {
                moved(&home, &old)
                    .map_err(|e| failed("move the earlier one aside (is it running?)", e))?;
            }
            moved(&fresh, &home).map_err(|e| {
                let _ = std::fs::rename(&old, &home);
                failed("put it in its place", e)
            })
        });
    if let Err(why) = made {
        // Only what this call made itself: its folder has a name of its own.
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(why);
    }
    let had = old.exists();
    // The new one is in place whatever happens now; what cannot be tidied is tidied by the next save.
    let note = match tuck_away(&old, &home) {
        Ok(()) if had => " The one before it is kept in its folder \"earlier\".",
        Ok(()) => "",
        Err(_) => " The one before it is kept beside it for now.",
    };
    Ok(format!(
        "Saved the adapter \"{name}\" in {}.{note}",
        home.display()
    ))
}

fn name_in(home: &Path) -> Option<String> {
    let about: Value = serde_json::from_str(&read_text(&home.join(ABOUT))?).ok()?;
    about["name"].as_str().map(str::to_string)
}

fn same_name(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
    plain(a) == plain(b)
}

/// Windows moves no folder while a file in it is open, and a window reads each list once a second: try for a second.
fn moved(from: &Path, to: &Path) -> std::io::Result<()> {
    for _ in 0..10 {
        if std::fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::fs::rename(from, to)
}

/// Puts the adapter that was moved aside, with the ones before it, under `earlier` of the one now in its place.  When
/// nothing is in its place (a save was cut off there) it goes back.  Nothing is ever deleted or written over.
fn tuck_away(old: &Path, home: &Path) -> std::io::Result<()> {
    if !old.exists() {
        return Ok(());
    }
    if !home.exists() {
        return std::fs::rename(old, home);
    }
    let kept = home.join(EARLIER);
    std::fs::create_dir_all(&kept)?;
    let free = |from: u32| {
        (from..)
            .find(|n| !kept.join(n.to_string()).exists())
            .unwrap_or(from)
    };
    let mut before: Vec<(u32, PathBuf)> = std::fs::read_dir(old.join(EARLIER))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_str()?.parse().ok()?, e.path())))
        .collect();
    before.sort();
    let mut last = 0;
    for (n, path) in before {
        last = free(n);
        std::fs::rename(path, kept.join(last.to_string()))?;
    }
    // Empty by now; when it is not, it stays where it is and moves along.
    let _ = std::fs::remove_dir(old.join(EARLIER));
    moved(old, &kept.join(free(last + 1).to_string()))
}

/// Every adapter that is whole, newest first.
pub fn list(data: &Path) -> Vec<Value> {
    let mut found: Vec<Value> = std::fs::read_dir(folder(data))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // One moved aside by a save that was cut off is still the one there is.
            match name.strip_prefix(".old-") {
                Some(own) => !folder(data).join(own).exists(),
                None => !name.starts_with('.'),
            }
        })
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
            "Shop caf\u{e9} tests",
            &exe,
            "reads  the\nshop's log",
            "shop"
        )
        .is_ok());
        let home = folder(&data).join("shop-caf\u{e9}-tests");
        for (n, bytes) in [(1, b"MZ two"), (2, b"MZ six")] {
            assert!(std::fs::write(&exe, bytes).is_ok());
            assert!(save(&data, "shop  caf\u{e9} tests", &exe, "", "").is_ok());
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

    /// The PC goes off between any two steps of a save: what was kept is still there after the next one.
    #[test]
    fn a_save_that_was_cut_off_loses_nothing() {
        for in_place in [false, true] {
            let (data, exe) = fresh("cut");
            for bytes in [b"MZ one", b"MZ two"] {
                assert!(std::fs::write(&exe, bytes).is_ok());
                assert!(save(&data, "shop", &exe, "", "").is_ok());
            }
            let home = folder(&data).join("shop");
            assert!(std::fs::rename(&home, folder(&data).join(".old-shop")).is_ok());
            assert_eq!(list(&data).len(), 1, "it is still shown");
            if in_place {
                assert!(std::fs::create_dir_all(&home).is_ok());
                assert!(std::fs::write(home.join("spine.exe"), b"MZ six").is_ok());
            }
            assert!(std::fs::write(&exe, b"MZ end").is_ok());
            assert!(save(&data, "shop", &exe, "", "").is_ok());
            let mut kept: Vec<Vec<u8>> = std::fs::read_dir(home.join(EARLIER))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| std::fs::read(e.path().join("spine.exe")).ok())
                .collect();
            kept.sort();
            let mut all: Vec<Vec<u8>> = vec![b"MZ one".to_vec(), b"MZ two".to_vec()];
            if in_place {
                all.insert(1, b"MZ six".to_vec());
            }
            assert_eq!(kept, all);
            assert_eq!(
                std::fs::read(home.join("spine.exe")).ok(),
                Some(b"MZ end".to_vec())
            );
            let _ = std::fs::remove_dir_all(&data);
        }
    }

    /// An adapter that is running cannot be moved: the new one is refused, and the old one keeps all it has.
    #[test]
    fn a_save_that_is_refused_leaves_the_old_one_whole() {
        let (data, exe) = fresh("busy");
        for _ in 0..2 {
            assert!(save(&data, "shop", &exe, "", "").is_ok());
        }
        let home = folder(&data).join("shop");
        let open = std::fs::File::open(home.join("spine.exe"));
        let said = save(&data, "shop", &exe, "", "");
        assert!(said.is_err(), "{said:?}");
        drop(open);
        assert_eq!(list(&data).first().map(|a| a["earlier"] == 1), Some(true));
        let left = std::fs::read_dir(folder(&data)).map_or(0, Iterator::count);
        assert_eq!(left, 1, "an unfinished copy was left");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn two_names_that_make_one_folder_name_are_two_adapters() {
        let (data, exe) = fresh("twins");
        for name in ["C# tests", "C++ tests", "c# Tests", "C++ tests"] {
            assert!(save(&data, name, &exe, "", "").is_ok());
        }
        let mut all: Vec<String> = list(&data)
            .iter()
            .map(|a| format!("{} {}", a["name"].as_str().unwrap_or(""), a["earlier"]))
            .collect();
        all.sort();
        assert_eq!(all, ["C++ tests 1", "c# Tests 1"]);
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
