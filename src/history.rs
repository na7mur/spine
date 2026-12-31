// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! Past step times and test times.
use crate::re;
use crate::text::median;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct History {
    path: PathBuf,
    writable: bool,
    /// The file exists but could not be read (another program had it open): it is not overwritten until it can be.
    unread: bool,
    pub stages: BTreeMap<String, Vec<f64>>,
    /// Test names in the order the suite runs them.
    pub names: Vec<String>,
    pub tests: HashMap<String, Vec<f64>>,
    pub overhead: BTreeMap<String, Vec<f64>>,
    pub runs: Vec<String>,
    pub crates: u64,
    /// Step order of the last passed build, per project.
    pub plans: BTreeMap<String, Vec<String>>,
}

fn numbers(v: &Value) -> Vec<f64> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_f64).collect(),
        other => other.as_f64().into_iter().collect(),
    }
}

fn keep_last(list: &mut Vec<f64>, n: usize) {
    let extra = list.len().saturating_sub(n);
    list.drain(..extra);
}

/// A small text file.  Windows PowerShell's `>` and `Out-File` write UTF-16, so that is read too.
pub fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if let Some(units) = wide_units(&bytes) {
        return String::from_utf16(&units).ok();
    }
    let text = String::from_utf8(bytes).ok()?;
    Some(
        text.strip_prefix('\u{feff}')
            .map(str::to_string)
            .unwrap_or(text),
    )
}

/// None when the bytes do not begin with a UTF-16 mark.
fn wide_units(bytes: &[u8]) -> Option<Vec<u16>> {
    let read = match bytes.get(..2)? {
        [0xFF, 0xFE] => u16::from_le_bytes,
        [0xFE, 0xFF] => u16::from_be_bytes,
        _ => return None,
    };
    let pairs = bytes[2..].chunks_exact(2);
    Some(pairs.map(|p| read([p[0], p[1]])).collect())
}

/// The lines of a list a person or a script adds to (watch.txt).  One line in another encoding must not lose the rest,
/// so what cannot be read is replaced, not refused.
pub fn read_list(path: &Path) -> Vec<String> {
    let Ok(bytes) = std::fs::read(path) else {
        return vec![];
    };
    let text = match wide_units(&bytes) {
        Some(units) => String::from_utf16_lossy(&units),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    };
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// (classname::name, seconds) for every test case in a junit file.
pub fn junit_cases(path: &Path) -> Vec<(String, f64)> {
    let Some(text) = read_text(path) else {
        return vec![];
    };
    let unescape = |s: &str| {
        s.replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    };
    re!(r#"<testcase\s((?:[^>"]|"[^"]*")*)>"#)
        .captures_iter(&text)
        .map(|c| {
            let attrs = &c[1];
            let get = |re: &regex::Regex| {
                re.captures(attrs)
                    .map(|m| unescape(&m[1]))
                    .unwrap_or_default()
            };
            let class = get(re!(r#"\bclassname="([^"]*)""#));
            let name = get(re!(r#"(?:^|\s)name="([^"]*)""#));
            let time = get(re!(r#"\btime="([^"]*)""#)).parse().unwrap_or(0.0);
            (format!("{class}::{name}"), time)
        })
        .collect()
}

/// Moves a file that cannot be understood out of the way, whole, so the next save cannot destroy it.  Only the three
/// newest such copies are kept.  Returns where it went.
pub fn set_aside(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let folder = path.parent()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut target = folder.join(format!("{stem}.bad-{stamp}{ext}"));
    let mut n = 1;
    while target.exists() {
        target = folder.join(format!("{stem}.bad-{stamp}-{n}{ext}"));
        n += 1;
    }
    std::fs::rename(path, &target).ok()?;
    let prefix = format!("{stem}.bad-");
    let mut old: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    old.sort();
    for (_, extra) in old.iter().rev().skip(3) {
        let _ = std::fs::remove_file(extra);
    }
    Some(target)
}

impl History {
    pub fn load(path: &Path, writable: bool) -> Self {
        let mut h = History {
            path: path.to_path_buf(),
            writable,
            ..Default::default()
        };
        let data = match std::fs::read(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return h,
            Err(_) => {
                // Held open by something else for a moment: leave it alone, and look again when there is news to save.
                h.unread = true;
                return h;
            }
            Ok(bytes) => String::from_utf8(bytes)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok()),
        };
        let Some(data) = data else {
            // Damaged (cut short, emptied, garbage): kept as it is, and Spine starts from nothing.
            let moved = set_aside(path);
            if moved.is_none() {
                // Could not be moved out of the way (another program holds it): it is left as it is, not written over.
                h.unread = true;
            }
            if let Some(kept) = moved {
                crate::incidents::append(
                    &path.with_file_name("service.log"),
                    &format!(
                        "{} {} could not be read and was kept as {}\n",
                        crate::text::stamp_minute(crate::text::now()),
                        path.file_name().unwrap_or_default().to_string_lossy(),
                        kept.file_name().unwrap_or_default().to_string_lossy()
                    ),
                );
            }
            return h;
        };
        h.fill(&data);
        h
    }

    fn fill(&mut self, data: &Value) {
        let h = self;
        let pairs = |key: &str| -> Vec<(String, Vec<f64>)> {
            data[key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|e| Some((e["n"].as_str()?.to_string(), numbers(&e["t"]))))
                        .collect()
                })
                .unwrap_or_default()
        };
        for (n, t) in pairs("stages") {
            if n.contains('|') && !t.is_empty() {
                h.stages.insert(n, t);
            }
        }
        for (n, t) in pairs("tests") {
            if h.tests.insert(n.clone(), t).is_none() {
                h.names.push(n);
            }
        }
        if let Some(o) = data["overhead"].as_object() {
            h.overhead = o.iter().map(|(k, v)| (k.clone(), numbers(v))).collect();
        }
        h.runs = data["runs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        h.crates = data["crates"].as_u64().unwrap_or(0);
        h.plans = serde_json::from_value(data["plans"].clone()).unwrap_or_default();
    }

    /// Puts what was learned in this session on top of what the file holds.
    fn merge_into(&mut self, mut disk: History) {
        for (k, mut newer) in std::mem::take(&mut self.stages) {
            let list = disk.stages.entry(k).or_default();
            list.append(&mut newer);
            keep_last(list, 10);
        }
        if !self.names.is_empty() {
            disk.names = std::mem::take(&mut self.names);
            disk.tests = std::mem::take(&mut self.tests);
        }
        for (k, mut newer) in std::mem::take(&mut self.overhead) {
            let list = disk.overhead.entry(k).or_default();
            list.append(&mut newer);
            keep_last(list, 10);
        }
        disk.runs.append(&mut self.runs);
        if self.crates > 0 {
            disk.crates = self.crates;
        }
        disk.plans.append(&mut self.plans);
        disk.path = std::mem::take(&mut self.path);
        disk.writable = self.writable;
        *self = disk;
    }

    pub fn samples(&self, kind: &str, stage: &str) -> Vec<f64> {
        if let Some(own) = self.stages.get(&format!("{kind}|{stage}")) {
            return own.clone();
        }
        let end = format!("|{stage}");
        self.stages
            .iter()
            .filter(|(k, _)| k.ends_with(&end))
            .flat_map(|(_, v)| v.iter().copied())
            .collect()
    }

    pub fn usual(&self, kind: &str, stage: &str) -> Option<f64> {
        median(&self.samples(kind, stage))
    }

    pub fn add(&mut self, kind: &str, stage: &str, seconds: f64) {
        let list = self.stages.entry(format!("{kind}|{stage}")).or_default();
        list.push((seconds * 10.0).round() / 10.0);
        keep_last(list, 10);
    }

    pub fn add_junit(&mut self, path: &Path) {
        let mut names = Vec::new();
        let mut tests = HashMap::new();
        for (key, time) in junit_cases(path) {
            if !tests.contains_key(&key) {
                let mut list = self.tests.get(&key).cloned().unwrap_or_default();
                list.push(time);
                keep_last(&mut list, 10);
                tests.insert(key.clone(), list);
                names.push(key);
            }
        }
        // A hand-picked run of a few tests must not replace the whole suite's order.
        if !names.is_empty() && names.len() * 2 >= self.names.len() {
            self.names = names;
            self.tests = tests;
        }
    }

    pub fn save(&mut self) {
        if !self.writable {
            return;
        }
        if self.unread {
            // The file could not be read at start: read it now, and never write over what has not been seen.
            let bytes = match std::fs::read(&self.path) {
                Ok(bytes) => bytes,
                // Gone since: there is nothing left to protect, and what was learned must still be kept.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => b"{}".to_vec(),
                Err(_) => return,
            };
            let parsed = String::from_utf8(bytes)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')).ok());
            let mut disk = History::default();
            match parsed {
                Some(data) => disk.fill(&data),
                None => {
                    if set_aside(&self.path).is_none() {
                        return;
                    }
                }
            }
            self.unread = false;
            self.merge_into(disk);
        }
        let data = json!({
            "stages": self.stages.iter().map(|(n, t)| json!({"n": n, "t": t})).collect::<Vec<_>>(),
            "tests": self.names.iter().map(|n| json!({"n": n, "t": self.tests.get(n)})).collect::<Vec<_>>(),
            "overhead": self.overhead,
            "runs": self.runs.iter().skip(self.runs.len().saturating_sub(200)).collect::<Vec<_>>(),
            "crates": self.crates,
            "plans": self.plans,
        });
        let tmp = self.path.with_extension("tmp");
        // Written and flushed before it replaces the old file: a power cut must not leave an empty one.
        let written = std::fs::File::create(&tmp).and_then(|mut f| {
            f.write_all(data.to_string().as_bytes())?;
            f.sync_all()
        });
        if written.is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_that_could_not_be_read_and_then_went_away_is_still_saved() {
        let path = std::env::temp_dir().join(format!("spine-gone-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut h = History::load(&path, true);
        h.unread = true; // as when another program held it open at the start
        h.add("build", "compile", 4.0);
        h.save();
        let again = History::load(&path, true);
        assert_eq!(again.usual("build", "compile"), Some(4.0));
        let _ = std::fs::remove_file(&path);
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spine-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn kept(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("history.bad-")
            })
            .collect()
    }

    #[test]
    fn a_damaged_file_is_kept_not_replaced() {
        for garbage in ["", "{\"stages\": [", "not json at all"] {
            let dir = folder("damaged");
            let path = dir.join("history.json");
            std::fs::write(&path, garbage).unwrap();
            let mut h = History::load(&path, true);
            assert!(h.stages.is_empty());
            h.add("build", "tests", 5.0);
            h.save();
            let copies = kept(&dir);
            assert_eq!(copies.len(), 1, "the damaged file is kept for {garbage:?}");
            assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), garbage);
            let fresh = History::load(&path, true);
            assert_eq!(fresh.usual("build", "tests"), Some(5.0));
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    // Windows keeps other programs out of an open file; elsewhere there is nothing to test.
    #[cfg(windows)]
    #[test]
    fn a_damaged_file_that_cannot_be_moved_is_not_written_over() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("stuck");
        let path = dir.join("history.json");
        std::fs::write(&path, "{cut off").unwrap();
        // Open for reading with no delete sharing: readable, but not renamable.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        let mut h = History::load(&path, true);
        h.add("build", "tests", 5.0);
        h.save();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{cut off",
            "the damaged file is still there"
        );
        drop(held);
        h.save();
        assert_eq!(kept(&dir).len(), 1, "once it can be moved, it is kept");
        assert_eq!(
            History::load(&path, true).usual("build", "tests"),
            Some(5.0)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Windows keeps other programs out of an open file; elsewhere there is nothing to test.
    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_not_overwritten() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = folder("locked");
        let path = dir.join("history.json");
        let mut before = History::load(&path, true);
        for _ in 0..3 {
            before.add("build", "tests", 40.0);
        }
        before.save();
        let original = std::fs::read_to_string(&path).unwrap();
        // Another program has it open and shares nothing.
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let mut h = History::load(&path, true);
        h.add("build", "tests", 41.0);
        h.save();
        drop(held);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            original,
            "nothing was written over it"
        );
        h.save();
        let merged = History::load(&path, true);
        assert_eq!(
            merged.samples("build", "tests"),
            vec![40.0, 40.0, 40.0, 41.0]
        );
        assert!(kept(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
