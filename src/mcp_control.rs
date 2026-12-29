// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.

//! The tools that drive Spine: its service, runs started in folders a person allowed, and windows.  Every answer is a
//! short structured record (ids, words from a fixed set, numbers), never a log.  Asking twice is safe for everything but `run_start` (see its description).

use super::{Mcp, NO_WINDOW};
use serde_json::{json, Map, Value};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Duration;

pub const TOOLS: [&str; 7] = [
    "service",
    "run_start",
    "run_stop",
    "run_wait",
    "tasks",
    "label",
    "window",
];
const NEED: &str = "0.8.0";
/// The control versions this connector speaks (see `control::LEVEL`): the monitor says what it speaks in `/health`.
const SPEAKS_MIN: u64 = 1;
const SPEAKS_MAX: u64 = 2;

/// The highest version the connector and the monitor both speak.  A monitor too old to say `control_min` speaks exactly
/// the level it reports.  `Err` carries the code to answer with: the monitor is older than this connector can talk to
/// (`update_needed`), or newer (`connector_old`).
fn negotiate(health: &Value) -> Result<u64, &'static str> {
    let theirs_max = health["control"].as_u64().unwrap_or(0);
    let theirs_min = health["control_min"].as_u64().unwrap_or(theirs_max);
    if theirs_max < SPEAKS_MIN {
        return Err("update_needed");
    }
    if theirs_min > SPEAKS_MAX {
        return Err("connector_old");
    }
    Ok(theirs_max.min(SPEAKS_MAX))
}

/// (name, what it does, [(argument, type, help, allowed words)], required arguments, only reads, ends things)
type Spec = (
    &'static str,
    &'static str,
    &'static [(
        &'static str,
        &'static str,
        &'static str,
        &'static [&'static str],
    )],
    &'static [&'static str],
    bool,
    bool,
);

const SPECS: [Spec; 7] = [
    ("service", "Spine itself. status says if it is up. start works when it is stopped or not running. stop and restart refuse while runs are going unless force is true. After stop it stays stopped until start.",
     &[("action", "string", "What to do.", &["status", "start", "stop", "restart"]),
       ("force", "boolean", "Stop or restart even though runs are going (they keep running, unwatched).", &[])],
     &["action"], false, true),
    ("run_start", "Starts a build or test run in a project folder the user has allowed, watched by Spine, and returns its run id at once. Use profile (a named command from the project's own rule file, e.g. full) or, only where the user allowed it, command. Not safe to repeat blindly: while a run is going, the same folder and command returns that run (already: true). To retry after a lost reply, send the same request_id with the same request: that returns the original run for an hour, even after it ended (age_seconds says how old it is, so a stable id such as tests can give back an old result: use a new id for each new attempt, letters, digits and - _ . only). The same request_id with a different request is refused. Without a request_id, a repeat after the run ended starts it again.",
     &[("folder", "string", "The project folder.", &[]),
       ("profile", "string", "A named command from the project's rule file; full is its main one.", &[]),
       ("command", "array", "The command as a list, e.g. [\"cargo\",\"test\"]. Only in folders allowed for any command.", &[]),
       ("title", "string", "Plain words for the window: the thread or task, e.g. Fix login bug.", &[]),
       ("job", "string", "Plain words for what is running, e.g. Running tests. Never a raw command.", &[]),
       ("window", "boolean", "Open a window for it on screen (default true).", &[]),
       ("request_id", "string", "Any text of yours, new for each deliberate start. Sending it again with the same request gives back the original run; with a different request it is refused.", &[])],
     &["folder"], false, false),
    ("run_stop", "Force-ends a run Spine started, with everything it started (no chance to clean up, so a half-finished git or install step may leave a lock). Stopping one that already ended is fine.",
     &[("run", "string", "The run id from run_start.", &[])], &["run"], false, true),
    ("run_wait", "Waits in one call, no polling, for the first error, a stall or the end of a run, then returns a short summary. If woke is timeout, nothing new: call again.",
     &[("run", "string", "The run id from run_start.", &[]),
       ("seconds", "number", "At most how long (default 30, up to 540).", &[]),
       ("until", "string", "event (default): first error, stall or end. end: only the end.", &["event", "end"])],
     &["run"], true, false),
    ("tasks", "What is running and which tasks have windows; give run for one run's summary.",
     &[("run", "string", "A run id, to see just that run.", &[])], &[], true, false),
    ("label", "Renames a run's window and banner in plain words, any time.",
     &[("run", "string", "The run id.", &[]), ("title", "string", "The thread or task.", &[]),
       ("job", "string", "What is being done.", &[])], &["run"], false, false),
    ("window", "Opens, brings forward (without taking the keyboard) or closes the window of a run or task, or of Spine itself.",
     &[("action", "string", "What to do.", &["open", "focus", "close"]),
       ("target", "string", "A run id, a task key from tasks, or main for Spine's own window.", &[])],
     &["action", "target"], false, false),
];

pub fn specs() -> Vec<Value> {
    SPECS
        .iter()
        .map(|(name, about, args, required, reads, ends)| {
            let mut properties = Map::new();
            for (key, kind, help, words) in *args {
                let mut one = super::schema(kind, help);
                if !words.is_empty() {
                    one["enum"] = json!(words);
                }
                properties.insert((*key).into(), one);
            }
            let mut input = json!({"type": "object", "properties": properties});
            if !required.is_empty() {
                input["required"] = json!(required);
            }
            json!({"name": name, "description": about, "inputSchema": input,
                   "annotations": {"readOnlyHint": reads, "destructiveHint": ends, "idempotentHint": *name != "run_start"}})
        })
        .collect()
}

/// Percent-encoding for a query value.
fn enc(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn query(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}={}", enc(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// What to tell Claude to do about a refusal, in words that leave no path or file name for the scrubber to eat.
fn hint(code: &str) -> Option<&'static str> {
    Some(match code {
        "folder_not_allowed" => "That folder is not allowed. Only the user can allow it: spine --allow \"<project folder>\" (add --worktrees \"<folder that holds its git worktrees>\" to cover those too).",
        "worktree_not_approved" => "That folder is a git worktree of an allowed project, but the folder it sits in is not approved. Only the user can approve it, once for the project: spine --allow \"<project folder>\" --worktrees \"<folder that holds the worktrees>\". Nothing else is needed for later worktrees there.",
        "worktree_not_verified" => "That folder is inside an approved worktree folder, but git does not list it as a worktree of the approved project, or its links do not point back, or a link or junction is in the way, or git itself could not answer (for example it does not trust the repository's owner). Nothing here is for the user to approve: create the worktree with git worktree add inside the approved folder, and tell the user if git reports a problem.",
        "raw_command_not_allowed" => "Only a named profile may run there (in a git worktree, never a raw command). Use profile, or in the project folder itself the user allows any command with: spine --allow \"<project folder>\" --any-command",
        "untrusted_profile" => "The project's rule file is not trusted yet, or in a git worktree it differs from the trusted one. The user trusts this version once with: spine --trust \"<project or worktree folder>\"",
        "no_such_profile" => "The project's rule file has no such name. Names are the keys under commands, or full.",
        "bad_rules_file" => "The project's rule file is not valid JSON.",
        "python_not_found" => "Starting a run needs Python 3.10 or newer on this PC.",
        "too_many_runs" => "Three runs are already going. Wait for one or stop one.",
        "request_id_reused" => "That request_id was used for a different request. Use a new request_id for a new start.",
        "too_fast" => "Too many starts in a minute. Wait a little.",
        "could_not_stop" => "The run is still going: it may need rights Spine lacks. Tell the user.",
        "no_such_folder" | "bad_folder" => "Give an existing folder on a local drive.",
        "give_a_profile_or_a_command" => "Give exactly one of profile or command.",
        "too_long" => "The command is too long to send. Put it in a script file in the project and run that.",
        "garbled" => "Spine did not answer properly just now. Try again in a moment.",
        "start_timeout" | "start_failed" | "check_py_not_found" => "The run could not be started. Spine's check script may be missing or Python too old: tell the user.",
        "unknown_run" => "No run of that number is known to Spine.",
        "stopped" => "Spine was stopped on purpose. Call the service tool with action start.",
        "connector_old" => "Spine was updated and no longer speaks this connector's version. Reading still works. Ask the user to restart Claude so it loads the new connector; starting runs waits until then.",
        "update_needed" => "Spine is too old for this connector. Reading still works. Ask the user to update Spine; starting runs waits until then.",
        _ => return None,
    })
}

fn failed(code: &str) -> Value {
    let mut out = json!({"ok": false, "error": code});
    if let Some(h) = hint(code) {
        out["hint"] = json!(h);
    }
    out
}

impl Mcp {
    fn down_or(&self, why: &str) -> Value {
        match why {
            "down" => failed("service_down"),
            "refused" => failed("refused"),
            "too_long" => failed("too_long"),
            _ => failed("garbled"),
        }
    }

    pub(super) fn control(&self, name: &str, a: &Value) -> Value {
        if name == "service" {
            return self.service(a);
        }
        if self.stopped_on_purpose() && !self.up() {
            return failed("stopped");
        }
        if !self.running() {
            return failed("service_down");
        }
        // A monitor that is merely slow to answer is not an old one.
        let health = match self.request("GET", "/health", 3) {
            Ok(health) => health,
            Err(why) => return self.down_or(why),
        };
        // Reading, stopping and waiting keep working whatever the versions: only what would start or change something
        // is held back when the two share no version.
        let apart = |code: &str| {
            let mut out = failed(code);
            out["need"] = json!(NEED);
            out["monitor"] = json!(health["version"]);
            out["connector"] = json!(env!("CARGO_PKG_VERSION"));
            out
        };
        let speaks = match negotiate(&health) {
            Ok(level) => level,
            Err(code) if matches!(name, "run_start" | "label" | "window") => return apart(code),
            Err(code) => {
                let said = self.ask_monitor(name, a, 0, &health);
                // One from before these tools has no such page at all: the versions are the reason, not a bad answer.
                return if said["error"] == "garbled" {
                    apart(code)
                } else {
                    said
                };
            }
        };
        self.ask_monitor(name, a, speaks, &health)
    }

    /// The question itself, to a monitor that answers; `speaks` is the version both know, 0 for none.
    fn ask_monitor(&self, name: &str, a: &Value, speaks: u64, health: &Value) -> Value {
        let text = |k: &str| a[k].as_str().unwrap_or("").to_string();
        match name {
            "run_start" => {
                let command = a["command"]
                    .as_array()
                    .map(|_| a["command"].to_string())
                    .unwrap_or_default();
                let window = if a["window"].as_bool() == Some(false) {
                    "0"
                } else {
                    "1"
                };
                let q = query(&[
                    ("folder", text("folder")),
                    ("profile", text("profile")),
                    ("argv", command),
                    ("title", text("title")),
                    ("job", text("job")),
                    ("window", window.to_string()),
                    ("request", text("request_id")),
                    (
                        "session",
                        std::env::var("CLAUDE_CODE_SESSION_ID").unwrap_or_default(),
                    ),
                ]);
                match self.request("POST", &format!("/run/start?{q}"), 20) {
                    Ok(said) if said["ok"] == true => {
                        let mut out = self.shape(&said);
                        // Only a monitor of level 2 or later gives the original run back for a repeated request id.
                        let id = text("request_id");
                        let clean: String = id
                            .chars()
                            .filter(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c))
                            .take(64)
                            .collect();
                        out["retry_safe"] = json!(speaks >= 2 && !id.is_empty() && clean == id);
                        out
                    }
                    Ok(said) => {
                        let code = said["error"].as_str().unwrap_or("start_failed");
                        let mut out = failed(code);
                        // The one thing only the user can do, written out so it can be pasted: never run by Claude.
                        if matches!(code, "folder_not_allowed" | "worktree_not_approved") {
                            let profile =
                                std::env::var_os("USERPROFILE").map(std::path::PathBuf::from);
                            let command = crate::control::canonical_folder(&text("folder"))
                                .ok()
                                .and_then(|f| {
                                    crate::worktrees::allow_command(&f, profile.as_deref())
                                });
                            if let Some(command) = command {
                                out["hint"] = json!(super::allow_hint(&command));
                                out["command_for_the_user"] = json!(command);
                            }
                        }
                        out
                    }
                    Err(why) => self.down_or(why),
                }
            }
            "run_stop" => {
                let q = query(&[("run", text("run"))]);
                match self.request("POST", &format!("/run/stop?{q}"), 15) {
                    Ok(said) if said["ok"] == true && said["result"] == "still_running" => {
                        let mut out = failed("could_not_stop");
                        out["run"] = said["run"].clone();
                        out
                    }
                    Ok(said) if said["ok"] == true => {
                        json!({"ok": true, "run": said["run"], "result": said["result"]})
                    }
                    Ok(_) => failed("unknown_run"),
                    Err(why) => self.down_or(why),
                }
            }
            "run_wait" => {
                let seconds = a["seconds"].as_f64().unwrap_or(30.0).clamp(1.0, 540.0);
                let until = if text("until") == "end" {
                    "end"
                } else {
                    "event"
                };
                let q = query(&[
                    ("run", text("run")),
                    ("seconds", seconds.to_string()),
                    ("until", until.into()),
                ]);
                match self.request("GET", &format!("/wait?{q}"), seconds as u64 + 20) {
                    Ok(said) => self.shape(&said),
                    Err(why) => self.down_or(why),
                }
            }
            "tasks" => {
                if !text("run").is_empty() {
                    return match self.request(
                        "GET",
                        &format!("/run?{}", query(&[("run", text("run"))])),
                        10,
                    ) {
                        Ok(said) => self.shape(&said),
                        Err(why) => self.down_or(why),
                    };
                }
                match self.request("GET", "/tasks", 10) {
                    Ok(said) => {
                        json!({"ok": true, "tasks": said["tasks"], "started": said["started"],
                                       "version": health["version"], "uptime": health["uptime"], "speaks": speaks})
                    }
                    Err(why) => self.down_or(why),
                }
            }
            "label" => {
                let q = query(&[
                    ("run", text("run")),
                    ("title", text("title")),
                    ("job", text("job")),
                ]);
                match self.request("POST", &format!("/label?{q}"), 10) {
                    Ok(said) if said["ok"] == true => json!({"ok": true, "run": said["run"]}),
                    Ok(_) => failed("unknown_run"),
                    Err(why) => self.down_or(why),
                }
            }
            "window" => {
                let q = query(&[("action", text("action")), ("target", text("target"))]);
                match self.request("POST", &format!("/window?{q}"), 15) {
                    Ok(said) => {
                        let mut out = json!({"ok": said["ok"], "window": said["window"]});
                        if said["ok"] != true {
                            out["error"] = said["why"].clone();
                        }
                        out
                    }
                    Err(why) => self.down_or(why),
                }
            }
            _ => failed("no_such_tool"),
        }
    }

    /// A run as the connector tells it: the state in a word, numbers, and the first error cut to a few lines.
    fn shape(&self, said: &Value) -> Value {
        let state = said["state"].as_str().unwrap_or("unknown");
        let mut out = json!({"ok": !["unknown", "lost"].contains(&state), "run": said["run"], "state": state});
        for key in [
            "woke",
            "already",
            "age_seconds",
            "exit",
            "seconds",
            "percent",
            "step",
            "window",
            "stalls",
        ] {
            if !said[key].is_null() {
                out[key] = said[key].clone();
            }
        }
        // Passed and failed, as the run's last count has them (the same words as build_status).
        if let Some(counts) = crate::mcp::test_counts(said) {
            out["tests"] = counts;
        } else if !said["tests"].is_null() {
            out["tests"] = said["tests"].clone();
        }
        if !said["first_error"].is_null() {
            let found = self.failure(&said["first_error"]);
            out["error"] = json!({"why": found["why"], "next": found["next"],
                                  "lines": found["lines"].as_array().map(|l| l.iter().take(8).cloned().collect::<Vec<_>>()),
                                  "known_fix": found["known_fix"]});
        }
        if out["ok"] == false {
            out["error"] = json!(if state == "lost" {
                "lost"
            } else {
                "unknown_run"
            });
        }
        out
    }

    // ---- the service ----

    fn exe(&self) -> Option<std::path::PathBuf> {
        std::env::current_exe().ok().map(super::installed)
    }

    fn service(&self, a: &Value) -> Value {
        let force = a["force"].as_bool() == Some(true);
        match a["action"].as_str().unwrap_or("status") {
            "status" => self.service_status(),
            "start" => self.service_start(),
            "stop" => self.service_stop(force),
            "restart" => {
                let stopped = self.service_stop(force);
                if stopped["ok"] == false {
                    return stopped;
                }
                self.service_start()
            }
            _ => failed("bad_action"),
        }
    }

    fn service_status(&self) -> Value {
        let health = self
            .request("GET", "/health", 3)
            .ok()
            .filter(|h| h["app"] == "spine");
        let up = health.is_some();
        let health = health.unwrap_or_default();
        json!({"ok": true, "up": up, "stopped_on_purpose": !up && self.stopped_on_purpose(),
               "version": health["version"], "uptime": health["uptime"], "control": health["control"],
               "connector": env!("CARGO_PKG_VERSION")})
    }

    fn service_start(&self) -> Value {
        if self.up() {
            let mut out = self.service_status();
            out["already"] = json!(true);
            return out;
        }
        let _ = std::fs::remove_file(self.data.join("stopped"));
        let Some(exe) = self.exe() else {
            return failed("no_program");
        };
        // A Stop that comes after this one wins, even when this start is still on its way.
        let cleared = !self.stopped_on_purpose();
        let _ = Command::new(exe)
            .arg("--background")
            .args(cleared.then_some("--unless-stopped"))
            .creation_flags(NO_WINDOW)
            .spawn();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(150));
            if self.up() {
                let mut out = self.service_status();
                out["started"] = json!(true);
                return out;
            }
        }
        failed("did_not_start")
    }

    fn service_stop(&self, force: bool) -> Value {
        // Even when it is already down, the stop is remembered: nothing may bring it back by itself.
        let _ = std::fs::create_dir_all(&self.data);
        if !self.up() {
            let _ = std::fs::write(self.data.join("stopped"), "");
            return json!({"ok": true, "up": false, "already": true});
        }
        let started = self
            .get("/health")
            .and_then(|h| h["runs"].as_u64())
            .unwrap_or(0) as usize;
        let going = started.max(
            self.get("/runs")
                .and_then(|r| r.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter(|r| r["state"] == "running")
                .count(),
        );
        if going > 0 && !force {
            return json!({"ok": false, "error": "busy", "runs": going,
                          "hint": "Runs are going. Stopping would leave them unwatched. Pass force true to stop anyway."});
        }
        let Some(exe) = self.exe() else {
            return failed("no_program");
        };
        let _ = Command::new(exe)
            .arg("--stop")
            .creation_flags(NO_WINDOW)
            .status();
        for _ in 0..80 {
            if !self.up() {
                let _ = std::fs::write(self.data.join("stopped"), "");
                return json!({"ok": true, "up": false});
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        failed("did_not_stop")
    }
}
