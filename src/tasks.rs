// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! What is going on, task by task, and which windows that calls for.  A task is a Claude session (its to-do list and
//! the builds it wraps), or a build nothing claims.  Pure: the monitor gathers, this decides.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Accents that are never read as a result: no green, red or amber.
const COLOURS: [u32; 8] = [
    0x3B6FE0, 0x8A4FD0, 0x0F9A9A, 0xFF6BC1, 0x7C7CFF, 0x4FC3F7, 0xD18BFF, 0x8FA3C8,
];
/// The most task windows open at once.
pub const MOST: usize = 4;
/// A build shorter than this never gets a window of its own: it would only flash.
const BRIEF: f64 = 8.0;

/// One watched run, as far as this needs it.
pub struct RunFacts {
    pub id: String,
    pub session: String,
    pub title: String,
    pub running: bool,
    pub state: &'static str,
    pub percent: f64,
    pub elapsed: f64,
    pub step: String,
    /// When it last wrote.
    pub last: f64,
}

/// How long a run took: until it ended, and only until now while it is still going.  A finished run's time must not
/// keep growing with the clock.
pub fn run_seconds(created: f64, ended: Option<f64>, now: f64) -> f64 {
    (ended.unwrap_or(now) - created).max(0.0)
}

/// Running, ten minutes past its last word, or two hours when it failed: a failure waits to be seen.
pub fn shown(r: &RunFacts, now: f64) -> bool {
    let failed = r.state == "stopped" || r.state == "unsure";
    r.running || now - r.last < if failed { 7200.0 } else { 600.0 }
}

/// No two tasks on screen share a colour, and a task keeps the one it got.
pub fn assign(tasks: &mut [Value], given: &mut Vec<(String, u32)>) {
    let keys: Vec<String> = tasks
        .iter()
        .filter_map(|t| t["key"].as_str().map(str::to_string))
        .collect();
    let mut used: Vec<u32> = vec![];
    for (task, key) in tasks.iter_mut().zip(&keys) {
        let had = given.iter().find(|g| &g.0 == key).map(|g| g.1);
        // Its old colour, unless a task already listed has taken it while this one was away.
        let found = had.filter(|c| !used.contains(c)).unwrap_or_else(|| {
            // The first free colour in the list: blue, then purple, then teal, the same in light and dark.
            let free = COLOURS
                .iter()
                .copied()
                .find(|c| !used.contains(c))
                .unwrap_or_else(|| colour(key));
            given.retain(|g| &g.0 != key);
            given.push((key.clone(), free));
            free
        });
        used.push(found);
        task["colour"] = json!(found);
    }
    let extra = given.len().saturating_sub(100);
    given.drain(..extra);
}

/// The same task always gets the same colour.
pub fn colour(key: &str) -> u32 {
    let hash = key.bytes().fold(0x811C_9DC5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    COLOURS[hash as usize % COLOURS.len()]
}

/// The tasks worth showing, active ones first and the newest first among them.  `jobs` is Jobs::view.
pub fn list(runs: &[RunFacts], jobs: &Value, now: f64) -> Vec<Value> {
    let mut out: Vec<(bool, f64, Value)> = vec![];
    let mut claimed: HashSet<&str> = HashSet::new();
    let newest = |session: &str| {
        runs.iter()
            .filter(|r| r.session == session)
            .max_by(|a, b| a.running.cmp(&b.running).then(a.last.total_cmp(&b.last)))
    };
    for job in jobs.as_array().into_iter().flatten() {
        let Some(session) = job["session"].as_str() else {
            continue;
        };
        claimed.insert(session);
        let (done, total) = (
            job["done"].as_u64().unwrap_or(0),
            job["total"].as_u64().unwrap_or(0),
        );
        let age = job["age"].as_f64().unwrap_or(0.0);
        let run = newest(session).filter(|r| shown(r, now));
        let building = run.is_some_and(|r| r.running && r.elapsed >= BRIEF);
        let failed = run.is_some_and(|r| r.state == "stopped" || r.state == "unsure");
        let working = done < total && age < 600.0 && total >= 2;
        let state = if building || working {
            "active"
        } else if failed {
            "failed"
        } else if done == total {
            "done"
        } else {
            "idle"
        };
        let now_doing = match run.filter(|r| r.running) {
            Some(r) => format!("building: {}", r.step),
            None => job["current"].as_str().unwrap_or("").to_string(),
        };
        let at = run.map_or(now - age, |r| r.last.max(now - age));
        out.push((
            state == "active",
            at,
            json!({"key": session, "title": job["title"], "colour": colour(session), "state": state,
                   "done": done, "total": total, "percent": job["percent"], "now": now_doing,
                   "run": run.map(|r| r.id.clone())}),
        ));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut rest: Vec<&RunFacts> = runs.iter().collect();
    rest.sort_by(|a, b| b.running.cmp(&a.running).then(b.last.total_cmp(&a.last)));
    for r in rest {
        let key = if r.session.is_empty() {
            format!("run-{}", r.id)
        } else {
            r.session.clone()
        };
        if claimed.contains(key.as_str()) || !seen.insert(key.clone()) {
            continue;
        }
        if !shown(r, now) {
            continue;
        }
        let state = match r.state {
            "running" if r.elapsed >= BRIEF => "active",
            "running" => "idle",
            "stopped" | "unsure" => "failed",
            "passed" => "done",
            _ => "idle",
        };
        out.push((
            state == "active",
            r.last,
            json!({"key": key, "title": r.title, "colour": colour(&key), "state": state,
                   "done": null, "total": null, "percent": r.percent, "now": r.step, "run": r.id,
                   "seconds": r.elapsed.round()}),
        ));
    }
    out.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    out.into_iter().take(12).map(|t| t.2).collect()
}

/// The tasks that should get a new window: active ones without one, that the user has not closed, up to `MOST`.
pub fn to_open(tasks: &[Value], open: &HashSet<String>, closed: &[String]) -> Vec<String> {
    tasks
        .iter()
        .filter(|t| t["state"] == "active")
        .filter_map(|t| t["key"].as_str())
        .filter(|k| !open.contains(*k) && !closed.iter().any(|c| c == k))
        .take(MOST.saturating_sub(open.len()))
        .map(str::to_string)
        .collect()
}

/// A window that has not asked for its task this long is gone.
const GONE: f64 = 6.0;

/// Which task windows are up.  Each asks for its task every second; one that stops asking while the monitor kept
/// running was closed by the user, and that task never gets another.
#[derive(Default)]
pub struct Windows {
    live: HashMap<String, f64>,
    /// The place along the screen each window took.
    places: HashMap<String, usize>,
    pub closed: Vec<String>,
    ticked: f64,
    since: f64,
}

impl Windows {
    /// `closed`: the tasks whose windows the user closed before.
    pub fn new(closed: Vec<String>) -> Self {
        Windows {
            closed,
            ..Default::default()
        }
    }

    pub fn seen(&mut self, key: &str, now: f64) {
        self.live.insert(key.to_string(), now);
    }

    /// Where a window says it sits.
    pub fn at(&mut self, key: &str, place: usize) {
        self.places.insert(key.to_string(), place);
    }

    /// The window closed itself, its task being over: new work may open one again.
    pub fn ended(&mut self, key: &str) {
        self.live.remove(key);
        self.places.remove(key);
    }

    /// Whether this task's window is up (or just asked for).
    pub fn is_live(&self, key: &str) -> bool {
        self.live.contains_key(key)
    }

    /// Asked for by name (Claude, through the connector): a task the user closed earlier may open again, and the
    /// window goes to the place the user last left one, else the first free place.  Returns that place.
    pub fn open_now(&mut self, key: &str, now: f64) -> usize {
        self.closed.retain(|c| c != key);
        let place = (0..)
            .find(|i| !self.places.values().any(|p| p == i))
            .unwrap_or(0);
        self.places.insert(key.to_string(), place);
        self.live.insert(key.to_string(), now + 15.0);
        place
    }

    /// Closed by name: it stays closed, like one the user closed, until it is asked for again.
    pub fn close_now(&mut self, key: &str) {
        self.ended(key);
        if !self.closed.iter().any(|c| c == key) {
            self.closed.push(key.to_string());
        }
    }

    /// The tasks to open windows for now, each with a free place, and whether `closed` gained one.
    pub fn tick(&mut self, tasks: &[Value], now: f64) -> (Vec<(String, usize)>, bool) {
        // After a sleep or a stall nobody has had a chance to ask: that closes nothing.
        if now - self.ticked > GONE {
            self.live.values_mut().for_each(|at| *at = (*at).max(now));
        }
        self.ticked = now;
        if self.since == 0.0 {
            self.since = now;
        }
        let gone: Vec<String> = self
            .live
            .iter()
            .filter(|(_, at)| now - **at > GONE)
            .map(|(k, _)| k.clone())
            .collect();
        let changed = !gone.is_empty();
        for key in gone {
            self.ended(&key);
            self.closed.push(key);
        }
        let extra = self.closed.len().saturating_sub(200);
        self.closed.drain(..extra);
        // Windows that outlived a restart get a moment to say so.
        if now - self.since < 8.0 {
            return (vec![], changed);
        }
        let open: HashSet<String> = self.live.keys().cloned().collect();
        let fresh = to_open(tasks, &open, &self.closed);
        let mut out = vec![];
        for key in fresh {
            let place = (0..)
                .find(|i| !self.places.values().any(|p| p == i))
                .unwrap_or(0);
            self.places.insert(key.clone(), place);
            self.live.insert(key.clone(), now + 15.0); // time to start
            out.push((key, place));
        }
        (out, changed)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_first_tasks_get_blue_then_purple_then_teal() {
        let mut tasks = vec![
            serde_json::json!({"key": "a"}),
            serde_json::json!({"key": "b"}),
            serde_json::json!({"key": "c"}),
        ];
        super::assign(&mut tasks, &mut vec![]);
        let got: Vec<u64> = tasks
            .iter()
            .map(|t| t["colour"].as_u64().unwrap())
            .collect();
        assert_eq!(got, vec![0x3B6FE0, 0x8A4FD0, 0x0F9A9A]);
    }

    #[test]
    fn a_finished_runs_time_stops_when_it_ends() {
        use super::run_seconds;
        assert_eq!(run_seconds(100.0, Some(111.0), 500.0), 11.0);
        assert_eq!(run_seconds(100.0, None, 142.0), 42.0);
        assert_eq!(run_seconds(100.0, Some(90.0), 500.0), 0.0);
    }

    use super::*;

    fn run(id: &str, session: &str, state: &'static str, last: f64) -> RunFacts {
        RunFacts {
            id: id.into(),
            session: session.into(),
            title: id.into(),
            running: state == "running",
            state,
            percent: 50.0,
            elapsed: 30.0,
            step: "tests".into(),
            last,
        }
    }

    #[test]
    fn a_session_and_its_build_are_one_task_and_others_stand_alone() {
        let jobs = json!([{"session": "s1", "title": "shop", "done": 1, "total": 3, "percent": 40, "age": 5.0,
                           "current": "write"}]);
        let runs = [
            run("a", "s1", "running", 1000.0),
            run("b", "", "running", 999.0),
            run("c", "s2", "passed", 998.0),
            run("old", "", "passed", 10.0),
        ];
        let tasks = list(&runs, &jobs, 1000.0);
        let seen: Vec<(&str, &str)> = tasks
            .iter()
            .filter_map(|t| Some((t["key"].as_str()?, t["state"].as_str()?)))
            .collect();
        assert_eq!(
            seen,
            [("s1", "active"), ("run-b", "active"), ("s2", "done")]
        );
        assert_eq!(tasks[0]["run"], "a");
        assert_eq!(tasks[0]["now"], "building: tests");
    }

    #[test]
    fn a_window_is_opened_once_and_never_again_after_the_user_closes_it() {
        let tasks: Vec<Value> = (0..6)
            .map(|i| json!({"key": format!("t{i}"), "state": "active"}))
            .collect();
        let mut open = HashSet::new();
        assert_eq!(to_open(&tasks, &open, &[]).len(), MOST);
        open.insert("t0".to_string());
        let next = to_open(&tasks, &open, &["t1".to_string()]);
        assert_eq!(next, ["t2", "t3", "t4"]);
        assert_eq!(colour("t0"), colour("t0"));
        let mut many: Vec<Value> = (0..6).map(|i| json!({"key": format!("t{i}")})).collect();
        let mut given = vec![];
        assign(&mut many, &mut given);
        let used: HashSet<u64> = many.iter().filter_map(|t| t["colour"].as_u64()).collect();
        assert_eq!(used.len(), 6, "all different");
        let first = many[3]["colour"].clone();
        many.reverse();
        assign(&mut many, &mut given);
        assert_eq!(many[2]["colour"], first, "and kept");
    }

    #[test]
    fn a_window_asked_for_by_name_opens_again_and_one_closed_by_name_stays_closed() {
        let tasks = [json!({"key": "a", "state": "active"})];
        let mut w = Windows::new(vec!["a".to_string()]);
        assert!(!w.is_live("a"));
        assert_eq!(w.open_now("a", 10.0), 0);
        assert!(w.is_live("a") && w.closed.is_empty());
        assert_eq!(w.open_now("b", 10.0), 1, "the next free place");
        w.close_now("a");
        w.close_now("a");
        assert!(!w.is_live("a"));
        assert_eq!(w.closed, ["a"], "once");
        assert!(w.tick(&tasks, 100.0).0.is_empty());
        assert!(
            w.tick(&tasks, 120.0).0.is_empty(),
            "closed by name stays closed"
        );
    }

    #[test]
    fn a_window_that_stops_asking_was_closed_but_a_sleeping_pc_closes_nothing() {
        let tasks = [json!({"key": "a", "state": "active"})];
        let mut w = Windows::default();
        assert!(
            w.tick(&tasks, 100.0).0.is_empty(),
            "not right after starting"
        );
        assert_eq!(w.tick(&tasks, 109.0).0, [("a".to_string(), 0)]);
        w.seen("a", 112.0);
        assert!(w.tick(&tasks, 114.0).0.is_empty());
        assert!(w.tick(&tasks, 9000.0).0.is_empty());
        assert!(w.closed.is_empty(), "the PC slept");
        for at in [9002.0, 9004.0, 9006.0, 9008.0] {
            assert!(w.tick(&tasks, at).0.is_empty());
        }
        assert_eq!(w.closed, ["a"]);
        w.ended("a");
        assert!(
            w.tick(&tasks, 9010.0).0.is_empty(),
            "closed by the user stays closed"
        );
    }
}
