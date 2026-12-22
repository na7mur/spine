// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
//! The incident log: one entry per thing that went wrong, however many lines said so.
use crate::history::read_text;
use crate::run::Problem;
use crate::text::{clean, clean_names, now, stamp_iso};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Incidents {
    pub list: Vec<Value>,
    data: PathBuf,
}

pub fn append(path: &Path, text: &str) {
    let _ = try_append(path, text);
}

/// Like `append`, and says whether the text was written.
pub fn try_append(path: &Path, text: &str) -> bool {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .is_ok()
}

fn s<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or("")
}

fn lines_of(item: &Value) -> usize {
    item["lines"].as_array().map_or(0, Vec::len)
}

impl Incidents {
    pub fn load(data: &Path) -> Self {
        let mut known: Vec<Value> = vec![];
        let text = read_text(&data.join("incidents.jsonl")).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        for line in lines.iter().skip(lines.len().saturating_sub(200)) {
            let Ok(item) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            match known.iter_mut().find(|k| k["id"] == item["id"]) {
                Some(old) => *old = item,
                None => known.push(item),
            }
        }
        known.drain(..known.len().saturating_sub(50));
        Incidents {
            list: known,
            data: data.to_path_buf(),
        }
    }

    fn save(&self, item: &Value, markdown: bool) {
        // What a build printed may hold a password or a key: the files must not keep it either.
        let item = &crate::text::hide_secrets_in(item.clone());
        append(&self.data.join("incidents.jsonl"), &format!("{item}\n"));
        if markdown {
            let lines: Vec<&str> = item["lines"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            append(
                &self.data.join("incidents.md"),
                &format!(
                    "\n## {} {}: {}\nStep: {}. Next: {}\nLog: {}\n\n```\n{}\n```\n",
                    s(item, "time"),
                    s(item, "severity").to_uppercase(),
                    s(item, "reason"),
                    s(item, "step"),
                    s(item, "next"),
                    s(item, "log"),
                    lines.join("\n")
                ),
            );
        }
    }

    /// Returns (title, text) when it is new and worth a notification.
    pub fn add(&mut self, run_id: &str, log: &str, p: &Problem) -> Option<(String, String)> {
        let mut category = p.category.clone();
        let mine = |list: &[Value], category: &str| {
            list.iter()
                .position(|i| i["run"] == run_id && i["category"] == category)
        };
        if let Some(note) = &p.resolve {
            if let Some(i) = mine(&self.list, &category) {
                let reason = format!("{} {note}", s(&self.list[i], "reason"));
                self.list[i]["severity"] = json!("resolved");
                self.list[i]["reason"] = json!(reason);
                let item = self.list[i].clone();
                self.save(&item, true);
            }
            return None;
        }
        // One failure makes many lines: keep them in the incident that already explains it.
        if category == "stopped" {
            if let Some(other) = ["compile", "tests", "smoke", "leak"]
                .iter()
                .find(|c| mine(&self.list, c).is_some())
            {
                category = other.to_string();
            }
        } else if ["warning", "tests", "compile"].contains(&category.as_str())
            && mine(&self.list, "stopped").is_some_and(|i| self.list[i]["severity"] != "resolved")
        {
            return None;
        }
        // A report taken back does not stand for a later, real one: that is new again.
        if let Some(i) = mine(&self.list, &category) {
            if self.list[i]["withdrawn"] == true {
                self.list.remove(i);
            }
        }
        let at = mine(&self.list, &category);
        let fresh = at.is_none();
        let mut item = at.map(|i| self.list[i].clone()).unwrap_or_else(|| {
            json!({"id": format!("{run_id}-{category}"), "run": run_id, "category": category, "log": log,
                   "time": stamp_iso(now()), "severity": p.severity})
        });
        let mut update = serde_json::Map::new();
        for (key, value) in [
            ("reason", &p.reason),
            ("next", &p.next),
            ("step", &p.step),
            ("severity", &p.severity),
        ] {
            if !value.is_empty() {
                update.insert(key.into(), json!(value));
            }
        }
        if !p.lines.is_empty() {
            update.insert("lines".into(), json!(p.lines));
        }
        if !fresh {
            if !(item["severity"] == "warning" && p.severity == "error") && category == "warning" {
                return None;
            }
            if p.category == "stopped" && category == "smoke" {
                update.remove("reason"); // the failed check says more than "the build stopped"
            }
            if p.lines.len() < lines_of(&item) && p.category != "stopped" {
                update.remove("lines");
            }
        }
        let before = item.clone();
        if let (Some(map), Value::Object(update)) =
            (item.as_object_mut(), clean(Value::Object(update)))
        {
            map.extend(update);
        }
        item["log"] = json!(clean_names(log));
        match at {
            Some(i) => self.list[i] = item.clone(),
            None => {
                self.list.push(item.clone());
                self.list.drain(..self.list.len().saturating_sub(50));
            }
        }
        if fresh || item != before {
            self.save(&item, fresh || item["reason"] != before["reason"]);
        }
        (fresh && item["severity"] == "error").then(|| {
            (
                format!("Spine: problem in {}", s(&item, "step")),
                s(&item, "reason").to_string(),
            )
        })
    }

    /// Takes back a report that turned out wrong.  Only when it still says exactly that.
    pub fn withdraw(&mut self, run_id: &str, reason: &str, note: &str) {
        for i in 0..self.list.len() {
            let item = &self.list[i];
            if item["run"] == run_id && item["reason"] == reason && item["severity"] != "resolved" {
                self.list[i]["severity"] = json!("resolved");
                self.list[i]["withdrawn"] = json!(true);
                self.list[i]["reason"] = json!(format!("{reason} {note}"));
                let item = self.list[i].clone();
                self.save(&item, true);
            }
        }
    }

    /// The run already has an error reported.
    pub fn failed(&self, run_id: &str) -> bool {
        self.list
            .iter()
            .any(|i| i["run"] == run_id && i["severity"] == "error")
    }

    pub fn latest_error(&self) -> Option<&Value> {
        self.list.iter().rev().find(|i| i["severity"] == "error")
    }
}
