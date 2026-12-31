// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! Overall progress: the to-do list of each Claude session, as the status line mod reports it.  No model is involved.

use monitor_core::text::{clean_names, cut, median};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Step {
    name: String,
    state: &'static str,
    started: Option<f64>,
    seconds: Option<f64>,
}

struct Job {
    session: String,
    title: String,
    steps: Vec<Step>,
    updated: f64,
}

#[derive(Default)]
pub struct Jobs {
    path: PathBuf,
    jobs: Vec<Job>,
    /// (session, folder name, last heard from): the sessions the status line is running in.
    open: Vec<(String, String, f64)>,
    /// How long finished steps took, newest last: where the time left comes from.
    took: Vec<f64>,
}

fn state(code: &str) -> &'static str {
    match code {
        "c" => "done",
        "i" => "now",
        _ => "todo",
    }
}

impl Jobs {
    pub fn load(data: &Path) -> Self {
        let path = data.join("jobs.json");
        let took = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<f64>>(&t).ok())
            .unwrap_or_default();
        let mut jobs = Jobs {
            path,
            jobs: vec![],
            open: vec![],
            took,
        };
        jobs.restore();
        jobs
    }

    /// The to-do lists as they were: a restart or an update must not wipe the bars.
    fn restore(&mut self) {
        let kept: Vec<Value> = std::fs::read_to_string(self.open_file())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        for job in kept.iter().take(8) {
            let steps = job["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    Some(Step {
                        name: s[0].as_str()?.to_string(),
                        state: state(s[1].as_str()?),
                        started: s[2].as_f64(),
                        seconds: s[3].as_f64(),
                    })
                })
                .collect();
            self.jobs.push(Job {
                session: job["s"].as_str().unwrap_or("").to_string(),
                title: job["t"].as_str().unwrap_or("").to_string(),
                steps,
                updated: job["at"].as_f64().unwrap_or(0.0),
            });
        }
    }

    fn open_file(&self) -> PathBuf {
        self.path.with_file_name("jobs-open.json")
    }

    fn keep(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let jobs: Vec<Value> = self
            .jobs
            .iter()
            .map(|j| {
                let steps: Vec<Value> = j
                    .steps
                    .iter()
                    .map(|s| {
                        let code = match s.state {
                            "done" => "c",
                            "now" => "i",
                            _ => "p",
                        };
                        json!([s.name, code, s.started, s.seconds])
                    })
                    .collect();
                json!({"s": j.session, "t": j.title, "at": j.updated, "steps": steps})
            })
            .collect();
        let _ = std::fs::write(self.open_file(), json!(jobs).to_string());
    }

    /// Takes one report: {"s": session, "t": title, "steps": [[name, "p" | "i" | "c"], ...]}.
    pub fn report(&mut self, text: &str, now: f64) -> bool {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        let (Some(session), Some(list)) = (v["s"].as_str(), v["steps"].as_array()) else {
            return false;
        };
        let at = self.jobs.iter().position(|j| j.session == session);
        let old = at.map(|i| self.jobs.remove(i));
        let mut learned = false;
        // How often a name has come by: the second "Run tests" of a list is not the first one.
        let mut met: Vec<String> = vec![];
        let steps: Vec<Step> = list
            .iter()
            .take(60)
            .filter_map(|item| {
                let name = clean_names(cut(item[0].as_str()?, 80));
                let state = state(item[1].as_str()?);
                let nth = met.iter().filter(|m| **m == name).count();
                met.push(name.clone());
                let before = old
                    .as_ref()
                    .and_then(|j| j.steps.iter().filter(|s| s.name == name).nth(nth));
                let mut started = before.and_then(|s| s.started);
                let mut seconds = before.and_then(|s| s.seconds);
                if state == "now" {
                    started.get_or_insert(now);
                }
                if state == "done" && seconds.is_none() {
                    // Only a step we saw begin has a known length.
                    seconds = started.map(|t| now - t);
                    if let Some(s) = seconds.filter(|s| *s >= 1.0) {
                        self.took.push(s);
                        learned = true;
                    }
                }
                Some(Step {
                    name,
                    state,
                    started,
                    seconds,
                })
            })
            .collect();
        if !steps.is_empty() {
            let title = clean_names(cut(v["t"].as_str().unwrap_or(""), 60));
            self.jobs.push(Job {
                session: session.to_string(),
                title,
                steps,
                updated: now,
            });
        }
        if self.jobs.len() > 8 {
            self.jobs.remove(0);
        }
        if learned {
            let extra = self.took.len().saturating_sub(100);
            self.took.drain(..extra);
            let _ = std::fs::write(&self.path, json!(self.took).to_string());
        }
        self.keep();
        true
    }

    /// A session saying it is there: {"s": session, "t": folder name}.
    pub fn seen(&mut self, text: &str, now: f64) -> bool {
        let Ok(v) = serde_json::from_str::<Value>(text) else {
            return false;
        };
        let Some(session) = v["s"].as_str() else {
            return false;
        };
        self.open.retain(|o| o.0 != session && now - o.2 < 30.0);
        if self.open.len() < 20 {
            let title = cut(v["t"].as_str().unwrap_or(""), 60).to_string();
            self.open.push((cut(session, 80).to_string(), title, now));
        }
        true
    }

    /// Sessions heard from in the last half minute, in a steady order.
    pub fn sessions(&self, now: f64) -> Value {
        let mut list: Vec<&(String, String, f64)> =
            self.open.iter().filter(|o| now - o.2 < 30.0).collect();
        list.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        Value::Array(
            list.iter()
                .map(|o| json!({"id": o.0, "title": o.1}))
                .collect(),
        )
    }

    /// The jobs worth showing, the latest first: unfinished ones for two hours, finished ones for ten minutes.
    pub fn view(&self, now: f64) -> Value {
        let typical = median(&self.took);
        let list: Vec<Value> = self
            .jobs
            .iter()
            .rev()
            .filter_map(|j| {
                let done = j.steps.iter().filter(|s| s.state == "done").count();
                let total = j.steps.len();
                let age = now - j.updated;
                if age > 7200.0 || (done == total && age > 600.0) {
                    return None;
                }
                let current = j.steps.iter().find(|s| s.state == "now");
                let spent = current.and_then(|s| s.started).map_or(0.0, |t| now - t);
                let part = match (current, typical) {
                    (Some(_), Some(t)) if t > 0.0 => (spent / t).min(0.9),
                    _ => 0.0,
                };
                let left = typical
                    .filter(|_| done < total)
                    .map(|t| ((total - done) as f64 * t - spent.min(t * 0.9)).max(1.0).round());
                let steps: Vec<Value> = j
                    .steps
                    .iter()
                    .map(|s| json!({"name": s.name, "state": s.state, "seconds": s.seconds.map(f64::round)}))
                    .collect();
                Some(json!({
                    "session": j.session, "title": j.title, "done": done, "total": total, "left": left, "age": age.round(),
                    "percent": (100.0 * (done as f64 + part) / total as f64).round(),
                    "current": current.map(|s| s.name.clone()), "steps": steps,
                }))
            })
            .collect();
        Value::Array(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_and_time_left_come_from_finished_steps() {
        let mut jobs = Jobs::default();
        assert!(jobs.report(
            r#"{"s":"a","t":"demo","steps":[["one","i"],["two","p"],["three","p"]]}"#,
            100.0
        ));
        assert!(jobs.report(
            r#"{"s":"a","t":"demo","steps":[["one","c"],["two","i"],["three","p"]]}"#,
            160.0
        ));
        let view = jobs.view(160.0);
        assert_eq!(view[0]["done"], 1);
        assert_eq!(view[0]["left"], 120.0);
        assert_eq!(view[0]["current"], "two");
        assert!(!jobs.report("not json", 161.0));
    }

    #[test]
    fn two_steps_of_the_same_name_keep_their_own_times() {
        let mut jobs = Jobs::default();
        let list = |a: &str, b: &str| {
            format!(r#"{{"s":"a","t":"demo","steps":[["Run tests","{a}"],["Run tests","{b}"]]}}"#)
        };
        jobs.report(&list("i", "p"), 100.0);
        jobs.report(&list("c", "p"), 150.0);
        let view = jobs.view(150.0);
        assert_eq!(view[0]["steps"][0]["seconds"], 50.0);
        assert!(view[0]["steps"][1]["seconds"].is_null(), "{view}");
        jobs.report(&list("c", "i"), 150.0);
        jobs.report(&list("c", "c"), 160.0);
        assert_eq!(jobs.view(160.0)[0]["steps"][1]["seconds"], 10.0);
    }

    #[test]
    fn lists_come_back_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("spine-jobs-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let mut jobs = Jobs::load(&dir);
        assert!(jobs.report(
            r#"{"s":"a","t":"demo","steps":[["one","c"],["two","i"]]}"#,
            100.0
        ));
        let again = Jobs::load(&dir).view(101.0);
        assert_eq!(again[0]["done"], 1);
        assert_eq!(again[0]["current"], "two");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
